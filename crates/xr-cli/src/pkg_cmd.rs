//! `uv`-style package manager & runner handlers (`init`, `add`, `remove`, `lock`, `sync`, `publish`, `search`, `port`, `run`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use xr_diagnostic::{
    Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, DualSpan, FactType, ResolutionMode,
    Severity, SymbolKind, Utf8Span1Based, Utf16Span0Based, render_human,
};
use xr_mcp::check_source_in_project;
use xr_pkg::{
    CasStore, DependencySpec, ProjectSection, RegistryConfig, XrLockfile, XrProjectManifest,
    XranClient, build_dual_xran_tarball, compile_materialized_r_library, default_cas_dir,
    ensure_pkg_allowed, materialize_offline_library, normalize_pkg_query, port_r_package,
    resolve_manifest_to_lockfile,
};
use xr_transpile::{
    NativeBundleOutput, build_provenance_for_source, transpile_xr_with_native_named,
    write_provenance_atomic,
};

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
        registry: registry.map(|r| RegistryConfig::Url(r.to_string())),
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
            registry: registry_override.map(|r| RegistryConfig::Url(r.to_string())),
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
        manifest.registry = Some(RegistryConfig::Url(reg_url.clone()));
    }

    let client = client_for_manifest(&reg_url, &manifest)?;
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
    let client = client_for_manifest(&reg_url, &manifest)?;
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
    let client = client_for_manifest(&reg_url, &manifest)?;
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

pub fn make_runtime_diagnostic(
    file: &str,
    code: &str,
    phase: CompilerPhase,
    fact_type: FactType,
    message: &str,
    line_1based: usize,
    col_1based: usize,
) -> DiagnosticIr {
    let ln = line_1based.max(1);
    let cl = col_1based.max(1);
    let span = DualSpan {
        file: file.to_string(),
        byte_start: 0,
        byte_end: 0,
        utf8_1based: Utf8Span1Based {
            start_line: ln,
            start_col: cl,
            end_line: ln,
            end_col: cl,
        },
        utf16_0based: Utf16Span0Based {
            start_line: ln - 1,
            start_col: cl - 1,
            end_line: ln - 1,
            end_col: cl - 1,
        },
    };
    DiagnosticIr::with_fixes(
        code,
        Severity::Error,
        phase,
        1,
        message,
        span,
        Vec::new(),
        DiagnosticFacts {
            fact_type,
            symbol_kind: SymbolKind::Unknown,
            resolution_mode: ResolutionMode::DynamicFallback,
            certainty: Certainty::PossibleDynamicSearchPath,
            expected: None,
            found: None,
            column: None,
            symbol: None,
            detail: Some(message.to_string()),
        },
        Vec::new(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn cmd_run(
    script: &Path,
    deny_warnings: bool,
    daemon: bool,
    no_native: bool,
    plot_out: Option<&Path>,
    provenance_out: Option<&Path>,
    agent_json: bool,
    args: &[String],
) -> anyhow::Result<ExitCode> {
    let source = fs::read_to_string(script)
        .with_context(|| format!("failed to read {}", script.display()))?;
    let (diags, _) = check_source_in_project(script, &source, 1);
    let mut has_err = false;
    for d in &diags {
        if d.severity == Severity::Error || (deny_warnings && d.severity == Severity::Warning) {
            has_err = true;
        }
        if !agent_json {
            eprintln!("{}", render_human(d, &source));
        }
    }
    if has_err {
        if agent_json {
            println!("{}", serde_json::to_string_pretty(&diags)?);
        }
        return Ok(ExitCode::from(1));
    }

    let bundle = transpile_xr_with_native_named(&source, &script.to_string_lossy())?;
    if let Ok(prov) = build_provenance_for_source(&script.to_string_lossy(), &source) {
        if let Some(prov_path) = provenance_out {
            let _ = write_provenance_atomic(prov_path, &prov);
        }
        if let Some(proj_root) = find_xr_toml_root(script) {
            let _ = write_provenance_atomic(&proj_root.join(".xr-provenance.json"), &prov);
        }
    }
    let mut r_body = bundle.r_source.clone();
    if bundle.has_native
        && !no_native
        && let Some(dll) = prepare_script_native_dll(&bundle, &script.to_string_lossy(), &source)
    {
        let clean = xr_worker::strip_windows_verbatim_prefix(&dll)
            .replace('\\', "/")
            .replace('"', "\\\"");
        r_body = format!("dyn.load(\"{clean}\")\n{r_body}");
    }

    let r_lib_dir = find_r_lib_dir(script);
    if daemon {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        return match crate::daemon::run_via_daemon(
            &cwd,
            r_lib_dir.as_deref(),
            args,
            &r_body,
            plot_out,
        ) {
            Ok(code) => Ok(code),
            Err(err) if agent_json => {
                let d = make_runtime_diagnostic(
                    &script.to_string_lossy(),
                    "XR0601",
                    CompilerPhase::Runtime,
                    FactType::RuntimeExecutionError,
                    &format!("{err:#}"),
                    1,
                    1,
                );
                println!("{}", serde_json::to_string_pretty(&[d])?);
                Ok(ExitCode::from(1))
            }
            Err(err) => Err(err),
        };
    }

    let lib_preamble = r_lib_dir
        .map(|p| {
            let clean = xr_worker::strip_windows_verbatim_prefix(&p)
                .replace('\\', "/")
                .replace('"', "\\\"");
            format!(".libPaths(c(\"{clean}\", .libPaths()))\n")
        })
        .unwrap_or_default();

    let pdf_tmp = if plot_out.is_some() {
        Some(
            tempfile::Builder::new()
                .prefix("xr_plot_")
                .suffix(".pdf")
                .tempfile()?
                .into_temp_path(),
        )
    } else {
        None
    };

    let plot_preamble = match (plot_out, pdf_tmp.as_ref()) {
        (Some(p), Some(pdf_p)) => {
            let clean = xr_worker::strip_windows_verbatim_prefix(p)
                .replace('\\', "/")
                .replace('"', "\\\"");
            let clean_pdf = xr_worker::strip_windows_verbatim_prefix(pdf_p)
                .replace('\\', "/")
                .replace('"', "\\\"");
            format!(
                ".xr_plot_out <- \"{clean}\"; .xr_pdf_tmp <- \"\"; .xr_plot_before <- grDevices::dev.cur(); if (requireNamespace(\"svglite\", quietly = TRUE)) {{ suppressWarnings(tryCatch(svglite::svglite(file = .xr_plot_out, width = 7, height = 4.6, bg = \"#ffffff\"), error = function(e) NULL)) }}; if (grDevices::dev.cur() <= .xr_plot_before && !identical(.Platform$OS.type, \"windows\") && isTRUE(capabilities(\"cairo\"))) {{ suppressWarnings(tryCatch(grDevices::svg(filename = .xr_plot_out, width = 7, height = 4.6, bg = \"#ffffff\"), error = function(e) NULL)) }}; if (grDevices::dev.cur() <= .xr_plot_before) {{ .xr_pdf_tmp <- \"{clean_pdf}\"; suppressWarnings(tryCatch(grDevices::pdf(file = .xr_pdf_tmp, width = 7, height = 4.6, bg = \"#ffffff\", compress = FALSE, colormodel = \"rgb\", useKerning = FALSE, useDingbats = FALSE), error = function(e) NULL)) }}\n"
            )
        }
        _ => String::new(),
    };
    let plot_epilogue = if plot_out.is_some() {
        "\ntryCatch(grDevices::dev.off(), error = function(e) NULL)\n"
    } else {
        ""
    };

    let tmp_path = tempfile::Builder::new()
        .prefix("xr_run_")
        .suffix(".R")
        .tempfile()?
        .into_temp_path();
    fs::write(
        &tmp_path,
        format!("{lib_preamble}{plot_preamble}{r_body}{plot_epilogue}"),
    )?;

    let rscript_bin = xr_worker::find_rscript_bin().unwrap_or_else(|| {
        PathBuf::from(if cfg!(windows) {
            "Rscript.exe"
        } else {
            "Rscript"
        })
    });
    if agent_json {
        let output = Command::new(rscript_bin)
            .arg("--vanilla")
            .arg(&tmp_path)
            .args(args)
            .output()
            .context("failed to execute Rscript --vanilla")?;
        if !output.status.success() {
            let stderr_s = String::from_utf8_lossy(&output.stderr);
            let stdout_s = String::from_utf8_lossy(&output.stdout);
            let msg = format!(
                "{}{}",
                stderr_s.trim(),
                if stdout_s.trim().is_empty() {
                    String::new()
                } else {
                    format!(" | stdout: {}", stdout_s.trim())
                }
            );
            let d = make_runtime_diagnostic(
                &script.to_string_lossy(),
                "XR0601",
                CompilerPhase::Runtime,
                FactType::RuntimeExecutionError,
                if msg.is_empty() {
                    "Rscript exited with non-zero status"
                } else {
                    &msg
                },
                1,
                1,
            );
            println!("{}", serde_json::to_string_pretty(&[d])?);
            return Ok(ExitCode::from(output.status.code().unwrap_or(1) as u8));
        }
        print!("{}", String::from_utf8_lossy(&output.stdout));
        return Ok(ExitCode::SUCCESS);
    }
    let status = Command::new(rscript_bin)
        .arg("--vanilla")
        .arg(&tmp_path)
        .args(args)
        .status()
        .context("failed to execute Rscript --vanilla")?;

    if let (Some(svg_path), Some(pdf_p)) = (plot_out, pdf_tmp.as_ref())
        && pdf_p.exists()
        && let Ok(pdf_bytes) = fs::read(pdf_p)
        && pdf_bytes.starts_with(b"%PDF-")
    {
        let svg = xr_worker::pdf_uncompressed_to_svg(&pdf_bytes)
            .context("failed to convert R PDF plot to vector SVG")?;
        if let Some(parent) = svg_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(svg_path, svg)?;
    }

    Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
}

fn prepare_script_native_dll(
    bundle: &NativeBundleOutput,
    script_label: &str,
    source: &str,
) -> Option<PathBuf> {
    let mut hasher = Sha256::new();
    hasher.update(bundle.rust_kernels_rs.as_bytes());
    hasher.update(bundle.c_shim_c.as_bytes());
    hasher.update(bundle.c_fallback_c.as_bytes());
    let key = hex::encode(hasher.finalize());

    let base_cache = std::env::var("XR_NATIVE_CACHE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_else(|_| ".".to_string());
            PathBuf::from(home).join(".xr").join("native-cache")
        });
    let cache_dir = base_cache.join(&key[..16]);
    let dll_name = if cfg!(windows) {
        "xr_native.dll"
    } else {
        "xr_native.so"
    };
    let cached_dll = cache_dir.join(dll_name);
    if cached_dll.is_file() {
        return Some(cached_dll);
    }

    let r_bin = xr_worker::find_r_bin()?;
    let tmp = tempfile::tempdir().ok()?;
    fs::write(
        tmp.path().join("xr_native_kernels.rs"),
        &bundle.rust_kernels_rs,
    )
    .ok()?;
    fs::write(tmp.path().join("xr_native_shim.c"), &bundle.c_shim_c).ok()?;
    fs::write(
        tmp.path().join("xr_native_c_fallback.c"),
        &bundle.c_fallback_c,
    )
    .ok()?;
    let mv = bundle.makevars.replace(
        "-C opt-level=3 -C panic=abort",
        "-C opt-level=3 -C target-cpu=native -C panic=abort",
    );
    let mv_win = bundle.makevars_win.replace(
        "-C opt-level=3 -C panic=abort",
        "-C opt-level=3 -C target-cpu=native -C panic=abort",
    );
    fs::write(tmp.path().join("Makevars"), mv).ok()?;
    fs::write(tmp.path().join("Makevars.win"), mv_win).ok()?;

    let out = Command::new(&r_bin)
        .current_dir(tmp.path())
        .args(["CMD", "SHLIB", "-o", dll_name, "xr_native_shim.c"])
        .output()
        .ok()?;
    let built = tmp.path().join(dll_name);
    if !out.status.success() || !built.is_file() {
        return None;
    }
    fs::create_dir_all(&cache_dir).ok()?;
    fs::copy(&built, &cached_dll).ok()?;
    if let Ok(prov) = build_provenance_for_source(script_label, source) {
        let _ = write_provenance_atomic(&cache_dir.join(".xr-provenance.json"), &prov);
    }
    Some(cached_dll)
}

fn find_xr_toml_root(script: &Path) -> Option<PathBuf> {
    let abs = fs::canonicalize(script).unwrap_or_else(|_| script.to_path_buf());
    let mut cur = abs.parent();
    while let Some(dir) = cur {
        if dir.join("xr.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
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
        .or_else(|| {
            manifest
                .registry
                .as_ref()
                .and_then(|r| r.url().map(str::to_string))
        })
        .or_else(|| std::env::var("XRAN_REGISTRY_URL").ok())
        .unwrap_or_else(|| DEFAULT_XRAN_URL.to_string())
}

fn client_for_manifest(reg_url: &str, manifest: &XrProjectManifest) -> anyhow::Result<XranClient> {
    let mut client = XranClient::new(reg_url)?;
    if client.trusted_pubkey.is_none()
        && let Some(pk_hex) = manifest.registry.as_ref().and_then(|r| r.trusted_pubkey())
    {
        client = client.with_trusted_pubkey(Some(XranClient::parse_pubkey_hex(pk_hex)?));
    }
    Ok(client)
}
