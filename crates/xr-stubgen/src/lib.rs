//! Out-of-process CRAN `.d.xr` stub generator (`xr.stubgen.v1`, `ADR-003`: 0% `libR`).

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::check_program;

pub const TOP_50_CRAN_PACKAGES: &[&str] = &[
    "dplyr",
    "ggplot2",
    "tidyr",
    "purrr",
    "readr",
    "stringr",
    "tibble",
    "forcats",
    "lubridate",
    "jsonlite",
    "httr",
    "httr2",
    "curl",
    "xml2",
    "data.table",
    "Matrix",
    "MASS",
    "survival",
    "nlme",
    "mgcv",
    "lattice",
    "boot",
    "cluster",
    "rpart",
    "nnet",
    "foreign",
    "KernSmooth",
    "spatial",
    "cli",
    "rlang",
    "vctrs",
    "lifecycle",
    "glue",
    "magrittr",
    "pillar",
    "pkgconfig",
    "R6",
    "withr",
    "digest",
    "scales",
    "gtable",
    "isoband",
    "farver",
    "labeling",
    "munsell",
    "RColorBrewer",
    "viridisLite",
    "generics",
    "tidyselect",
    "hms",
];

pub const TIER1_SCIENTIFIC_PACKAGES: &[&str] = &["stats", "Matrix", "terra", "sf", "data.table"];

const RESERVED_IDENTIFIERS: &[&str] = &[
    "if",
    "else",
    "repeat",
    "while",
    "function",
    "for",
    "in",
    "next",
    "break",
    "TRUE",
    "FALSE",
    "NULL",
    "Inf",
    "NaN",
    "NA",
    "NA_integer_",
    "NA_real_",
    "NA_complex_",
    "NA_character_",
    "type",
];

const STUBGEN_INSPECT_R: &str = r#"
args <- commandArgs(trailingOnly = TRUE)
pkg <- args[1]
if (!requireNamespace(pkg, quietly = TRUE)) {
  cat("MISSING\n")
  quit(status = 0)
}
ns <- asNamespace(pkg)
ver <- as.character(utils::packageVersion(pkg))
cat(sprintf("VER\t%s\n", ver))
exports <- sort(getNamespaceExports(pkg))
fmt_default <- function(val) {
  if (missing(val)) return("NONE|Dynamic")
  if (is.null(val)) return("NULL|Dynamic?")
  if (is.logical(val) && length(val) == 1L && !is.na(val)) {
    return(if (isTRUE(val)) "TRUE|Logical" else "FALSE|Logical")
  }
  if (is.integer(val) && length(val) == 1L && !is.na(val)) {
    return(sprintf("%dL|Integer", val))
  }
  if (is.numeric(val) && length(val) == 1L && is.finite(val)) {
    return(sprintf("%s|Numeric", format(val, scientific = FALSE, digits = 6)))
  }
  if (is.character(val) && length(val) == 1L && !is.na(val) &&
      nchar(val) <= 32L && grepl("^[A-Za-z0-9_ .,-]*$", val)) {
    return(sprintf("\"%s\"|Character", val))
  }
  "NONE|Dynamic"
}
map_col_type <- function(col) {
  if (is.integer(col)) return("Integer")
  if (is.numeric(col)) return("Numeric")
  if (is.logical(col)) return("Logical")
  if (is.character(col) || is.factor(col)) return("Character")
  "Dynamic"
}
for (sym in exports) {
  obj <- tryCatch(getExportedValue(pkg, sym), error = function(e) NULL)
  if (is.null(obj)) next
  if (is.function(obj)) {
    fmls <- tryCatch(formals(obj), error = function(e) NULL)
    if (is.null(fmls)) {
      cat(sprintf("FN\t%s\t\n", sym))
      next
    }
    p_strs <- character(0)
    p_names <- names(fmls)
    for (i in seq_along(fmls)) {
      pn <- p_names[i]
      if (is.null(pn) || !nzchar(pn)) next
      if (identical(pn, "...")) {
        p_strs <- c(p_strs, "...:Dynamic:NONE")
      } else {
        info <- fmt_default(fmls[[i]])
        parts <- strsplit(info, "|", fixed = TRUE)[[1L]]
        p_strs <- c(p_strs, paste(pn, parts[2L], parts[1L], sep = ":"))
      }
    }
    cat(sprintf("FN\t%s\t%s\n", sym, paste(p_strs, collapse = ";")))
  } else if (is.data.frame(obj) && ncol(obj) > 0L && ncol(obj) <= 32L) {
    c_strs <- vapply(names(obj), function(cn) {
      paste(cn, map_col_type(obj[[cn]]), sep = ":")
    }, character(1))
    cat(sprintf("DF\t%s\t%s\n", sym, paste(c_strs, collapse = ";")))
  } else {
    cat(sprintf("VAL\t%s\n", sym))
  }
}
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StubPackageRecord {
    pub name: String,
    pub version: String,
    pub exports_count: usize,
    pub file: String,
    pub d_xr_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StubgenManifest {
    pub schema_version: String,
    pub packages: Vec<StubPackageRecord>,
}

fn is_valid_xr_ident(s: &str) -> bool {
    if s.is_empty() || RESERVED_IDENTIFIERS.contains(&s) {
        return false;
    }
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '.') {
        return false;
    }
    if first == '.' && s.chars().nth(1).is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
}

fn curated_overlay(pkg: &str, sym: &str) -> Option<&'static str> {
    match (pkg, sym) {
        ("dplyr", "filter") => Some("filter <- function(.data: D, ...: Dynamic): D { .data }"),
        ("dplyr", "select") => Some("select <- function(.data: D, ...: Dynamic): D { .data }"),
        ("dplyr", "mutate") => Some("mutate <- function(.data: D, ...: Dynamic): D { .data }"),
        ("dplyr", "arrange") => Some("arrange <- function(.data: D, ...: Dynamic): D { .data }"),
        ("dplyr", "group_by") => Some("group_by <- function(.data: D, ...: Dynamic): D { .data }"),
        ("dplyr", "summarise") => {
            Some("summarise <- function(.data: D, ...: Dynamic): Dynamic { .data }")
        }
        ("dplyr", "summarize") => {
            Some("summarize <- function(.data: D, ...: Dynamic): Dynamic { .data }")
        }
        ("MASS", "rlm") => {
            Some("rlm <- function(formula: Formula, data: Dynamic, ...: Dynamic): Dynamic { NULL }")
        }
        _ => None,
    }
}

/// Locates `Rscript` across `XR_RSCRIPT`, `PATH`, Windows CRAN/Registry roots, and macOS/POSIX paths.
#[must_use]
pub fn find_system_rscript() -> Option<PathBuf> {
    xr_worker::find_rscript_bin()
}

/// Harvests `.d.xr` stubs for `packages` using out-of-process `Rscript --vanilla`.
pub fn harvest_packages(
    rscript: &Path,
    packages: &[String],
    out_dir: &Path,
) -> anyhow::Result<StubgenManifest> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create {}", out_dir.display()))?;
    let mut records = Vec::new();

    for pkg in packages {
        let mut cmd = Command::new(rscript);
        cmd.env_clear();
        for key in xr_worker::allowed_worker_env_keys() {
            if let Some(val) = env::var_os(key) {
                cmd.env(key, val);
            }
        }
        let out = cmd
            .arg("--vanilla")
            .arg("-e")
            .arg(STUBGEN_INSPECT_R)
            .arg(pkg)
            .output()
            .with_context(|| format!("failed to run Rscript stubgen for {pkg}"))?;
        if !out.status.success() {
            bail!(
                "Rscript stubgen failed for {pkg}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut version = "0.0.0".to_string();
        let mut lines = vec![format!(
            "# Generated by xr-stubgen (`xr.stubgen.v1`) for CRAN package `{pkg}`"
        )];
        let mut seen = BTreeSet::new();
        let mut exports_count = 0usize;

        for raw_line in stdout.lines() {
            let parts: Vec<&str> = raw_line.split('\t').collect();
            match parts.first().copied() {
                Some("MISSING") => {
                    bail!("CRAN package '{pkg}' is not installed in R library");
                }
                Some("VER") if parts.len() >= 2 => {
                    version = parts[1].trim().to_string();
                }
                Some("FN") if parts.len() >= 2 => {
                    let sym = parts[1].trim();
                    if !is_valid_xr_ident(sym) || !seen.insert(sym.to_string()) {
                        continue;
                    }
                    if let Some(ov) = curated_overlay(pkg, sym) {
                        lines.push(ov.to_string());
                        exports_count += 1;
                        continue;
                    }
                    let params_raw = parts.get(2).copied().unwrap_or("");
                    let mut p_rendered = Vec::new();
                    let mut p_seen = BTreeSet::new();
                    for p_item in params_raw.split(';').filter(|s| !s.is_empty()) {
                        let pf: Vec<&str> = p_item.splitn(3, ':').collect();
                        if pf.len() < 3 {
                            continue;
                        }
                        let (pname, pty, pdef) = (pf[0], pf[1], pf[2]);
                        if pname == "..." {
                            if p_seen.insert("...".to_string()) {
                                p_rendered.push("...: Dynamic".to_string());
                            }
                            continue;
                        }
                        if !is_valid_xr_ident(pname) || !p_seen.insert(pname.to_string()) {
                            continue;
                        }
                        let safe_ty = infer_safe_stub_param_type(pname, pty);
                        if pdef == "NONE" {
                            p_rendered.push(format!("{pname}: {safe_ty}"));
                        } else {
                            p_rendered.push(format!("{pname}: {safe_ty} = {pdef}"));
                        }
                    }
                    lines.push(format!(
                        "{sym} <- function({}): Dynamic {{ NULL }}",
                        p_rendered.join(", ")
                    ));
                    exports_count += 1;
                }
                Some("DF") if parts.len() >= 3 => {
                    let sym = parts[1].trim();
                    if !is_valid_xr_ident(sym) || !seen.insert(sym.to_string()) {
                        continue;
                    }
                    let cols: Vec<String> = parts[2]
                        .split(';')
                        .filter_map(|c| {
                            let (cn, ct) = c.split_once(':')?;
                            is_valid_xr_ident(cn).then(|| format!("{cn}: {ct}"))
                        })
                        .collect();
                    if cols.is_empty() {
                        lines.push(format!("{sym} <: Dynamic <- NULL"));
                    } else {
                        lines.push(format!(
                            "{sym} <: DataFrame<{{ {} }}> <- structure()",
                            cols.join(", ")
                        ));
                    }
                    exports_count += 1;
                }
                Some("VAL") if parts.len() >= 2 => {
                    let sym = parts[1].trim();
                    if !is_valid_xr_ident(sym) || !seen.insert(sym.to_string()) {
                        continue;
                    }
                    lines.push(format!("{sym} <: Dynamic <- NULL"));
                    exports_count += 1;
                }
                _ => {}
            }
        }

        let stub_src = format!("{}\n", lines.join("\n"));
        let parsed = parse(&stub_src, RParserOptions::default());
        if parsed.has_errors() {
            bail!(
                "generated stub for {pkg} failed xr_syntax parse: {:?}",
                parsed.diagnostics()
            );
        }
        let prog = lower_program(&parsed.syntax());
        let diags = check_program(&format!("{pkg}.d.xr"), &stub_src, 1, &prog);
        if !diags.is_empty() {
            bail!("generated stub for {pkg} had diagnostics: {diags:?}");
        }

        let file_name = format!("{pkg}.d.xr");
        let stub_path = out_dir.join(&file_name);
        fs::write(&stub_path, &stub_src)?;
        let digest = hex::encode(Sha256::digest(stub_src.as_bytes()));
        records.push(StubPackageRecord {
            name: pkg.clone(),
            version,
            exports_count,
            file: file_name,
            d_xr_sha256: digest,
        });
    }

    let manifest = StubgenManifest {
        schema_version: "xr.stubgen.v1".to_string(),
        packages: records,
    };
    fs::write(
        out_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

fn infer_safe_stub_param_type(pname: &str, pty: &str) -> &'static str {
    match pty.trim() {
        "Dynamic?" => "Dynamic?",
        "Numeric" | "Integer" => "Numeric?",
        "Logical"
            if matches!(
                pname,
                "na.rm"
                    | "log"
                    | "log.p"
                    | "lower.tail"
                    | "decreasing"
                    | "drop"
                    | "exact"
                    | "quiet"
                    | "quietly"
                    | "verbose"
                    | "recursive"
                    | "overwrite"
                    | "append"
                    | "fixed"
                    | "perl"
                    | "ignore.case"
                    | "useBytes"
            ) =>
        {
            "Logical"
        }
        _ => "Dynamic",
    }
}
