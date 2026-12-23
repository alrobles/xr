//! Incremental static checking pipeline for MCP and CLI (`xr-syntax -> xr-hir -> xr-types -> xr-diagnostic`).

pub mod compound_tools;
pub mod contract_fuzzer;
pub mod ffi_c_abi;
pub mod lib_stubs;
pub mod lsp;
pub mod pkg_check;
pub mod server;
pub mod telemetry;

use std::fs;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
    validate_and_apply_fix,
};
use xr_hir::lower_program;
use xr_pkg::{DescriptionFile, NamespaceFile, resolve_r_source_files};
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
        let fixes = xr0005_parse_fixes(code, &message, &span);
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
            fixes,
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

/// Check a single `.xr`/`.R` script using `.xr/library`, `DESCRIPTION`, `NAMESPACE`,
/// `src/` C-ABI, and sibling `R/` bindings from its nearest project root.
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
    let has_pkg_desc = root.join("DESCRIPTION").is_file();
    if !lib_dir.is_dir() && !has_pkg_desc {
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
        let fixes = xr0005_parse_fixes(code, &message, &span);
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
            fixes,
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
    let mut seed = xr_types::PackageSeedEnv {
        extra_package_exports,
        extra_package_stubs,
        ..Default::default()
    };

    let desc = fs::read_to_string(root.join("DESCRIPTION"))
        .ok()
        .and_then(|raw| DescriptionFile::parse(&raw).ok());
    let ns = fs::read_to_string(root.join("NAMESPACE"))
        .ok()
        .and_then(|raw| NamespaceFile::parse(&raw).ok());
    let c_abi = ffi_c_abi::scan_package_c_abi(&root);
    if has_pkg_desc {
        if let Some(ref nsf) = ns {
            for imp in &nsf.imports {
                seed.imported_packages.push(imp.name.clone());
            }
            for imp in &nsf.import_froms {
                for sym in &imp.symbols {
                    seed.imported_symbols
                        .push((imp.package.clone(), sym.clone()));
                }
            }
        }
        seed.bindings
            .extend(ffi_c_abi::seed_native_and_data_symbols(
                &root,
                &c_abi,
                ns.as_ref(),
            ));
        let abs_target = fs::canonicalize(file_path).ok();
        if let Ok((r_files, _)) = resolve_r_source_files(&root, desc.as_ref()) {
            for sibling in r_files {
                if abs_target
                    .as_ref()
                    .is_some_and(|t| fs::canonicalize(&sibling).ok().as_ref() == Some(t))
                {
                    continue;
                }
                if let Ok(sib_src) = fs::read_to_string(&sibling) {
                    let sib_parsed = parse(&sib_src, RParserOptions::default());
                    let sib_prog = lower_program(&sib_parsed.syntax());
                    let sib_checked = xr_types::check_program_with_package_env(
                        &sibling.to_string_lossy(),
                        &sib_src,
                        1,
                        &sib_prog,
                        &seed,
                    );
                    seed.aliases.extend(sib_checked.aliases);
                    seed.bindings.extend(sib_checked.bindings);
                }
            }
        }
    }

    let checked =
        xr_types::check_program_with_package_env(&file_str, source, document_version, &prog, &seed);
    let bound_names: Vec<String> = checked.bindings.iter().map(|(n, _)| n.clone()).collect();
    let lint_diags = lint_syntax_tree(&syntax, &file_str, source, document_version, &bound_names);
    let typecheck_us = t_tc.elapsed().as_micros();

    if diagnostics.is_empty() {
        diagnostics.extend(checked.diagnostics);
        diagnostics.extend(lint_diags);
        if has_pkg_desc {
            ffi_c_abi::check_ffi_calls_in_program(
                &file_str,
                source,
                &prog,
                desc.as_ref(),
                ns.as_ref(),
                &c_abi,
                &mut diagnostics,
            );
        }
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

/// Repeatedly applies all `ProvenClosedProfile` + `MachineApplicable` fixes until fixpoint.
#[must_use]
pub fn apply_all_machine_fixes(file_path: &std::path::Path, source: &str) -> (String, usize) {
    let mut current = source.to_string();
    let mut applied = 0usize;
    for _ in 0..1024 {
        let (diags, _) = check_source_in_project(file_path, &current, 1);
        let mut applied_this_round = false;
        for d in &diags {
            if d.facts.certainty != Certainty::ProvenClosedProfile {
                continue;
            }
            if let Some(fix) = d
                .fixes
                .iter()
                .find(|f| f.applicability == FixApplicability::MachineApplicable)
                && let Ok(patched) = validate_and_apply_fix(&current, fix, d.facts.certainty)
                && patched != current
            {
                current = patched;
                applied += 1;
                applied_this_round = true;
                break;
            }
        }
        if !applied_this_round {
            break;
        }
    }
    (current, applied)
}

fn xr0005_parse_fixes(
    code: &str,
    message: &str,
    span: &xr_diagnostic::DualSpan,
) -> Vec<CandidateFix> {
    if code != "XR0005" {
        return Vec::new();
    }
    let title = if message.contains("'->'") {
        "Replace '->' with ':' in return type annotation"
    } else {
        "Replace '<:' with ':' in function signature"
    };
    vec![CandidateFix {
        title: title.to_string(),
        applicability: FixApplicability::MachineApplicable,
        preserves_comments: true,
        edits: vec![TextEdit {
            span: span.clone(),
            replacement: ":".to_string(),
        }],
    }]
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
