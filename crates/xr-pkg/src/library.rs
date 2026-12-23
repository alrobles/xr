//! Offline `.xr/library/` materialization from `xr.lock` + `0444` `CasStore` (`M5`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cas::CasStore;
use crate::lockfile::{XrLockfile, is_valid_cran_pkg_name};
use crate::r_metadata::{BASE_R_PACKAGES, NamespaceFile};
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::{PackageSeedEnv, XrType, check_program_with_package_env};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MaterializedPackageEntry {
    pub name: String,
    pub version: String,
    pub source_tarball_sha256: String,
    pub tree_sha256: String,
    pub materialized_dir: String,
    pub exported_symbols_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryMaterializeReport {
    pub library_dir: PathBuf,
    pub lock_sha256: String,
    pub materialized_packages: Vec<MaterializedPackageEntry>,
    pub skipped_base_packages: Vec<String>,
}

pub fn materialize_offline_library(
    project_root: &Path,
    cas: &CasStore,
    out_library_dir: Option<&Path>,
) -> anyhow::Result<LibraryMaterializeReport> {
    let lock_path = project_root.join("xr.lock");
    let raw_lock = fs::read_to_string(&lock_path)
        .with_context(|| format!("missing lockfile {}", lock_path.display()))?;
    let lock = XrLockfile::from_toml_str(&raw_lock)?;
    lock.validate()?;
    let lock_sha256 = hex::encode(Sha256::digest(raw_lock.as_bytes()));

    let library_dir = out_library_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_root.join(".xr").join("library"));
    fs::create_dir_all(&library_dir)
        .with_context(|| format!("failed to create {}", library_dir.display()))?;
    let canon_lib = fs::canonicalize(&library_dir)?;

    let mut materialized_packages = Vec::new();
    let mut skipped_base_packages = Vec::new();
    let mut active_names = BTreeSet::new();

    for pkg in &lock.packages {
        if !is_valid_cran_pkg_name(&pkg.name) {
            bail!("unsafe package name `{}` in xr.lock", pkg.name);
        }
        let is_base = pkg.source.as_deref() == Some("base")
            || (BASE_R_PACKAGES.contains(&pkg.name.as_str())
                && cas.verify_entry(&pkg.source_tarball_sha256).is_err());
        if is_base {
            skipped_base_packages.push(pkg.name.clone());
            continue;
        }

        let verification = cas.verify_entry(&pkg.source_tarball_sha256)?;
        let (meta_pkg, meta_ver) = cas.read_meta_identity(&pkg.source_tarball_sha256)?;
        if meta_pkg != pkg.name || meta_ver != pkg.version {
            bail!(
                "CAS metadata mismatch for `{}` ({}): found `{meta_pkg}` ({meta_ver})",
                pkg.name,
                pkg.version,
            );
        }
        if let Some(expected_tree) = &pkg.tree_sha256
            && &verification.tree_sha256 != expected_tree
        {
            bail!(
                "tree_sha256 mismatch for `{}`: expected {}, got {}",
                pkg.name,
                expected_tree,
                verification.tree_sha256
            );
        }

        let dest = canon_lib.join(&pkg.name);
        if dest.parent() != Some(canon_lib.as_path()) {
            bail!("unsafe destination outside library root for `{}`", pkg.name);
        }
        if let Ok(md) = fs::symlink_metadata(&dest) {
            if md.file_type().is_symlink() {
                bail!("refusing to remove symlink at {}", dest.display());
            }
            fs::remove_dir_all(&dest)?;
        }
        fs::create_dir_all(&dest)?;
        active_names.insert(pkg.name.clone());

        let pkg_prefix = format!("{}/", pkg.name);
        let mut files = Vec::new();
        collect_cas_payload_files(&verification.entry_dir, &verification.entry_dir, &mut files)?;
        for (rel, src) in files {
            if rel == ".xr-cas-meta.toml" {
                continue;
            }
            let stripped = rel.strip_prefix(&pkg_prefix).unwrap_or(&rel);
            let target = dest.join(stripped);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            match fs::hard_link(&src, &target) {
                Ok(()) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::CrossesDevices
                            | io::ErrorKind::Unsupported
                            | io::ErrorKind::PermissionDenied
                    ) || matches!(e.raw_os_error(), Some(1 | 17 | 50 | 1142)) =>
                {
                    fs::copy(&src, &target)?;
                }
                Err(e) => {
                    return Err(e)
                        .with_context(|| format!("failed to materialize `{}`", target.display()));
                }
            }
        }

        let ns_path = dest.join("NAMESPACE");
        let exported_symbols_count = if ns_path.is_file() {
            let ns_raw = fs::read_to_string(&ns_path)?;
            NamespaceFile::parse(&ns_raw)?.exported_names().len()
        } else {
            0
        };

        materialized_packages.push(MaterializedPackageEntry {
            name: pkg.name.clone(),
            version: pkg.version.clone(),
            source_tarball_sha256: pkg.source_tarball_sha256.clone(),
            tree_sha256: verification.tree_sha256,
            materialized_dir: dest.to_string_lossy().to_string(),
            exported_symbols_count,
        });
    }

    // Purge orphan package directories not present in current xr.lock
    if let Ok(entries) = fs::read_dir(&canon_lib) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with(".xr-library-manifest.json") || active_names.contains(name) {
                continue;
            }
            if let Ok(md) = fs::symlink_metadata(&path) {
                if md.file_type().is_symlink() {
                    let _ = fs::remove_file(&path);
                } else if md.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                }
            }
        }
    }

    let report = LibraryMaterializeReport {
        library_dir: library_dir.clone(),
        lock_sha256,
        materialized_packages,
        skipped_base_packages,
    };
    let manifest_path = library_dir.join(".xr-library-manifest.json");
    let tmp_path = library_dir.join(".xr-library-manifest.json.tmp");
    fs::write(&tmp_path, serde_json::to_string_pretty(&report)?)?;
    fs::rename(&tmp_path, &manifest_path)?;
    Ok(report)
}

#[must_use]
pub fn discover_library_exports(library_dir: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = BTreeMap::new();
    let allowed: Option<BTreeSet<String>> =
        fs::read_to_string(library_dir.join(".xr-library-manifest.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<LibraryMaterializeReport>(&raw).ok())
            .map(|rep| {
                rep.materialized_packages
                    .into_iter()
                    .map(|p| p.name)
                    .collect()
            });
    let Ok(entries) = fs::read_dir(library_dir) else {
        return out;
    };
    for entry in entries.filter_map(Result::ok) {
        let pkg_dir = entry.path();
        if !pkg_dir.is_dir() {
            continue;
        }
        let Some(pkg_name) = pkg_dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(ref set) = allowed
            && !set.contains(pkg_name)
        {
            continue;
        }
        let ns_path = pkg_dir.join("NAMESPACE");
        if ns_path.is_file()
            && let Ok(raw) = fs::read_to_string(&ns_path)
            && let Ok(parsed) = NamespaceFile::parse(&raw)
        {
            out.insert(pkg_name.to_string(), parsed.exported_names());
        }
    }
    out
}

/// Parses `.d.xr` stubs inside `.xr/library/<pkg>/inst/stubs/` into typed bindings.
#[must_use]
pub fn load_materialized_library_stubs(library_dir: &Path) -> Vec<(String, Vec<(String, XrType)>)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(library_dir) else {
        return out;
    };
    for entry in entries.filter_map(Result::ok) {
        let pkg_dir = entry.path();
        if !pkg_dir.is_dir() {
            continue;
        }
        let Some(pkg_name) = pkg_dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if pkg_name.starts_with('.') {
            continue;
        }
        let stub_path = pkg_dir
            .join("inst")
            .join("stubs")
            .join(format!("{pkg_name}.d.xr"));
        if !stub_path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&stub_path) else {
            continue;
        };
        let parsed = parse(&raw, RParserOptions::default());
        let prog = lower_program(&parsed.syntax());
        let checked = check_program_with_package_env(
            &stub_path.to_string_lossy(),
            &raw,
            1,
            &prog,
            &PackageSeedEnv::default(),
        );
        if !checked.bindings.is_empty() {
            out.push((pkg_name.to_string(), checked.bindings));
        }
    }
    out
}

fn collect_cas_payload_files(
    base: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_cas_payload_files(base, &path, out)?;
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        } else {
            bail!("unexpected non-regular entry `{}` in CAS", path.display());
        }
    }
    Ok(())
}
