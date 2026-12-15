//! Out-of-process `R CMD INSTALL` materializer for `.xr/r-lib` (`0% libR` in `xr`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};

use crate::lockfile::XrLockfile;
use crate::r_metadata::BASE_R_PACKAGES;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RLibInstallState {
    pub installed: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct RLibCompileReport {
    pub r_lib_dir: PathBuf,
    pub compiled_count: usize,
    pub cached_count: usize,
}

/// Install locked packages from `.xr/library/<pkg>` into `.xr/r-lib` via `R CMD INSTALL`.
///
/// Packages whose `source_tarball_sha256` matches `.xr/r-lib/.xr-installed.json` are skipped.
pub fn compile_materialized_r_library(
    project_root: &Path,
    lock: &XrLockfile,
) -> anyhow::Result<RLibCompileReport> {
    let lib_dir = project_root.join(".xr").join("library");
    let r_lib_dir = project_root.join(".xr").join("r-lib");
    fs::create_dir_all(&r_lib_dir)?;
    let state_path = r_lib_dir.join(".xr-installed.json");

    let mut state: RLibInstallState = if state_path.is_file() {
        let raw = fs::read_to_string(&state_path)?;
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        RLibInstallState::default()
    };

    let mut compiled_count = 0usize;
    let mut cached_count = 0usize;

    for pkg in &lock.packages {
        if pkg.source.as_deref() == Some("base") || BASE_R_PACKAGES.contains(&pkg.name.as_str()) {
            continue;
        }
        let pkg_dir = lib_dir.join(&pkg.name);
        if !pkg_dir.is_dir() {
            continue;
        }
        if state.installed.get(&pkg.name) == Some(&pkg.source_tarball_sha256)
            && r_lib_dir.join(&pkg.name).is_dir()
        {
            cached_count += 1;
            continue;
        }

        // Copy to a writable staging directory because CAS hardlinks are 0444 read-only
        let stage = tempfile::tempdir()?;
        let stage_pkg = stage.path().join(&pkg.name);
        copy_dir_writable(&pkg_dir, &stage_pkg)?;

        let r_bin = xr_worker::find_r_bin()
            .context("R binary not found; install R or set XR_R_BIN")?;
        let mut cmd = Command::new(r_bin);
        cmd.env_clear();
        for key in xr_worker::allowed_worker_env_keys() {
            if let Some(val) = std::env::var_os(key) {
                cmd.env(key, val);
            }
        }
        let out = cmd
            .args(["CMD", "INSTALL", "--no-multiarch", "--no-docs", "-l"])
            .arg(&r_lib_dir)
            .arg(&stage_pkg)
            .output()
            .with_context(|| format!("failed to invoke R CMD INSTALL for {}", pkg.name))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            bail!(
                "R CMD INSTALL failed for {}:\n{}\n{}",
                pkg.name,
                stdout.trim(),
                stderr.trim()
            );
        }
        state
            .installed
            .insert(pkg.name.clone(), pkg.source_tarball_sha256.clone());
        compiled_count += 1;
    }

    let tmp = state_path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&state)?)?;
    fs::rename(&tmp, &state_path)?;

    Ok(RLibCompileReport {
        r_lib_dir,
        compiled_count,
        cached_count,
    })
}

fn copy_dir_writable(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_writable(&p, &target)?;
        } else if p.is_file() {
            fs::copy(&p, &target)?;
        }
    }
    Ok(())
}
