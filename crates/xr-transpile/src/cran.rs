//! CRAN-compatible package and file emitter (`xr build --cran`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::native_emit::{
    render_c_fallback, render_c_shim_for_pkg, render_makevars_cran, render_rust_kernels,
};
use crate::native_lower::{NativeKernelSpec, transpile_xr_for_cran};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CranBuildReport {
    pub output_root: PathBuf,
    pub transpiled_files: usize,
    pub copied_files: usize,
}

/// Fast line-anchored pre-filter (`D2-B`): detects `# @native`, `# @requires`, or `# @ensures`
/// at the start of a line (ignoring `#'` Roxygen comments).
#[must_use]
pub fn has_line_anchored_xr_directive(source: &str) -> bool {
    for line in source.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if !trimmed.starts_with('#') || trimmed.starts_with("#'") {
            continue;
        }
        let after_hash = trimmed[1..].trim_start_matches([' ', '\t']);
        for tag in ["@native", "@requires", "@ensures"] {
            if let Some(rest) = after_hash.strip_prefix(tag)
                && rest
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
            {
                return true;
            }
        }
    }
    false
}

/// Transpiles a `.xr`/`.R` file or an entire R package directory into a CRAN-clean target.
pub fn build_cran_target(input: &Path, out: Option<&Path>) -> anyhow::Result<CranBuildReport> {
    if input.is_file() {
        let source = fs::read_to_string(input)
            .with_context(|| format!("failed to read {}", input.display()))?;
        let bundle = transpile_xr_for_cran(&source)
            .with_context(|| format!("transpile errors in {}", input.display()))?;
        let target = match out {
            Some(p) => p.to_path_buf(),
            None => input.with_extension("R"),
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, bundle.r_source)?;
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
    copy_pkg_dir(
        input,
        &output_root,
        false,
        &mut report,
        &mut accumulated_kernels,
    )?;
    if !accumulated_kernels.is_empty() {
        let src_dir = output_root.join("src");
        fs::create_dir_all(&src_dir)?;
        let pkg_name = read_package_name(&output_root);
        let has_existing_r_init = dir_has_r_init(&src_dir);
        let c_init_sym = (!has_existing_r_init)
            .then(|| pkg_name.as_deref().map(|p| p.replace('.', "_")))
            .flatten();

        let rust_dir = src_dir.join("rust");
        fs::create_dir_all(&rust_dir)?;
        fs::write(
            rust_dir.join("xr_native_kernels.rs"),
            render_rust_kernels(&accumulated_kernels),
        )?;
        fs::write(
            src_dir.join("xr_native_shim.c"),
            render_c_shim_for_pkg(&accumulated_kernels, c_init_sym.as_deref()),
        )?;
        fs::write(
            rust_dir.join("xr_native_c_fallback.c"),
            render_c_fallback(&accumulated_kernels),
        )?;
        if !src_dir.join("Makevars").exists() {
            fs::write(src_dir.join("Makevars"), render_makevars_cran(false))?;
        }
        if !src_dir.join("Makevars.win").exists() {
            fs::write(src_dir.join("Makevars.win"), render_makevars_cran(true))?;
        }
        if let Some(pkg) = pkg_name.as_deref() {
            ensure_namespace_usedynlib(&output_root, pkg, c_init_sym.is_some())?;
        }
    }
    Ok(report)
}

fn read_package_name(pkg_root: &Path) -> Option<String> {
    let raw = fs::read_to_string(pkg_root.join("DESCRIPTION")).ok()?;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("Package:") {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn dir_has_r_init(src_dir: &Path) -> bool {
    let Ok(rd) = fs::read_dir(src_dir) else {
        return false;
    };
    for entry in rd.filter_map(Result::ok) {
        let p = entry.path();
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        if p.is_file()
            && matches!(ext, "c" | "cc" | "cpp" | "cxx")
            && let Ok(text) = fs::read_to_string(&p)
            && text.contains("R_init_")
        {
            return true;
        }
    }
    false
}

fn ensure_namespace_usedynlib(
    pkg_root: &Path,
    pkg_name: &str,
    with_registration: bool,
) -> anyhow::Result<()> {
    let ns_path = pkg_root.join("NAMESPACE");
    if !ns_path.is_file() {
        return Ok(());
    }
    let mut ns = fs::read_to_string(&ns_path)?;
    if ns.contains("useDynLib(") {
        return Ok(());
    }
    if !ns.ends_with('\n') {
        ns.push('\n');
    }
    if with_registration {
        ns.push_str(&format!("useDynLib({pkg_name}, .registration = TRUE)\n"));
    } else {
        ns.push_str(&format!("useDynLib({pkg_name})\n"));
    }
    fs::write(&ns_path, ns)?;
    Ok(())
}

fn copy_pkg_dir(
    src: &Path,
    dst: &Path,
    in_r_dir: bool,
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
            let child_in_r = !in_r_dir && name_str == "R";
            copy_pkg_dir(&path, &target, child_in_r, report, accumulated_kernels)?;
            continue;
        }

        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext == "xr" && !name_str.ends_with(".d.xr") {
            let source = fs::read_to_string(&path)?;
            let bundle = transpile_xr_for_cran(&source)?;
            fs::write(target.with_extension("R"), &bundle.r_source)?;
            if bundle.has_native {
                accumulated_kernels.extend(bundle.kernels);
            }
            report.transpiled_files += 1;
        } else if in_r_dir
            && matches!(ext, "R" | "r")
            && let Ok(source) = fs::read_to_string(&path)
            && has_line_anchored_xr_directive(&source)
        {
            let bundle = transpile_xr_for_cran(&source)?;
            let unchanged =
                crate::fmt::format_xr_source(&source).is_ok_and(|fmt| fmt == bundle.r_source);
            if bundle.has_native || !unchanged {
                fs::write(&target, &bundle.r_source)?;
                accumulated_kernels.extend(bundle.kernels);
                report.transpiled_files += 1;
            } else {
                // False-positive in string literal: copy byte-for-byte untouched
                fs::copy(&path, &target)?;
                report.copied_files += 1;
            }
        } else {
            fs::copy(&path, &target)?;
            report.copied_files += 1;
        }
    }
    Ok(())
}
