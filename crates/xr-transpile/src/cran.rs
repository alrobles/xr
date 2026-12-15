//! CRAN-compatible package and file emitter (`xr build --cran`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::erasure::transpile_xr_to_r;
use crate::native_lower::transpile_xr_with_native;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CranBuildReport {
    pub output_root: PathBuf,
    pub transpiled_files: usize,
    pub copied_files: usize,
}

/// Transpiles a `.xr`/`.R` file or an entire R package directory into a CRAN-clean target.
pub fn build_cran_target(input: &Path, out: Option<&Path>) -> anyhow::Result<CranBuildReport> {
    if input.is_file() {
        let source = fs::read_to_string(input)
            .with_context(|| format!("failed to read {}", input.display()))?;
        let r_code = transpile_xr_to_r(&source).map_err(|errs| {
            anyhow::anyhow!(
                "parse errors in {}: {}",
                input.display(),
                errs.into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })?;
        let target = match out {
            Some(p) => p.to_path_buf(),
            None => input.with_extension("R"),
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, r_code)?;
        return Ok(CranBuildReport {
            output_root: target,
            transpiled_files: 1,
            copied_files: 0,
        });
    }

    if !input.is_dir() {
        bail!("input path does not exist: {}", input.display());
    }

    let output_root = match out {
        Some(p) => p.to_path_buf(),
        None => {
            let name = input.file_name().and_then(|s| s.to_str()).unwrap_or("pkg");
            input.with_file_name(format!("{name}-cran"))
        }
    };
    if output_root.exists() {
        fs::remove_dir_all(&output_root)?;
    }
    fs::create_dir_all(&output_root)?;

    let mut report = CranBuildReport {
        output_root: output_root.clone(),
        transpiled_files: 0,
        copied_files: 0,
    };
    copy_pkg_dir(input, &output_root, &mut report)?;
    Ok(report)
}

fn copy_pkg_dir(src: &Path, dst: &Path, report: &mut CranBuildReport) -> anyhow::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();

        if matches!(
            name_str.as_ref(),
            ".git"
                | ".gitignore"
                | "target"
                | "xr.toml"
                | "xr.lock"
                | ".xr"
                | ".xr-harness"
                | ".xr-provenance.json"
                | ".xr-provenance.json.tmp"
                | ".didal_runs"
                | "refs"
                | "dist-cran"
                | "dist-tarball"
                | "dist-cran-check"
        ) || name_str.ends_with(".xrproj")
        {
            continue;
        }

        let target = dst.join(&name);
        if path.is_dir() {
            fs::create_dir_all(&target)?;
            copy_pkg_dir(&path, &target, report)?;
            continue;
        }

        if path.extension().and_then(|s| s.to_str()) == Some("xr") && !name_str.ends_with(".d.xr") {
            let source = fs::read_to_string(&path)?;
            let bundle = transpile_xr_with_native(&source)?;
            fs::write(target.with_extension("R"), &bundle.r_source)?;
            if bundle.has_native
                && let Some(pkg_root) = target.parent().and_then(|p| p.parent())
            {
                let src_dir = pkg_root.join("src");
                fs::create_dir_all(&src_dir)?;
                fs::write(
                    src_dir.join("xr_native_kernels.rs"),
                    &bundle.rust_kernels_rs,
                )?;
                fs::write(src_dir.join("xr_native_shim.c"), &bundle.c_shim_c)?;
                fs::write(src_dir.join("xr_native_c_fallback.c"), &bundle.c_fallback_c)?;
                if !src_dir.join("Makevars").exists() {
                    fs::write(src_dir.join("Makevars"), &bundle.makevars)?;
                }
                if !src_dir.join("Makevars.win").exists() {
                    fs::write(src_dir.join("Makevars.win"), &bundle.makevars_win)?;
                }
            }
            report.transpiled_files += 1;
        } else {
            fs::copy(&path, &target)?;
            report.copied_files += 1;
        }
    }
    Ok(())
}
