//! Sprint 1 Track B gates: base R manifest, trivia-safe fix engine,
//! fact-interpolated `xr explain`, and insta snapshot contracts.

use insta::{assert_json_snapshot, assert_snapshot};
use serde_json::json;
use xr_diagnostic::fix_engine::FixValidationError;
use xr_diagnostic::manifest::base_manifest;
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, DiagnosticLabel,
    FactType, FixApplicability, LabelRole, ResolutionMode, Severity, SourceLineIndex, SymbolKind,
    TextEdit, render_explain_with_facts, render_human, validate_and_apply_fix,
};
use xr_syntax::{RParserOptions, TextRange, TextSize, parse};

fn span_for(source: &str, file: &str, start: u32, end: u32) -> xr_diagnostic::DualSpan {
    SourceLineIndex::new(source).span_for_range(
        file,
        TextRange::new(TextSize::from(start), TextSize::from(end)),
    )
}

fn raw_span(file: &str, start: u32, end: u32) -> xr_diagnostic::DualSpan {
    xr_diagnostic::DualSpan {
        file: file.to_string(),
        byte_start: start,
        byte_end: end,
        utf8_1based: xr_diagnostic::Utf8Span1Based {
            start_line: 1,
            start_col: 1,
            end_line: 1,
            end_col: 1,
        },
        utf16_0based: xr_diagnostic::Utf16Span0Based {
            start_line: 0,
            start_col: 0,
            end_line: 0,
            end_col: 0,
        },
    }
}

fn sample_diag() -> (String, DiagnosticIr) {
    // Non-BMP emoji, tab indentation, and CRLF line endings on purpose.
    let source = "# análisis 🧪\r\n\tdf <- stats::df  # fallback\r\n".to_string();
    let span = span_for(&source, "sample.xr", 19, 21);
    let diag = DiagnosticIr::with_fixes(
        "XR0104",
        Severity::Warning,
        CompilerPhase::Typecheck,
        7,
        "Unbound 'df' falls back to stats::df closure on the search path",
        span.clone(),
        vec![DiagnosticLabel {
            role: LabelRole::Primary,
            message: "dynamic search-path fallback".to_string(),
            span: span.clone(),
        }],
        DiagnosticFacts {
            fact_type: FactType::SearchPathFallback,
            symbol_kind: SymbolKind::Closure,
            resolution_mode: ResolutionMode::DynamicFallback,
            certainty: Certainty::PossibleDynamicSearchPath,
            expected: Some("data.frame".to_string()),
            found: Some("closure".to_string()),
            column: None,
            symbol: Some("df".to_string()),
            detail: Some("stats::df is a function, not a data value".to_string()),
        },
        vec![CandidateFix {
            title: "Qualify with stats::df".to_string(),
            applicability: FixApplicability::MachineApplicable,
            preserves_comments: true,
            edits: vec![TextEdit {
                span,
                replacement: "stats::df".to_string(),
            }],
        }],
    );
    (source, diag)
}

#[test]
fn agent_json_snapshot_and_schema() {
    let (source, diag) = sample_diag();
    let _ = source;
    let value = serde_json::to_value(&diag).expect("serialize DiagnosticIr");

    assert_json_snapshot!(value.clone());

    let schema_str = include_str!("../../../docs/schemas/xr.diagnostic.v1.json");
    let schema_json: serde_json::Value =
        serde_json::from_str(schema_str).expect("valid schema json");
    let validator = jsonschema::validator_for(&schema_json).expect("valid schema");
    assert!(
        validator.is_valid(&value),
        "DiagnosticIr must satisfy xr.diagnostic.v1.json: {:#?}",
        validator.iter_errors(&value).collect::<Vec<_>>()
    );
}

#[test]
fn human_render_snapshot() {
    let (source, diag) = sample_diag();
    assert_snapshot!(render_human(&diag, &source));
}

#[test]
fn explain_with_facts_snapshots() {
    let (_, diag) = sample_diag();
    assert_snapshot!(render_explain_with_facts(&diag).expect("XR0104 template"));

    let source = "df$missing_col\n";
    let span = span_for(source, "cols.xr", 3, 14);
    let column_diag = DiagnosticIr::with_fixes(
        "XR0201",
        Severity::Error,
        CompilerPhase::Typecheck,
        1,
        "Column 'missing_col' is absent in closed DataFrame",
        span.clone(),
        vec![DiagnosticLabel {
            role: LabelRole::Primary,
            message: "absent column".to_string(),
            span,
        }],
        DiagnosticFacts {
            fact_type: FactType::MissingColumn,
            symbol_kind: SymbolKind::Local,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected: Some("DataFrame<{ id: Integer }>".to_string()),
            found: Some("missing_col".to_string()),
            column: Some("missing_col".to_string()),
            symbol: Some("df".to_string()),
            detail: None,
        },
        Vec::new(),
    );
    assert_snapshot!(render_explain_with_facts(&column_diag).expect("XR0201 template"));

    assert!(
        render_explain_with_facts(&DiagnosticIr {
            code: "XR9999".to_string(),
            ..column_diag
        })
        .is_none()
    );
}

#[test]
fn explain_templates_cover_sprint1_codes() {
    for code in [
        "XR0001", "XR0002", "XR0003", "XR0004", "XR0101", "XR0104", "XR0105", "XR0201", "XR0301",
    ] {
        assert!(
            xr_diagnostic::explain_code(code).is_some(),
            "missing explain template for {code}"
        );
    }
}

#[test]
fn base_manifest_entries_and_lookups() {
    let manifest = base_manifest();
    assert_eq!(manifest.schema_version, "xr.base_manifest.v1");
    assert_eq!(
        manifest.packages,
        vec![
            "base",
            "methods",
            "datasets",
            "utils",
            "grDevices",
            "graphics",
            "stats"
        ]
    );
    assert!(
        manifest.entries.len() >= 2700,
        "expected >= 2700 manifest entries, got {}",
        manifest.entries.len()
    );

    for (pkg, sym) in [
        ("datasets", "iris"),
        ("datasets", "mtcars"),
        ("datasets", "ToothGrowth"),
    ] {
        let entry = manifest
            .lookup_in_package(pkg, sym)
            .unwrap_or_else(|| panic!("missing {pkg}::{sym}"));
        assert_eq!(entry.symbol_kind, SymbolKind::LazyData, "{pkg}::{sym}");
        assert!(entry.attached, "{pkg}::{sym} must be attached");
    }

    for (pkg, sym) in [("stats", "df"), ("stats", "filter")] {
        let entry = manifest
            .lookup_in_package(pkg, sym)
            .unwrap_or_else(|| panic!("missing {pkg}::{sym}"));
        assert_eq!(entry.symbol_kind, SymbolKind::Closure, "{pkg}::{sym}");
    }

    let if_entry = manifest
        .lookup_in_package("base", "if")
        .expect("base::if present");
    assert_eq!(if_entry.symbol_kind, SymbolKind::Special);

    let sum_entry = manifest
        .lookup_in_package("base", "sum")
        .expect("base::sum present");
    assert_eq!(sum_entry.symbol_kind, SymbolKind::Builtin);

    // Cross-package lookup returns every binding for a shared symbol name.
    let filter_hits = manifest.lookup_symbol("filter");
    assert!(filter_hits.iter().any(|e| e.package == "stats"));
}

fn simple_fix(source: &str, start: u32, end: u32, replacement: &str) -> CandidateFix {
    CandidateFix {
        title: "test fix".to_string(),
        applicability: FixApplicability::MachineApplicable,
        preserves_comments: true,
        edits: vec![TextEdit {
            span: span_for(source, "fix.R", start, end),
            replacement: replacement.to_string(),
        }],
    }
}

#[test]
fn fix_engine_applies_trivia_safe_edit() {
    let source = "x <- 1  # keep me\n";
    let fix = simple_fix(source, 5, 6, "42");
    let patched = validate_and_apply_fix(source, &fix, Certainty::ProvenClosedProfile)
        .expect("trivia-safe fix must apply");
    assert_eq!(patched, "x <- 42  # keep me\n");
}

#[test]
fn fix_engine_rejects_bad_inputs() {
    let source = "x <- 1  # keep me\n";

    // MachineApplicable under dynamic search-path uncertainty is refused.
    let fix = simple_fix(source, 5, 6, "42");
    assert_eq!(
        validate_and_apply_fix(source, &fix, Certainty::PossibleDynamicSearchPath),
        Err(FixValidationError::UncertainSearchPathMachineApplicable)
    );

    // Boundary inside a multi-byte character is not a char boundary.
    let unicode_source = "x <- \"🧪\"\n";
    let mut bad = simple_fix(unicode_source, 6, 10, "y");
    bad.edits[0].span = raw_span("fix.R", 7, 9);
    assert_eq!(
        validate_and_apply_fix(unicode_source, &bad, Certainty::ProvenClosedProfile),
        Err(FixValidationError::InvalidUtf8Boundary)
    );

    // Overlapping edits are refused.
    let mut overlap = simple_fix(source, 5, 6, "4");
    overlap.edits.push(TextEdit {
        span: span_for(source, "fix.R", 5, 7),
        replacement: "2".to_string(),
    });
    assert_eq!(
        validate_and_apply_fix(source, &overlap, Certainty::ProvenClosedProfile),
        Err(FixValidationError::OverlappingEdits)
    );

    // A fix that deletes the comment is refused when comments must be preserved.
    let clobber = simple_fix(source, 0, 15, "y <- 2\n");
    assert_eq!(
        validate_and_apply_fix(source, &clobber, Certainty::ProvenClosedProfile),
        Err(FixValidationError::CommentClobbered)
    );

    // A fix that breaks parsing is refused.
    let broken = simple_fix(source, 5, 6, "(");
    assert_eq!(
        validate_and_apply_fix(source, &broken, Certainty::ProvenClosedProfile),
        Err(FixValidationError::ReparseIntroducedErrors)
    );

    // Same broken edit is allowed when comment preservation is not required and
    // parse damage is tolerated only if the original already had errors.
    let broken_free = simple_fix("x <- 1\n", 5, 6, "(");
    assert_eq!(
        validate_and_apply_fix("x <- 1\n", &broken_free, Certainty::ProvenClosedProfile),
        Err(FixValidationError::ReparseIntroducedErrors)
    );
}

#[test]
fn fix_engine_error_display_and_parse_baseline() {
    let err = FixValidationError::OverlappingEdits;
    assert!(!err.to_string().is_empty());
    let _ = std::error::Error::source(&err);

    // Sanity: the fixture sources parse cleanly before fixes are applied.
    for src in ["x <- 1  # keep me\n", "x <- \"🧪\"\n", "df$col |> mean()\n"] {
        assert!(!parse(src, RParserOptions::default()).has_errors(), "{src}");
    }
    let _ = json!({"ok": true});
}
