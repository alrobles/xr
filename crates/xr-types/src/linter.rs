//! Native Rust `lintr` / `jarl`-style static linter (`XR0401`–`XR0409`) over
//! `&xr_syntax::RSyntaxNode`, emitting `xr.diagnostic.v1` with `MachineApplicable` fixes.

use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
};
use xr_syntax::{Direction, RSyntaxKind, RSyntaxNode, SyntaxKind, TextRange, TextSize};

/// Runs native `lintr`/`jarl`-style checks on `root`, returning schema-compliant
/// `xr.diagnostic.v1` warnings with `MachineApplicable` fixes.
#[must_use]
pub fn lint_syntax_tree(
    root: &RSyntaxNode,
    file: &str,
    source: &str,
    document_version: u64,
    bound_names: &[String],
) -> Vec<DiagnosticIr> {
    let index = SourceLineIndex::new(source);
    let mut diags = Vec::new();

    for node in root.descendants() {
        match node.kind() {
            RSyntaxKind::R_BINARY_EXPRESSION => {
                check_binary_lints(&node, file, source, document_version, &index, &mut diags);
            }
            RSyntaxKind::R_IDENTIFIER => {
                check_tf_lint(
                    &node,
                    file,
                    source,
                    document_version,
                    &index,
                    bound_names,
                    &mut diags,
                );
            }
            RSyntaxKind::R_CALL => {
                check_any_isna_lint(&node, file, source, document_version, &index, &mut diags);
                crate::linter_contracts::check_stopifnot_truthiness_lint(
                    &node,
                    file,
                    source,
                    document_version,
                    &index,
                    &mut diags,
                );
            }
            _ => {}
        }
    }
    check_semicolon_lints(root, file, source, document_version, &index, &mut diags);
    crate::linter_contracts::check_contract_lints(
        root,
        file,
        source,
        document_version,
        &index,
        &mut diags,
    );

    diags
}

fn check_binary_lints(
    node: &RSyntaxNode,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    let mut children = node.children();
    let (Some(lhs), Some(rhs)) = (children.next(), children.next()) else {
        return;
    };
    let op_tok = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia());
    let Some(op) = op_tok else {
        return;
    };

    match op.kind() {
        RSyntaxKind::ASSIGN => {
            check_colon_local_bind_mistake(&lhs, &op, file, source, document_version, index, diags);
        }
        RSyntaxKind::ASSIGN_RIGHT => {
            check_arrow_local_bind_mistake(
                &lhs,
                &rhs,
                &op,
                file,
                source,
                document_version,
                index,
                diags,
            );
        }
        RSyntaxKind::EQUAL => {
            check_colon_local_bind_mistake(&lhs, &op, file, source, document_version, index, diags);
            // `x = 1` top-level or block assignment -> `x <- 1`
            // `air_r_parser` only uses R_BINARY_EXPRESSION for assignment `=` (named args use R_ARGUMENT).
            let span = index.span_for_range(file, op.text_trimmed_range());
            diags.push(make_lint(
                "XR0406",
                "Use '<-' instead of '=' for assignment (lint:assignment_operator)",
                "=",
                span.clone(),
                document_version,
                "Replace '=' with '<-'",
                span,
                "<-".to_string(),
            ));
        }
        RSyntaxKind::EQUAL2 | RSyntaxKind::NOT_EQUAL => {
            let neg = if op.kind() == RSyntaxKind::NOT_EQUAL {
                "!"
            } else {
                ""
            };
            let lhs_txt = node_text(&lhs, source);
            let rhs_txt = node_text(&rhs, source);

            let mut check_special = |target: &RSyntaxNode, other_txt: &str| -> bool {
                let kind = target.kind();
                let (code, fn_name, rule) = if kind == RSyntaxKind::R_NA_EXPRESSION {
                    ("XR0401", "is.na", "lint:equals_na")
                } else if kind == RSyntaxKind::R_NULL_EXPRESSION {
                    ("XR0402", "is.null", "lint:equals_null")
                } else if kind == RSyntaxKind::R_NAN_EXPRESSION {
                    ("XR0403", "is.nan", "lint:equals_nan")
                } else {
                    return false;
                };
                let span = index.span_for_range(file, node.text_trimmed_range());
                let replacement = format!("{neg}{fn_name}({other_txt})");
                diags.push(make_lint(
                    code,
                    format!("Use '{replacement}' instead of comparing with '=='/'!=' ({rule})"),
                    fn_name,
                    span.clone(),
                    document_version,
                    format!("Replace with '{replacement}'"),
                    span,
                    replacement,
                ));
                true
            };

            if check_special(&rhs, lhs_txt) || check_special(&lhs, rhs_txt) {
                return;
            }

            // `class(x) == "foo"` -> `inherits(x, "foo")`
            if op.kind() == RSyntaxKind::EQUAL2
                && let Some(inner_arg) = extract_single_call_arg(&lhs, "class", source)
                && rhs.kind() == RSyntaxKind::R_STRING_VALUE
            {
                let span = index.span_for_range(file, node.text_trimmed_range());
                let replacement = format!("inherits({inner_arg}, {rhs_txt})");
                diags.push(make_lint(
                    "XR0407",
                    format!("Use '{replacement}' instead of 'class(...) ==' (lint:class_equals)"),
                    "class",
                    span.clone(),
                    document_version,
                    format!("Replace with '{replacement}'"),
                    span,
                    replacement,
                ));
            }
        }
        RSyntaxKind::COLON => {
            let lhs_txt = node_text(&lhs, source);
            if !matches!(lhs_txt, "1" | "1L") {
                return;
            }
            if let Some(arg) = extract_single_call_arg(&rhs, "length", source) {
                let replacement = format!("seq_along({arg})");
                let span = index.span_for_range(file, node.text_trimmed_range());
                diags.push(make_lint(
                    "XR0410",
                    format!(
                        "Use '{replacement}' instead of '{lhs_txt}:length(...)' (lint:seq_length)"
                    ),
                    "length",
                    span.clone(),
                    document_version,
                    format!("Replace with '{replacement}'"),
                    span,
                    replacement,
                ));
            } else if let Some(arg) = extract_single_call_arg(&rhs, "nrow", source) {
                let replacement = format!("seq_len(nrow({arg}))");
                let span = index.span_for_range(file, node.text_trimmed_range());
                diags.push(make_lint(
                    "XR0410",
                    format!(
                        "Use '{replacement}' instead of '{lhs_txt}:nrow(...)' (lint:seq_length)"
                    ),
                    "nrow",
                    span.clone(),
                    document_version,
                    format!("Replace with '{replacement}'"),
                    span,
                    replacement,
                ));
            } else if let Some(arg) = extract_single_call_arg(&rhs, "ncol", source) {
                let replacement = format!("seq_len(ncol({arg}))");
                let span = index.span_for_range(file, node.text_trimmed_range());
                diags.push(make_lint(
                    "XR0410",
                    format!(
                        "Use '{replacement}' instead of '{lhs_txt}:ncol(...)' (lint:seq_length)"
                    ),
                    "ncol",
                    span.clone(),
                    document_version,
                    format!("Replace with '{replacement}'"),
                    span,
                    replacement,
                ));
            }
        }
        _ => {}
    }
}

fn check_tf_lint(
    node: &RSyntaxNode,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    bound_names: &[String],
    diags: &mut Vec<DiagnosticIr>,
) {
    let text = node.text_trimmed().to_string();
    let replacement = match text.as_str() {
        "T" => "TRUE",
        "F" => "FALSE",
        _ => return,
    };
    if is_lexically_bound_tf(node, &text, source, bound_names) {
        return;
    }
    if let Some(parent) = node.parent() {
        // Ignore `df$T`, `arg = ...`, parameter definitions, `for (T in ...)`, or assignment target
        if matches!(
            parent.kind(),
            RSyntaxKind::R_EXTRACT_EXPRESSION
                | RSyntaxKind::R_ARGUMENT_NAME_CLAUSE
                | RSyntaxKind::R_PARAMETER
                | RSyntaxKind::R_FOR_STATEMENT
                | RSyntaxKind::XR_LOCAL_TYPE_BIND
        ) {
            return;
        }
        if parent.kind() == RSyntaxKind::R_BINARY_EXPRESSION {
            let op_kind = parent
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| !t.kind().is_trivia())
                .map(|t| t.kind());
            let is_lhs = parent.children().next().is_some_and(|first| &first == node);
            let is_rhs = parent
                .children()
                .nth(1)
                .is_some_and(|second| &second == node);
            if (is_lhs
                && matches!(
                    op_kind,
                    Some(RSyntaxKind::ASSIGN | RSyntaxKind::SUPER_ASSIGN | RSyntaxKind::EQUAL)
                ))
                || (is_rhs
                    && matches!(
                        op_kind,
                        Some(RSyntaxKind::ASSIGN_RIGHT | RSyntaxKind::SUPER_ASSIGN_RIGHT)
                    ))
            {
                return;
            }
        }
    }
    let span = index.span_for_range(file, node.text_trimmed_range());
    diags.push(make_lint(
        "XR0404",
        format!("Use '{replacement}' instead of mutable '{text}' (lint:true_false_symbol)"),
        &text,
        span.clone(),
        document_version,
        format!("Replace '{text}' with '{replacement}'"),
        span,
        replacement.to_string(),
    ));
}

fn is_lexically_bound_tf(
    node: &RSyntaxNode,
    name: &str,
    source: &str,
    bound_names: &[String],
) -> bool {
    if bound_names.iter().any(|n| n == name) {
        return true;
    }
    let use_start = node.text_trimmed_range().start();
    let mut cur = node.parent();
    while let Some(anc) = cur {
        match anc.kind() {
            RSyntaxKind::R_FUNCTION_DEFINITION => {
                if let Some(params) = anc
                    .children()
                    .find(|c| c.kind() == RSyntaxKind::R_PARAMETERS)
                {
                    for p in params.descendants() {
                        if p.kind() == RSyntaxKind::R_PARAMETER
                            && p.children().next().is_some_and(|id| {
                                id.kind() == RSyntaxKind::R_IDENTIFIER
                                    && node_text(&id, source) == name
                            })
                        {
                            return true;
                        }
                    }
                }
            }
            RSyntaxKind::R_FOR_STATEMENT => {
                if anc.children().next().is_some_and(|id| {
                    id.kind() == RSyntaxKind::R_IDENTIFIER && node_text(&id, source) == name
                }) {
                    return true;
                }
            }
            RSyntaxKind::R_BRACED_STATEMENTS | RSyntaxKind::R_ROOT => {
                for desc in anc.descendants() {
                    if desc.text_trimmed_range().start() >= use_start {
                        continue;
                    }
                    if desc.kind() == RSyntaxKind::R_BINARY_EXPRESSION {
                        let op_kind = desc
                            .children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .find(|t| !t.kind().is_trivia())
                            .map(|t| t.kind());
                        if matches!(
                            op_kind,
                            Some(
                                RSyntaxKind::ASSIGN
                                    | RSyntaxKind::SUPER_ASSIGN
                                    | RSyntaxKind::EQUAL
                            )
                        ) && desc.children().next().is_some_and(|lhs| {
                            lhs.kind() == RSyntaxKind::R_IDENTIFIER
                                && node_text(&lhs, source) == name
                        }) {
                            return true;
                        }
                    } else if desc.kind() == RSyntaxKind::XR_LOCAL_TYPE_BIND
                        && desc.children().next().is_some_and(|lhs| {
                            lhs.kind() == RSyntaxKind::R_IDENTIFIER
                                && node_text(&lhs, source) == name
                        })
                    {
                        return true;
                    }
                }
            }
            _ => {}
        }
        cur = anc.parent();
    }
    false
}

fn check_any_isna_lint(
    node: &RSyntaxNode,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    let Some(callee) = node.children().next() else {
        return;
    };
    if callee.kind() != RSyntaxKind::R_IDENTIFIER || node_text(&callee, source) != "any" {
        return;
    }
    let Some(arg_expr) = first_call_arg_expr(node) else {
        return;
    };
    if let Some(inner) = extract_single_call_arg(&arg_expr, "is.na", source) {
        let replacement = format!("anyNA({inner})");
        let span = index.span_for_range(file, node.text_trimmed_range());
        diags.push(make_lint(
            "XR0408",
            format!("Use '{replacement}' instead of 'any(is.na(...))' (lint:any_is_na)"),
            "any",
            span.clone(),
            document_version,
            format!("Replace with '{replacement}'"),
            span,
            replacement,
        ));
    }
}

fn check_semicolon_lints(
    root: &RSyntaxNode,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    let nl = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let bytes = source.as_bytes();

    for elem in root.descendants_with_tokens(Direction::Next) {
        let Some(tok) = elem.into_token() else {
            continue;
        };
        if tok.kind() != RSyntaxKind::SEMICOLON {
            continue;
        }
        if tok.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                RSyntaxKind::XR_TYPE_DECL
                    | RSyntaxKind::XR_TYPE_EXPR
                    | RSyntaxKind::XR_TYPE_ANNOTATION
                    | RSyntaxKind::XR_LOCAL_TYPE_BIND
            )
        }) {
            continue;
        }
        let range = tok.text_trimmed_range();
        let e = usize::from(range.end());
        let mut ws_end = e;
        while matches!(bytes.get(ws_end), Some(b' ' | b'\t')) {
            ws_end += 1;
        }
        let is_trailing = matches!(bytes.get(ws_end), None | Some(b'\n' | b'\r' | b'#'));
        let span = index.span_for_range(file, range);
        let (fix_title, fix_range, replacement) = if is_trailing {
            ("Remove unnecessary ';'", range, String::new())
        } else {
            (
                "Split ';'-separated statements onto separate lines",
                TextRange::new(range.start(), TextSize::from(ws_end as u32)),
                nl.to_string(),
            )
        };
        diags.push(make_lint(
            "XR0409",
            "Avoid ';' statement separator; place each statement on its own line (lint:semicolon)",
            ";",
            span,
            document_version,
            fix_title,
            index.span_for_range(file, fix_range),
            replacement,
        ));
    }
}

fn extract_single_call_arg<'a>(
    call_node: &RSyntaxNode,
    fn_name: &str,
    source: &'a str,
) -> Option<&'a str> {
    if call_node.kind() != RSyntaxKind::R_CALL {
        return None;
    }
    let callee = call_node.children().next()?;
    if callee.kind() != RSyntaxKind::R_IDENTIFIER || node_text(&callee, source) != fn_name {
        return None;
    }
    let arg = first_call_arg_expr(call_node)?;
    Some(node_text(&arg, source))
}

fn first_call_arg_expr(call_node: &RSyntaxNode) -> Option<RSyntaxNode> {
    let args = call_node
        .children()
        .find(|c| c.kind() == RSyntaxKind::R_CALL_ARGUMENTS)?;
    let arg_list = args
        .children()
        .find(|c| c.kind() == RSyntaxKind::R_ARGUMENT_LIST)?;
    let mut items = arg_list
        .children()
        .filter(|c| c.kind() == RSyntaxKind::R_ARGUMENT);
    let first = items.next()?;
    if items.next().is_some() {
        return None;
    }
    first
        .children()
        .find(|c| c.kind() != RSyntaxKind::R_ARGUMENT_NAME_CLAUSE)
}

fn node_text<'a>(node: &RSyntaxNode, source: &'a str) -> &'a str {
    let range: TextRange = node.text_trimmed_range();
    let s = usize::from(range.start());
    let e = usize::from(range.end());
    source.get(s..e).unwrap_or("")
}

#[allow(clippy::too_many_arguments)]
fn make_lint(
    code: &str,
    message: impl Into<String>,
    symbol: &str,
    span: xr_diagnostic::DualSpan,
    document_version: u64,
    fix_title: impl Into<String>,
    fix_span: xr_diagnostic::DualSpan,
    replacement: String,
) -> DiagnosticIr {
    DiagnosticIr::with_fixes(
        code,
        Severity::Warning,
        CompilerPhase::Typecheck,
        document_version,
        message,
        span,
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::SyntaxGuardViolation,
            symbol_kind: SymbolKind::Special,
            resolution_mode: ResolutionMode::Lexical,
            certainty: Certainty::ProvenClosedProfile,
            expected: None,
            found: None,
            column: None,
            symbol: Some(symbol.to_string()),
            detail: Some("xr lint (lintr/jarl rule)".to_string()),
        },
        vec![CandidateFix {
            title: fix_title.into(),
            applicability: FixApplicability::MachineApplicable,
            preserves_comments: true,
            edits: vec![TextEdit {
                span: fix_span,
                replacement,
            }],
        }],
    )
}

fn check_colon_local_bind_mistake(
    lhs: &RSyntaxNode,
    _assign_op: &xr_syntax::RSyntaxToken,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    if lhs.kind() != RSyntaxKind::R_BINARY_EXPRESSION {
        return;
    }
    let colon_tok = lhs
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == RSyntaxKind::COLON);
    let Some(colon) = colon_tok else {
        return;
    };
    let mut children = lhs.children();
    let (Some(var_node), Some(ty_node)) = (children.next(), children.next()) else {
        return;
    };
    if var_node.kind() != RSyntaxKind::R_IDENTIFIER {
        return;
    }
    let ty_ident = node_text(&ty_node, source)
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    if !crate::lattice::is_probable_type_ident(ty_ident, &rustc_hash::FxHashMap::default()) {
        return;
    }
    let span = index.span_for_range(file, colon.text_trimmed_range());
    let mut d = make_lint(
        "XR0005",
        "Use '<:' instead of ':' for local typed binding (e.g., 'x <: Numeric <- 1')",
        ty_ident,
        span.clone(),
        document_version,
        "Replace ':' with ' <:'",
        span,
        " <:".to_string(),
    );
    d.severity = Severity::Error;
    diags.push(d);
}

#[allow(clippy::too_many_arguments)]
fn check_arrow_local_bind_mistake(
    lhs: &RSyntaxNode,
    rhs: &RSyntaxNode,
    arrow_op: &xr_syntax::RSyntaxToken,
    file: &str,
    source: &str,
    document_version: u64,
    index: &SourceLineIndex<'_>,
    diags: &mut Vec<DiagnosticIr>,
) {
    if lhs.kind() != RSyntaxKind::R_IDENTIFIER || rhs.kind() != RSyntaxKind::R_BINARY_EXPRESSION {
        return;
    }
    let Some(ty_node) = rhs.children().next() else {
        return;
    };
    let ty_ident = node_text(&ty_node, source)
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    if !crate::lattice::is_probable_type_ident(ty_ident, &rustc_hash::FxHashMap::default()) {
        return;
    }
    let span = index.span_for_range(file, arrow_op.text_trimmed_range());
    let mut d = make_lint(
        "XR0005",
        "Use '<:' instead of '->' for local typed binding (e.g., 'x <: Numeric <- 1')",
        ty_ident,
        span.clone(),
        document_version,
        "Replace '->' with '<:'",
        span,
        "<:".to_string(),
    );
    d.severity = Severity::Error;
    diags.push(d);
}
