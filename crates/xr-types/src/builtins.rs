//! Builtin constructor & container type inference for zero-annotation R ergonomics
//! (`data.frame`, `matrix`, `c`, `subset`, `head`, `tail`, `cbind`, `t`, `solve`).

use xr_hir::{ExprId, HirBinOp, HirCallArg, HirExprKind, HirProgram};
use xr_syntax::TextRange;

use crate::types::{NaRefinement, RowSchema, XrType};

pub(crate) fn collect_formula_idents(
    prog: &HirProgram,
    expr_id: ExprId,
    out: &mut Vec<(String, TextRange)>,
) {
    let expr = prog.expr(expr_id);
    match &expr.kind {
        HirExprKind::Ident(name) => {
            if name != "." {
                out.push((name.clone(), expr.range));
            }
        }
        HirExprKind::FormulaLit { lhs, rhs } => {
            if let Some(l) = lhs {
                collect_formula_idents(prog, *l, out);
            }
            collect_formula_idents(prog, *rhs, out);
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            collect_formula_idents(prog, *lhs, out);
            collect_formula_idents(prog, *rhs, out);
        }
        HirExprKind::Unary { expr: inner, .. } => {
            collect_formula_idents(prog, *inner, out);
        }
        HirExprKind::Call { args, .. } => {
            for a in args {
                if let Some(v) = a.value {
                    collect_formula_idents(prog, v, out);
                }
            }
        }
        _ => {}
    }
}

fn effective_num_ref(ty: &XrType) -> NaRefinement {
    match ty {
        XrType::Numeric(r) => *r,
        XrType::Integer(r) | XrType::Logical(r) if r.has_no_na() => NaRefinement::Finite,
        XrType::Matrix(inner) => effective_num_ref(inner),
        _ => NaRefinement::MayContainNa,
    }
}

#[must_use]
pub(crate) fn infer_binary_type(op: HirBinOp, lty: &XrType, rty: &XrType) -> XrType {
    let lref = effective_num_ref(lty);
    let rref = effective_num_ref(rty);
    // Sound IEEE-754 arithmetic:
    // - NoNa +- NoNa can produce Inf - Inf = NaN -> MayContainNa
    // - Finite +- Finite overflows to +-Inf, never NaN -> NoNa
    let add_sub_na = match (lref, rref) {
        (NaRefinement::Finite, NaRefinement::Finite)
        | (NaRefinement::Finite, NaRefinement::NoNa)
        | (NaRefinement::NoNa, NaRefinement::Finite) => NaRefinement::NoNa,
        _ => NaRefinement::MayContainNa,
    };
    // - 0.0 * Inf = NaN, so Finite * NoNa -> MayContainNa; Finite * Finite -> NoNa
    let mul_na = match (lref, rref) {
        (NaRefinement::Finite, NaRefinement::Finite) => NaRefinement::NoNa,
        _ => NaRefinement::MayContainNa,
    };
    let seq_na = if lty.requires_no_na() && rty.requires_no_na() {
        NaRefinement::NoNa
    } else {
        NaRefinement::MayContainNa
    };
    match op {
        HirBinOp::Div => {
            if matches!(lty, XrType::Matrix(_)) || matches!(rty, XrType::Matrix(_)) {
                XrType::Matrix(Box::new(XrType::Numeric(NaRefinement::MayContainNa)))
            } else {
                XrType::Numeric(NaRefinement::MayContainNa)
            }
        }
        HirBinOp::Add | HirBinOp::Sub => {
            if matches!(lty, XrType::Matrix(_)) || matches!(rty, XrType::Matrix(_)) {
                XrType::Matrix(Box::new(XrType::Numeric(add_sub_na)))
            } else {
                match (lty, rty) {
                    (XrType::Integer(_), XrType::Integer(_)) => {
                        XrType::Integer(NaRefinement::MayContainNa)
                    }
                    (
                        XrType::Numeric(_),
                        XrType::Numeric(_) | XrType::Integer(_) | XrType::Logical(_),
                    )
                    | (XrType::Integer(_) | XrType::Logical(_), XrType::Numeric(_)) => {
                        XrType::Numeric(add_sub_na)
                    }
                    _ => XrType::Dynamic,
                }
            }
        }
        HirBinOp::Mul => {
            if matches!(lty, XrType::Matrix(_)) || matches!(rty, XrType::Matrix(_)) {
                XrType::Matrix(Box::new(XrType::Numeric(mul_na)))
            } else {
                match (lty, rty) {
                    (XrType::Integer(_), XrType::Integer(_)) => {
                        XrType::Integer(NaRefinement::MayContainNa)
                    }
                    (
                        XrType::Numeric(_),
                        XrType::Numeric(_) | XrType::Integer(_) | XrType::Logical(_),
                    )
                    | (XrType::Integer(_) | XrType::Logical(_), XrType::Numeric(_)) => {
                        XrType::Numeric(mul_na)
                    }
                    _ => XrType::Dynamic,
                }
            }
        }
        HirBinOp::Seq => match (lty, rty) {
            (XrType::Integer(_), XrType::Integer(_)) => XrType::Integer(seq_na),
            _ => XrType::Numeric(NaRefinement::MayContainNa),
        },
        HirBinOp::MatMul => XrType::Matrix(Box::new(XrType::Numeric(NaRefinement::MayContainNa))),
        HirBinOp::Pow => XrType::Numeric(NaRefinement::MayContainNa),
        HirBinOp::Cmp | HirBinOp::Logic => XrType::Logical(NaRefinement::MayContainNa),
        HirBinOp::Other => XrType::Dynamic,
    }
}

/// Infers refined container/vector types for core base R constructors without
/// requiring explicit `<: DataFrame<{...}>` or matrix annotations.
#[must_use]
pub(crate) fn infer_builtin_call(
    name: &str,
    arg_types: &[(Option<String>, XrType, TextRange)],
    raw_args: &[HirCallArg],
    prog: &HirProgram,
    source: &str,
    pipe_lhs: Option<&XrType>,
) -> Option<XrType> {
    match name {
        "data.frame" => infer_data_frame(arg_types, raw_args, prog),
        "list" => infer_list(arg_types, raw_args, prog),
        "structure" => infer_structure(arg_types, raw_args, prog, source),
        "c" => Some(infer_c_vector(arg_types)),
        "numeric" | "double" => Some(XrType::Numeric(NaRefinement::Finite)),
        "integer" | "length" | "seq_along" | "seq_len" => Some(XrType::Integer(NaRefinement::NoNa)),
        "logical" => Some(XrType::Logical(NaRefinement::NoNa)),
        "matrix" => Some(infer_matrix(arg_types)),
        "diag" => Some(XrType::Matrix(Box::new(XrType::Numeric(
            NaRefinement::NoNa,
        )))),
        "t" => infer_transpose(arg_types, pipe_lhs),
        "solve" => Some(XrType::Matrix(Box::new(XrType::Numeric(
            NaRefinement::MayContainNa,
        )))),
        "crossprod" | "tcrossprod" => Some(XrType::Matrix(Box::new(XrType::Numeric(
            NaRefinement::MayContainNa,
        )))),
        "subset" | "head" | "tail" => infer_data_preserving(arg_types, pipe_lhs),
        "cbind" => infer_cbind(arg_types, raw_args, prog),
        _ => None,
    }
}

fn infer_list(
    arg_types: &[(Option<String>, XrType, TextRange)],
    raw_args: &[HirCallArg],
    prog: &HirProgram,
) -> Option<XrType> {
    let has_named = arg_types.iter().any(|(n, _, _)| n.is_some());
    if !has_named {
        return Some(XrType::Dynamic);
    }
    let mut fields = Vec::new();
    let mut open = false;
    for (idx, (arg_name, arg_ty, _)) in arg_types.iter().enumerate() {
        if let Some(n) = arg_name {
            fields.push((n.clone(), arg_ty.clone()));
        } else {
            open = true;
            if let Some(raw) = raw_args.get(idx)
                && let Some(val_id) = raw.value
                && matches!(prog.expr(val_id).kind, HirExprKind::Ident(ref s) if s == "...")
            {
                open = true;
            }
        }
    }
    Some(XrType::Record {
        s3_class: None,
        schema: RowSchema {
            fields,
            open_row_var: open.then_some(None),
        },
    })
}

fn infer_structure(
    arg_types: &[(Option<String>, XrType, TextRange)],
    raw_args: &[HirCallArg],
    prog: &HirProgram,
    source: &str,
) -> Option<XrType> {
    let base_ty = arg_types
        .iter()
        .find(|(n, _, _)| n.as_deref() == Some(".Data") || n.is_none())
        .map(|(_, ty, _)| ty.clone())
        .unwrap_or(XrType::Dynamic);
    let class_idx = raw_args
        .iter()
        .position(|a| a.name.as_deref() == Some("class"));
    let s3_class = class_idx
        .and_then(|idx| raw_args.get(idx)?.value)
        .and_then(|eid| extract_first_string_lit(prog, source, eid));

    if let Some(cls) = s3_class {
        let schema = match base_ty {
            XrType::Record { schema, .. } => schema,
            XrType::DataFrame(schema) => schema,
            _ => RowSchema {
                fields: Vec::new(),
                open_row_var: Some(None),
            },
        };
        return Some(XrType::Record {
            s3_class: Some(cls),
            schema,
        });
    }
    Some(base_ty)
}

fn extract_first_string_lit(
    prog: &HirProgram,
    source: &str,
    eid: xr_hir::ExprId,
) -> Option<String> {
    let expr = prog.expr(eid);
    match &expr.kind {
        HirExprKind::Literal(xr_hir::HirLitKind::Str { is_na: false }) => {
            unquote_literal(source, expr.range)
        }
        HirExprKind::Call { callee, args, .. } if matches!(&prog.expr(*callee).kind, HirExprKind::Ident(n) if n == "c") => {
            args.first()
                .and_then(|a| a.value)
                .and_then(|v| extract_first_string_lit(prog, source, v))
        }
        _ => None,
    }
}

fn unquote_literal(source: &str, range: TextRange) -> Option<String> {
    let raw = source
        .get(usize::from(range.start())..usize::from(range.end()))?
        .trim();
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
    (!inner.is_empty()).then(|| inner.to_string())
}

fn infer_data_frame(
    arg_types: &[(Option<String>, XrType, TextRange)],
    raw_args: &[HirCallArg],
    prog: &HirProgram,
) -> Option<XrType> {
    let mut fields = Vec::new();
    for (idx, (arg_name, arg_ty, _)) in arg_types.iter().enumerate() {
        let col_name = if let Some(n) = arg_name {
            if matches!(
                n.as_str(),
                "stringsAsFactors" | "row.names" | "check.rows" | "check.names"
            ) {
                continue;
            }
            n.clone()
        } else if let Some(raw) = raw_args.get(idx)
            && let Some(val_id) = raw.value
            && let HirExprKind::Ident(ident) = &prog.expr(val_id).kind
        {
            ident.clone()
        } else {
            format!("V{}", idx + 1)
        };
        fields.push((col_name, arg_ty.clone()));
    }
    Some(XrType::DataFrame(RowSchema {
        fields,
        open_row_var: None,
    }))
}

fn infer_c_vector(arg_types: &[(Option<String>, XrType, TextRange)]) -> XrType {
    if arg_types.is_empty() {
        return XrType::Null;
    }
    let all_no_na = arg_types.iter().all(|(_, ty, _)| ty.requires_no_na());
    let non_num_ref = if all_no_na {
        NaRefinement::NoNa
    } else {
        NaRefinement::MayContainNa
    };
    let num_ref = arg_types
        .iter()
        .map(|(_, ty, _)| effective_num_ref(ty))
        .fold(NaRefinement::Finite, |a, b| a.join(b));

    let mut has_int = false;
    let mut has_num = false;
    let mut has_char = false;
    let mut has_logi = false;
    let mut has_other = false;

    for (_, ty, _) in arg_types {
        match ty {
            XrType::Integer(_) => has_int = true,
            XrType::Numeric(_) => has_num = true,
            XrType::Character(_) => has_char = true,
            XrType::Logical(_) => has_logi = true,
            _ => has_other = true,
        }
    }

    if has_other {
        XrType::Dynamic
    } else if has_char {
        XrType::Character(non_num_ref)
    } else if has_num {
        XrType::Numeric(num_ref)
    } else if has_int {
        XrType::Integer(non_num_ref)
    } else if has_logi {
        XrType::Logical(non_num_ref)
    } else {
        XrType::Dynamic
    }
}

fn infer_matrix(arg_types: &[(Option<String>, XrType, TextRange)]) -> XrType {
    let data_ty = arg_types
        .iter()
        .find(|(name, _, _)| name.as_deref() == Some("data"))
        .or_else(|| arg_types.iter().find(|(name, _, _)| name.is_none()))
        .map(|(_, ty, _)| ty.clone())
        .unwrap_or(XrType::Logical(NaRefinement::MayContainNa));

    let elem_ty = match data_ty {
        XrType::Matrix(inner) => *inner,
        XrType::Dynamic => XrType::Numeric(NaRefinement::MayContainNa),
        other => other,
    };
    XrType::Matrix(Box::new(elem_ty))
}

fn infer_transpose(
    arg_types: &[(Option<String>, XrType, TextRange)],
    pipe_lhs: Option<&XrType>,
) -> Option<XrType> {
    let first = arg_types
        .iter()
        .find(|(n, _, _)| n.as_deref() == Some("x") || n.is_none())
        .map(|(_, ty, _)| ty)
        .or(pipe_lhs)?;
    match first {
        XrType::Matrix(inner) => Some(XrType::Matrix(inner.clone())),
        _ => Some(XrType::Matrix(Box::new(XrType::Numeric(
            NaRefinement::MayContainNa,
        )))),
    }
}

fn infer_data_preserving(
    arg_types: &[(Option<String>, XrType, TextRange)],
    pipe_lhs: Option<&XrType>,
) -> Option<XrType> {
    let target = arg_types
        .iter()
        .find(|(n, _, _)| n.as_deref() == Some("x"))
        .or_else(|| arg_types.first())
        .map(|(_, ty, _)| ty.clone())
        .or_else(|| pipe_lhs.cloned())?;
    match target {
        XrType::DataFrame(_) | XrType::Matrix(_) => Some(target),
        _ => None,
    }
}

fn infer_cbind(
    arg_types: &[(Option<String>, XrType, TextRange)],
    raw_args: &[HirCallArg],
    prog: &HirProgram,
) -> Option<XrType> {
    if arg_types.is_empty() {
        return None;
    }
    let has_df = arg_types
        .iter()
        .any(|(_, ty, _)| matches!(ty, XrType::DataFrame(_)));
    if has_df {
        let mut fields = Vec::new();
        let mut open = false;
        for (idx, (name, ty, _)) in arg_types.iter().enumerate() {
            match ty {
                XrType::DataFrame(schema) => {
                    fields.extend(schema.fields.clone());
                    if schema.open_row_var.is_some() {
                        open = true;
                    }
                }
                other => {
                    let col = if let Some(n) = name {
                        n.clone()
                    } else if let Some(raw) = raw_args.get(idx)
                        && let Some(val_id) = raw.value
                        && let HirExprKind::Ident(ident) = &prog.expr(val_id).kind
                    {
                        ident.clone()
                    } else {
                        format!("V{}", idx + 1)
                    };
                    fields.push((col, other.clone()));
                }
            }
        }
        return Some(XrType::DataFrame(RowSchema {
            fields,
            open_row_var: open.then_some(None),
        }));
    }
    Some(XrType::Matrix(Box::new(XrType::Numeric(
        NaRefinement::MayContainNa,
    ))))
}
