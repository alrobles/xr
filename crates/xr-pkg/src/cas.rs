//! Content-addressable store (CAS) for verified package tarballs.
//! Entries publish atomically at `<root>/sha256/<prefix2>/<sha256>` frozen
//! read-only (`0444` files / `0555` dirs on Unix) with a `.xr-cas-meta.toml`
//! sidecar; `verify_entry` re-audits modes, file set, and digests so same-UID
//! mutation after publication is detected as cache poisoning.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, EntryType};

const META_FILE_NAME: &str = ".xr-cas-meta.toml";
pub const MAX_DECOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ARCHIVE_ENTRIES: usize = 4_096;
pub const MAX_EXPANSION_RATIO: u64 = 100;
const EXPANSION_GRACE_BYTES: u64 = 8 * 1024 * 1024;

static STAGING_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Local CAS root (e.g. an `ext4` path or `$TMPDIR`-backed directory).
#[derive(Debug, Clone)]
pub struct CasStore {
    pub root: PathBuf,
}

/// Result of a successful `verify_entry` audit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasVerification {
    pub entry_dir: PathBuf,
    pub tree_sha256: String,
    pub file_count: usize,
}

/// Handle to a published CAS entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasEntry {
    pub package: String,
    pub version: String,
    pub tarball_sha256: String,
    pub tree_sha256: String,
    pub abi_fingerprint: String,
    pub entry_dir: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
struct CasMetaFile {
    package: String,
    version: String,
    tarball_sha256: String,
    tree_sha256: String,
    abi_fingerprint: String,
    file_count: usize,
    files: Vec<CasMetaFileEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CasMetaFileEntry {
    path: String,
    size: u64,
    sha256: String,
}

struct WalkedFile {
    rel: String,
    path: PathBuf,
}

/// RAII guard for the in-root staging directory used during ingest.
struct StagingDir(PathBuf);

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = chmod_tree(&self.0, 0o644, 0o755);
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl CasStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Read a `.tar.gz` file from disk, compute its SHA-256, and ingest it into the CAS.
    pub fn ingest_tarball_file(
        &self,
        name: &str,
        version: &str,
        tarball_path: &Path,
        abi_fingerprint: &str,
    ) -> Result<CasEntry> {
        let bytes = fs::read(tarball_path)
            .with_context(|| format!("failed to read {}", tarball_path.display()))?;
        let sha = sha256_hex(&bytes);
        self.ingest_tarball(name, version, &bytes, &sha, abi_fingerprint)
    }

    /// Ingest a `.tar.gz` package tarball into the CAS.
    ///
    /// `expected_sha256` must equal the SHA-256 of `tarball_gz_bytes` and names
    /// the published entry. Returns the published [`CasEntry`].
    pub fn ingest_tarball(
        &self,
        name: &str,
        version: &str,
        tarball_gz_bytes: &[u8],
        expected_sha256: &str,
        abi_fingerprint: &str,
    ) -> Result<CasEntry> {
        self.ingest_tarball_with_limit(
            name,
            version,
            tarball_gz_bytes,
            expected_sha256,
            abi_fingerprint,
            MAX_DECOMPRESSED_BYTES,
        )
    }

    /// Ingest a `.tar.gz` package tarball into the CAS with an explicit decompression cap.
    pub fn ingest_tarball_with_limit(
        &self,
        name: &str,
        version: &str,
        tarball_gz_bytes: &[u8],
        expected_sha256: &str,
        abi_fingerprint: &str,
        max_decompressed_bytes: u64,
    ) -> Result<CasEntry> {
        if !is_sha256_hex(expected_sha256) {
            bail!("invalid expected sha256 `{expected_sha256}`");
        }
        let actual = sha256_hex(tarball_gz_bytes);
        if actual != expected_sha256 {
            bail!("tarball sha256 mismatch: expected {expected_sha256}, computed {actual}");
        }
        ensure_cas_root_0700(&self.root)?;

        let entry_dir = self.entry_dir(expected_sha256);
        if entry_dir.is_dir() {
            // Already published: reuse it, but only after re-verifying integrity.
            self.verify_entry(expected_sha256)?;
            let meta = read_cas_meta(&entry_dir)?;
            return Ok(CasEntry::from_meta(meta, entry_dir));
        }

        let staging = self.create_staging_dir()?;
        extract_tar_gz(tarball_gz_bytes, &staging.0, max_decompressed_bytes)?;

        let mut meta_files = Vec::new();
        let mut tree_input = String::new();
        for file in walk_files(&staging.0)? {
            if file.rel == META_FILE_NAME {
                bail!("tarball contains reserved CAS metadata path `{META_FILE_NAME}`");
            }
            let (size, file_sha) =
                hash_file(&file.path).with_context(|| format!("failed to hash `{}`", file.rel))?;
            tree_input.push_str(&format!("{}\0{size}\0{file_sha}\n", file.rel));
            meta_files.push(CasMetaFileEntry {
                path: file.rel,
                size,
                sha256: file_sha,
            });
        }
        let tree_sha256 = sha256_hex(tree_input.as_bytes());

        let meta = CasMetaFile {
            package: name.to_owned(),
            version: version.to_owned(),
            tarball_sha256: expected_sha256.to_owned(),
            tree_sha256: tree_sha256.clone(),
            abi_fingerprint: abi_fingerprint.to_owned(),
            file_count: meta_files.len(),
            files: meta_files,
        };
        let meta_toml =
            toml::to_string_pretty(&meta).context("failed to serialize CAS metadata")?;
        fs::write(staging.0.join(META_FILE_NAME), meta_toml)?;

        // Publish first, freeze second: rename(2) needs write permission on the
        // moved directory itself (to update `..`), so it cannot be 0555 yet.
        let parent = entry_dir
            .parent()
            .context("CAS entry path has no parent directory")?;
        fs::create_dir_all(parent)?;
        fs::rename(&staging.0, &entry_dir)
            .with_context(|| format!("failed to publish CAS entry {}", entry_dir.display()))?;
        if let Err(e) = chmod_tree(&entry_dir, 0o444, 0o555) {
            let _ = chmod_tree(&entry_dir, 0o644, 0o755);
            let _ = fs::remove_dir_all(&entry_dir);
            return Err(e).context("failed to freeze CAS entry");
        }

        Ok(CasEntry::from_meta(meta, entry_dir))
    }

    /// Re-audit a published entry: permissions, file set, and all digests.
    ///
    /// Any mutation — including same-UID `chmod` + edit — fails with a
    /// `"cache poisoning detected"` error.
    pub fn verify_entry(&self, expected_sha256: &str) -> Result<CasVerification> {
        if !is_sha256_hex(expected_sha256) {
            bail!("invalid expected sha256 `{expected_sha256}`");
        }
        ensure_cas_root_0700(&self.root)?;
        let entry_dir = self.entry_dir(expected_sha256);
        if !entry_dir.is_dir() {
            bail!("CAS entry not found for sha256 {expected_sha256}");
        }
        let meta = read_cas_meta(&entry_dir)?;
        if meta.tarball_sha256 != expected_sha256 {
            return Err(poisoning(
                "metadata tarball_sha256 does not match entry address",
            ));
        }
        let (tree_sha256, file_count) = audit_entry(&entry_dir, &meta)
            .map_err(|e| anyhow::anyhow!("cache poisoning detected: {e}"))?;
        Ok(CasVerification {
            entry_dir,
            tree_sha256,
            file_count,
        })
    }

    pub fn read_meta_identity(&self, expected_sha256: &str) -> Result<(String, String)> {
        let meta = read_cas_meta(&self.entry_dir(expected_sha256))?;
        Ok((meta.package, meta.version))
    }

    /// Verify an entry, then materialize it into `library_dir/pkg_name`.
    ///
    /// Files are hard-linked from the CAS; on `EXDEV` (`CrossesDevices`) the
    /// implementation falls back to copying.
    pub fn link_into_library(
        &self,
        expected_sha256: &str,
        library_dir: &Path,
        pkg_name: &str,
    ) -> Result<PathBuf> {
        anyhow::ensure!(
            crate::lockfile::is_valid_cran_pkg_name(pkg_name),
            "invalid CRAN package name `{pkg_name}`"
        );
        let verification = self.verify_entry(expected_sha256)?;
        let meta = read_cas_meta(&verification.entry_dir)?;
        let dest = library_dir.join(pkg_name);
        fs::create_dir_all(&dest)?;
        let pkg_prefix = format!("{pkg_name}/");
        for file in &meta.files {
            let src = verification.entry_dir.join(&file.path);
            let rel = file.path.strip_prefix(&pkg_prefix).unwrap_or(&file.path);
            let target = dest.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            if fs::symlink_metadata(&target).is_ok() {
                fs::remove_file(&target)
                    .with_context(|| format!("failed to replace `{}`", target.display()))?;
            }
            match fs::hard_link(&src, &target) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
                    fs::copy(&src, &target)
                        .with_context(|| format!("failed to copy `{}`", file.path))?;
                }
                Err(e) => {
                    return Err(e).with_context(|| format!("failed to link `{}`", file.path));
                }
            }
        }
        Ok(dest)
    }

    /// Restore writable permissions across the whole CAS root so temporary
    /// test directories (`tempfile::TempDir`) can be removed cleanly.
    pub fn unfreeze_cas_for_cleanup(&self) -> Result<()> {
        if self.root.exists() {
            chmod_tree(&self.root, 0o644, 0o755)?;
            ensure_cas_root_0700(&self.root)?;
        }
        Ok(())
    }

    fn entry_dir(&self, sha256: &str) -> PathBuf {
        self.root.join("sha256").join(&sha256[..2]).join(sha256)
    }

    fn create_staging_dir(&self) -> Result<StagingDir> {
        ensure_cas_root_0700(&self.root)?;
        for _ in 0..16 {
            let unique = format!(
                ".staging-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or_default(),
                STAGING_COUNTER.fetch_add(1, Ordering::Relaxed),
            );
            let path = self.root.join(unique);
            match fs::create_dir(&path) {
                Ok(()) => return Ok(StagingDir(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).context("failed to create CAS staging dir"),
            }
        }
        bail!("could not allocate a unique CAS staging directory")
    }
}

impl CasEntry {
    fn from_meta(meta: CasMetaFile, entry_dir: PathBuf) -> Self {
        Self {
            package: meta.package,
            version: meta.version,
            tarball_sha256: meta.tarball_sha256,
            tree_sha256: meta.tree_sha256,
            abi_fingerprint: meta.abi_fingerprint,
            entry_dir,
        }
    }
}

fn poisoning(msg: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("cache poisoning detected: {msg}")
}

fn read_cas_meta(entry_dir: &Path) -> Result<CasMetaFile> {
    let path = entry_dir.join(META_FILE_NAME);
    let text = fs::read_to_string(&path)
        .with_context(|| format!("CAS entry is missing `{META_FILE_NAME}`"))?;
    toml::from_str(&text).context("invalid CAS metadata")
}

/// Full audit of a published entry. Every failure is reported to the caller,
/// which wraps it as cache poisoning.
fn audit_entry(entry_dir: &Path, meta: &CasMetaFile) -> Result<(String, usize)> {
    if meta.file_count != meta.files.len() {
        bail!("metadata file_count does not match the file list");
    }
    let meta_paths: BTreeSet<&str> = meta.files.iter().map(|f| f.path.as_str()).collect();
    if meta_paths.len() != meta.files.len() {
        bail!("duplicate paths in CAS metadata");
    }

    audit_dirs_readonly(entry_dir)?;
    let files = walk_files(entry_dir)?;
    for file in &files {
        ensure_readonly(&file.path)?;
    }

    let actual_paths: BTreeSet<&str> = files
        .iter()
        .map(|f| f.rel.as_str())
        .filter(|rel| *rel != META_FILE_NAME)
        .collect();
    let missing: Vec<&str> = meta_paths.difference(&actual_paths).copied().collect();
    let extra: Vec<&str> = actual_paths.difference(&meta_paths).copied().collect();
    if !missing.is_empty() || !extra.is_empty() {
        bail!("file set mismatch (missing: {missing:?}, extra: {extra:?})");
    }

    let meta_by_path: BTreeMap<&str, &CasMetaFileEntry> =
        meta.files.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut tree_input = String::new();
    let mut count = 0usize;
    for file in &files {
        if file.rel == META_FILE_NAME {
            continue;
        }
        let (size, sha) = hash_file(&file.path)?;
        tree_input.push_str(&format!("{}\0{size}\0{sha}\n", file.rel));
        match meta_by_path.get(file.rel.as_str()) {
            Some(expected) if expected.size == size && expected.sha256 == sha => {}
            _ => bail!("content mismatch for `{}`", file.rel),
        }
        count += 1;
    }
    let tree_sha256 = sha256_hex(tree_input.as_bytes());
    if tree_sha256 != meta.tree_sha256 {
        bail!("tree_sha256 mismatch");
    }
    if count != meta.file_count {
        bail!("file_count mismatch");
    }
    Ok((tree_sha256, count))
}

struct LimitedReader<R> {
    inner: R,
    read_bytes: u64,
    limit: u64,
}

impl<R: Read> Read for LimitedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.limit.saturating_sub(self.read_bytes);
        if remaining == 0 {
            let mut probe = [0u8; 1];
            if self.inner.read(&mut probe)? > 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("CAS decompression limit exceeded ({} bytes)", self.limit),
                ));
            }
            return Ok(0);
        }
        let max_to_read = (buf.len() as u64).min(remaining) as usize;
        let n = self.inner.read(&mut buf[..max_to_read])?;
        self.read_bytes = self.read_bytes.saturating_add(n as u64);
        Ok(n)
    }
}

fn extract_tar_gz(bytes: &[u8], dest: &Path, max_decompressed_bytes: u64) -> Result<()> {
    let ratio_cap = (bytes.len() as u64)
        .saturating_mul(MAX_EXPANSION_RATIO)
        .max(EXPANSION_GRACE_BYTES);
    let effective_limit = max_decompressed_bytes.min(ratio_cap);

    let decoder = GzDecoder::new(bytes);
    let limited = LimitedReader {
        inner: decoder,
        read_bytes: 0,
        limit: effective_limit,
    };
    let mut archive = Archive::new(limited);
    let entries = archive.entries().context("failed to read tar.gz entries")?;
    let mut count = 0usize;
    for entry in entries {
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            bail!("tarball exceeded max entry count ({MAX_ARCHIVE_ENTRIES})");
        }
        let mut entry = entry.context("failed to read tar entry")?;
        let declared_size = entry.header().size().unwrap_or(0);
        if declared_size > effective_limit {
            bail!("tar entry size {declared_size} exceeds decompression limit {effective_limit}");
        }
        let rel = entry
            .path()
            .context("failed to read tar entry path")?
            .into_owned();
        validate_tar_path(&rel)?;
        match entry.header().entry_type() {
            EntryType::Directory => {
                fs::create_dir_all(dest.join(&rel))?;
            }
            EntryType::Regular => {
                let target = dest.join(&rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = fs::File::create(&target)
                    .with_context(|| format!("failed to create `{}`", target.display()))?;
                io::copy(&mut entry, &mut out)
                    .with_context(|| format!("failed to extract `{}`", rel.display()))?;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(unix)]
fn ensure_cas_root_0700(root: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(root).context("failed to create CAS root")?;
    fs::set_permissions(root, fs::Permissions::from_mode(0o700))
        .with_context(|| format!("failed to enforce 0700 on CAS root {}", root.display()))?;
    let mode = fs::metadata(root)?.permissions().mode() & 0o777;
    if (mode & 0o077) != 0 {
        bail!(
            "CAS root {} has unsafe group/world permissions ({mode:o})",
            root.display()
        );
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_cas_root_0700(root: &Path) -> Result<()> {
    fs::create_dir_all(root).context("failed to create CAS root")
}

/// Reject absolute paths and any `..`/prefix component (tar-slip defense).
fn validate_tar_path(path: &Path) -> Result<()> {
    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            _ => bail!("unsafe path `{}` in tarball", path.display()),
        }
    }
    if !has_normal {
        bail!("empty path in tarball");
    }
    Ok(())
}

fn audit_dirs_readonly(dir: &Path) -> Result<()> {
    ensure_readonly(dir)?;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            audit_dirs_readonly(&entry.path())?;
        }
    }
    Ok(())
}

fn walk_files(root: &Path) -> Result<Vec<WalkedFile>> {
    let mut out = Vec::new();
    collect_files(root, root, &mut out)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn collect_files(base: &Path, dir: &Path, out: &mut Vec<WalkedFile>) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .with_context(|| format!("failed to read directory `{}`", dir.display()))?
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_files(base, &path, out)?;
        } else if file_type.is_file() {
            out.push(WalkedFile {
                rel: rel_slash(base, &path),
                path,
            });
        } else {
            bail!("non-regular file `{}` in tree", path.display());
        }
    }
    Ok(())
}

fn rel_slash(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn hash_file(path: &Path) -> Result<(u64, String)> {
    let mut file =
        fs::File::open(path).with_context(|| format!("failed to open `{}`", path.display()))?;
    let mut hasher = Sha256::new();
    let mut len = 0u64;
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
    Ok((len, hex::encode(hasher.finalize())))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(unix)]
fn ensure_readonly(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path)?.permissions().mode();
    if mode & 0o222 != 0 {
        bail!("`{}` is writable (mode {mode:o})", path.display());
    }
    Ok(())
}

#[cfg(not(unix))]
fn ensure_readonly(path: &Path) -> Result<()> {
    let meta = fs::metadata(path)?;
    if meta.is_file() && !meta.permissions().readonly() {
        bail!("`{}` is writable on non-unix host", path.display());
    }
    Ok(())
}

#[cfg(unix)]
fn chmod_tree(root: &Path, file_mode: u32, dir_mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        let meta = fs::symlink_metadata(&path)?;
        let file_type = meta.file_type();
        if file_type.is_dir() {
            fs::set_permissions(&path, fs::Permissions::from_mode(dir_mode))?;
            for entry in fs::read_dir(&path)? {
                stack.push(entry?.path());
            }
        } else if file_type.is_file() {
            fs::set_permissions(&path, fs::Permissions::from_mode(file_mode))?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn chmod_tree(root: &Path, file_mode: u32, _dir_mode: u32) -> Result<()> {
    // Only toggle readonly on regular files; Windows NTFS directories with readonly
    // attribute block cleanup and have legacy shell semantics.
    let readonly = (file_mode & 0o222) == 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        let meta = fs::symlink_metadata(&path)?;
        let file_type = meta.file_type();
        if file_type.is_dir() {
            for entry in fs::read_dir(&path)? {
                stack.push(entry?.path());
            }
        } else if file_type.is_file() {
            let mut perms = meta.permissions();
            if perms.readonly() != readonly {
                perms.set_readonly(readonly);
                fs::set_permissions(&path, perms)?;
            }
        }
    }
    Ok(())
}

/// 64 lowercase hex characters.
fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
