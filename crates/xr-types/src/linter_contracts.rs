//! Contract-specific static lints (`XR0411` Roxygen `@native`/`@requires`/`@ensures`,
//! `XR0412` non-logical `stopifnot(length(x))` truthiness error).

use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
};
use xr_syntax::{Direction, RSyntaxKind, RSyntaxNode};

pub(crate) fn check_contract_lints(
    root: &RSyntaxNode,
    file: &str,
    _source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    for elem in root.descendants_with_tokens(Direction::Next) {
        if let Some(tok) = elem.into_token() {
            for piece in tok.leading_trivia().pieces() {
                if let Some(comment) = piece.as_comments() {
                    let text = comment.text();
                    let trimmed = text.trim();
                    if let Some(rest) = trimmed.strip_prefix("#'") {
                        let tag = rest.trim_start();
                        if tag.starts_with("@native")
                            || tag.starts_with("@requires")
                            || tag.starts_with("@ensures")
                        {
                            let span = index.span_for_range(file, comment.text_range());
                            diags.push(DiagnosticIr::with_fixes(
                                "XR0411",
                                Severity::Warning,
                                CompilerPhase::Typecheck,
                                document_version,
                                "Use single-hash `# @...` instead of `#' @...` so roxygen2 does not warn on unknown tags".to_string(),
                                span.clone(),
                                Vec::new(),
                                DiagnosticFacts {
                                    fact_type: FactType::SyntaxGuardViolation,
                                    symbol_kind: SymbolKind::Unknown,
                                    resolution_mode: ResolutionMode::Lexical,
                                    certainty: Certainty::ProvenClosedProfile,
                                    expected: Some(format!("# {tag}")),
                                    found: Some(trimmed.to_string()),
                                    column: None,
                                    symbol: None,
                                    detail: None,
                                },
                                vec![CandidateFix {
                                    title: "Convert `#' @...` to `# @...`".to_string(),
                                    applicability: FixApplicability::MachineApplicable,
                                    edits: vec![TextEdit {
                                        span,
                                        replacement: format!("# {tag}"),
                                    }],
                                    preserves_comments: false,
                                }],
                            ));
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn check_stopifnot_truthiness_lint(
    call_node: &RSyntaxNode,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    let Some(callee) = call_node.children().next() else {
        return;
    };
    let callee_txt = callee.text_trimmed().to_string();
    if callee_txt != "stopifnot" && callee_txt != "base::stopifnot" {
        return;
    }
    let Some(arg_list) = call_node
        .children()
        .find(|c| c.kind() == RSyntaxKind::R_CALL_ARGUMENTS)
        .and_then(|ca| {
            ca.children()
                .find(|c| c.kind() == RSyntaxKind::R_ARGUMENT_LIST)
        })
    else {
        return;
    };
    for arg in arg_list
        .children()
        .filter(|c| c.kind() == RSyntaxKind::R_ARGUMENT)
    {
        let Some(val_node) = arg
            .children()
            .find(|c| c.kind() != RSyntaxKind::R_ARGUMENT_NAME_CLAUSE)
        else {
            continue;
        };
        let is_non_logical = match val_node.kind() {
            RSyntaxKind::R_INTEGER_VALUE | RSyntaxKind::R_DOUBLE_VALUE => true,
            RSyntaxKind::R_CALL => val_node.children().next().is_some_and(|c| {
                matches!(
                    c.text_trimmed().to_string().as_str(),
                    "length" | "nrow" | "ncol"
                )
            }),
            _ => false,
        };
        if is_non_logical {
            let range = val_node.text_trimmed_range();
            let raw = source
                .get(usize::from(range.start())..usize::from(range.end()))
                .unwrap_or("")
                .trim();
            let span = index.span_for_range(file, range);
            diags.push(DiagnosticIr::with_fixes(
                "XR0412",
                Severity::Error,
                CompilerPhase::Typecheck,
                document_version,
                format!(
                    "`stopifnot({raw})` always fails in R because `{raw}` is not logical (no truthy coercion)"
                ),
                span.clone(),
                Vec::new(),
                DiagnosticFacts {
                    fact_type: FactType::SyntaxGuardViolation,
                    symbol_kind: SymbolKind::Closure,
                    resolution_mode: ResolutionMode::Lexical,
                    certainty: Certainty::ProvenClosedProfile,
                    expected: Some("Logical expression (e.g. `length(x) > 0L`)".to_string()),
                    found: Some(raw.to_string()),
                    column: None,
                    symbol: Some("stopifnot".to_string()),
                    detail: None,
                },
                vec![CandidateFix {
                    title: format!("Compare `{raw} > 0L`"),
                    applicability: FixApplicability::MaybeIncorrect,
                    edits: vec![TextEdit {
                        span,
                        replacement: format!("{raw} > 0L"),
                    }],
                    preserves_comments: true,
                }],
            ));
        }
    }
}
