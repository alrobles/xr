//! Linear `O(N)` CST-to-HIR lowering consuming `xr_syntax::RSyntaxNode`.

use xr_syntax::{RSyntaxKind, RSyntaxNode, SyntaxKind, TextRange};

use crate::contracts_ir::FnContracts;
use crate::hir::{
    ExprId, HirBinOp, HirExprKind, HirLitKind, HirParam, HirProgram, HirStmt, HirUnOp,
};
use crate::lower_contracts::{harvest_body_stopifnot, scan_leading_contract_trivia};
use crate::lower_types::{
    extract_dollar_parts, extract_subset_parts, extract_type_from_annotation, lower_arg_list,
    lower_na_literal, lower_namespace, lower_repeat, lower_subset, lower_type_decl,
    lower_type_expr, lower_while,
};

#[must_use]
pub fn lower_program(root: &RSyntaxNode) -> HirProgram {
    let mut prog = HirProgram::default();
    let root_text = root.text_with_trivia().to_string();
    for child in root.children() {
        if child.kind() == RSyntaxKind::R_STATEMENT_LIST {
            prog.stmts = lower_stmt_list(&mut prog, &child, &root_text);
            break;
        }
    }
    prog
}

fn lower_stmt_list(
    prog: &mut HirProgram,
    list_node: &RSyntaxNode,
    root_text: &str,
) -> Vec<HirStmt> {
    let mut out = Vec::new();
    let mut pending_native: Option<TextRange> = None;
    let mut pending_contracts: Option<FnContracts> = None;
    for child in list_node.children() {
        let trivia = scan_leading_contract_trivia(&child);
        prog.roxygen_contract_tags.extend(trivia.roxygen_tags);
        if let Some(r) = trivia.native_range
            && let Some(prev) = pending_native.replace(r)
        {
            prog.misplaced_native_attrs.push(prev);
        }
        if trivia.native_range.is_some()
            || !trivia.hard_requires.is_empty()
            || !trivia.raw_requires_clauses.is_empty()
            || !trivia.ensures.is_empty()
        {
            pending_contracts = Some(FnContracts {
                hard_requires: trivia.hard_requires,
                raw_requires_clauses: trivia.raw_requires_clauses,
                soft_requires: Vec::new(),
                ensures: trivia.ensures,
                fp_mode: trivia.fp_mode,
                leading_stopifnot_count: 0,
            });
        }
        match child.kind() {
            RSyntaxKind::XR_TYPE_DECL => {
                let raw = child.text_trimmed().to_string();
                if raw.starts_with('@') {
                    if raw.trim() == "@native" {
                        if let Some(prev) = pending_native.replace(child.text_trimmed_range()) {
                            prog.misplaced_native_attrs.push(prev);
                        }
                    } else {
                        if let Some(prev) = pending_native.take() {
                            prog.misplaced_native_attrs.push(prev);
                        }
                        prog.misplaced_native_attrs.push(child.text_trimmed_range());
                    }
                } else {
                    if let Some(prev) = pending_native.take() {
                        prog.misplaced_native_attrs.push(prev);
                    }
                    if let Some(decl) = lower_type_decl(&child) {
                        out.push(decl);
                    }
                }
            }
            RSyntaxKind::XR_TYPE_ANNOTATION => {
                if child.text_trimmed().to_string().trim() == "@native"
                    && let Some(prev) = pending_native.replace(child.text_trimmed_range())
                {
                    prog.misplaced_native_attrs.push(prev);
                }
            }
            RSyntaxKind::R_EXPRESSION_STATEMENT => {
                if let Some(expr_node) = child.children().next() {
                    let id = lower_expr(prog, &expr_node);
                    let mut fc = pending_contracts.take().unwrap_or_default();
                    if let HirExprKind::Assign { value, .. } = &prog.expr(id).kind
                        && matches!(prog.expr(*value).kind, HirExprKind::Function { .. })
                    {
                        let fn_val = *value;
                        harvest_body_stopifnot(prog, root_text, fn_val, &mut fc);
                        if !fc.hard_requires.is_empty()
                            || !fc.raw_requires_clauses.is_empty()
                            || !fc.soft_requires.is_empty()
                            || !fc.ensures.is_empty()
                            || pending_native.is_some()
                        {
                            prog.fn_contracts.push((fn_val, fc));
                        }
                        if let Some(attr_range) = pending_native.take() {
                            prog.native_fns.push((fn_val, attr_range));
                        }
                    } else if let Some(attr_range) = pending_native.take() {
                        prog.misplaced_native_attrs.push(attr_range);
                    }
                    out.push(HirStmt::Expr(id));
                } else if let Some(prev) = pending_native.take() {
                    prog.misplaced_native_attrs.push(prev);
                }
            }
            RSyntaxKind::R_EMPTY_STATEMENT => {}
            _ => {
                let id = lower_expr(prog, &child);
                if let Some(attr_range) = pending_native.take() {
                    if let HirExprKind::Assign { value, .. } = &prog.expr(id).kind
                        && matches!(prog.expr(*value).kind, HirExprKind::Function { .. })
                    {
                        prog.native_fns.push((*value, attr_range));
                    } else {
                        prog.misplaced_native_attrs.push(attr_range);
                    }
                }
                out.push(HirStmt::Expr(id));
            }
        }
    }
    if let Some(r) = pending_native {
        prog.misplaced_native_attrs.push(r);
    }
    out
}

/// Normalizes an R identifier or operator token by stripping surrounding backticks.
#[must_use]
pub fn normalize_ident(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('`') && trimmed.ends_with('`') {
        trimmed[1..trimmed.len() - 1].replace("``", "`")
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn normalize_node_ident(node: &RSyntaxNode) -> String {
    normalize_ident(&node.text_trimmed().to_string())
}

pub(crate) fn lower_expr(prog: &mut HirProgram, node: &RSyntaxNode) -> ExprId {
    let range = node.text_trimmed_range();
    match node.kind() {
        RSyntaxKind::R_IDENTIFIER => {
            let name = normalize_node_ident(node);
            let kind = if name == "_" {
                HirExprKind::Placeholder
            } else {
                HirExprKind::Ident(name)
            };
            prog.alloc_expr(range, kind)
        }
        RSyntaxKind::R_INTEGER_VALUE => prog.alloc_expr(
            range,
            HirExprKind::Literal(HirLitKind::Int { is_na: false }),
        ),
        RSyntaxKind::R_DOUBLE_VALUE | RSyntaxKind::R_COMPLEX_VALUE => prog.alloc_expr(
            range,
            HirExprKind::Literal(HirLitKind::Double {
                is_na_or_nan: false,
                is_inf: false,
            }),
        ),
        RSyntaxKind::R_TRUE_EXPRESSION | RSyntaxKind::R_FALSE_EXPRESSION => prog.alloc_expr(
            range,
            HirExprKind::Literal(HirLitKind::Logical { is_na: false }),
        ),
        RSyntaxKind::R_STRING_VALUE => prog.alloc_expr(
            range,
            HirExprKind::Literal(HirLitKind::Str { is_na: false }),
        ),
        RSyntaxKind::R_NULL_EXPRESSION => {
            prog.alloc_expr(range, HirExprKind::Literal(HirLitKind::Null))
        }
        RSyntaxKind::R_INF_EXPRESSION => prog.alloc_expr(
            range,
            HirExprKind::Literal(HirLitKind::Double {
                is_na_or_nan: false,
                is_inf: true,
            }),
        ),
        RSyntaxKind::R_NAN_EXPRESSION => prog.alloc_expr(
            range,
            HirExprKind::Literal(HirLitKind::Double {
                is_na_or_nan: true,
                is_inf: false,
            }),
        ),
        RSyntaxKind::R_NA_EXPRESSION => lower_na_literal(prog, node, range),
        RSyntaxKind::R_PARENTHESIZED_EXPRESSION => {
            if let Some(inner) = node.children().next() {
                lower_expr(prog, &inner)
            } else {
                prog.alloc_expr(range, HirExprKind::Dynamic)
            }
        }
        RSyntaxKind::R_BRACED_STATEMENTS => {
            let root_text = node.text_with_trivia().to_string();
            let stmts = node
                .children()
                .find(|c| c.kind() == RSyntaxKind::R_STATEMENT_LIST)
                .map(|sl| lower_stmt_list(prog, &sl, &root_text))
                .unwrap_or_default();
            prog.alloc_expr(range, HirExprKind::Block(stmts))
        }
        RSyntaxKind::R_UNARY_EXPRESSION => lower_unary(prog, node, range),
        RSyntaxKind::R_BINARY_EXPRESSION => lower_binary(prog, node, range),
        RSyntaxKind::XR_LOCAL_TYPE_BIND => lower_local_bind(prog, node, range),
        RSyntaxKind::R_FUNCTION_DEFINITION => lower_function(prog, node, range),
        RSyntaxKind::R_IF_STATEMENT => lower_if(prog, node, range),
        RSyntaxKind::R_FOR_STATEMENT => lower_for(prog, node, range),
        RSyntaxKind::R_WHILE_STATEMENT => lower_while(prog, node, range),
        RSyntaxKind::R_REPEAT_STATEMENT => lower_repeat(prog, node, range),
        RSyntaxKind::R_BREAK_EXPRESSION => prog.alloc_expr(range, HirExprKind::Break),
        RSyntaxKind::R_NEXT_EXPRESSION => prog.alloc_expr(range, HirExprKind::Next),
        RSyntaxKind::R_EXTRACT_EXPRESSION => lower_extract(prog, node, range),
        RSyntaxKind::R_NAMESPACE_EXPRESSION => lower_namespace(prog, node, range),
        RSyntaxKind::R_CALL => lower_call(prog, node, range),
        RSyntaxKind::R_SUBSET => lower_subset(prog, node, range, false),
        RSyntaxKind::R_SUBSET2 => lower_subset(prog, node, range, true),
        _ => prog.alloc_expr(range, HirExprKind::Dynamic),
    }
}

fn lower_unary(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let op_tok = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map(|t| t.kind());
    let Some(arg_node) = node.children().next() else {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    };
    let arg_id = lower_expr(prog, &arg_node);
    match op_tok {
        Some(RSyntaxKind::TILDE) => prog.alloc_expr(
            range,
            HirExprKind::FormulaLit {
                lhs: None,
                rhs: arg_id,
            },
        ),
        Some(RSyntaxKind::BANG) => prog.alloc_expr(
            range,
            HirExprKind::Unary {
                op: HirUnOp::Not,
                expr: arg_id,
            },
        ),
        Some(RSyntaxKind::MINUS) => prog.alloc_expr(
            range,
            HirExprKind::Unary {
                op: HirUnOp::Neg,
                expr: arg_id,
            },
        ),
        Some(RSyntaxKind::PLUS) => prog.alloc_expr(
            range,
            HirExprKind::Unary {
                op: HirUnOp::Pos,
                expr: arg_id,
            },
        ),
        _ => prog.alloc_expr(
            range,
            HirExprKind::Unary {
                op: HirUnOp::Help,
                expr: arg_id,
            },
        ),
    }
}

fn lower_binary(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut children = node.children();
    let (Some(lhs_node), Some(rhs_node)) = (children.next(), children.next()) else {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    };
    let op_tok = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia());
    let op_kind = op_tok.as_ref().map(|t| t.kind());
    let op_text = op_tok.as_ref().map(|t| t.text_trimmed());
    let op_range = op_tok.as_ref().map_or(range, |t| t.text_trimmed_range());

    let lhs = lower_expr(prog, &lhs_node);
    let rhs = lower_expr(prog, &rhs_node);

    match op_kind {
        Some(RSyntaxKind::ASSIGN | RSyntaxKind::EQUAL) => {
            if lhs_node.kind() == RSyntaxKind::R_IDENTIFIER {
                prog.alloc_expr(
                    range,
                    HirExprKind::Assign {
                        target: normalize_node_ident(&lhs_node),
                        target_range: lhs_node.text_trimmed_range(),
                        ascribed: None,
                        value: rhs,
                    },
                )
            } else if lhs_node.kind() == RSyntaxKind::R_EXTRACT_EXPRESSION
                && let Some((base_id, column, col_range)) = extract_dollar_parts(prog, &lhs_node)
            {
                prog.alloc_expr(
                    range,
                    HirExprKind::AssignColumn {
                        base: base_id,
                        column,
                        col_range,
                        value: rhs,
                    },
                )
            } else if let Some((base, double_bracket, args)) = extract_subset_parts(prog, &lhs_node)
            {
                prog.alloc_expr(
                    range,
                    HirExprKind::AssignSubset {
                        base,
                        double_bracket,
                        args,
                        value: rhs,
                    },
                )
            } else {
                prog.alloc_expr(
                    range,
                    HirExprKind::Binary {
                        op: HirBinOp::Other,
                        lhs,
                        rhs,
                    },
                )
            }
        }
        Some(RSyntaxKind::SUPER_ASSIGN) => {
            if lhs_node.kind() == RSyntaxKind::R_IDENTIFIER {
                prog.alloc_expr(
                    range,
                    HirExprKind::SuperAssign {
                        target: normalize_node_ident(&lhs_node),
                        target_range: lhs_node.text_trimmed_range(),
                        value: rhs,
                    },
                )
            } else if lhs_node.kind() == RSyntaxKind::R_EXTRACT_EXPRESSION
                && let Some((base_id, column, col_range)) = extract_dollar_parts(prog, &lhs_node)
            {
                prog.alloc_expr(
                    range,
                    HirExprKind::AssignColumn {
                        base: base_id,
                        column,
                        col_range,
                        value: rhs,
                    },
                )
            } else if let Some((base, double_bracket, args)) = extract_subset_parts(prog, &lhs_node)
            {
                prog.alloc_expr(
                    range,
                    HirExprKind::AssignSubset {
                        base,
                        double_bracket,
                        args,
                        value: rhs,
                    },
                )
            } else {
                prog.alloc_expr(
                    range,
                    HirExprKind::Binary {
                        op: HirBinOp::Other,
                        lhs,
                        rhs,
                    },
                )
            }
        }
        Some(RSyntaxKind::ASSIGN_RIGHT | RSyntaxKind::SUPER_ASSIGN_RIGHT) => {
            if rhs_node.kind() == RSyntaxKind::R_IDENTIFIER {
                let target = normalize_node_ident(&rhs_node);
                let target_range = rhs_node.text_trimmed_range();
                let kind = if op_kind == Some(RSyntaxKind::SUPER_ASSIGN_RIGHT) {
                    HirExprKind::SuperAssign {
                        target,
                        target_range,
                        value: lhs,
                    }
                } else {
                    HirExprKind::Assign {
                        target,
                        target_range,
                        ascribed: None,
                        value: lhs,
                    }
                };
                prog.alloc_expr(range, kind)
            } else if let Some((base, double_bracket, args)) = extract_subset_parts(prog, &lhs_node)
            {
                prog.alloc_expr(
                    range,
                    HirExprKind::AssignSubset {
                        base,
                        double_bracket,
                        args,
                        value: rhs,
                    },
                )
            } else {
                prog.alloc_expr(
                    range,
                    HirExprKind::Binary {
                        op: HirBinOp::Other,
                        lhs,
                        rhs,
                    },
                )
            }
        }
        Some(RSyntaxKind::PIPE) => prog.alloc_expr(
            range,
            HirExprKind::Pipe {
                lhs,
                rhs,
                pipe_range: op_range,
            },
        ),
        Some(RSyntaxKind::TILDE) => prog.alloc_expr(
            range,
            HirExprKind::FormulaLit {
                lhs: Some(lhs),
                rhs,
            },
        ),
        Some(RSyntaxKind::PLUS) => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Add,
                lhs,
                rhs,
            },
        ),
        Some(RSyntaxKind::MINUS) => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Sub,
                lhs,
                rhs,
            },
        ),
        Some(RSyntaxKind::MULTIPLY) => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Mul,
                lhs,
                rhs,
            },
        ),
        Some(RSyntaxKind::DIVIDE) => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Div,
                lhs,
                rhs,
            },
        ),
        Some(RSyntaxKind::EXPONENTIATE | RSyntaxKind::EXPONENTIATE2) => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Pow,
                lhs,
                rhs,
            },
        ),
        Some(
            RSyntaxKind::EQUAL2
            | RSyntaxKind::NOT_EQUAL
            | RSyntaxKind::LESS_THAN
            | RSyntaxKind::LESS_THAN_OR_EQUAL_TO
            | RSyntaxKind::GREATER_THAN
            | RSyntaxKind::GREATER_THAN_OR_EQUAL_TO,
        ) => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Cmp,
                lhs,
                rhs,
            },
        ),
        Some(RSyntaxKind::AND | RSyntaxKind::AND2 | RSyntaxKind::OR | RSyntaxKind::OR2) => prog
            .alloc_expr(
                range,
                HirExprKind::Binary {
                    op: HirBinOp::Logic,
                    lhs,
                    rhs,
                },
            ),
        _ if op_text == Some(":") => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Seq,
                lhs,
                rhs,
            },
        ),
        _ if op_text == Some("%*%") => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::MatMul,
                lhs,
                rhs,
            },
        ),
        _ => prog.alloc_expr(
            range,
            HirExprKind::Binary {
                op: HirBinOp::Other,
                lhs,
                rhs,
            },
        ),
    }
}

fn lower_local_bind(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut target = String::new();
    let mut target_range = range;
    let mut ascribed = None;
    let mut rhs_node = None;

    for child in node.children() {
        match child.kind() {
            RSyntaxKind::R_IDENTIFIER if target.is_empty() => {
                target = normalize_node_ident(&child);
                target_range = child.text_trimmed_range();
            }
            RSyntaxKind::XR_TYPE_ANNOTATION => {
                ascribed = extract_type_from_annotation(&child);
            }
            _ => rhs_node = Some(child),
        }
    }

    let value = rhs_node
        .map(|n| lower_expr(prog, &n))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    prog.alloc_expr(
        range,
        HirExprKind::Assign {
            target,
            target_range,
            ascribed,
            value,
        },
    )
}

fn lower_function(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut params = Vec::new();
    let mut ret_type = None;
    let mut body_node = None;

    for child in node.children() {
        match child.kind() {
            RSyntaxKind::R_PARAMETERS => {
                if let Some(plist) = child
                    .children()
                    .find(|c| c.kind() == RSyntaxKind::R_PARAMETER_LIST)
                {
                    for p in plist
                        .children()
                        .filter(|c| c.kind() == RSyntaxKind::R_PARAMETER)
                    {
                        params.push(lower_param(prog, &p));
                    }
                }
            }
            RSyntaxKind::XR_TYPE_ANNOTATION => {
                ret_type = extract_type_from_annotation(&child);
            }
            _ => body_node = Some(child),
        }
    }

    let body = body_node
        .map(|b| lower_expr(prog, &b))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    prog.alloc_expr(
        range,
        HirExprKind::Function {
            params,
            ret_type,
            body,
        },
    )
}

fn lower_param(prog: &mut HirProgram, node: &RSyntaxNode) -> HirParam {
    let mut name = String::new();
    let mut name_range = node.text_trimmed_range();
    let mut is_dots = false;
    let mut ty = None;
    let mut default = None;

    for child in node.children() {
        match child.kind() {
            RSyntaxKind::R_IDENTIFIER | RSyntaxKind::R_DOT_DOT_I => {
                name = normalize_node_ident(&child);
                name_range = child.text_trimmed_range();
            }
            RSyntaxKind::R_DOTS => {
                name = "...".to_string();
                name_range = child.text_trimmed_range();
                is_dots = true;
            }
            RSyntaxKind::XR_TYPE_ANNOTATION => {
                ty = extract_type_from_annotation(&child);
            }
            RSyntaxKind::R_PARAMETER_DEFAULT => {
                if let Some(val) = child.children().next() {
                    default = Some(lower_expr(prog, &val));
                }
            }
            _ => {}
        }
    }

    HirParam {
        name,
        name_range,
        ty,
        default,
        is_dots,
    }
}

fn lower_if(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut children = node.children();
    let cond = children
        .next()
        .map(|c| lower_expr(prog, &c))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    let then_branch = children
        .next()
        .map(|c| lower_expr(prog, &c))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    let else_branch = children
        .next()
        .and_then(|else_clause| else_clause.children().next())
        .map(|c| lower_expr(prog, &c));

    prog.alloc_expr(
        range,
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        },
    )
}

fn lower_for(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut var = String::new();
    let mut var_type = None;
    let mut exprs = Vec::new();

    for child in node.children() {
        match child.kind() {
            RSyntaxKind::R_IDENTIFIER | RSyntaxKind::R_DOTS | RSyntaxKind::R_DOT_DOT_I
                if var.is_empty() =>
            {
                var = normalize_node_ident(&child);
            }
            RSyntaxKind::XR_TYPE_ANNOTATION => {
                var_type = extract_type_from_annotation(&child);
            }
            _ => exprs.push(child),
        }
    }

    let seq = exprs
        .first()
        .map(|n| lower_expr(prog, n))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    let body = exprs
        .get(1)
        .map(|n| lower_expr(prog, n))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));

    prog.alloc_expr(
        range,
        HirExprKind::For {
            var,
            var_type,
            seq,
            body,
        },
    )
}

fn lower_extract(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let is_dollar = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == RSyntaxKind::DOLLAR);
    let mut children = node.children();
    let Some(base_node) = children.next() else {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    };
    let base = lower_expr(prog, &base_node);
    if !is_dollar {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    }
    let Some(col_node) = children.next() else {
        return prog.alloc_expr(range, HirExprKind::Dynamic);
    };
    let col_raw = col_node.text_trimmed().to_string();
    let column = col_raw
        .trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .to_string();
    prog.alloc_expr(
        range,
        HirExprKind::ExtractDollar {
            base,
            column,
            col_range: col_node.text_trimmed_range(),
        },
    )
}

fn lower_call(prog: &mut HirProgram, node: &RSyntaxNode, range: TextRange) -> ExprId {
    let mut callee_node = None;
    let mut type_args = Vec::new();
    let mut args = Vec::new();

    for child in node.children() {
        match child.kind() {
            RSyntaxKind::XR_TURBOFISH_TYPE_ARGS => {
                type_args = child
                    .children()
                    .filter(|c| c.kind() == RSyntaxKind::XR_TYPE_EXPR)
                    .map(|c| lower_type_expr(&c))
                    .collect();
            }
            RSyntaxKind::R_CALL_ARGUMENTS => {
                if let Some(arg_list) = child
                    .children()
                    .find(|c| c.kind() == RSyntaxKind::R_ARGUMENT_LIST)
                {
                    args = lower_arg_list(prog, &arg_list);
                }
            }
            _ => callee_node = Some(child),
        }
    }

    let callee = callee_node
        .map(|n| lower_expr(prog, &n))
        .unwrap_or_else(|| prog.alloc_expr(range, HirExprKind::Dynamic));
    if type_args.is_empty()
        && let HirExprKind::Ident(ref name) = prog.expr(callee).kind
        && name == "return"
    {
        let ret_val = args.first().and_then(|a| a.value);
        return prog.alloc_expr(range, HirExprKind::Return(ret_val));
    }
    prog.alloc_expr(
        range,
        HirExprKind::Call {
            callee,
            type_args,
            args,
        },
    )
}
