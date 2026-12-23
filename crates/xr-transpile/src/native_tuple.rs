//! Multi-output stack `(val, grad)` tuple, 2-pass scalar tail, and fixed-buffer helpers.

use std::collections::BTreeSet;

use xr_hir::{ExprId, HirBinOp, HirExprKind, HirProgram, HirStmt};

use crate::native_expr::slice_raw_source;
use crate::native_stmt::is_numeric_alloc_call;

#[derive(Debug, Clone)]
pub(crate) enum MultiOutKind {
    ScalarTail {
        tail_expr: ExprId,
        accs: BTreeSet<String>,
    },
    Tuple {
        exprs: Vec<ExprId>,
        accs: BTreeSet<String>,
    },
}

impl MultiOutKind {
    pub(crate) fn out_len(&self) -> usize {
        match self {
            Self::ScalarTail { .. } => 1,
            Self::Tuple { exprs, .. } => exprs.len(),
        }
    }

    pub(crate) fn accs(&self) -> &BTreeSet<String> {
        match self {
            Self::ScalarTail { accs, .. } | Self::Tuple { accs, .. } => accs,
        }
    }
}

pub(crate) fn detect_fixed_out_len(
    prog: &HirProgram,
    source: &str,
    body_id: ExprId,
) -> Option<usize> {
    let HirExprKind::Block(stmts) = &prog.expr(body_id).kind else {
        return None;
    };
    for s in stmts {
        if let HirStmt::Expr(eid) = *s
            && let HirExprKind::Assign { value, .. } = &prog.expr(eid).kind
            && is_numeric_alloc_call(prog, *value)
            && let HirExprKind::Call { args, .. } = &prog.expr(*value).kind
            && let Some(arg0) = args.first().and_then(|a| a.value)
        {
            let raw = slice_raw_source(prog, source, arg0);
            if let Ok(k) = raw.trim().trim_end_matches('L').parse::<usize>()
                && (1..=64).contains(&k)
            {
                return Some(k);
            }
        }
    }
    None
}

pub(crate) fn detect_multi_out_return(
    prog: &HirProgram,
    body_id: ExprId,
    params: &[(String, bool)],
) -> Option<MultiOutKind> {
    let param_names: BTreeSet<&str> = params.iter().map(|(n, _)| n.as_str()).collect();
    let stmts = match &prog.expr(body_id).kind {
        HirExprKind::Block(s) => s.as_slice(),
        _ => return None,
    };
    let mut has_for = false;
    let mut has_alloc_or_write = false;
    for s in stmts {
        if let HirStmt::Expr(eid) = *s {
            scan_shape(prog, eid, &mut has_for, &mut has_alloc_or_write);
        }
    }
    if !has_for || has_alloc_or_write {
        return None;
    }
    let last_eid = match stmts.last()? {
        HirStmt::Expr(eid) => *eid,
        _ => return None,
    };
    let inner_eid = match &prog.expr(last_eid).kind {
        HirExprKind::Return(Some(inner)) => *inner,
        _ => last_eid,
    };

    let mut accs = BTreeSet::new();
    for s in stmts {
        if let HirStmt::Expr(eid) = *s {
            collect_loop_add_accs(prog, eid, false, &mut accs);
        }
    }

    if let HirExprKind::Call { callee, args, .. } = &prog.expr(inner_eid).kind
        && let HirExprKind::Ident(cname) = &prog.expr(*callee).kind
        && cname == "c"
        && (2..=64).contains(&args.len())
    {
        let exprs: Vec<ExprId> = args.iter().filter_map(|a| a.value).collect();
        if exprs.len() == args.len() {
            return Some(MultiOutKind::Tuple { exprs, accs });
        }
    }

    if let HirExprKind::Ident(n) = &prog.expr(inner_eid).kind
        && param_names.contains(n.as_str())
    {
        return None;
    }
    Some(MultiOutKind::ScalarTail {
        tail_expr: inner_eid,
        accs,
    })
}

fn scan_shape(prog: &HirProgram, eid: ExprId, has_for: &mut bool, has_alloc_or_write: &mut bool) {
    match &prog.expr(eid).kind {
        HirExprKind::For { body, .. } => {
            *has_for = true;
            scan_shape(prog, *body, has_for, has_alloc_or_write);
        }
        HirExprKind::Assign { value, .. } => {
            if is_numeric_alloc_call(prog, *value) {
                *has_alloc_or_write = true;
            }
            scan_shape(prog, *value, has_for, has_alloc_or_write);
        }
        HirExprKind::AssignSubset { .. } => {
            *has_alloc_or_write = true;
        }
        HirExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            scan_shape(prog, *then_branch, has_for, has_alloc_or_write);
            if let Some(eb) = else_branch {
                scan_shape(prog, *eb, has_for, has_alloc_or_write);
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(sub) = *s {
                    scan_shape(prog, sub, has_for, has_alloc_or_write);
                }
            }
        }
        _ => {}
    }
}

fn collect_loop_add_accs(
    prog: &HirProgram,
    eid: ExprId,
    in_loop: bool,
    accs: &mut BTreeSet<String>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::For { body, .. } | HirExprKind::While { body, .. } => {
            collect_loop_add_accs(prog, *body, true, accs);
        }
        HirExprKind::Assign { target, value, .. } if in_loop => {
            if let HirExprKind::Binary {
                op: HirBinOp::Add,
                lhs,
                rhs,
            } = &prog.expr(*value).kind
                && (matches!(&prog.expr(*lhs).kind, HirExprKind::Ident(n) if n == target)
                    || matches!(&prog.expr(*rhs).kind, HirExprKind::Ident(n) if n == target))
            {
                accs.insert(target.clone());
            }
        }
        HirExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_loop_add_accs(prog, *then_branch, in_loop, accs);
            if let Some(eb) = else_branch {
                collect_loop_add_accs(prog, *eb, in_loop, accs);
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(sub) = *s {
                    collect_loop_add_accs(prog, sub, in_loop, accs);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn collect_matrix_params(
    prog: &HirProgram,
    expr_id: ExprId,
    mats: &mut BTreeSet<String>,
) {
    match &prog.expr(expr_id).kind {
        HirExprKind::Subset { base, args, .. } => {
            if args.len() == 2
                && let HirExprKind::Ident(name) = &prog.expr(*base).kind
            {
                mats.insert(name.clone());
            }
            for a in args {
                collect_matrix_params(prog, *a, mats);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(c) = &prog.expr(*callee).kind
                && matches!(c.as_str(), "nrow" | "ncol")
                && let Some(first) = args.first().and_then(|a| a.value)
                && let HirExprKind::Ident(v) = &prog.expr(first).kind
            {
                mats.insert(v.clone());
            }
            for a in args {
                if let Some(v) = a.value {
                    collect_matrix_params(prog, v, mats);
                }
            }
        }
        HirExprKind::Assign { value, .. } | HirExprKind::Unary { expr: value, .. } => {
            collect_matrix_params(prog, *value, mats);
        }
        HirExprKind::AssignSubset { args, value, .. } => {
            for a in args {
                collect_matrix_params(prog, *a, mats);
            }
            collect_matrix_params(prog, *value, mats);
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            collect_matrix_params(prog, *lhs, mats);
            collect_matrix_params(prog, *rhs, mats);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_matrix_params(prog, *cond, mats);
            collect_matrix_params(prog, *then_branch, mats);
            if let Some(e) = else_branch {
                collect_matrix_params(prog, *e, mats);
            }
        }
        HirExprKind::For { seq, body, .. } | HirExprKind::While { cond: seq, body } => {
            collect_matrix_params(prog, *seq, mats);
            collect_matrix_params(prog, *body, mats);
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    collect_matrix_params(prog, *id, mats);
                }
            }
        }
        HirExprKind::Return(Some(v)) => collect_matrix_params(prog, *v, mats),
        _ => {}
    }
}

pub(crate) fn collect_vector_params(
    prog: &HirProgram,
    expr_id: ExprId,
    vecs: &mut BTreeSet<String>,
) {
    match &prog.expr(expr_id).kind {
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind {
                vecs.insert(name.clone());
            }
            for a in args {
                collect_vector_params(prog, *a, vecs);
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind {
                vecs.insert(name.clone());
            }
            for a in args {
                collect_vector_params(prog, *a, vecs);
            }
            collect_vector_params(prog, *value, vecs);
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(c) = &prog.expr(*callee).kind
                && matches!(c.as_str(), "length" | "seq_along")
                && let Some(first) = args.first().and_then(|a| a.value)
                && let HirExprKind::Ident(v) = &prog.expr(first).kind
            {
                vecs.insert(v.clone());
            }
            for a in args {
                if let Some(v) = a.value {
                    collect_vector_params(prog, v, vecs);
                }
            }
        }
        HirExprKind::Assign { value, .. } | HirExprKind::Unary { expr: value, .. } => {
            collect_vector_params(prog, *value, vecs);
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            collect_vector_params(prog, *lhs, vecs);
            collect_vector_params(prog, *rhs, vecs);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_vector_params(prog, *cond, vecs);
            collect_vector_params(prog, *then_branch, vecs);
            if let Some(e) = else_branch {
                collect_vector_params(prog, *e, vecs);
            }
        }
        HirExprKind::For { seq, body, .. } | HirExprKind::While { cond: seq, body } => {
            collect_vector_params(prog, *seq, vecs);
            collect_vector_params(prog, *body, vecs);
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(id) = s {
                    collect_vector_params(prog, *id, vecs);
                }
            }
        }
        HirExprKind::Return(Some(v)) => collect_vector_params(prog, *v, vecs),
        _ => {}
    }
}
