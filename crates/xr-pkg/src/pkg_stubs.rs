//! Canonical `inst/stubs/<pkg>.d.xr` generation and `XRAN S2_AUTO_GATED` SHA-256 parity.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use tar::Archive;
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::{PackageSeedEnv, XrType, check_program_with_package_env};

use crate::library::{discover_library_exports, load_materialized_library_stubs};
use crate::r_metadata::{DescriptionFile, NamespaceFile, resolve_r_source_files};

const MAX_S2_TARBALL_BYTES: u64 = 64 * 1024 * 1024;
const FORBIDDEN_BINARY_EXTS: &[&str] = &["so", "dll", "dylib", "exe", "o", "a"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageStubReport {
    pub package_name: String,
    pub stub_content: String,
    pub d_xr_sha256: String,
    pub exported_count: usize,
}

/// Deterministically generates `inst/stubs/<pkg>.d.xr` from `R/*.{xr,R,r}` (or `inst/xr/`)
/// using 2-pass `xr-types` checking so `R/*.xr` and `D2-B` `R/*.R` yield identical SHA-256 stubs.
pub fn generate_package_d_xr_stub(pkg_dir: &Path) -> anyhow::Result<PackageStubReport> {
    let desc_raw = fs::read_to_string(pkg_dir.join("DESCRIPTION"))
        .with_context(|| format!("missing DESCRIPTION in {}", pkg_dir.display()))?;
    let desc = DescriptionFile::parse(&desc_raw)?;
    let pkg_name = desc
        .package
        .clone()
        .context("DESCRIPTION missing Package field")?;

    let ns_path = pkg_dir.join("NAMESPACE");
    let ns = if ns_path.is_file() {
        Some(NamespaceFile::parse(&fs::read_to_string(&ns_path)?)?)
    } else {
        None
    };
    let exported = ns
        .as_ref()
        .map(NamespaceFile::exported_names)
        .unwrap_or_default();

    let (r_files, _) = resolve_r_source_files(pkg_dir, Some(&desc))?;
    let inst_xr_dir = pkg_dir.join("inst").join("xr");
    let mut source_paths: Vec<PathBuf> = Vec::with_capacity(r_files.len());
    for p in r_files {
        if inst_xr_dir.is_dir()
            && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
        {
            let mut matched = None;
            for ext in ["xr", "R", "r"] {
                let cand = inst_xr_dir.join(format!("{stem}.{ext}"));
                if cand.is_file() {
                    matched = Some(cand);
                    break;
                }
            }
            source_paths.push(matched.unwrap_or(p));
        } else {
            source_paths.push(p);
        }
    }

    let mut imported_packages = Vec::new();
    let mut imported_symbols = Vec::new();
    if let Some(ref nsf) = ns {
        for imp in &nsf.imports {
            imported_packages.push(imp.name.clone());
        }
        for imp in &nsf.import_froms {
            for sym in &imp.symbols {
                imported_symbols.push((imp.package.clone(), sym.clone()));
            }
        }
    }

    let mut parsed_programs = Vec::new();
    for p in &source_paths {
        let src =
            fs::read_to_string(p).with_context(|| format!("failed to read {}", p.display()))?;
        let parsed = parse(&src, RParserOptions::default());
        let prog = lower_program(&parsed.syntax());
        let rel = p
            .strip_prefix(pkg_dir)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/");
        parsed_programs.push((rel, src, prog));
    }

    let lib_dir = pkg_dir.join(".xr").join("library");
    let extra_package_exports: Vec<(String, Vec<String>)> = discover_library_exports(&lib_dir)
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();
    let extra_package_stubs = load_materialized_library_stubs(&lib_dir);

    let seed_p1 = PackageSeedEnv {
        aliases: Vec::new(),
        bindings: Vec::new(),
        imported_packages: imported_packages.clone(),
        imported_symbols: imported_symbols.clone(),
        extra_package_exports: extra_package_exports.clone(),
        extra_package_stubs: extra_package_stubs.clone(),
    };
    let mut all_aliases: BTreeMap<String, XrType> = BTreeMap::new();
    let mut all_bindings: BTreeMap<String, XrType> = BTreeMap::new();
    for (rel, src, prog) in &parsed_programs {
        let p1 = check_program_with_package_env(rel, src, 1, prog, &seed_p1);
        for (k, v) in p1.aliases {
            all_aliases.insert(k, v);
        }
        for (k, v) in p1.bindings {
            all_bindings.insert(k, v);
        }
    }

    let seed_p2 = PackageSeedEnv {
        aliases: all_aliases.into_iter().collect(),
        bindings: all_bindings.into_iter().collect(),
        imported_packages,
        imported_symbols,
        extra_package_exports,
        extra_package_stubs,
    };
    let mut final_bindings: BTreeMap<String, XrType> = BTreeMap::new();
    for (rel, src, prog) in &parsed_programs {
        let p2 = check_program_with_package_env(rel, src, 1, prog, &seed_p2);
        for (k, v) in p2.bindings {
            final_bindings.insert(k, v);
        }
    }

    let mut targets: BTreeSet<String> = exported.clone();
    if targets.is_empty() {
        targets.extend(
            final_bindings
                .keys()
                .filter(|k| !k.starts_with('.'))
                .cloned(),
        );
    }

    let mut lines = vec![format!("# Auto-generated xr type stubs for {pkg_name}")];
    for sym in &targets {
        let ty = final_bindings.get(sym).cloned().unwrap_or(XrType::Dynamic);
        lines.push(render_stub_binding(sym, &ty));
    }
    let stub_content = format!("{}\n", lines.join("\n"));

    let stub_parse = parse(&stub_content, RParserOptions::default());
    if stub_parse.has_errors() {
        bail!(
            "generated .d.xr stub for {pkg_name} failed parse: {:?}",
            stub_parse.diagnostics()
        );
    }

    let d_xr_sha256 = hex::encode(Sha256::digest(stub_content.as_bytes()));
    Ok(PackageStubReport {
        package_name: pkg_name,
        stub_content,
        d_xr_sha256,
        exported_count: targets.len(),
    })
}

/// Writes `inst/stubs/<pkg>.d.xr` deterministically and returns its SHA-256 report.
pub fn write_package_d_xr_stub(pkg_dir: &Path) -> anyhow::Result<PackageStubReport> {
    let rep = generate_package_d_xr_stub(pkg_dir)?;
    let stub_dir = pkg_dir.join("inst").join("stubs");
    fs::create_dir_all(&stub_dir)?;
    fs::write(
        stub_dir.join(format!("{}.d.xr", rep.package_name)),
        &rep.stub_content,
    )?;
    Ok(rep)
}

/// Verifies `inst/stubs/<pkg>.d.xr` matches the regenerated canonical stub SHA-256 (`XRAN S2_AUTO_GATED`).
pub fn verify_s2_d_xr_parity(pkg_dir: &Path) -> anyhow::Result<PackageStubReport> {
    let rep = generate_package_d_xr_stub(pkg_dir)?;
    let stub_path = pkg_dir
        .join("inst")
        .join("stubs")
        .join(format!("{}.d.xr", rep.package_name));
    let on_disk = fs::read_to_string(&stub_path)
        .with_context(|| format!("missing stub file {}", stub_path.display()))?;
    let on_disk_sha = hex::encode(Sha256::digest(on_disk.as_bytes()));
    anyhow::ensure!(
        on_disk_sha == rep.d_xr_sha256,
        "S2_AUTO_GATED .d.xr SHA-256 mismatch for {}: on-disk={on_disk_sha}, expected={}",
        rep.package_name,
        rep.d_xr_sha256
    );
    Ok(rep)
}

/// Unpacks a `.tar.gz` submission inside a clean tempdir, rejects infiltrated binaries,
/// and verifies `inst/stubs/<pkg>.d.xr` SHA-256 parity (`XRAN S2_AUTO_GATED`).
pub fn verify_s2_tarball_d_xr_parity(tarball_gz_bytes: &[u8]) -> anyhow::Result<PackageStubReport> {
    let gz = GzDecoder::new(tarball_gz_bytes);
    let mut decompressed = Vec::new();
    gz.take(MAX_S2_TARBALL_BYTES + 1)
        .read_to_end(&mut decompressed)?;
    anyhow::ensure!(
        (decompressed.len() as u64) <= MAX_S2_TARBALL_BYTES,
        "tarball exceeds S2_AUTO_GATED {MAX_S2_TARBALL_BYTES} bytes limit"
    );

    let tmp = tempfile::tempdir()?;
    let mut archive = Archive::new(decompressed.as_slice());
    for entry in archive.entries()? {
        let mut entry = entry?;
        let rel = entry.path()?.into_owned();
        if let Some(ext) = rel.extension().and_then(|s| s.to_str())
            && FORBIDDEN_BINARY_EXTS.contains(&ext.to_ascii_lowercase().as_str())
        {
            bail!(
                "S2_AUTO_GATED rejected binary artifact in tarball: {}",
                rel.display()
            );
        }
        entry.unpack_in(tmp.path())?;
    }

    let pkg_root = fs::read_dir(tmp.path())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_dir() && p.join("DESCRIPTION").is_file())
        .context("tarball missing top-level package directory with DESCRIPTION")?;
    verify_s2_d_xr_parity(&pkg_root)
}

fn render_stub_binding(sym: &str, ty: &XrType) -> String {
    match ty {
        XrType::Function(sig) => {
            let params_s = sig
                .params
                .iter()
                .map(|p| {
                    if p.is_dots || p.name == "..." {
                        "...: Dynamic".to_string()
                    } else {
                        let tname = p.ty.stub_type_syntax();
                        if p.has_default {
                            format!("{}: {} = {}", p.name, tname, literal_for_type(&p.ty))
                        } else {
                            format!("{}: {}", p.name, tname)
                        }
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let ret_s = sig.ret.stub_type_syntax();
            let body_s = literal_for_type(&sig.ret);
            format!("{sym} <- function({params_s}): {ret_s} {{ {body_s} }}")
        }
        XrType::Dynamic => format!("{sym} <: Dynamic <- NULL"),
        other => format!(
            "{sym} <: {} <- {}",
            other.stub_type_syntax(),
            literal_for_type(other)
        ),
    }
}

fn literal_for_type(ty: &XrType) -> String {
    match ty {
        XrType::Numeric(_) => "0.0".to_string(),
        XrType::Integer(_) => "0L".to_string(),
        XrType::Logical(_) => "FALSE".to_string(),
        XrType::Character(_) => "\"\"".to_string(),
        XrType::Matrix(inner) => format!("matrix({})", literal_for_type(inner)),
        XrType::DataFrame(row) => {
            let cols: Vec<String> = row
                .fields
                .iter()
                .map(|(n, t)| format!("{n} = {}", literal_for_type(t)))
                .collect();
            format!("data.frame({})", cols.join(", "))
        }
        XrType::Record { s3_class, schema } => {
            let fields: Vec<String> = schema
                .fields
                .iter()
                .map(|(n, t)| format!("{n} = {}", literal_for_type(t)))
                .collect();
            let list_expr = format!("list({})", fields.join(", "));
            if let Some(cls) = s3_class {
                format!("structure({list_expr}, class = \"{cls}\")")
            } else {
                list_expr
            }
        }
        XrType::Null | XrType::Nullable(_) | XrType::Dynamic => "NULL".to_string(),
        _ => "NULL".to_string(),
    }
}
