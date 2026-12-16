//! CRAN-compatible package and file emitter (`xr build --cran`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::native_emit::{render_c_fallback, render_c_shim, render_makevars, render_rust_kernels};
use crate::native_lower::{NativeKernelSpec, transpile_xr_with_native};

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
        let bundle = transpile_xr_with_native(&source)
            .with_context(|| format!("transpile errors in {}", input.display()))?;
        let r_code = bundle.r_source;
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
    let mut accumulated_kernels = Vec::new();
    copy_pkg_dir(input, &output_root, &mut report, &mut accumulated_kernels)?;
    if !accumulated_kernels.is_empty() {
        let src_dir = output_root.join("src");
        fs::create_dir_all(&src_dir)?;
        fs::write(
            src_dir.join("xr_native_kernels.rs"),
            render_rust_kernels(&accumulated_kernels),
        )?;
        fs::write(
            src_dir.join("xr_native_shim.c"),
            render_c_shim(&accumulated_kernels),
        )?;
        fs::write(
            src_dir.join("xr_native_c_fallback.c"),
            render_c_fallback(&accumulated_kernels),
        )?;
        if !src_dir.join("Makevars").exists() {
            fs::write(src_dir.join("Makevars"), render_makevars(false))?;
        }
        if !src_dir.join("Makevars.win").exists() {
            fs::write(src_dir.join("Makevars.win"), render_makevars(true))?;
        }
    }
    Ok(report)
}

fn copy_pkg_dir(
    src: &Path,
    dst: &Path,
    report: &mut CranBuildReport,
    accumulated_kernels: &mut Vec<NativeKernelSpec>,
) -> anyhow::Result<()> {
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
            copy_pkg_dir(&path, &target, report, accumulated_kernels)?;
            continue;
        }

        if path.extension().and_then(|s| s.to_str()) == Some("xr") && !name_str.ends_with(".d.xr") {
            let source = fs::read_to_string(&path)?;
            let bundle = transpile_xr_with_native(&source)?;
            fs::write(target.with_extension("R"), &bundle.r_source)?;
            if bundle.has_native {
                accumulated_kernels.extend(bundle.kernels);
            }
            report.transpiled_files += 1;
        } else {
            fs::copy(&path, &target)?;
            report.copied_files += 1;
        }
    }
    Ok(())
}
