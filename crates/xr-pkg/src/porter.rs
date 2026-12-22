//! Port existing CRAN/R packages into typed `.xr` packages (`xr port`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::lockfile::is_valid_cran_pkg_name;
use crate::manifest::{ProjectSection, XrProjectManifest};
use crate::pkg_stubs::write_package_d_xr_stub;
use crate::r_metadata::DescriptionFile;
use crate::registry::ensure_pkg_allowed;

#[derive(Debug, Clone)]
pub struct PortReport {
    pub source_package: String,
    pub target_package: String,
    pub output_dir: PathBuf,
    pub r_files_converted: usize,
    pub stub_symbols: usize,
}

pub fn port_r_package(
    src_dir: &Path,
    out_dir: &Path,
    target_name_override: Option<&str>,
) -> anyhow::Result<PortReport> {
    let desc_path = src_dir.join("DESCRIPTION");
    let desc_raw = fs::read_to_string(&desc_path)
        .with_context(|| format!("missing DESCRIPTION at {}", desc_path.display()))?;
    let desc = DescriptionFile::parse(&desc_raw)?;
    let orig_pkg = desc
        .package
        .clone()
        .context("DESCRIPTION missing Package field")?;
    let pkg_version = desc.version.clone().unwrap_or_else(|| "0.1.0".to_string());
    ensure_pkg_allowed(&orig_pkg)?;

    let target_pkg = match target_name_override {
        Some(n) => {
            ensure_pkg_allowed(n)?;
            n.to_string()
        }
        None => format!("{orig_pkg}.xr"),
    };
    anyhow::ensure!(
        is_valid_cran_pkg_name(&target_pkg),
        "target package name `{target_pkg}` is not valid CRAN grammar"
    );

    if out_dir.exists() {
        fs::remove_dir_all(out_dir)?;
    }
    fs::create_dir_all(out_dir)?;

    copy_clean_tree(src_dir, out_dir)?;

    // Rewrite DESCRIPTION Package: field
    let updated_desc = rewrite_description_package(&desc_raw, &target_pkg);
    fs::write(out_dir.join("DESCRIPTION"), updated_desc)?;

    // Rewrite NAMESPACE useDynLib(<orig>, ...) -> useDynLib(<target>, ...)
    let ns_path = out_dir.join("NAMESPACE");
    if ns_path.is_file() {
        let ns_raw = fs::read_to_string(&ns_path)?;
        let rewritten_ns = rewrite_namespace_dynlib(&ns_raw, &orig_pkg, &target_pkg);
        fs::write(&ns_path, rewritten_ns)?;
    }

    // Rewrite R_init_<orig> -> R_init_<target> in C/C++ sources if renamed
    if orig_pkg != target_pkg {
        rewrite_r_init_symbol(&out_dir.join("src"), &orig_pkg, &target_pkg)?;
    }

    // Convert R/*.R -> R/*.xr
    let mut r_files_converted = 0usize;
    let r_dir = out_dir.join("R");
    if r_dir.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(&r_dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        entries.sort();
        for p in entries {
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            if p.is_file() && matches!(ext, "R" | "r") {
                let raw = fs::read_to_string(&p)?;
                let xr_path = p.with_extension("xr");
                fs::write(&xr_path, raw)?;
                fs::remove_file(&p)?;
                r_files_converted += 1;
            }
        }
    }

    // Write canonical inst/stubs/<target_pkg>.d.xr
    let stub_rep = write_package_d_xr_stub(out_dir)?;

    // Write xr.toml
    let manifest = XrProjectManifest {
        project: ProjectSection {
            name: target_pkg.clone(),
            version: pkg_version,
            r_version: "4.3.3".to_string(),
        },
        registry: None,
        dependencies: Default::default(),
    };
    fs::write(out_dir.join("xr.toml"), manifest.to_toml_pretty()?)?;

    Ok(PortReport {
        source_package: orig_pkg,
        target_package: target_pkg,
        output_dir: out_dir.to_path_buf(),
        r_files_converted,
        stub_symbols: stub_rep.exported_count,
    })
}

fn copy_clean_tree(src: &Path, dst: &Path) -> anyhow::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(
            name_str.as_ref(),
            ".git"
                | "target"
                | ".xr"
                | ".Rproj.user"
                | "renv"
                | "revdep"
                | "vignettes"
                | "docs"
                | ".github"
                | "data-raw"
                | "cache"
                | "figure"
                | "functions"
        ) || name_str.ends_with(".Rcheck")
            || name_str.ends_with(".tar.gz")
            || name_str.ends_with(".Rproj")
        {
            continue;
        }
        let target = dst.join(&name);
        if path.is_dir() {
            if name_str == "target" && src.file_name().and_then(|s| s.to_str()) == Some("rust") {
                continue;
            }
            fs::create_dir_all(&target)?;
            copy_clean_tree(&path, &target)?;
        } else if path.is_file() {
            if name_str.ends_with(".o")
                || name_str.ends_with(".so")
                || name_str.ends_with(".a")
                || name_str.ends_with(".dll")
                || name_str.ends_with(".exe")
                || name_str.ends_with(".zip")
                || name_str.ends_with(".rdb")
                || name_str.ends_with(".rdx")
            {
                continue;
            }
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn rewrite_description_package(raw: &str, target_pkg: &str) -> String {
    let mut out = Vec::new();
    let mut replaced = false;
    for line in raw.lines() {
        if !replaced && line.starts_with("Package:") {
            out.push(format!("Package: {target_pkg}"));
            replaced = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !replaced {
        out.insert(0, format!("Package: {target_pkg}"));
    }
    format!("{}\n", out.join("\n"))
}

fn rewrite_namespace_dynlib(raw: &str, orig_pkg: &str, target_pkg: &str) -> String {
    if orig_pkg == target_pkg {
        return raw.to_string();
    }
    raw.replace(
        &format!("useDynLib({orig_pkg}"),
        &format!("useDynLib({target_pkg}"),
    )
}

fn rewrite_r_init_symbol(src_dir: &Path, orig_pkg: &str, target_pkg: &str) -> anyhow::Result<()> {
    if !src_dir.is_dir() {
        return Ok(());
    }
    let old_sym = format!("R_init_{}", orig_pkg.replace('.', "_"));
    let new_sym = format!("R_init_{}", target_pkg.replace('.', "_"));
    if old_sym == new_sym {
        return Ok(());
    }
    for entry in fs::read_dir(src_dir)?.filter_map(Result::ok) {
        let p = entry.path();
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        if p.is_file() && matches!(ext, "c" | "cc" | "cpp" | "cxx" | "h" | "hpp") {
            let text = fs::read_to_string(&p)?;
            if text.contains(&old_sym) {
                fs::write(&p, text.replace(&old_sym, &new_sym))?;
            }
        }
    }
    Ok(())
}

pub fn assert_not_forbidden(name: &str) -> anyhow::Result<()> {
    if ensure_pkg_allowed(name).is_err() {
        bail!("refusing forbidden package `{name}`");
    }
    Ok(())
}
