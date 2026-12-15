//! `uv`-style package manager & runner handlers (`init`, `add`, `remove`, `lock`, `sync`, `publish`, `search`, `port`, `run`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, bail};
use xr_diagnostic::{Severity, render_human};
use xr_mcp::check_source_in_project;
use xr_pkg::{
    CasStore, DependencySpec, ProjectSection, XrLockfile, XrProjectManifest, XranClient,
    build_dual_xran_tarball, compile_materialized_r_library, default_cas_dir, ensure_pkg_allowed,
    materialize_offline_library, normalize_pkg_query, port_r_package, resolve_manifest_to_lockfile,
};
use xr_transpile::transpile_xr_to_r;

pub const DEFAULT_XRAN_URL: &str = "http://127.0.0.1:8788";

pub fn cmd_init(
    dir: &Path,
    name: Option<&str>,
    registry: Option<&str>,
) -> anyhow::Result<ExitCode> {
    fs::create_dir_all(dir)?;
    let toml_path = dir.join("xr.toml");
    if toml_path.exists() {
        bail!("xr.toml already exists at {}", toml_path.display());
    }
    let proj_name = name
        .map(str::to_string)
        .or_else(|| {
            dir.canonicalize()
                .ok()
                .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_string))
        })
        .unwrap_or_else(|| "xr_project".to_string());

    let manifest = XrProjectManifest {
        project: ProjectSection {
            name: proj_name.clone(),
            version: "0.1.0".to_string(),
            r_version: "4.3.3".to_string(),
        },
        registry: registry.map(str::to_string),
        dependencies: BTreeMap::new(),
    };
    fs::write(&toml_path, manifest.to_toml_pretty()?)?;
    println!(
        "Initialized xr project `{proj_name}` at {}",
        toml_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_add(
    project: &Path,
    spec_raw: &str,
    registry_override: Option<&str>,
) -> anyhow::Result<ExitCode> {
    let toml_path = project.join("xr.toml");
    let mut manifest = if toml_path.is_file() {
        XrProjectManifest::from_toml_str(&fs::read_to_string(&toml_path)?)?
    } else {
        let proj_name = project
            .canonicalize()
            .ok()
            .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_string))
            .unwrap_or_else(|| "xr_project".to_string());
        XrProjectManifest {
            project: ProjectSection {
                name: proj_name,
                version: "0.1.0".to_string(),
                r_version: "4.3.3".to_string(),
            },
            registry: registry_override.map(str::to_string),
            dependencies: BTreeMap::new(),
        }
    };

    let (raw_pkg, ver_opt) = match spec_raw.split_once('@') {
        Some((p, v)) => (p.trim(), Some(v.trim().to_string())),
        None => (spec_raw.trim(), None),
    };
    let pkg = normalize_pkg_query(raw_pkg);
    ensure_pkg_allowed(&pkg)?;

    let reg_url = resolve_registry_url(&manifest, registry_override);
    if manifest.registry.is_none() && registry_override.is_some() {
        manifest.registry = Some(reg_url.clone());
    }

    let client = XranClient::new(&reg_url)?;
    let index = client.fetch_index()?;
    let versions = index
        .packages
        .get(&pkg)
        .with_context(|| format!("package `{pkg}` not found on XRAN registry {reg_url}"))?;
    let req_spec = ver_opt.as_deref().unwrap_or("*");
    let req_range = xr_pkg::resolver::parse_version_range(req_spec)?;
    let chosen = versions
        .iter()
        .filter_map(|e| {
            xr_pkg::resolver::CranVersion::parse(&e.version)
                .ok()
                .filter(|cv| req_range.contains(cv))
                .map(|cv| (cv, e))
        })
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, e)| e.clone())
        .with_context(|| format!("no matching version `{req_spec}` for `{pkg}`"))?;

    manifest.dependencies.insert(
        pkg.clone(),
        DependencySpec::Simple(ver_opt.unwrap_or_else(|| chosen.version.clone())),
    );
    fs::write(&toml_path, manifest.to_toml_pretty()?)?;
    println!("Added {pkg}@{} to {}", chosen.version, toml_path.display());

    let _ = lock_and_sync(project, Some(&reg_url), false)?;
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_remove(project: &Path, pkg_raw: &str) -> anyhow::Result<ExitCode> {
    let toml_path = project.join("xr.toml");
    let mut manifest = XrProjectManifest::from_toml_str(&fs::read_to_string(&toml_path)?)?;
    let pkg = normalize_pkg_query(pkg_raw);
    let removed = manifest.dependencies.remove(&pkg).is_some()
        || manifest.dependencies.remove(pkg_raw).is_some();
    if !removed {
        bail!("package `{pkg}` is not in {}", toml_path.display());
    }
    fs::write(&toml_path, manifest.to_toml_pretty()?)?;
    println!("Removed `{pkg}` from {}", toml_path.display());
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_lock(project: &Path, registry_override: Option<&str>) -> anyhow::Result<ExitCode> {
    let toml_path = project.join("xr.toml");
    let manifest = XrProjectManifest::from_toml_str(&fs::read_to_string(&toml_path)?)?;
    let reg_url = resolve_registry_url(&manifest, registry_override);
    let client = XranClient::new(&reg_url)?;
    let index = client.fetch_index()?;
    let (lock, _) = resolve_manifest_to_lockfile(&manifest, &index, &reg_url)?;
    let lock_path = project.join("xr.lock");
    fs::write(&lock_path, lock.to_toml_pretty()?)?;
    println!(
        "xr lock OK: {} package(s) locked to {}",
        lock.packages.len(),
        lock_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_sync(
    project: &Path,
    registry_override: Option<&str>,
    compile_r_lib: bool,
) -> anyhow::Result<ExitCode> {
    let (lock, compiled) = lock_and_sync(project, registry_override, compile_r_lib)?;
    println!(
        "xr sync OK: {} package(s) materialized{}",
        lock.packages.len(),
        if compile_r_lib {
            format!(" ({compiled} compiled to .xr/r-lib)")
        } else {
            String::new()
        }
    );
    Ok(ExitCode::SUCCESS)
}

fn lock_and_sync(
    project: &Path,
    registry_override: Option<&str>,
    compile_r_lib: bool,
) -> anyhow::Result<(XrLockfile, usize)> {
    let toml_path = project.join("xr.toml");
    let manifest = XrProjectManifest::from_toml_str(&fs::read_to_string(&toml_path)?)?;
    let reg_url = resolve_registry_url(&manifest, registry_override);
    let client = XranClient::new(&reg_url)?;
    let index = client.fetch_index()?;
    let (lock, ordered) = resolve_manifest_to_lockfile(&manifest, &index, &reg_url)?;
    fs::write(project.join("xr.lock"), lock.to_toml_pretty()?)?;

    let cas = CasStore::new(default_cas_dir(project));
    for pkg in &ordered {
        client.download_into_cas(&cas, pkg)?;
    }
    let _ = materialize_offline_library(project, &cas, None)?;
    let compiled = if compile_r_lib {
        compile_materialized_r_library(project, &lock)?.compiled_count
    } else {
        0
    };
    Ok((lock, compiled))
}

pub fn cmd_publish(pkg_dir: &Path, registry: &str, token_env: &str) -> anyhow::Result<ExitCode> {
    let (pkg, ver, bytes) = build_dual_xran_tarball(pkg_dir)?;
    let client = XranClient::new(registry)?;
    let entry = client.publish_tarball_bytes(&bytes, token_env)?;
    println!(
        "xr publish OK: {pkg}@{} -> {} (sha256={})",
        ver, registry, entry.tarball_sha256
    );
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_search(query: Option<&str>, registry: &str) -> anyhow::Result<ExitCode> {
    let client = XranClient::new(registry)?;
    let index = client.fetch_index()?;
    let q = query.map(|s| s.trim().to_ascii_lowercase());
    let mut matches = 0usize;
    for (name, versions) in &index.packages {
        let Some(latest) = versions.last() else {
            continue;
        };
        if let Some(ref needle) = q
            && !name.to_ascii_lowercase().contains(needle)
            && !latest.cli_alias.to_ascii_lowercase().contains(needle)
            && !latest.title.to_ascii_lowercase().contains(needle)
        {
            continue;
        }
        println!(
            "{:<20} {:<10} {:<20} {}",
            latest.name, latest.version, latest.cli_alias, latest.title
        );
        matches += 1;
    }
    if matches == 0 {
        println!("(no matching packages)");
    }
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_port(src_dir: &Path, out_dir: &Path, name: Option<&str>) -> anyhow::Result<ExitCode> {
    let rep = port_r_package(src_dir, out_dir, name)?;
    println!(
        "xr port OK: {} -> {} ({} .R -> .xr, {} stub symbol(s)) at {}",
        rep.source_package,
        rep.target_package,
        rep.r_files_converted,
        rep.stub_symbols,
        rep.output_dir.display()
    );
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_run(script: &Path, deny_warnings: bool, args: &[String]) -> anyhow::Result<ExitCode> {
    let source = fs::read_to_string(script)
        .with_context(|| format!("failed to read {}", script.display()))?;
    let (diags, _) = check_source_in_project(script, &source, 1);
    let mut has_err = false;
    for d in &diags {
        if d.severity == Severity::Error || (deny_warnings && d.severity == Severity::Warning) {
            has_err = true;
        }
        eprintln!("{}", render_human(d, &source));
    }
    if has_err {
        return Ok(ExitCode::from(1));
    }

    let r_body = transpile_xr_to_r(&source).map_err(|errs| {
        anyhow::anyhow!(
            "transpile errors: {}",
            errs.into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;

    let lib_preamble = find_r_lib_dir(script)
        .map(|p| {
            let clean = xr_worker::strip_windows_verbatim_prefix(&p).replace('"', "\\\"");
            format!(".libPaths(c(\"{clean}\", .libPaths()))\n")
        })
        .unwrap_or_default();

    let tmp_path = tempfile::Builder::new()
        .prefix("xr_run_")
        .suffix(".R")
        .tempfile()?
        .into_temp_path();
    fs::write(&tmp_path, format!("{lib_preamble}{r_body}"))?;

    let rscript_bin = xr_worker::find_rscript_bin().unwrap_or_else(|| {
        PathBuf::from(if cfg!(windows) {
            "Rscript.exe"
        } else {
            "Rscript"
        })
    });
    let status = Command::new(rscript_bin)
        .arg("--vanilla")
        .arg(&tmp_path)
        .args(args)
        .status()
        .context("failed to execute Rscript --vanilla")?;

    Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
}

fn find_r_lib_dir(script: &Path) -> Option<PathBuf> {
    let abs = fs::canonicalize(script).unwrap_or_else(|_| script.to_path_buf());
    let mut cur = abs.parent();
    while let Some(dir) = cur {
        let r_lib = dir.join(".xr").join("r-lib");
        if r_lib.is_dir() {
            return Some(r_lib);
        }
        cur = dir.parent();
    }
    None
}

fn resolve_registry_url(manifest: &XrProjectManifest, override_url: Option<&str>) -> String {
    override_url
        .map(str::to_string)
        .or_else(|| manifest.registry.clone())
        .or_else(|| std::env::var("XRAN_REGISTRY_URL").ok())
        .unwrap_or_else(|| DEFAULT_XRAN_URL.to_string())
}
