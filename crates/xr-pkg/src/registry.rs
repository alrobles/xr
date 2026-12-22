//! `uv`-style XRAN registry client, CAS downloader, and dual CRAN+xr packager (`0% libR`).

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use ed25519_dalek::{Signature, VerifyingKey};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::Builder;
use xr_transpile::build_cran_target;

use crate::cas::CasStore;
use crate::lockfile::XrLockfile;
use crate::manifest::XrProjectManifest;
use crate::r_metadata::DescriptionFile;

const FORBIDDEN_PACKAGES: &[&str] = &["mdd", "mdddb", "mddmaps", "rosario"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryPackageVersion {
    pub name: String,
    #[serde(default)]
    pub cli_alias: String,
    pub version: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub needs_compilation: String,
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub suggests: Vec<String>,
    #[serde(default)]
    pub linking_to: Vec<String>,
    pub tarball_sha256: String,
    pub tree_sha256: String,
    #[serde(default)]
    pub d_xr_sha256: Option<String>,
    pub tarball_path: String,
    #[serde(default)]
    pub stub_path: Option<String>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signing_payload: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer_pubkey_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hex: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryIndex {
    pub registry_version: u32,
    pub packages: BTreeMap<String, Vec<RegistryPackageVersion>>,
}

/// Normalize `foo-xr` -> `foo.xr` while preserving standard CRAN names.
#[must_use]
pub fn normalize_pkg_query(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stem) = trimmed.strip_suffix("-xr")
        && !stem.is_empty()
    {
        return format!("{stem}.xr");
    }
    trimmed.to_string()
}

pub fn ensure_pkg_allowed(name: &str) -> anyhow::Result<()> {
    let lower = name.trim().to_ascii_lowercase();
    let stem = lower
        .strip_suffix(".xr")
        .or_else(|| lower.strip_suffix("-xr"))
        .unwrap_or(&lower);
    if FORBIDDEN_PACKAGES.contains(&lower.as_str()) || FORBIDDEN_PACKAGES.contains(&stem) {
        bail!("package `{name}` is excluded from xr/XRAN");
    }
    Ok(())
}

/// Resolve shared CAS directory (`XR_CAS_DIR`, Windows `%LOCALAPPDATA%\xr\cas`,
/// `~/.cache/xr/cas`, or `<project>/.xr/cas`).
#[must_use]
pub fn default_cas_dir(project_root: &Path) -> PathBuf {
    if let Ok(custom) = std::env::var("XR_CAS_DIR")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    if cfg!(windows)
        && let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return PathBuf::from(local).join("xr").join("cas");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".cache").join("xr").join("cas");
    }
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.trim().is_empty()
    {
        return PathBuf::from(profile).join(".cache").join("xr").join("cas");
    }
    project_root.join(".xr").join("cas")
}

pub struct XranClient {
    pub base_url: String,
    pub trusted_pubkey: Option<[u8; 32]>,
}

impl XranClient {
    pub fn new(base_url: &str) -> anyhow::Result<Self> {
        let trimmed = base_url.trim().trim_end_matches('/').to_string();
        anyhow::ensure!(
            trimmed.starts_with("http://")
                || trimmed.starts_with("https://")
                || trimmed.starts_with("file://"),
            "registry URL must start with http://, https://, or file:// (got `{trimmed}`)"
        );
        let trusted_pubkey = std::env::var("XRAN_TRUSTED_PUBKEY_HEX")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(|hex_str| Self::parse_pubkey_hex(&hex_str))
            .transpose()?;
        Ok(Self {
            base_url: trimmed,
            trusted_pubkey,
        })
    }

    #[must_use]
    pub fn with_trusted_pubkey(mut self, pubkey: Option<[u8; 32]>) -> Self {
        self.trusted_pubkey = pubkey;
        self
    }

    pub fn parse_pubkey_hex(hex_str: &str) -> anyhow::Result<[u8; 32]> {
        let trimmed = hex_str.trim();
        anyhow::ensure!(
            trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()),
            "trusted Ed25519 pubkey must be 64 hex chars (got len {})",
            trimmed.len()
        );
        let bytes = hex::decode(trimmed)?;
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Ok(arr)
    }

    pub fn verify_package_signature(&self, pkg: &RegistryPackageVersion) -> anyhow::Result<()> {
        if self.trusted_pubkey.is_some() && pkg.signature_hex.is_none() {
            bail!(
                "package {} {} is unsigned, but a trusted Ed25519 pubkey is required",
                pkg.name,
                pkg.version
            );
        }
        let Some(sig_hex) = &pkg.signature_hex else {
            return Ok(());
        };
        let pk_hex = pkg.signer_pubkey_hex.as_deref().with_context(|| {
            format!(
                "package {} {} has signature_hex without signer_pubkey_hex",
                pkg.name, pkg.version
            )
        })?;
        let pk_bytes = Self::parse_pubkey_hex(pk_hex)?;
        if let Some(trusted) = self.trusted_pubkey
            && pk_bytes != trusted
        {
            bail!(
                "package {} {} signer pubkey {pk_hex} does not match trusted pubkey",
                pkg.name,
                pkg.version
            );
        }
        anyhow::ensure!(
            sig_hex.len() == 128 && sig_hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "package {} {} invalid Ed25519 signature hex length",
            pkg.name,
            pkg.version
        );
        let sig_bytes = hex::decode(sig_hex)?;
        let mut sig_arr = [0u8; 64];
        sig_arr.copy_from_slice(&sig_bytes);
        let vk = VerifyingKey::from_bytes(&pk_bytes).map_err(|e| {
            anyhow::anyhow!(
                "package {} {} invalid Ed25519 pubkey: {e}",
                pkg.name,
                pkg.version
            )
        })?;
        let sig = Signature::from_bytes(&sig_arr);
        let canonical_payload = format!(
            "xran-ed25519-v1:{}:{}:{}:{}:{}",
            pkg.name,
            pkg.version,
            pkg.tarball_sha256,
            pkg.tree_sha256,
            pkg.audit_sha256.as_deref().unwrap_or("")
        );
        if let Some(declared_payload) = &pkg.signing_payload {
            anyhow::ensure!(
                declared_payload == &canonical_payload,
                "package {} {} signing_payload mismatch",
                pkg.name,
                pkg.version
            );
        }
        vk.verify_strict(canonical_payload.as_bytes(), &sig)
            .map_err(|e| {
                anyhow::anyhow!(
                    "package {} {} Ed25519 signature verification failed: {e}",
                    pkg.name,
                    pkg.version
                )
            })?;
        Ok(())
    }

    pub fn fetch_index(&self) -> anyhow::Result<RegistryIndex> {
        if let Some(dir) = self.base_url.strip_prefix("file://") {
            let raw = fs::read_to_string(Path::new(dir).join("index.json"))?;
            return Ok(serde_json::from_str(&raw)?);
        }
        let url = format!("{}/api/v1/index.json", self.base_url);
        let bytes = http_get_bytes(&url)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn download_into_cas(
        &self,
        cas: &CasStore,
        pkg: &RegistryPackageVersion,
    ) -> anyhow::Result<()> {
        self.verify_package_signature(pkg)?;
        if let Ok(ver) = cas.verify_entry(&pkg.tarball_sha256) {
            if !pkg.tree_sha256.is_empty() {
                anyhow::ensure!(
                    ver.tree_sha256 == pkg.tree_sha256,
                    "CAS tree_sha256 mismatch for {} {}: expected {}, got {}",
                    pkg.name,
                    pkg.version,
                    pkg.tree_sha256,
                    ver.tree_sha256
                );
            }
            return Ok(());
        }
        let tmp = tempfile::tempdir()?;
        let tarball_file = tmp
            .path()
            .join(format!("{}_{}.tar.gz", pkg.name, pkg.version));

        let bytes = if let Some(dir) = self.base_url.strip_prefix("file://") {
            let src = Path::new(dir).join(&pkg.tarball_path);
            fs::read(&src)
                .with_context(|| format!("failed to read mirror tarball {}", src.display()))?
        } else {
            let url = format!(
                "{}/api/v1/packages/{}/{}/tarball",
                self.base_url, pkg.name, pkg.version
            );
            http_get_bytes(&url)?
        };
        let actual_sha = hex::encode(Sha256::digest(&bytes));
        anyhow::ensure!(
            actual_sha == pkg.tarball_sha256,
            "SHA-256 mismatch downloading {} {}: expected {}, got {actual_sha}",
            pkg.name,
            pkg.version,
            pkg.tarball_sha256
        );
        fs::write(&tarball_file, &bytes)?;

        let cas_entry =
            cas.ingest_tarball_file(&pkg.name, &pkg.version, &tarball_file, "noarch")?;
        if !pkg.tree_sha256.is_empty() {
            anyhow::ensure!(
                cas_entry.tree_sha256 == pkg.tree_sha256,
                "tree_sha256 mismatch for {} {}: expected {}, got {}",
                pkg.name,
                pkg.version,
                pkg.tree_sha256,
                cas_entry.tree_sha256
            );
        }
        Ok(())
    }

    pub fn submit_tarball_bytes(
        &self,
        tarball_bytes: &[u8],
        token_env: &str,
    ) -> anyhow::Result<serde_json::Value> {
        if self.base_url.starts_with("file://") {
            bail!("`xr submit` requires an http:// or https:// XRAN registry URL");
        }
        let token = std::env::var(token_env)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .with_context(|| format!("missing submit token in env var `{token_env}`"))?;

        let url = format!("{}/api/v1/submissions", self.base_url);
        let resp = match http_agent()
            .post(&url)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Content-Type", "application/gzip")
            .send_bytes(tarball_bytes)
        {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let err_body = r.into_string().unwrap_or_default();
                bail!("submission failed (HTTP {code}): {}", err_body.trim());
            }
            Err(ureq::Error::Transport(t)) => {
                bail!("submission transport failed: {t}");
            }
        };
        let body = read_bounded_response(resp)?;
        Ok(serde_json::from_slice(&body)?)
    }

    pub fn publish_tarball_bytes(
        &self,
        tarball_bytes: &[u8],
        token_env: &str,
    ) -> anyhow::Result<RegistryPackageVersion> {
        if self.base_url.starts_with("file://") {
            bail!("`xr publish` requires an http:// or https:// XRAN registry URL");
        }
        let token = std::env::var(token_env)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .with_context(|| format!("missing publish token in env var `{token_env}`"))?;

        let url = format!("{}/api/v1/publish", self.base_url);
        let resp = match http_agent()
            .post(&url)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Content-Type", "application/gzip")
            .send_bytes(tarball_bytes)
        {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let err_body = r.into_string().unwrap_or_default();
                bail!("publish failed (HTTP {code}): {}", err_body.trim());
            }
            Err(ureq::Error::Transport(t)) => {
                bail!("publish transport failed: {t}");
            }
        };
        let body = read_bounded_response(resp)?;
        Ok(serde_json::from_slice(&body)?)
    }
}

/// Resolve `xr.toml` dependencies against `index.json` into canonical `xr.lock` using `PubGrub`.
pub fn resolve_manifest_to_lockfile(
    manifest: &XrProjectManifest,
    index: &RegistryIndex,
    registry_url: &str,
) -> anyhow::Result<(XrLockfile, Vec<RegistryPackageVersion>)> {
    crate::resolver::resolve_manifest_with_pubgrub(manifest, index, registry_url)
}

/// Build a dual CRAN + xr `.tar.gz` tarball from a package directory.
///
/// `R/*.xr` files are transpiled into `R/*.R` for `R CMD INSTALL` compatibility,
/// while original typed `.xr` files are preserved under `inst/xr/`.
pub fn build_dual_xran_tarball(pkg_dir: &Path) -> anyhow::Result<(String, String, Vec<u8>)> {
    let desc_raw = fs::read_to_string(pkg_dir.join("DESCRIPTION"))
        .with_context(|| format!("missing DESCRIPTION in {}", pkg_dir.display()))?;
    let desc = DescriptionFile::parse(&desc_raw)?;
    let pkg_name = desc.package.context("DESCRIPTION missing Package field")?;
    let pkg_version = desc.version.unwrap_or_else(|| "0.1.0".to_string());
    ensure_pkg_allowed(&pkg_name)?;

    let tmp = tempfile::tempdir()?;
    let cran_out = tmp.path().join(&pkg_name);
    let _ = build_cran_target(pkg_dir, Some(&cran_out))?;

    // Clean any leftover rust/target, cache, raw data, or build artifacts inside cran_out
    for rel in [
        "src/rust/target",
        "src/.cargo",
        "renv",
        "tests/testthat/_snaps",
        "data-raw",
        "cache",
        "figure",
        "functions",
    ] {
        let p = cran_out.join(rel);
        if p.exists() {
            let _ = fs::remove_dir_all(&p);
        }
    }

    // Preserve typed .xr and D2-B annotated R/*.{R,r} originals under inst/xr/
    let src_r_dir = pkg_dir.join("R");
    if src_r_dir.is_dir() {
        for entry in fs::read_dir(&src_r_dir)?.filter_map(Result::ok) {
            let p = entry.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            let is_xr = ext == "xr";
            let is_d2b = matches!(ext, "R" | "r")
                && fs::read_to_string(&p)
                    .is_ok_and(|raw| xr_transpile::cran::has_line_anchored_xr_directive(&raw));
            if p.is_file() && (is_xr || is_d2b) {
                let dst = cran_out.join("inst").join("xr").join(entry.file_name());
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&p, &dst)?;
            }
        }
    }

    // Ensure inst/stubs/<pkg>.d.xr exists for XRAN S2_AUTO_GATED parity (never overwrite curated stub)
    let stub_dst = cran_out
        .join("inst")
        .join("stubs")
        .join(format!("{pkg_name}.d.xr"));
    if !stub_dst.is_file() {
        let rep = crate::pkg_stubs::generate_package_d_xr_stub(pkg_dir)?;
        if let Some(parent) = stub_dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&stub_dst, rep.stub_content)?;
    }

    let mut tar_buf = Vec::new();
    {
        let mut builder = Builder::new(&mut tar_buf);
        append_dir_sorted(&mut builder, &cran_out, &cran_out, &pkg_name)?;
        builder.finish()?;
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&tar_buf)?;
    let bytes = gz.finish()?;
    Ok((pkg_name, pkg_version, bytes))
}

fn append_dir_sorted<W: Write>(
    builder: &mut Builder<W>,
    root: &Path,
    dir: &Path,
    prefix: &str,
) -> anyhow::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();

    for p in entries {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.ends_with(".o")
            || name.ends_with(".so")
            || name.ends_with(".a")
            || name.ends_with(".dll")
            || name.ends_with(".exe")
            || name.ends_with(".zip")
            || name.ends_with(".rdb")
            || name.ends_with(".rdx")
        {
            continue;
        }
        if p.is_dir() {
            append_dir_sorted(builder, root, &p, prefix)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            let archive_path = format!("{prefix}/{rel}");
            let mut f = fs::File::open(&p)?;
            let mut data = Vec::new();
            f.read_to_end(&mut data)?;
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            header.set_cksum();
            builder.append_data(&mut header, archive_path, data.as_slice())?;
        }
    }
    Ok(())
}

const MAX_HTTP_PAYLOAD_BYTES: u64 = 64 * 1024 * 1024;

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .build()
}

fn read_bounded_response(resp: ureq::Response) -> anyhow::Result<Vec<u8>> {
    let mut buf = Vec::new();
    resp.into_reader()
        .take(MAX_HTTP_PAYLOAD_BYTES + 1)
        .read_to_end(&mut buf)?;
    anyhow::ensure!(
        (buf.len() as u64) <= MAX_HTTP_PAYLOAD_BYTES,
        "HTTP response exceeded {MAX_HTTP_PAYLOAD_BYTES} bytes limit"
    );
    Ok(buf)
}

fn http_get_bytes(url: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        url.starts_with("http://") || url.starts_with("https://"),
        "refusing non-HTTP(S) registry URL `{url}`"
    );
    let resp = match http_agent().get(url).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let err_body = r.into_string().unwrap_or_default();
            bail!("HTTP GET {url} failed ({code}): {}", err_body.trim());
        }
        Err(ureq::Error::Transport(t)) => {
            bail!("HTTP GET {url} transport error: {t}");
        }
    };
    read_bounded_response(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_tampered_file_url_tarball_sha256() {
        let tmp = tempfile::tempdir().unwrap();
        let mirror = tmp.path().join("mirror");
        let cas_dir = tmp.path().join("cas");
        fs::create_dir_all(&mirror).unwrap();
        fs::write(mirror.join("pkg.tar.gz"), b"tampered-payload").unwrap();

        let client = XranClient::new(&format!("file://{}", mirror.display())).unwrap();
        let cas = CasStore::new(&cas_dir);
        let pkg = RegistryPackageVersion {
            name: "demo".to_string(),
            cli_alias: String::new(),
            version: "0.1.0".to_string(),
            title: String::new(),
            license: "MIT".to_string(),
            needs_compilation: "no".to_string(),
            depends: Vec::new(),
            imports: Vec::new(),
            suggests: Vec::new(),
            linking_to: Vec::new(),
            tarball_sha256: "0".repeat(64),
            tree_sha256: "0".repeat(64),
            d_xr_sha256: None,
            tarball_path: "pkg.tar.gz".to_string(),
            stub_path: None,
            size_bytes: 16,
            audit_sha256: None,
            signing_payload: None,
            signer_pubkey_hex: None,
            signature_hex: None,
        };

        let err = client.download_into_cas(&cas, &pkg).unwrap_err();
        assert!(
            err.to_string().contains("SHA-256 mismatch"),
            "expected SHA-256 mismatch, got: {err}"
        );
    }
}
