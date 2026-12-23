//! Type-expression CST-to-HIR lowering for `xr` (`DataFrame<{...}>`, `Formula<...>`, `Scoped<...>`).

use xr_syntax::{RSyntaxKind, RSyntaxNode, RSyntaxToken, SyntaxKind, TextRange};

use crate::hir::{ExprId, HirCallArg, HirExprKind, HirProgram, HirStmt, HirTypeExpr};
use crate::lower::{lower_expr, normalize_node_ident};

pub(crate) fn lower_type_decl(node: &RSyntaxNode) -> Option<HirStmt> {
    let idents: Vec<RSyntaxToken> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == RSyntaxKind::IDENT)
        .collect();
    // idents[0] is `type`, idents[1] is alias name, remaining idents before `=` are TypeParams
    let name_tok = idents.get(1)?;
    let name = name_tok.text_trimmed().to_string();
    let params = idents
        .iter()
        .skip(2)
        .map(|t| t.text_trimmed().to_string())
        .collect();
    let ty_node = node
        .children()
        .find(|c| c.kind() == RSyntaxKind::XR_TYPE_EXPR)?;
    let ty = lower_type_expr(&ty_node);
    Some(HirStmt::TypeDecl {
        name,
        params,
        ty,
        range: node.text_trimmed_range(),
    })
}

pub(crate) fn extract_type_from_annotation(ann: &RSyntaxNode) -> Option<HirTypeExpr> {
    ann.children()
        .find(|c| c.kind() == RSyntaxKind::XR_TYPE_EXPR)
        .map(|c| lower_type_expr(&c))
}

pub(crate) fn lower_type_expr(node: &RSyntaxNode) -> HirTypeExpr {
    let range = node.text_trimmed_range();
    let mut has_q = false;
    let mut has_bang_na = false;
    let mut has_bang_finite = false;
    let mut has_null_kw = false;
    let mut ident_name: Option<String> = None;

    let tokens: Vec<RSyntaxToken> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();

    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind() {
            RSyntaxKind::NULL_KW => has_null_kw = true,
            RSyntaxKind::IDENT if ident_name.is_none() => {
                ident_name = Some(tok.text_trimmed().to_string());
            }
            RSyntaxKind::WAT => has_q = true,
            RSyntaxKind::BANG
                if tokens.get(idx + 1).is_some_and(|n| {
                    n.kind() == RSyntaxKind::IDENT && n.text_trimmed() == "na"
                }) =>
            {
                has_bang_na = true;
            }
            RSyntaxKind::BANG
                if tokens.get(idx + 1).is_some_and(|n| {
                    n.kind() == RSyntaxKind::IDENT && n.text_trimmed() == "finite"
                }) =>
            {
                has_bang_finite = true;
            }
            _ => {}
        }
    }

    let child_types: Vec<HirTypeExpr> = node
        .children()
        .filter(|c| c.kind() == RSyntaxKind::XR_TYPE_EXPR)
        .map(|c| lower_type_expr(&c))
        .collect();

    let s3_class = if ident_name.as_deref() == Some("S3") {
        extract_s3_class_name(&tokens)
    } else {
        None
    };

    let base = if let Some(schema) = node
        .children()
        .find(|c| c.kind() == RSyntaxKind::XR_ROW_SCHEMA)
    {
        let (fields, open_tail) = extract_row_schema_parts(&schema);
        match ident_name.as_deref() {
            Some("List") => HirTypeExpr::Record {
                s3_class: None,
                fields,
                open_tail,
                range,
            },
            Some("S3") => HirTypeExpr::Record {
                s3_class,
                fields,
                open_tail,
                range,
            },
            _ => HirTypeExpr::DataFrame {
                fields,
                open_tail,
                range,
            },
        }
    } else if has_null_kw {
        HirTypeExpr::Null(range)
    } else {
        match ident_name.as_deref() {
            Some("S3") => HirTypeExpr::Record {
                s3_class,
                fields: Vec::new(),
                open_tail: Some(None),
                range,
            },
            Some("Formula") if child_types.len() == 3 => HirTypeExpr::Formula {
                response: Box::new(child_types[0].clone()),
                terms: Box::new(child_types[1].clone()),
                data: Box::new(child_types[2].clone()),
                range,
            },
            Some("Scoped") if child_types.len() == 2 => HirTypeExpr::Scoped {
                value: Box::new(child_types[0].clone()),
                data: Box::new(child_types[1].clone()),
                range,
            },
            Some(name) => HirTypeExpr::Named {
                name: name.to_string(),
                args: child_types,
                range,
            },
            None if child_types.len() == 1 => child_types[0].clone(),
            None => HirTypeExpr::Named {
                name: "Dynamic".to_string(),
                args: Vec::new(),
                range,
            },
        }
    };

    if has_q {
        HirTypeExpr::Nullable {
            inner: Box::new(base),
            range,
        }
    } else if has_bang_na {
        HirTypeExpr::NoNa {
            inner: Box::new(base),
            range,
        }
    } else if has_bang_finite {
        HirTypeExpr::Finite {
            inner: Box::new(base),
            range,
        }
    } else {
        base
    }
}

fn extract_s3_class_name(tokens: &[RSyntaxToken]) -> Option<String> {
    let mut seen_s3 = false;
    for tok in tokens {
        match tok.kind() {
            RSyntaxKind::IDENT if !seen_s3 && tok.text_trimmed() == "S3" => {
                seen_s3 = true;
            }
            RSyntaxKind::R_DOUBLE_QUOTED_STRING_LITERAL
            | RSyntaxKind::R_SINGLE_QUOTED_STRING_LITERAL
                if seen_s3 =>
            {
                let raw = tok.text_trimmed();
                let inner = raw
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
                return (!inner.is_empty()).then(|| inner.to_string());
            }
            RSyntaxKind::IDENT if seen_s3 => {
                return Some(tok.text_trimmed().to_string());
            }
            _ => {}
        }
    }
    None
}

type RowSchemaParts = (
    Vec<(String, HirTypeExpr, TextRange)>,
    Option<Option<String>>,
);

fn extract_row_schema_parts(schema: &RSyntaxNode) -> RowSchemaParts {
    let mut fields = Vec::new();
    let mut open_tail = None;

    for child in schema.children() {
        match child.kind() {
            RSyntaxKind::XR_ROW_FIELD => {
                if let Some(name_tok) = child
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == RSyntaxKind::IDENT)
                    && let Some(ty_node) = child
                        .children()
                        .find(|c| c.kind() == RSyntaxKind::XR_TYPE_EXPR)
                {
                    fields.push((
                        name_tok.text_trimmed().to_string(),
                        lower_type_expr(&ty_node),
                        name_tok.text_trimmed_range(),
                    ));
                }
            }
            RSyntaxKind::XR_ROW_TAIL => {
                let row_var = child
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == RSyntaxKind::IDENT)
                    .map(|t| t.text_trimmed().to_string());
                open_tail = Some(row_var);
            }
            _ => {}
        }
    }

    (fields, open_tail)
}

pub(crate) fn lower_while(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(prog, &c))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    let body = children
        .next()
        .map(|c| lower_expr(prog, &c))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    prog.alloc_expr(range, HirExprKind::While { cond, body })
}

pub(crate) fn lower_repeat(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let body = node
        .children()
        .next()
        .map(|c| lower_expr(prog, &c))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    prog.alloc_expr(range, HirExprKind::Repeat { body })
}

pub(crate) fn lower_na_literal(
    prog: &mut HirProgram,
    node: &RSyntaxNode,
    range: TextRange,
) -> ExprId {
    let tok_kind = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map(|t| t.kind());
    let lit = match tok_kind {
        Some(RSyntaxKind::NA_INTEGER_KW) => crate::hir::HirLitKind::Int { is_na: true },
        Some(RSyntaxKind::NA_DOUBLE_KW) => crate::hir::HirLitKind::Double {
            is_na_or_nan: true,
            is_inf: false,
        },
        Some(RSyntaxKind::NA_CHARACTER_KW) => crate::hir::HirLitKind::Str { is_na: true },
        _ => crate::hir::HirLitKind::Logical { is_na: true },
    };
    prog.alloc_expr(range, crate::hir::HirExprKind::Literal(lit))
}

pub(crate) fn extract_subset_parts(
    prog: &mut HirProgram,
    node: &RSyntaxNode,
) -> Option<(ExprId, bool, Vec<ExprId>)> {
    let double_bracket = match node.kind() {
        RSyntaxKind::R_SUBSET => false,
        RSyntaxKind::R_SUBSET2 => true,
        _ => return None,
    };
    let mut children = node.children();
    let base_node = children.next()?;
    let base = lower_expr(prog, &base_node);
    let mut args = Vec::new();
    if let Some(sub_args) = children.next()
        && let Some(arg_list) = sub_args
            .children()
            .find(|c| c.kind() == RSyntaxKind::R_ARGUMENT_LIST)
    {
        for item in lower_arg_list(prog, &arg_list) {
            if let Some(val) = item.value {
                args.push(val);
            }
        }
    }
    Some((base, double_bracket, args))
}

pub(crate) fn lower_subset(
    prog: &mut HirProgram,
    node: &RSyntaxNode,
    range: TextRange,
    double_bracket: bool,
) -> ExprId {
    let mut children = node.children();
    let Some(base_node) = children.next() else {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    };
    let base = lower_expr(prog, &base_node);
    let mut args = Vec::new();
    if let Some(sub_args) = children.next()
        && let Some(arg_list) = sub_args
            .children()
            .find(|c| c.kind() == RSyntaxKind::R_ARGUMENT_LIST)
    {
        for item in lower_arg_list(prog, &arg_list) {
            if let Some(val) = item.value {
                args.push(val);
            }
        }
    }
    prog.alloc_expr(
        range,
        HirExprKind::Subset {
            base,
            double_bracket,
            args,
        },
    )
}

pub(crate) fn lower_arg_list(prog: &mut HirProgram, arg_list: &RSyntaxNode) -> Vec<HirCallArg> {
    let mut out = Vec::new();
    for arg in arg_list
        .children()
        .filter(|c| c.kind() == RSyntaxKind::R_ARGUMENT)
    {
        let mut name = None;
        let mut name_range = None;
        let mut value = None;
        for ch in arg.children() {
            if ch.kind() == RSyntaxKind::R_ARGUMENT_NAME_CLAUSE {
                if let Some(n) = ch.children().next() {
                    name = Some(normalize_node_ident(&n));
                    name_range = Some(n.text_trimmed_range());
                }
            } else {
                value = Some(lower_expr(prog, &ch));
            }
        }
        out.push(HirCallArg {
            name,
            name_range,
            value,
            range: arg.text_trimmed_range(),
        });
    }
    out
}

pub(crate) fn extract_dollar_parts(
    prog: &mut HirProgram,
    node: &RSyntaxNode,
) -> Option<(ExprId, String, TextRange)> {
    let is_dollar = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == RSyntaxKind::DOLLAR);
    if !is_dollar {
        return None;
    }
    let mut children = node.children();
    let base_node = children.next()?;
    let col_node = children.next()?;
    let base = lower_expr(prog, &base_node);
    let col_raw = col_node.text_trimmed().to_string();
    let column = col_raw
        .trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .to_string();
    Some((base, column, col_node.text_trimmed_range()))
}

pub(crate) fn lower_namespace(
    prog: &mut HirProgram,
    node: &RSyntaxNode,
    range: TextRange,
) -> ExprId {
    let mut children = node.children();
    let (Some(pkg_node), Some(sym_node)) = (children.next(), children.next()) else {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    };
    let package = pkg_node
        .text_trimmed()
        .to_string()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .to_string();
    let symbol = sym_node
        .text_trimmed()
        .to_string()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .to_string();
    prog.alloc_expr(range, HirExprKind::NamespaceRef { package, symbol })
}
