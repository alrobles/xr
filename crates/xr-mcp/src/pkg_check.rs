//! Multi-file package static check (`xr check <pkg_dir>`) validating cross-file
//! `xr-types`, `DESCRIPTION`, `NAMESPACE` exports/imports, and `.xr/library/` (`M5`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use xr_diagnostic::{
    Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType, ResolutionMode, Severity,
    SourceLineIndex, SymbolKind,
};
use xr_hir::{ExprId, HirCallArg, HirExprKind, HirProgram, HirStmt, lower_program};
use xr_pkg::{
    BASE_R_PACKAGES, DescriptionFile, NamespaceFile, XrLockfile, XrProjectManifest,
    discover_library_exports, resolve_r_source_files,
};
use xr_syntax::{RParserOptions, TextRange, TextSize, collect_parse_errors, parse};
use xr_types::{PackageSeedEnv, XrType, check_program_with_package_env, lint_syntax_tree};

use crate::{CheckTimings, split_xr_error_prefix};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageCheckReport {
    pub package_root: String,
    pub package_name: Option<String>,
    pub checked_files: Vec<String>,
    pub exported_symbols: Vec<String>,
    pub materialized_packages: Vec<String>,
    pub native_kernels: Vec<crate::telemetry::NativeKernelTelemetry>,
    pub elided_call_sites: Vec<crate::telemetry::ElidedCallTelemetry>,
    pub diagnostics: Vec<DiagnosticIr>,
    pub timings: CheckTimings,
}

struct ParsedRFile {
    rel_path: String,
    source: String,
    prog: HirProgram,
    syntax: xr_syntax::RSyntaxNode,
}

pub fn check_package_dir(pkg_dir: &Path) -> anyhow::Result<PackageCheckReport> {
    let t_total = Instant::now();
    let mut diagnostics = Vec::new();

    let desc = load_and_check_description(pkg_dir, &mut diagnostics)?;
    check_xr_toml_and_lock(pkg_dir, desc.as_ref(), &mut diagnostics);

    let lib_dir = pkg_dir.join(".xr").join("library");
    let lib_exports = discover_library_exports(&lib_dir);
    let extra_package_stubs = crate::lib_stubs::load_materialized_library_stubs(&lib_dir);
    let materialized_packages: Vec<String> = lib_exports.keys().cloned().collect();
    let extra_package_exports: Vec<(String, Vec<String>)> = lib_exports
        .iter()
        .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
        .collect();

    let ns_path = pkg_dir.join("NAMESPACE");
    let ns_raw = fs::read_to_string(&ns_path).unwrap_or_default();
    let ns = if ns_path.is_file() {
        Some(NamespaceFile::parse(&ns_raw)?)
    } else {
        None
    };

    let (r_files, missing_collate) = resolve_r_source_files(pkg_dir, desc.as_ref())?;
    if !missing_collate.is_empty() || desc.as_ref().is_some_and(|d| !d.collate.is_empty()) {
        let desc_str = fs::read_to_string(pkg_dir.join("DESCRIPTION")).unwrap_or_default();
        let desc_idx = SourceLineIndex::new(&desc_str);
        for mf in missing_collate {
            diagnostics.push(pkg_diag(
                "XR0501",
                Severity::Error,
                "DESCRIPTION",
                &desc_idx,
                1,
                Some(mf.clone()),
                format!("Collate entry '{mf}' does not exist in R/"),
            ));
        }
        if desc.as_ref().is_some_and(|d| !d.collate.is_empty()) {
            let r_dir = pkg_dir.join("R");
            if let Ok(entries) = fs::read_dir(&r_dir) {
                let included: BTreeSet<PathBuf> = r_files.iter().cloned().collect();
                for entry in entries.filter_map(Result::ok) {
                    let p = entry.path();
                    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
                    if p.is_file()
                        && matches!(ext, "xr" | "R" | "r")
                        && !included.contains(&p)
                        && !included.contains(&p.with_extension("xr"))
                    {
                        let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                        diagnostics.push(pkg_diag(
                            "XR0501",
                            Severity::Error,
                            "DESCRIPTION",
                            &desc_idx,
                            1,
                            Some(fname.to_string()),
                            format!("File 'R/{fname}' is omitted from DESCRIPTION Collate"),
                        ));
                    }
                }
            }
        }
    }

    let t_parse = Instant::now();
    let mut parsed_files = Vec::new();
    for path in &r_files {
        let rel = path
            .strip_prefix(pkg_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(path)?;
        let parsed = parse(&source, RParserOptions::default());
        let syntax = parsed.syntax();
        let idx = SourceLineIndex::new(&source);
        for err in collect_parse_errors(&parsed) {
            let (code, msg) = split_xr_error_prefix(&err.message);
            diagnostics.push(DiagnosticIr::with_fixes(
                code,
                Severity::Error,
                CompilerPhase::Parse,
                1,
                msg,
                idx.span_for_range(&rel, err.range),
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
                Vec::new(),
            ));
        }
        parsed_files.push((rel, source, syntax));
    }
    let parse_us = t_parse.elapsed().as_micros();

    let t_hir = Instant::now();
    let files: Vec<ParsedRFile> = parsed_files
        .into_iter()
        .map(|(rel_path, source, syntax)| ParsedRFile {
            rel_path,
            source,
            prog: lower_program(&syntax),
            syntax,
        })
        .collect();
    let hir_us = t_hir.elapsed().as_micros();

    let t_tc = Instant::now();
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

    let c_abi = crate::ffi_c_abi::scan_package_c_abi(pkg_dir);
    let native_and_data =
        crate::ffi_c_abi::seed_native_and_data_symbols(pkg_dir, &c_abi, ns.as_ref());

    let seed_p1 = PackageSeedEnv {
        aliases: Vec::new(),
        bindings: native_and_data.clone(),
        imported_packages: imported_packages.clone(),
        imported_symbols: imported_symbols.clone(),
        extra_package_exports: extra_package_exports.clone(),
        extra_package_stubs: extra_package_stubs.clone(),
    };

    let mut all_aliases: Vec<(String, XrType)> = Vec::new();
    let mut all_bindings: Vec<(String, XrType)> = native_and_data;
    let mut def_origins: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for f in &files {
        let p1 = check_program_with_package_env(&f.rel_path, &f.source, 1, &f.prog, &seed_p1);
        for (name, ty) in p1.aliases {
            merge_kv(&mut all_aliases, name, ty);
        }
        for (name, ty) in p1.bindings {
            def_origins
                .entry(name.clone())
                .or_default()
                .push(f.rel_path.clone());
            merge_kv(&mut all_bindings, name, ty);
        }
        for gv in p1.global_variables {
            merge_kv(&mut all_bindings, gv, XrType::Dynamic);
        }
    }

    for (sym, origins) in &def_origins {
        if origins.len() > 1 {
            let last_file = origins.last().map(String::as_str).unwrap_or("R/");
            if let Some(rf) = files.iter().find(|f| f.rel_path == last_file) {
                let idx = SourceLineIndex::new(&rf.source);
                diagnostics.push(pkg_diag(
                    "XR0504",
                    Severity::Warning,
                    &rf.rel_path,
                    &idx,
                    1,
                    Some(sym.clone()),
                    format!(
                        "Symbol '{sym}' is defined at top level in multiple R/ files ({})",
                        origins.join(", ")
                    ),
                ));
            }
        }
    }

    let seed_p2 = PackageSeedEnv {
        aliases: all_aliases,
        bindings: all_bindings,
        imported_packages,
        imported_symbols,
        extra_package_exports,
        extra_package_stubs,
    };
    let bound_names: Vec<String> = seed_p2.bindings.iter().map(|(n, _)| n.clone()).collect();

    let mut native_kernels = Vec::new();
    let mut elided_call_sites = Vec::new();
    for f in &files {
        let tel =
            crate::telemetry::collect_contract_telemetry_from_prog(&f.rel_path, &f.source, &f.prog);
        native_kernels.extend(tel.native_kernels);
        elided_call_sites.extend(tel.elided_call_sites);
        let p2 = check_program_with_package_env(&f.rel_path, &f.source, 1, &f.prog, &seed_p2);
        diagnostics.extend(p2.diagnostics);
        diagnostics.extend(lint_syntax_tree(
            &f.syntax,
            &f.rel_path,
            &f.source,
            1,
            &bound_names,
        ));
        check_r_file_pkg_refs(f, desc.as_ref(), &lib_exports, &mut diagnostics);
        crate::ffi_c_abi::check_ffi_calls_in_program(
            &f.rel_path,
            &f.source,
            &f.prog,
            desc.as_ref(),
            ns.as_ref(),
            &c_abi,
            &mut diagnostics,
        );
    }

    if let Some(ref nsf) = ns
        && c_abi.has_registration_table
    {
        let ns_idx = SourceLineIndex::new(&ns_raw);
        for udl in &nsf.use_dyn_libs {
            for sym in &udl.symbols {
                if !c_abi.entries.contains_key(sym) {
                    diagnostics.push(pkg_diag(
                        "XR0505",
                        Severity::Error,
                        "NAMESPACE",
                        &ns_idx,
                        udl.line,
                        Some(sym.clone()),
                        format!("NAMESPACE useDynLib() lists '{sym}' which is not in src/ R_CallMethodDef[]"),
                    ));
                }
            }
        }
    }

    let exported_symbols = if let Some(ref nsf) = ns {
        check_namespace_contracts(nsf, &ns_raw, desc.as_ref(), &def_origins, &mut diagnostics);
        let mut syms = nsf.exported_names();
        for pat in &nsf.export_patterns {
            for def_name in def_origins.keys() {
                if matches_export_pattern(&pat.name, def_name) {
                    syms.insert(def_name.clone());
                }
            }
        }
        syms.into_iter().collect()
    } else {
        Vec::new()
    };

    let typecheck_us = t_tc.elapsed().as_micros();
    let total_us = t_total.elapsed().as_micros();

    Ok(PackageCheckReport {
        package_root: pkg_dir.to_string_lossy().to_string(),
        package_name: desc.and_then(|d| d.package),
        checked_files: files.into_iter().map(|f| f.rel_path).collect(),
        exported_symbols,
        materialized_packages,
        native_kernels,
        elided_call_sites,
        diagnostics,
        timings: CheckTimings {
            parse_us,
            hir_us,
            typecheck_us,
            total_us,
        },
    })
}

fn load_and_check_description(
    pkg_dir: &Path,
    diagnostics: &mut Vec<DiagnosticIr>,
) -> anyhow::Result<Option<DescriptionFile>> {
    let desc_path = pkg_dir.join("DESCRIPTION");
    if !desc_path.is_file() {
        let idx = SourceLineIndex::new("");
        diagnostics.push(pkg_diag(
            "XR0501",
            Severity::Error,
            "DESCRIPTION",
            &idx,
            1,
            None,
            "Missing DESCRIPTION file in package directory".to_string(),
        ));
        return Ok(None);
    }
    let raw = fs::read_to_string(&desc_path)?;
    let idx = SourceLineIndex::new(&raw);
    let desc = DescriptionFile::parse(&raw)?;
    for field in desc.missing_required_fields() {
        diagnostics.push(pkg_diag(
            "XR0501",
            Severity::Error,
            "DESCRIPTION",
            &idx,
            1,
            Some(field.to_string()),
            format!("DESCRIPTION is missing required CRAN field '{field}'"),
        ));
    }
    Ok(Some(desc))
}

fn check_xr_toml_and_lock(
    pkg_dir: &Path,
    desc: Option<&DescriptionFile>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    let toml_path = pkg_dir.join("xr.toml");
    if toml_path.is_file()
        && let Ok(raw) = fs::read_to_string(&toml_path)
    {
        let idx = SourceLineIndex::new(&raw);
        match XrProjectManifest::from_toml_str(&raw) {
            Ok(m) => {
                if let Some(d) = desc {
                    if d.package.as_deref().is_some_and(|p| p != m.project.name) {
                        diagnostics.push(pkg_diag(
                            "XR0501",
                            Severity::Error,
                            "xr.toml",
                            &idx,
                            1,
                            Some(m.project.name.clone()),
                            format!(
                                "xr.toml project.name '{}' does not match DESCRIPTION Package '{:?}'",
                                m.project.name, d.package
                            ),
                        ));
                    }
                    if d.version.as_deref().is_some_and(|v| v != m.project.version) {
                        diagnostics.push(pkg_diag(
                            "XR0501",
                            Severity::Error,
                            "xr.toml",
                            &idx,
                            1,
                            Some(m.project.version.clone()),
                            format!(
                                "xr.toml project.version '{}' does not match DESCRIPTION Version '{:?}'",
                                m.project.version, d.version
                            ),
                        ));
                    }
                }
            }
            Err(err) => {
                diagnostics.push(pkg_diag(
                    "XR0501",
                    Severity::Error,
                    "xr.toml",
                    &idx,
                    1,
                    None,
                    format!("Invalid xr.toml: {err}"),
                ));
            }
        }
    }

    let lock_path = pkg_dir.join("xr.lock");
    if lock_path.is_file()
        && let Ok(raw) = fs::read_to_string(&lock_path)
    {
        let idx = SourceLineIndex::new(&raw);
        if let Err(err) = XrLockfile::from_toml_str(&raw).and_then(|l| l.validate()) {
            diagnostics.push(pkg_diag(
                "XR0504",
                Severity::Error,
                "xr.lock",
                &idx,
                1,
                None,
                format!("Invalid xr.lock: {err}"),
            ));
        }
    }
}

fn check_r_file_pkg_refs(
    f: &ParsedRFile,
    desc: Option<&DescriptionFile>,
    lib_exports: &BTreeMap<String, BTreeSet<String>>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    let idx = SourceLineIndex::new(&f.source);
    let self_pkg = desc.and_then(|d| d.package.as_deref());
    let mut refs: Vec<(String, Option<String>, TextRange, bool)> = Vec::new();
    for stmt in &f.prog.stmts {
        if let HirStmt::Expr(eid) = stmt {
            collect_pkg_refs(&f.prog, *eid, &f.source, &mut refs);
        }
    }
    for (pkg, sym_opt, range, _is_runtime_attach) in refs {
        if self_pkg == Some(pkg.as_str()) || BASE_R_PACKAGES.contains(&pkg.as_str()) {
            continue;
        }
        let declared = desc.is_some_and(|d| d.has_any_dep(&pkg));
        if !declared {
            diagnostics.push(DiagnosticIr::with_fixes(
                "XR0503",
                Severity::Error,
                CompilerPhase::Pkg,
                1,
                format!(
                    "Package '{pkg}' used in {} is not declared in DESCRIPTION",
                    f.rel_path
                ),
                idx.span_for_range(&f.rel_path, range),
                Vec::new(),
                pkg_facts(Some(pkg.clone())),
                Vec::new(),
            ));
        }
        if let Some(sym) = sym_opt
            && let Some(exports) = lib_exports.get(&pkg)
            && !exports.contains(&sym)
        {
            diagnostics.push(DiagnosticIr::with_fixes(
                "XR0301",
                Severity::Error,
                CompilerPhase::Pkg,
                1,
                format!("Symbol '{pkg}::{sym}' is not exported in .xr/library/{pkg}/NAMESPACE"),
                idx.span_for_range(&f.rel_path, range),
                Vec::new(),
                DiagnosticFacts {
                    fact_type: FactType::SearchPathFallback,
                    symbol_kind: SymbolKind::Unknown,
                    resolution_mode: ResolutionMode::NamespaceExport,
                    certainty: Certainty::ProvenClosedProfile,
                    expected: None,
                    found: None,
                    column: None,
                    symbol: Some(format!("{pkg}::{sym}")),
                    detail: Some("absent from materialized NAMESPACE".to_string()),
                },
                Vec::new(),
            ));
        }
    }
}

fn check_namespace_contracts(
    ns: &NamespaceFile,
    ns_raw: &str,
    desc: Option<&DescriptionFile>,
    def_origins: &BTreeMap<String, Vec<String>>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    let idx = SourceLineIndex::new(ns_raw);
    for imp in &ns.imports {
        check_ns_dep(&imp.name, imp.line, desc, &idx, diagnostics);
    }
    for imp in &ns.import_froms {
        check_ns_dep(&imp.package, imp.line, desc, &idx, diagnostics);
    }
    for exp in &ns.exports {
        if !def_origins.contains_key(&exp.name) {
            diagnostics.push(pkg_diag(
                "XR0502",
                Severity::Error,
                "NAMESPACE",
                &idx,
                exp.line,
                Some(exp.name.clone()),
                format!(
                    "NAMESPACE exports '{}' but no top-level definition exists in R/",
                    exp.name
                ),
            ));
        }
    }
    for m in &ns.s3_methods {
        let fn_name = format!("{}.{}", m.generic, m.class);
        if !def_origins.contains_key(&fn_name) {
            diagnostics.push(pkg_diag(
                "XR0502",
                Severity::Error,
                "NAMESPACE",
                &idx,
                m.line,
                Some(fn_name.clone()),
                format!(
                    "NAMESPACE declares S3method({}, {}) but '{fn_name}' is not defined in R/",
                    m.generic, m.class
                ),
            ));
        }
    }
}

fn check_ns_dep(
    pkg: &str,
    line: usize,
    desc: Option<&DescriptionFile>,
    idx: &SourceLineIndex<'_>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    if BASE_R_PACKAGES.contains(&pkg) {
        return;
    }
    let declared = desc.is_some_and(|d| d.has_runtime_dep(pkg));
    if !declared {
        diagnostics.push(pkg_diag(
            "XR0503",
            Severity::Error,
            "NAMESPACE",
            idx,
            line,
            Some(pkg.to_string()),
            format!("NAMESPACE imports '{pkg}' which is missing from DESCRIPTION Imports/Depends"),
        ));
    }
}

fn collect_pkg_refs(
    prog: &HirProgram,
    expr_id: ExprId,
    source: &str,
    out: &mut Vec<(String, Option<String>, TextRange, bool)>,
) {
    let expr = prog.expr(expr_id);
    match &expr.kind {
        HirExprKind::NamespaceRef { package, symbol } => {
            out.push((package.clone(), Some(symbol.clone()), expr.range, false));
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(fn_name) = &prog.expr(*callee).kind
                && matches!(
                    fn_name.as_str(),
                    "library" | "require" | "requireNamespace" | "loadNamespace"
                )
                && let Some(pkg) = extract_pkg_arg(prog, source, args)
            {
                out.push((pkg, None, expr.range, true));
            }
            collect_pkg_refs(prog, *callee, source, out);
            for a in args {
                if let Some(v) = a.value {
                    collect_pkg_refs(prog, v, source, out);
                }
            }
        }
        HirExprKind::Assign { value, .. }
        | HirExprKind::SuperAssign { value, .. }
        | HirExprKind::Unary { expr: value, .. }
        | HirExprKind::Return(Some(value)) => {
            collect_pkg_refs(prog, *value, source, out);
        }
        HirExprKind::Binary { lhs, rhs, .. }
        | HirExprKind::Pipe { lhs, rhs, .. }
        | HirExprKind::While {
            cond: lhs,
            body: rhs,
        } => {
            collect_pkg_refs(prog, *lhs, source, out);
            collect_pkg_refs(prog, *rhs, source, out);
        }
        HirExprKind::Function { body, .. } | HirExprKind::Repeat { body } => {
            collect_pkg_refs(prog, *body, source, out)
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_pkg_refs(prog, *cond, source, out);
            collect_pkg_refs(prog, *then_branch, source, out);
            if let Some(eb) = else_branch {
                collect_pkg_refs(prog, *eb, source, out);
            }
        }
        HirExprKind::For { seq, body, .. } => {
            collect_pkg_refs(prog, *seq, source, out);
            collect_pkg_refs(prog, *body, source, out);
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(e) = s {
                    collect_pkg_refs(prog, *e, source, out);
                }
            }
        }
        HirExprKind::ExtractDollar { base, .. } => collect_pkg_refs(prog, *base, source, out),
        HirExprKind::AssignColumn { base, value, .. } => {
            collect_pkg_refs(prog, *base, source, out);
            collect_pkg_refs(prog, *value, source, out);
        }
        HirExprKind::Subset { base, args, .. } => {
            collect_pkg_refs(prog, *base, source, out);
            for a in args {
                collect_pkg_refs(prog, *a, source, out);
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            collect_pkg_refs(prog, *base, source, out);
            for a in args {
                collect_pkg_refs(prog, *a, source, out);
            }
            collect_pkg_refs(prog, *value, source, out);
        }
        HirExprKind::Ident(_)
        | HirExprKind::Literal(_)
        | HirExprKind::Placeholder
        | HirExprKind::FormulaLit { .. }
        | HirExprKind::Break
        | HirExprKind::Next
        | HirExprKind::Return(None)
        | HirExprKind::Dynamic => {}
    }
}

fn extract_pkg_arg(prog: &HirProgram, source: &str, args: &[HirCallArg]) -> Option<String> {
    let first = args
        .iter()
        .find(|a| a.name.as_deref() == Some("package"))
        .or_else(|| args.first())?;
    let val = first.value?;
    let expr = prog.expr(val);
    match &expr.kind {
        HirExprKind::Ident(n) => Some(n.clone()),
        HirExprKind::Literal(xr_hir::HirLitKind::Str { .. }) => {
            let raw = source
                .get(usize::from(expr.range.start())..usize::from(expr.range.end()))?
                .trim();
            raw.strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .map(str::to_string)
        }
        _ => None,
    }
}

fn merge_kv(vec: &mut Vec<(String, XrType)>, key: String, val: XrType) {
    if let Some(slot) = vec.iter_mut().find(|(k, _)| k == &key) {
        slot.1 = val;
    } else {
        vec.push((key, val));
    }
}

fn matches_export_pattern(pattern: &str, name: &str) -> bool {
    match pattern {
        "^[^\\\\.]" | "^[^.]" => !name.starts_with('.'),
        "." | ".*" | "^.*" => true,
        _ => {
            let trimmed = pattern.trim_start_matches('^').trim_end_matches('$');
            if trimmed.is_empty() {
                true
            } else {
                name.contains(trimmed)
            }
        }
    }
}

fn pkg_facts(symbol: Option<String>) -> DiagnosticFacts {
    DiagnosticFacts {
        fact_type: FactType::PackageContractViolation,
        symbol_kind: SymbolKind::Unknown,
        resolution_mode: ResolutionMode::NamespaceExport,
        certainty: Certainty::ProvenClosedProfile,
        expected: None,
        found: None,
        column: None,
        symbol,
        detail: None,
    }
}

fn pkg_diag(
    code: &str,
    severity: Severity,
    file: &str,
    idx: &SourceLineIndex<'_>,
    line_1based: usize,
    symbol: Option<String>,
    message: String,
) -> DiagnosticIr {
    let offset = idx.line_offset_1based(line_1based);
    let range = TextRange::new(TextSize::from(offset), TextSize::from(offset));
    DiagnosticIr::with_fixes(
        code,
        severity,
        CompilerPhase::Pkg,
        1,
        message,
        idx.span_for_range(file, range),
        Vec::new(),
        pkg_facts(symbol),
        Vec::new(),
    )
}

pub fn resolve_package_dir(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if name == "DESCRIPTION" || name.ends_with(".xrproj") {
        return path.parent().map(Path::to_path_buf);
    }
    None
}
