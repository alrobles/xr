//! Commit 0 / Sprint 1A deterministic integration & contract gates.

use serde_json::json;
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, DiagnosticLabel,
    FactType, FixApplicability, LabelRole, ResolutionMode, Severity, SourceLineIndex, SymbolKind,
    TextEdit,
};
use xr_hir::HirArena;
use xr_syntax::{
    RParserOptions, RSyntaxKind, TextRange, TextSize, build_xr_type_annotation_sample, parse,
};
use xr_transpile::erase_spans_preserving_columns;

#[test]
fn cst_identity_across_syntax_hir_diagnostic() {
    let source = "# análisis 🧪\r\ndf$col |> mean()\n";
    let parsed = parse(source, RParserOptions::default());
    assert!(!parsed.has_errors(), "valid R must parse cleanly");

    let r_root = parsed.syntax();
    let mut arena = HirArena::new();
    let r_id = arena.lower_cst(&r_root);
    let r_node = arena.get(r_id).expect("R root lowered");
    assert_eq!(r_node.syntax_kind, RSyntaxKind::R_ROOT);
    assert!(!r_node.has_xr_extension);

    let xr_root = build_xr_type_annotation_sample("x", "Numeric");
    let xr_id = arena.lower_cst(&xr_root);
    let xr_node = arena.get(xr_id).expect("XR root lowered");
    assert_eq!(xr_node.syntax_kind, RSyntaxKind::XR_TYPE_ANNOTATION);
    assert!(
        xr_node.has_xr_extension,
        "XR_* node must propagate through HIR"
    );

    let index = SourceLineIndex::new(source);
    let span = index.span_for_node("sample.xr", &r_root);
    assert_eq!(span.byte_start, 0);
}

#[test]
fn dual_span_utf8_utf16_non_bmp_and_crlf() {
    // Line 1: "# 🧬\r\n" (bytes: '#' (1) + ' ' (1) + '🧬' (4) + '\r' (1) + '\n' (1) = 8)
    // Line 2: "\tx <- 1"
    let source = "# 🧬\r\n\tx <- 1";
    let index = SourceLineIndex::new(source);

    // Span covering "🧬" on line 1 (bytes 2..6)
    let emoji_span = index.span_for_range(
        "utf.xr",
        TextRange::new(TextSize::from(2), TextSize::from(6)),
    );
    assert_eq!(emoji_span.utf8_1based.start_line, 1);
    assert_eq!(emoji_span.utf8_1based.start_col, 3);
    assert_eq!(emoji_span.utf8_1based.end_col, 4);
    assert_eq!(emoji_span.utf16_0based.start_line, 0);
    assert_eq!(emoji_span.utf16_0based.start_col, 2);
    // Non-BMP emoji occupies 2 UTF-16 code units
    assert_eq!(emoji_span.utf16_0based.end_col, 4);

    // Span covering "x" after tab on line 2 (byte 9..10)
    let x_span = index.span_for_range(
        "utf.xr",
        TextRange::new(TextSize::from(9), TextSize::from(10)),
    );
    assert_eq!(x_span.utf8_1based.start_line, 2);
    assert_eq!(x_span.utf8_1based.start_col, 2);
    assert_eq!(x_span.utf16_0based.start_line, 1);
    assert_eq!(x_span.utf16_0based.start_col, 1);
}

#[test]
fn diagnostic_ir_conforms_to_frozen_json_schema() {
    let schema_str = include_str!("../../../docs/schemas/xr.diagnostic.v1.json");
    let schema_json: serde_json::Value =
        serde_json::from_str(schema_str).expect("valid schema json");
    let validator = jsonschema::validator_for(&schema_json).expect("valid draft 2020-12 schema");

    let source = "df$missing_col\n";
    let index = SourceLineIndex::new(source);
    let span = index.span_for_range(
        "test.xr",
        TextRange::new(TextSize::from(3), TextSize::from(14)),
    );

    let diag = DiagnosticIr::with_fixes(
        "XR0201",
        Severity::Error,
        CompilerPhase::Typecheck,
        1,
        "Column 'missing_col' is absent in closed DataFrame",
        span.clone(),
        vec![DiagnosticLabel {
            role: LabelRole::Primary,
            message: "absent column".to_string(),
            span: span.clone(),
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
        vec![CandidateFix {
            title: "Replace with known column 'id'".to_string(),
            applicability: FixApplicability::MachineApplicable,
            preserves_comments: true,
            edits: vec![TextEdit {
                span,
                replacement: "id".to_string(),
            }],
        }],
    );

    let instance = serde_json::to_value(&diag).expect("serialize DiagnosticIr");
    assert!(
        validator.is_valid(&instance),
        "DiagnosticIr must satisfy xr.diagnostic.v1.json: {:#?}",
        validator.iter_errors(&instance).collect::<Vec<_>>()
    );

    let invalid = json!({
        "schema_version": "xr.diagnostic.v999",
        "code": "BAD"
    });
    assert!(!validator.is_valid(&invalid));
}

#[test]
fn uncertain_search_path_forbids_machine_applicable_fix() {
    let source = "df |> head()\n";
    let index = SourceLineIndex::new(source);
    let span = index.span_for_range(
        "sp.xr",
        TextRange::new(TextSize::from(0), TextSize::from(2)),
    );

    let diag = DiagnosticIr::with_fixes(
        "XR0104",
        Severity::Warning,
        CompilerPhase::Typecheck,
        1,
        "Symbol 'df' resolved via dynamic search path fallback",
        span.clone(),
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::SearchPathFallback,
            symbol_kind: SymbolKind::Closure,
            resolution_mode: ResolutionMode::DynamicFallback,
            certainty: Certainty::PossibleDynamicSearchPath,
            expected: None,
            found: None,
            column: None,
            symbol: Some("df".to_string()),
            detail: Some("stats::df exists on attached search path".to_string()),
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

    assert_eq!(
        diag.fixes[0].applicability,
        FixApplicability::MaybeIncorrect
    );
}

#[test]
fn differential_oracle_smoke_when_rscript_available() {
    let Some(rscript) = xr_oracle_harness::find_system_rscript() else {
        // Pure-Rust nodes without R (e.g. reumanlab-alpha) skip external Rscript invocation cleanly.
        return;
    };

    let annotated = "f <- function(x: Numeric = 1) {\n\tx + 2\n}\n";
    // Erase ": Numeric" (bytes 15..24)
    let start = annotated.find(": Numeric").expect("annotation present");
    let end = start + ": Numeric".len();
    let erased = erase_spans_preserving_columns(
        annotated,
        &[TextRange::new(
            TextSize::from(u32::try_from(start).unwrap()),
            TextSize::from(u32::try_from(end).unwrap()),
        )],
    );
    assert_eq!(erased.lines().count(), annotated.lines().count());

    let parsed_xr = xr_syntax::parse(&erased, RParserOptions::default());
    assert!(!parsed_xr.has_errors());

    let count =
        xr_oracle_harness::parse_expression_count(&rscript, &erased).expect("Rscript oracle parse");
    assert_eq!(count, 1);
}
