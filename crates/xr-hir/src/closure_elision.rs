//! Interprocedural closure invariant propagation for `.xr_unchk_<fn>` elision.

use std::collections::{BTreeMap, BTreeSet};

use xr_syntax::TextRange;

use crate::contract_solver::DimUf;
use crate::ensures_chain::{
    CallerFacts, ElidedCallSite, FnSummary, type_is_finite, type_is_int, type_is_nona, walk_expr,
};
use crate::hir::{ExprId, HirExprKind, HirLitKind, HirParam, HirProgram, HirStmt, HirUnOp};

pub(crate) fn collect_mutated_idents(prog: &HirProgram, eid: ExprId, out: &mut BTreeSet<String>) {
    match &prog.expr(eid).kind {
        HirExprKind::Assign { target, value, .. }
        | HirExprKind::SuperAssign { target, value, .. } => {
            out.insert(target.clone());
            collect_mutated_idents(prog, *value, out);
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind {
                out.insert(name.clone());
            }
            for a in args {
                collect_mutated_idents(prog, *a, out);
            }
            collect_mutated_idents(prog, *value, out);
        }
        HirExprKind::For { var, seq, body, .. } => {
            out.insert(var.clone());
            collect_mutated_idents(prog, *seq, out);
            collect_mutated_idents(prog, *body, out);
        }
        HirExprKind::While { cond, body } => {
            collect_mutated_idents(prog, *cond, out);
            collect_mutated_idents(prog, *body, out);
        }
        HirExprKind::Repeat { body } | HirExprKind::Unary { expr: body, .. } => {
            collect_mutated_idents(prog, *body, out);
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            collect_mutated_idents(prog, *lhs, out);
            collect_mutated_idents(prog, *rhs, out);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_mutated_idents(prog, *cond, out);
            collect_mutated_idents(prog, *then_branch, out);
            if let Some(eb) = else_branch {
                collect_mutated_idents(prog, *eb, out);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            collect_mutated_idents(prog, *callee, out);
            for a in args {
                if let Some(v) = a.value {
                    collect_mutated_idents(prog, v, out);
                }
            }
        }
        HirExprKind::Function { body, .. } => collect_mutated_idents(prog, *body, out),
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(sub) = s {
                    collect_mutated_idents(prog, *sub, out);
                }
            }
        }
        HirExprKind::Return(Some(v)) => collect_mutated_idents(prog, *v, out),
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn walk_nested_closure(
    prog: &HirProgram,
    source: &str,
    closure_params: &[HirParam],
    closure_body: ExprId,
    caller_fn: Option<&str>,
    summaries: &BTreeMap<String, FnSummary>,
    outer_uf: &mut DimUf,
    outer_facts: &BTreeMap<String, CallerFacts>,
    outer_len_scalars: &BTreeMap<String, String>,
    out: &mut Vec<ElidedCallSite>,
) {
    let mut mutated = BTreeSet::new();
    collect_mutated_idents(prog, closure_body, &mut mutated);
    for p in closure_params {
        mutated.insert(p.name.clone());
    }

    let mut inner_facts = outer_facts.clone();
    for m in &mutated {
        inner_facts.remove(m);
    }
    let mut inner_uf = outer_uf.clone_without(&mutated);
    let mut inner_len_scalars = outer_len_scalars.clone();
    for m in &mutated {
        inner_len_scalars.remove(m);
    }

    for p in closure_params {
        let mut cf = CallerFacts::default();
        if let Some(ref ty) = p.ty {
            if type_is_finite(ty) {
                cf.finite = true;
                cf.no_na = true;
            } else if type_is_nona(ty) {
                cf.no_na = true;
            }
            if type_is_int(ty) {
                cf.is_int = true;
            }
        }
        inner_facts.insert(p.name.clone(), cf);
    }

    walk_expr(
        prog,
        source,
        closure_body,
        caller_fn,
        summaries,
        &mut inner_uf,
        &mut inner_facts,
        &mut inner_len_scalars,
        out,
    );
}

pub(crate) fn expr_is_finite(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    _unused: bool,
    facts: &BTreeMap<String, CallerFacts>,
) -> bool {
    match &prog.expr(eid).kind {
        HirExprKind::Ident(v) => facts.get(v).is_some_and(|f| f.finite),
        HirExprKind::Literal(
            HirLitKind::Int { is_na: false }
            | HirLitKind::Double {
                is_na_or_nan: false,
                is_inf: false,
            },
        ) => true,
        HirExprKind::Unary {
            op: HirUnOp::Neg,
            expr,
        } => parse_lit_f64(prog, source, *expr).is_some(),
        _ => false,
    }
}

pub(crate) fn parse_lit_f64(prog: &HirProgram, source: &str, eid: ExprId) -> Option<f64> {
    match &prog.expr(eid).kind {
        HirExprKind::Literal(
            HirLitKind::Int { is_na: false }
            | HirLitKind::Double {
                is_na_or_nan: false,
                is_inf: false,
            },
        ) => {
            let r = prog.expr(eid).range;
            source
                .get(usize::from(r.start())..usize::from(r.end()))?
                .trim()
                .trim_end_matches('L')
                .parse::<f64>()
                .ok()
        }
        HirExprKind::Unary {
            op: HirUnOp::Neg,
            expr,
        } => parse_lit_f64(prog, source, *expr).map(|v| -v),
        _ => None,
    }
}

#[allow(dead_code)]
fn _touch(_: TextRange) {}
