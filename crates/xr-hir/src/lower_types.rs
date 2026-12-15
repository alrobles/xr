//! Type-expression CST-to-HIR lowering for `xr` (`DataFrame<{...}>`, `Formula<...>`, `Scoped<...>`).

use xr_syntax::{RSyntaxKind, RSyntaxNode, RSyntaxToken, SyntaxKind, TextRange};

use crate::hir::{HirStmt, HirTypeExpr};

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
            _ => {}
        }
    }

    let child_types: Vec<HirTypeExpr> = node
        .children()
        .filter(|c| c.kind() == RSyntaxKind::XR_TYPE_EXPR)
        .map(|c| lower_type_expr(&c))
        .collect();

    let base = if let Some(schema) = node
        .children()
        .find(|c| c.kind() == RSyntaxKind::XR_ROW_SCHEMA)
    {
        lower_row_schema(&schema, range)
    } else if has_null_kw {
        HirTypeExpr::Null(range)
    } else {
        match ident_name.as_deref() {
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
    } else {
        base
    }
}

fn lower_row_schema(schema: &RSyntaxNode, range: TextRange) -> HirTypeExpr {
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

    HirTypeExpr::DataFrame {
        fields,
        open_tail,
        range,
    }
}
