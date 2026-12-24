//! Pure in-memory virtual R/`xr` package filesystem (`memfs`) engine (`0% libR`, `wasm32`-safe).

use std::collections::{BTreeMap, BTreeSet};

use xr_diagnostic::{
    Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType, FixApplicability,
    ResolutionMode, Severity, SourceLineIndex, SymbolKind, validate_and_apply_fix,
};
use xr_hir::{
    HirExprKind, HirProgram, HirStmt, certify_native_kernel, classify_kernel_guard_tier,
    fp_mode_label, lower_program,
};
use xr_syntax::{RParserOptions, collect_parse_errors, parse};
use xr_transpile::{format_xr_source, transpile_xr_to_pure_r};
use xr_types::{PackageSeedEnv, XrType, check_program_with_package_env, lint_syntax_tree};

use crate::{split_xr_error_prefix, xr0005_parse_fixes};

/// Seeds the default virtual `ecoxr` Extended R package in `memfs`.
#[must_use]
pub fn default_memfs_files() -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    files.insert(
        "DESCRIPTION".to_string(),
        concat!(
            "Package: ecoxr\n",
            "Type: Package\n",
            "Title: Ecological Niche Kernels in Extended R\n",
            "Version: 0.1.0\n",
            "Author: Angel Luis Robles Fernandez\n",
            "Maintainer: Angel Luis Robles Fernandez <author@example.org>\n",
            "Description: Multi-file Extended R virtual package running in browser WebAssembly.\n",
            "Imports: stats, terra\n",
            "License: MIT\n",
            "Encoding: UTF-8\n",
        )
        .to_string(),
    );
    files.insert(
        "NAMESPACE".to_string(),
        concat!(
            "export(ricker_step)\n",
            "export(fit_niche_par)\n",
            "export(weighted_energy)\n",
            "importFrom(stats, optim)\n",
        )
        .to_string(),
    );
    files.insert(
        "R/model.xr".to_string(),
        concat!(
            "#' Discrete Ricker population step\n",
            "#' @param n Population size vector\n",
            "#' @param r Intrinsic growth rate\n",
            "#' @param k Carrying capacity\n",
            "#' @return Next-step population vector\n",
            "#' @export\n",
            "ricker_step <- function(n: Numeric!finite, r: Numeric!finite, k: Numeric!finite): Numeric {\n",
            "  # @requires all(n >= 0) && all(k > 0)\n",
            "  # @ensures !anyNA(.result)\n",
            "  n * exp(r * (1.0 - n / k))\n",
            "}\n\n",
            "#' Fit optimal niche center via stats::optim\n",
            "#' @param start Initial parameter vector\n",
            "#' @return Closed List record with optimal par, value, and convergence\n",
            "#' @export\n",
            "fit_niche_par <- function(start: Numeric!finite): List<{ par: Numeric!finite, value: Numeric!finite, convergence: Integer!na }> {\n",
            "  res <- optim(start, function(p) sum((p - 2.0)^2))\n",
            "  list(par = res$par, value = res$value, convergence = res$convergence)\n",
            "}\n",
        )
        .to_string(),
    );
    files.insert(
        "R/kernels.xr".to_string(),
        concat!(
            "#' Weighted ecological energy reduction (@native Kahan-SIMD8)\n",
            "#' @param x Input state vector\n",
            "#' @param w Weight vector of identical length\n",
            "#' @return Scalar weighted sum\n",
            "#' @export\n",
            "@native\n",
            "weighted_energy <- function(x: Numeric!finite, w: Numeric!finite): Numeric {\n",
            "  # @requires length(w) == length(x)\n",
            "  acc <- 0.0\n",
            "  for (i in seq_along(x)) {\n",
            "    acc <- acc + x[i] * w[i]\n",
            "  }\n",
            "  acc\n",
            "}\n",
        )
        .to_string(),
    );
    files
}

#[derive(Debug, Clone, Default)]
pub struct DescriptionMeta {
    pub package_name: String,
    pub imported_packages: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NamespaceMeta {
    pub exports: Vec<String>,
    pub imports: Vec<String>,
    pub import_from: Vec<(String, String)>,
}

#[must_use]
pub fn parse_description_meta(raw: &str) -> DescriptionMeta {
    let mut meta = DescriptionMeta {
        package_name: "pkg".to_string(),
        imported_packages: Vec::new(),
    };
    let mut current_field: Option<String> = None;
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    for line in raw.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(ref f) = current_field
                && let Some(val) = fields.get_mut(f)
            {
                val.push(' ');
                val.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            fields.insert(key.clone(), v.trim().to_string());
            current_field = Some(key);
        }
    }
    if let Some(pkg) = fields.get("Package") {
        let trimmed = pkg.trim();
        if !trimmed.is_empty() {
            meta.package_name = trimmed.to_string();
        }
    }
    for key in ["Imports", "Depends"] {
        if let Some(val) = fields.get(key) {
            for item in val.split(',') {
                let pkg = item.split('(').next().unwrap_or("").trim().to_string();
                if !pkg.is_empty() && pkg != "R" && !meta.imported_packages.contains(&pkg) {
                    meta.imported_packages.push(pkg);
                }
            }
        }
    }
    meta
}

#[must_use]
pub fn parse_namespace_meta(raw: &str) -> NamespaceMeta {
    let mut meta = NamespaceMeta::default();
    for line in raw.lines() {
        let tr = line.trim();
        if tr.is_empty() || tr.starts_with('#') {
            continue;
        }
        if let Some(inner) = tr.strip_prefix("export(").and_then(|s| s.strip_suffix(')')) {
            for sym in inner.split(',') {
                let s = sym.trim().trim_matches('"').trim_matches('\'');
                if !s.is_empty() && !meta.exports.contains(&s.to_string()) {
                    meta.exports.push(s.to_string());
                }
            }
        } else if let Some(inner) = tr.strip_prefix("import(").and_then(|s| s.strip_suffix(')')) {
            for pkg in inner.split(',') {
                let p = pkg.trim().trim_matches('"').trim_matches('\'');
                if !p.is_empty() && !meta.imports.contains(&p.to_string()) {
                    meta.imports.push(p.to_string());
                }
            }
        } else if let Some(inner) = tr
            .strip_prefix("importFrom(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let mut parts = inner.split(',');
            let pkg = parts
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !pkg.is_empty() {
                for sym in parts {
                    let s = sym.trim().trim_matches('"').trim_matches('\'');
                    if !s.is_empty() {
                        meta.import_from.push((pkg.to_string(), s.to_string()));
                    }
                }
            }
        }
    }
    meta
}

#[derive(Debug, Clone)]
pub struct MemfsCheckOutcome {
    pub files_checked: usize,
    pub fixes_applied: usize,
    pub modified_files: Vec<String>,
    pub diagnostics: Vec<DiagnosticIr>,
    pub bindings: Vec<(String, XrType)>,
}

fn collect_r_source_keys(files: &BTreeMap<String, String>) -> Vec<String> {
    files
        .keys()
        .filter(|p| {
            p.starts_with("R/")
                && !p[2..].contains('/')
                && (p.ends_with(".xr") || p.ends_with(".R") || p.ends_with(".r"))
                && !p.ends_with(".d.xr")
        })
        .cloned()
        .collect()
}

fn check_file_parse_and_lower(
    file: &str,
    source: &str,
) -> (Vec<DiagnosticIr>, HirProgram, xr_syntax::RSyntaxNode) {
    let parsed = parse(source, RParserOptions::default());
    let root = parsed.syntax();
    let parse_errors = collect_parse_errors(&parsed);
    let index = SourceLineIndex::new(source);
    let mut diags = Vec::new();
    for err in parse_errors {
        let span = index.span_for_range(file, err.range);
        let (code, message) = split_xr_error_prefix(&err.message);
        let fixes = xr0005_parse_fixes(code, &message, &span);
        diags.push(DiagnosticIr::with_fixes(
            code,
            Severity::Error,
            CompilerPhase::Parse,
            1,
            message,
            span,
            Vec::new(),
            DiagnosticFacts {
                fact_type: FactType::SyntaxGuardViolation,
                symbol_kind: SymbolKind::Unknown,
                resolution_mode: ResolutionMode::Lexical,
                certainty: Certainty::ProvenClosedProfile,
                expected: None,
                found: None,
                column: None,
                symbol: None,
                detail: Some("air_r_parser syntax error".to_string()),
            },
            fixes,
        ));
    }
    let prog = lower_program(&root);
    (diags, prog, root)
}

#[must_use]
pub fn build_memfs_package_seed(files: &BTreeMap<String, String>) -> PackageSeedEnv {
    let desc = files
        .get("DESCRIPTION")
        .map(|s| parse_description_meta(s))
        .unwrap_or_default();
    let ns = files
        .get("NAMESPACE")
        .map(|s| parse_namespace_meta(s))
        .unwrap_or_default();

    let mut seed = PackageSeedEnv {
        imported_packages: desc.imported_packages,
        imported_symbols: ns.import_from,
        ..PackageSeedEnv::default()
    };
    for pkg in ns.imports {
        if !seed.imported_packages.contains(&pkg) {
            seed.imported_packages.push(pkg);
        }
    }

    for path in collect_r_source_keys(files) {
        let Some(src) = files.get(&path) else {
            continue;
        };
        let (_, prog, _) = check_file_parse_and_lower(&path, src);
        let checked = check_program_with_package_env(&path, src, 1, &prog, &seed);
        for (name, ty) in checked.aliases {
            if !seed.aliases.iter().any(|(n, _)| n == &name) {
                seed.aliases.push((name, ty));
            }
        }
        for (name, ty) in checked.bindings {
            if let Some((_, existing)) = seed.bindings.iter_mut().find(|(n, _)| n == &name) {
                *existing = ty;
            } else {
                seed.bindings.push((name, ty));
            }
        }
    }
    seed
}

fn check_single_target_pass(
    files: &BTreeMap<String, String>,
    targets: &[String],
    full_seed: &PackageSeedEnv,
    check_exports: bool,
) -> MemfsCheckOutcome {
    let mut diagnostics = Vec::new();
    let mut all_bindings = Vec::new();
    let mut defined_symbols = BTreeSet::new();

    for path in targets {
        let Some(src) = files.get(path) else {
            continue;
        };
        let (mut parse_diags, prog, root) = check_file_parse_and_lower(path, src);
        let checked = check_program_with_package_env(path, src, 1, &prog, full_seed);
        for (n, _) in &checked.bindings {
            defined_symbols.insert(n.clone());
        }
        all_bindings.extend(checked.bindings);

        if parse_diags.is_empty() {
            let bound_names: Vec<String> =
                full_seed.bindings.iter().map(|(n, _)| n.clone()).collect();
            diagnostics.extend(checked.diagnostics);
            diagnostics.extend(lint_syntax_tree(&root, path, src, 1, &bound_names));
        } else {
            diagnostics.append(&mut parse_diags);
        }
    }

    if check_exports && let Some(ns_raw) = files.get("NAMESPACE") {
        let ns = parse_namespace_meta(ns_raw);
        let ns_index = SourceLineIndex::new(ns_raw);
        for exp in ns.exports {
            if !defined_symbols.contains(&exp) && !full_seed.bindings.iter().any(|(n, _)| n == &exp)
            {
                let start = ns_raw.find(&exp).unwrap_or(0) as u32;
                let end = start + exp.len() as u32;
                let span = ns_index.span_for_range(
                    "NAMESPACE",
                    xr_syntax::TextRange::new(start.into(), end.into()),
                );
                diagnostics.push(DiagnosticIr::with_fixes(
                    "XR0502",
                    Severity::Error,
                    CompilerPhase::Pkg,
                    1,
                    format!("NAMESPACE exports '{exp}' which has no top-level definition in R/"),
                    span,
                    Vec::new(),
                    DiagnosticFacts {
                        fact_type: FactType::PackageContractViolation,
                        symbol_kind: SymbolKind::Unknown,
                        resolution_mode: ResolutionMode::NamespaceExport,
                        certainty: Certainty::ProvenClosedProfile,
                        expected: Some("top-level definition in R/".to_string()),
                        found: None,
                        column: None,
                        symbol: Some(exp),
                        detail: None,
                    },
                    Vec::new(),
                ));
            }
        }
    }

    MemfsCheckOutcome {
        files_checked: targets.len(),
        fixes_applied: 0,
        modified_files: Vec::new(),
        diagnostics,
        bindings: all_bindings,
    }
}

/// Checks a single virtual file or the entire virtual package, optionally applying machine-applicable fixes.
#[must_use]
pub fn check_memfs_target(
    files: &mut BTreeMap<String, String>,
    target: Option<&str>,
    fix: bool,
) -> MemfsCheckOutcome {
    let check_exports = target.is_none() || target == Some(".");
    let targets: Vec<String> = match target {
        Some(t) if t != "." => vec![t.trim_start_matches('/').to_string()],
        _ => collect_r_source_keys(files),
    };

    let mut total_fixes = 0usize;
    let mut modified_set = BTreeSet::new();

    if fix {
        for _ in 0..32 {
            let full_seed = build_memfs_package_seed(files);
            let pass = check_single_target_pass(files, &targets, &full_seed, false);
            let mut applied_round = false;
            for d in &pass.diagnostics {
                if d.facts.certainty != Certainty::ProvenClosedProfile {
                    continue;
                }
                let file_key = d.primary_span.file.clone();
                let Some(src) = files.get(&file_key).cloned() else {
                    continue;
                };
                if let Some(cand) = d
                    .fixes
                    .iter()
                    .find(|f| f.applicability == FixApplicability::MachineApplicable)
                    && let Ok(patched) = validate_and_apply_fix(&src, cand, d.facts.certainty)
                    && patched != src
                {
                    let formatted = format_xr_source(&patched).unwrap_or(patched);
                    files.insert(file_key.clone(), formatted);
                    modified_set.insert(file_key);
                    total_fixes += 1;
                    applied_round = true;
                    break;
                }
            }
            if !applied_round {
                break;
            }
        }
    }

    let full_seed = build_memfs_package_seed(files);
    let mut outcome = check_single_target_pass(files, &targets, &full_seed, check_exports);
    outcome.fixes_applied = total_fixes;
    outcome.modified_files = modified_set.into_iter().collect();
    outcome
}

/// Renders `<pkg>.d.xr` stub definitions for exported package symbols.
#[must_use]
pub fn render_memfs_package_stubs(files: &BTreeMap<String, String>) -> (String, String) {
    let desc = files
        .get("DESCRIPTION")
        .map(|s| parse_description_meta(s))
        .unwrap_or_default();
    let ns = files
        .get("NAMESPACE")
        .map(|s| parse_namespace_meta(s))
        .unwrap_or_default();
    let seed = build_memfs_package_seed(files);
    let exports: BTreeSet<String> = ns.exports.into_iter().collect();
    let mut lines = vec![format!("# Package stubs for {}", desc.package_name)];
    for (name, ty) in &seed.bindings {
        if exports.is_empty() || exports.contains(name) {
            lines.push(format!("{name} <: {}", ty.stub_type_syntax()));
        }
    }
    (desc.package_name, lines.join("\n") + "\n")
}

/// Transpiles the virtual package to a Pure-R target directory inside `memfs`.
pub fn build_pure_r_in_memory(
    files: &BTreeMap<String, String>,
    out_prefix: &str,
) -> Result<(BTreeMap<String, String>, usize), String> {
    let prefix = out_prefix.trim_matches('/');
    let join_out = |rel: &str| -> String {
        if prefix.is_empty() {
            rel.to_string()
        } else {
            format!("{prefix}/{rel}")
        }
    };
    let mut out = BTreeMap::new();
    let mut transpiled = 0usize;
    for (path, content) in files {
        let p = path.trim_start_matches('/');
        if p.starts_with("dist/")
            || p.starts_with("dist_r/")
            || p.starts_with(".xr/")
            || (!prefix.is_empty() && p.starts_with(&format!("{prefix}/")))
        {
            continue;
        }
        if p.ends_with(".xr") && !p.ends_with(".d.xr") {
            let pure = transpile_xr_to_pure_r(content).map_err(|e| format!("{p}: {e}"))?;
            let r_rel = format!("{}.R", p.strip_suffix(".xr").unwrap_or(p));
            out.insert(join_out(&r_rel), pure);
            transpiled += 1;
        } else if p == "NAMESPACE" {
            let cleaned: String = content
                .lines()
                .filter(|l| !l.trim().starts_with("useDynLib("))
                .map(|l| format!("{l}\n"))
                .collect();
            out.insert(join_out(p), cleaned);
        } else {
            out.insert(join_out(p), content.clone());
        }
    }
    Ok((out, transpiled))
}

/// Generates CRAN-compliant `man/*.Rd` files in memory from Roxygen comments + `.xr` contracts.
#[must_use]
pub fn generate_memfs_rd(
    files: &BTreeMap<String, String>,
    out_prefix: &str,
) -> Vec<(String, String)> {
    let prefix = out_prefix.trim_matches('/');
    let mut out = Vec::new();
    for path in collect_r_source_keys(files) {
        let Some(src) = files.get(&path) else {
            continue;
        };
        let parsed = parse(src, RParserOptions::default());
        if parsed.has_errors() {
            continue;
        }
        let prog: HirProgram = lower_program(&parsed.syntax());
        let native_ids: BTreeSet<u32> = prog.native_fns.iter().map(|(id, _)| id.0).collect();

        for stmt in &prog.stmts {
            let HirStmt::Expr(eid) = *stmt else {
                continue;
            };
            let HirExprKind::Assign { target, value, .. } = &prog.expr(eid).kind else {
                continue;
            };
            if target.starts_with('.') {
                continue;
            }
            let HirExprKind::Function {
                params, ret_type, ..
            } = &prog.expr(*value).kind
            else {
                continue;
            };
            let stmt_start = usize::from(prog.expr(eid).range.start());
            let (title, description, param_descs, ret_desc, no_rd) =
                parse_simple_roxygen(src, stmt_start);
            if no_rd {
                continue;
            }
            let fc = prog.contracts_of(*value).cloned().unwrap_or_default();
            let mut r_params = Vec::new();
            let mut rd_args = Vec::new();
            for p in params {
                let ty_str = p.ty.as_ref().map(|ty| {
                    let r = match ty {
                        xr_hir::HirTypeExpr::Named { range, .. }
                        | xr_hir::HirTypeExpr::Finite { range, .. }
                        | xr_hir::HirTypeExpr::NoNa { range, .. }
                        | xr_hir::HirTypeExpr::Nullable { range, .. }
                        | xr_hir::HirTypeExpr::DataFrame { range, .. }
                        | xr_hir::HirTypeExpr::Record { range, .. }
                        | xr_hir::HirTypeExpr::Formula { range, .. }
                        | xr_hir::HirTypeExpr::Scoped { range, .. }
                        | xr_hir::HirTypeExpr::Null(range) => *range,
                    };
                    src.get(usize::from(r.start())..usize::from(r.end()))
                        .unwrap_or("")
                        .trim()
                        .to_string()
                });
                let def_val = p.default.and_then(|d| {
                    let r = prog.expr(d).range;
                    src.get(usize::from(r.start())..usize::from(r.end()))
                        .map(|s| s.trim().to_string())
                });
                if let Some(ref dv) = def_val {
                    r_params.push(format!("{} = {dv}", p.name));
                } else {
                    r_params.push(p.name.clone());
                }
                let ty_tag = ty_str
                    .map(|t| format!("[\\code{{{t}}}] "))
                    .unwrap_or_default();
                let desc = param_descs
                    .get(&p.name)
                    .cloned()
                    .unwrap_or_else(|| format!("Argument \\code{{{}}}.", p.name));
                rd_args.push(format!(
                    "\\item{{{}}}{{{ty_tag}{}}}",
                    p.name,
                    desc.replace('%', "\\%")
                ));
            }
            let ret_str = ret_type.as_ref().map(|rt| {
                let r = match rt {
                    xr_hir::HirTypeExpr::Named { range, .. }
                    | xr_hir::HirTypeExpr::Finite { range, .. }
                    | xr_hir::HirTypeExpr::NoNa { range, .. }
                    | xr_hir::HirTypeExpr::Nullable { range, .. }
                    | xr_hir::HirTypeExpr::DataFrame { range, .. }
                    | xr_hir::HirTypeExpr::Record { range, .. }
                    | xr_hir::HirTypeExpr::Formula { range, .. }
                    | xr_hir::HirTypeExpr::Scoped { range, .. }
                    | xr_hir::HirTypeExpr::Null(range) => *range,
                };
                src.get(usize::from(r.start())..usize::from(r.end()))
                    .unwrap_or("")
                    .trim()
                    .to_string()
            });

            let mut rd = String::new();
            rd.push_str("% Generated by xr doc rd (wasm32 memfs)\n");
            rd.push_str(&format!("\\name{{{target}}}\n\\alias{{{target}}}\n"));
            let effective_title = if title.is_empty() {
                format!("Function `{target}`")
            } else {
                title
            };
            let effective_desc = if description.is_empty() {
                effective_title.clone()
            } else {
                description
            };
            rd.push_str(&format!(
                "\\title{{{}}}\n\\usage{{\n{target}({})\n}}\n",
                effective_title.replace('%', "\\%"),
                r_params.join(", ")
            ));
            if !rd_args.is_empty() {
                rd.push_str(&format!("\\arguments{{\n{}\n}}\n", rd_args.join("\n")));
            }
            if !ret_desc.is_empty() || ret_str.is_some() {
                let ret_ty = ret_str
                    .map(|r| format!("[\\code{{{r}}}] "))
                    .unwrap_or_default();
                let body = if ret_desc.is_empty() {
                    "Computed result.".to_string()
                } else {
                    ret_desc.replace('%', "\\%")
                };
                rd.push_str(&format!("\\value{{\n{ret_ty}{body}\n}}\n"));
            }
            rd.push_str(&format!(
                "\\description{{\n{}\n}}\n",
                effective_desc.replace('%', "\\%")
            ));
            if !fc.raw_requires_clauses.is_empty() || native_ids.contains(&value.0) {
                rd.push_str("\\details{\n");
                if !fc.raw_requires_clauses.is_empty() {
                    rd.push_str("Preconditions (\\code{# @requires}):\n\\itemize{\n");
                    for req in &fc.raw_requires_clauses {
                        rd.push_str(&format!("\\item \\code{{{}}}\n", req.replace('%', "\\%")));
                    }
                    rd.push_str("}\n");
                }
                if native_ids.contains(&value.0) {
                    let cert = certify_native_kernel(&prog, *value);
                    let (tier, _) = classify_kernel_guard_tier(&cert);
                    rd.push_str(&format!(
                        "Compiled with \\code{{# @native}}: fp_mode=\\code{{{}}}, guard_tier=\\code{{{}}}.\n",
                        fp_mode_label(cert.fp_mode),
                        tier
                    ));
                }
                rd.push_str("}\n");
            }
            let rel = if prefix.is_empty() {
                format!("{target}.Rd")
            } else {
                format!("{prefix}/{target}.Rd")
            };
            out.push((rel, rd));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

type ParsedRoxygen = (String, String, BTreeMap<String, String>, String, bool);

fn parse_simple_roxygen(src: &str, stmt_start: usize) -> ParsedRoxygen {
    let prefix = &src[..stmt_start.min(src.len())];
    let mut lines = Vec::new();
    for line in prefix.lines().rev() {
        let tr = line.trim();
        if tr.is_empty() {
            if lines.is_empty() {
                continue;
            }
            break;
        }
        if let Some(rest) = tr.strip_prefix("#'") {
            lines.push(rest.trim());
        } else if tr.starts_with('#') {
            continue;
        } else {
            break;
        }
    }
    lines.reverse();

    let mut title = String::new();
    let mut desc = String::new();
    let mut params = BTreeMap::new();
    let mut ret_desc = String::new();
    let mut no_rd = false;
    for l in lines {
        if let Some(rest) = l.strip_prefix("@param") {
            let mut parts = rest.trim().splitn(2, char::is_whitespace);
            let p = parts.next().unwrap_or("").trim();
            let d = parts.next().unwrap_or("").trim();
            if !p.is_empty() {
                params.insert(p.to_string(), d.to_string());
            }
        } else if let Some(rest) = l
            .strip_prefix("@return")
            .or_else(|| l.strip_prefix("@returns"))
        {
            ret_desc = rest.trim().to_string();
        } else if let Some(rest) = l.strip_prefix("@title") {
            title = rest.trim().to_string();
        } else if let Some(rest) = l.strip_prefix("@description") {
            desc = rest.trim().to_string();
        } else if l.starts_with("@noRd") {
            no_rd = true;
        } else if !l.starts_with('@') && !l.is_empty() {
            if title.is_empty() {
                title = l.to_string();
            } else if desc.is_empty() {
                desc = l.to_string();
            }
        }
    }
    (title, desc, params, ret_desc, no_rd)
}

pub struct ExprTypeReport {
    pub display_type: String,
    pub stub_syntax: String,
    pub pure_r: String,
    pub diagnostics: Vec<DiagnosticIr>,
    pub checked_source: String,
}

/// Infers the static `xr` type + Pure-R lowering of an expression against the virtual package environment.
#[must_use]
pub fn infer_memfs_expr(files: &BTreeMap<String, String>, expr_src: &str) -> ExprTypeReport {
    let seed = build_memfs_package_seed(files);
    let trimmed = expr_src.trim();
    let wrapped = format!(".__xr_expr__ <- (\n{trimmed}\n)");
    let (mut diags, prog, _) = check_file_parse_and_lower("<repl>", &wrapped);
    let mut display_type = "Dynamic".to_string();
    let mut stub_syntax = "Dynamic".to_string();
    let checked_source = if diags.is_empty() {
        let checked = check_program_with_package_env("<repl>", &wrapped, 1, &prog, &seed);
        diags.extend(checked.diagnostics);
        if let Some((_, ty)) = checked.bindings.iter().find(|(n, _)| n == ".__xr_expr__") {
            display_type = ty.detailed_schema_name();
            stub_syntax = ty.stub_type_syntax();
        }
        wrapped
    } else {
        // Fallback: allow top-level assignments or statements directly
        let (p_diags, raw_prog, _) = check_file_parse_and_lower("<repl>", trimmed);
        if p_diags.is_empty() {
            diags.clear();
            let checked = check_program_with_package_env("<repl>", trimmed, 1, &raw_prog, &seed);
            diags.extend(checked.diagnostics);
            if let Some((_, ty)) = checked.bindings.last() {
                display_type = ty.detailed_schema_name();
                stub_syntax = ty.stub_type_syntax();
            }
        }
        trimmed.to_string()
    };
    let pure_r = transpile_xr_to_pure_r(trimmed)
        .unwrap_or_else(|_| trimmed.to_string())
        .trim()
        .to_string();
    ExprTypeReport {
        display_type,
        stub_syntax,
        pure_r,
        diagnostics: diags,
        checked_source,
    }
}
