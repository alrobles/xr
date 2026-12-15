//! Incremental static checking pipeline for MCP and CLI (`xr-syntax -> xr-hir -> xr-types -> xr-diagnostic`).

pub mod lib_stubs;
pub mod pkg_check;
pub mod server;

use std::time::Instant;

use serde::{Deserialize, Serialize};
use xr_diagnostic::{
    Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType, ResolutionMode, Severity,
    SourceLineIndex, SymbolKind,
};
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, collect_parse_errors, parse};
use xr_types::{CheckedProgram, XrType, check_program_with_bindings, lint_syntax_tree};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckTimings {
    pub parse_us: u128,
    pub hir_us: u128,
    pub typecheck_us: u128,
    pub total_us: u128,
}

/// Parses, lowers to HIR, and runs the gradual typechecker on `source`,
/// returning `xr.diagnostic.v1` records plus per-phase microsecond timings.
#[must_use]
pub fn check_source_with_timings(
    file: &str,
    source: &str,
    document_version: u64,
) -> (Vec<DiagnosticIr>, CheckTimings) {
    let (diags, timings, _) = check_source_with_bindings(file, source, document_version);
    (diags, timings)
}

/// Parses, lowers to HIR, and runs the gradual typechecker on `source`,
/// returning diagnostics, per-phase timings, and inferred top-level variable types.
#[must_use]
pub fn check_source_with_bindings(
    file: &str,
    source: &str,
    document_version: u64,
) -> (Vec<DiagnosticIr>, CheckTimings, Vec<(String, XrType)>) {
    let t_total = Instant::now();

    let t_parse = Instant::now();
    let parsed = parse(source, RParserOptions::default());
    let root = parsed.syntax();
    let parse_errors = collect_parse_errors(&parsed);
    let parse_us = t_parse.elapsed().as_micros();

    let index = SourceLineIndex::new(source);
    let mut diagnostics = Vec::new();

    for err in parse_errors {
        let span = index.span_for_range(file, err.range);
        let (code, message) = split_xr_error_prefix(&err.message);
        diagnostics.push(DiagnosticIr::with_fixes(
            code,
            Severity::Error,
            CompilerPhase::Parse,
            document_version,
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
            Vec::new(),
        ));
    }

    let t_hir = Instant::now();
    let prog = lower_program(&root);
    let hir_us = t_hir.elapsed().as_micros();

    let t_tc = Instant::now();
    let CheckedProgram {
        diagnostics: type_diags,
        bindings,
    } = check_program_with_bindings(file, source, document_version, &prog);
    let bound_names: Vec<String> = bindings.iter().map(|(n, _)| n.clone()).collect();
    let lint_diags = lint_syntax_tree(&root, file, source, document_version, &bound_names);
    let typecheck_us = t_tc.elapsed().as_micros();

    if diagnostics.is_empty() {
        diagnostics.extend(type_diags);
        diagnostics.extend(lint_diags);
    }

    let total_us = t_total.elapsed().as_micros();
    (
        diagnostics,
        CheckTimings {
            parse_us,
            hir_us,
            typecheck_us,
            total_us,
        },
        bindings,
    )
}

/// Check a single `.xr`/`.R` script using `.xr/library` stubs from its nearest project root.
#[must_use]
pub fn check_source_in_project(
    file_path: &std::path::Path,
    source: &str,
    document_version: u64,
) -> (Vec<DiagnosticIr>, CheckTimings) {
    let Some(root) = lib_stubs::find_project_root_for_file(file_path) else {
        return check_source_with_timings(&file_path.to_string_lossy(), source, document_version);
    };
    let lib_dir = root.join(".xr").join("library");
    if !lib_dir.is_dir() {
        return check_source_with_timings(&file_path.to_string_lossy(), source, document_version);
    }

    let t_total = Instant::now();
    let t_parse = Instant::now();
    let parsed = parse(source, RParserOptions::default());
    let syntax = parsed.syntax();
    let parse_errors = collect_parse_errors(&parsed);
    let parse_us = t_parse.elapsed().as_micros();

    let file_str = file_path.to_string_lossy();
    let index = SourceLineIndex::new(source);
    let mut diagnostics = Vec::new();
    for err in parse_errors {
        let span = index.span_for_range(&file_str, err.range);
        let (code, message) = split_xr_error_prefix(&err.message);
        diagnostics.push(DiagnosticIr::with_fixes(
            code,
            Severity::Error,
            CompilerPhase::Parse,
            document_version,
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
            Vec::new(),
        ));
    }

    let t_hir = Instant::now();
    let prog = lower_program(&syntax);
    let hir_us = t_hir.elapsed().as_micros();

    let t_tc = Instant::now();
    let lib_exports = xr_pkg::discover_library_exports(&lib_dir);
    let extra_package_exports: Vec<(String, Vec<String>)> = lib_exports
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();
    let extra_package_stubs = lib_stubs::load_materialized_library_stubs(&lib_dir);
    let seed = xr_types::PackageSeedEnv {
        extra_package_exports,
        extra_package_stubs,
        ..Default::default()
    };
    let checked =
        xr_types::check_program_with_package_env(&file_str, source, document_version, &prog, &seed);
    let bound_names: Vec<String> = checked.bindings.iter().map(|(n, _)| n.clone()).collect();
    let lint_diags = lint_syntax_tree(&syntax, &file_str, source, document_version, &bound_names);
    let typecheck_us = t_tc.elapsed().as_micros();

    if diagnostics.is_empty() {
        diagnostics.extend(checked.diagnostics);
        diagnostics.extend(lint_diags);
    }
    let total_us = t_total.elapsed().as_micros();
    (
        diagnostics,
        CheckTimings {
            parse_us,
            hir_us,
            typecheck_us,
            total_us,
        },
    )
}

/// Parses, lowers, and typechecks `source`, emitting `xr.diagnostic.v1` records.
#[must_use]
pub fn check_source_to_diagnostics(
    file: &str,
    source: &str,
    document_version: u64,
) -> Vec<DiagnosticIr> {
    check_source_with_timings(file, source, document_version).0
}

fn split_xr_error_prefix(raw: &str) -> (&str, String) {
    if let Some(rest) = raw.strip_prefix('[')
        && rest.len() >= 7
        && rest.as_bytes()[6] == b']'
        && rest.starts_with("XR")
        && rest[2..6].bytes().all(|b| b.is_ascii_digit())
    {
        return (&raw[1..7], rest[7..].trim_start().to_string());
    }
    ("XR0001", raw.to_string())
}
