//! `#![no_std]` layout validation (`XR0405`) for `@native` numeric kernels.

use std::collections::BTreeSet;

use xr_hir::{ExprId, HirExprKind, HirParam, HirStmt};
use xr_syntax::TextRange;

use crate::checker::Checker;
use crate::native_check::emit_xr0405;

pub(crate) fn validate_native_no_std_layout(
    checker: &mut Checker<'_>,
    params: &[HirParam],
    body_id: ExprId,
) {
    let param_names: BTreeSet<String> = params.iter().map(|p| p.name.clone()).collect();
    let stmts = match &checker.prog.expr(body_id).kind {
        HirExprKind::Block(s) => s.clone(),
        _ => vec![HirStmt::Expr(body_id)],
    };

    let mut len_aliases: BTreeSet<String> = BTreeSet::new();
    let mut alloc_vecs: Vec<(String, TextRange)> = Vec::new();
    for stmt in &stmts {
        let HirStmt::Expr(eid) = *stmt else {
            continue;
        };
        if let HirExprKind::Assign { target, value, .. } = &checker.prog.expr(eid).kind {
            if is_param_length_call(checker, *value, &param_names) {
                len_aliases.insert(target.clone());
            } else if is_vec_alloc_call(checker, *value) {
                alloc_vecs.push((target.clone(), checker.prog.expr(eid).range));
                if !alloc_len_matches_param(checker, *value, &param_names, &len_aliases) {
                    emit_xr0405(
                        checker,
                        checker.prog.expr(*value).range,
                        Some(target),
                        format!(
                            "[XR0405] `@native` output buffer `{target}` length must be `length(<vector_param>)`"
                        ),
                    );
                }
            }
        }
    }

    let returned_ident = stmts.last().and_then(|s| match s {
        HirStmt::Expr(eid) => match &checker.prog.expr(*eid).kind {
            HirExprKind::Ident(v) => Some(v.clone()),
            HirExprKind::Return(Some(inner)) => {
                if let HirExprKind::Ident(v) = &checker.prog.expr(*inner).kind {
                    Some(v.clone())
                } else {
                    None
                }
            }
            _ => None,
        },
        _ => None,
    });

    if alloc_vecs.len() > 1 {
        let (extra, range) = &alloc_vecs[1];
        emit_xr0405(
            checker,
            *range,
            Some(extra),
            "[XR0405] `@native` #![no_std] kernels allow at most one preallocated output vector; split multi-pass scratch buffers into separate `@native` kernels or an R wrapper".to_string(),
        );
    } else if let Some((buf, range)) = alloc_vecs.first()
        && returned_ident.as_deref() != Some(buf.as_str())
    {
        emit_xr0405(
            checker,
            *range,
            Some(buf),
            format!(
                "[XR0405] `@native` local vector `{buf}` must be the returned output buffer (no intermediate scratch arrays in #![no_std] kernels)"
            ),
        );
    }

    let out_buf = alloc_vecs.first().map(|(n, _)| n.as_str());
    scan_no_std_stmts(
        checker,
        body_id,
        &param_names,
        &len_aliases,
        out_buf,
        None,
        true,
    );
}

fn is_param_length_call(
    checker: &Checker<'_>,
    eid: ExprId,
    param_names: &BTreeSet<String>,
) -> bool {
    let HirExprKind::Call { callee, args, .. } = &checker.prog.expr(eid).kind else {
        return false;
    };
    let HirExprKind::Ident(cname) = &checker.prog.expr(*callee).kind else {
        return false;
    };
    matches!(cname.as_str(), "length" | "nrow" | "ncol")
        && args.first().and_then(|a| a.value).is_some_and(|v| {
            matches!(&checker.prog.expr(v).kind, HirExprKind::Ident(p) if param_names.contains(p))
        })
}

fn is_vec_alloc_call(checker: &Checker<'_>, eid: ExprId) -> bool {
    let HirExprKind::Call { callee, .. } = &checker.prog.expr(eid).kind else {
        return false;
    };
    matches!(
        &checker.prog.expr(*callee).kind,
        HirExprKind::Ident(n) if matches!(n.as_str(), "numeric" | "double" | "integer" | "logical")
    )
}

fn alloc_len_matches_param(
    checker: &Checker<'_>,
    eid: ExprId,
    param_names: &BTreeSet<String>,
    len_aliases: &BTreeSet<String>,
) -> bool {
    let HirExprKind::Call { args, .. } = &checker.prog.expr(eid).kind else {
        return false;
    };
    let Some(arg0) = args.first().and_then(|a| a.value) else {
        return false;
    };
    if is_param_length_call(checker, arg0, param_names) {
        return true;
    }
    if matches!(&checker.prog.expr(arg0).kind, HirExprKind::Ident(v) if len_aliases.contains(v)) {
        return true;
    }
    let r = checker.prog.expr(arg0).range;
    if let Some(raw) = checker
        .source
        .get(usize::from(r.start())..usize::from(r.end()))
        && let Ok(k) = raw.trim().trim_end_matches('L').parse::<usize>()
        && (1..=64).contains(&k)
    {
        return true;
    }
    false
}

fn is_param_bounded_for_seq(
    checker: &Checker<'_>,
    seq: ExprId,
    param_names: &BTreeSet<String>,
    len_aliases: &BTreeSet<String>,
) -> bool {
    match &checker.prog.expr(seq).kind {
        HirExprKind::Call { callee, args, .. } => {
            let HirExprKind::Ident(cname) = &checker.prog.expr(*callee).kind else {
                return false;
            };
            let Some(arg0) = args.first().and_then(|a| a.value) else {
                return false;
            };
            match cname.as_str() {
                "seq_along" => {
                    matches!(&checker.prog.expr(arg0).kind, HirExprKind::Ident(p) if param_names.contains(p))
                }
                "seq_len" => {
                    is_param_length_call(checker, arg0, param_names)
                        || matches!(&checker.prog.expr(arg0).kind, HirExprKind::Ident(n) if len_aliases.contains(n))
                }
                _ => false,
            }
        }
        HirExprKind::Binary {
            op: xr_hir::HirBinOp::Seq,
            lhs,
            rhs,
        } => {
            let lr = checker.prog.expr(*lhs).range;
            let lhs_raw = checker
                .source
                .get(usize::from(lr.start())..usize::from(lr.end()))
                .map(str::trim);
            let lhs_one = matches!(lhs_raw, Some("1" | "1L" | "1.0"));
            lhs_one
                && (is_param_length_call(checker, *rhs, param_names)
                    || matches!(&checker.prog.expr(*rhs).kind, HirExprKind::Ident(n) if len_aliases.contains(n)))
        }
        _ => false,
    }
}

fn scan_no_std_stmts(
    checker: &mut Checker<'_>,
    eid: ExprId,
    param_names: &BTreeSet<String>,
    len_aliases: &BTreeSet<String>,
    out_buf: Option<&str>,
    loop_var: Option<&str>,
    is_top_level: bool,
) {
    let expr = checker.prog.expr(eid).clone();
    match expr.kind {
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(sub) = s {
                    scan_no_std_stmts(
                        checker,
                        sub,
                        param_names,
                        len_aliases,
                        out_buf,
                        loop_var,
                        is_top_level,
                    );
                }
            }
        }
        HirExprKind::Assign { value, .. } => {
            if is_top_level && is_vec_alloc_call(checker, value) {
                return;
            }
            scan_no_std_stmts(
                checker,
                value,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        HirExprKind::For { var, seq, body, .. } => {
            if !is_param_bounded_for_seq(checker, seq, param_names, len_aliases) {
                emit_xr0405(
                    checker,
                    checker.prog.expr(seq).range,
                    Some(&var),
                    "[XR0405] `@native` `for` loop bound must derive from a formal vector parameter (e.g. `for (i in seq_along(x))`), not a local/scalar bound".to_string(),
                );
            }
            scan_no_std_stmts(
                checker,
                body,
                param_names,
                len_aliases,
                out_buf,
                Some(&var),
                false,
            );
        }
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(name) = &checker.prog.expr(base).kind
                && !param_names.contains(name)
            {
                emit_xr0405(
                    checker,
                    expr.range,
                    Some(name),
                    format!(
                        "[XR0405] `@native` kernels can only index formal vector parameters (`{name}[...]` reads a local variable); split multi-pass kernels or move scratch buffers to R"
                    ),
                );
            }
            for a in args {
                scan_no_std_stmts(
                    checker,
                    a,
                    param_names,
                    len_aliases,
                    out_buf,
                    loop_var,
                    false,
                );
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            let valid_lhs = if let HirExprKind::Ident(name) = &checker.prog.expr(base).kind
                && out_buf.is_some_and(|ob| ob == name)
                && args.len() == 1
            {
                let is_loop_idx = loop_var.is_some_and(|lv| {
                    matches!(&checker.prog.expr(args[0]).kind, HirExprKind::Ident(v) if v == lv)
                });
                let is_const_slot = matches!(
                    &checker.prog.expr(args[0]).kind,
                    HirExprKind::Literal(xr_hir::HirLitKind::Int { is_na: false })
                );
                is_loop_idx || is_const_slot
            } else {
                false
            };
            if !valid_lhs {
                emit_xr0405(
                    checker,
                    expr.range,
                    None,
                    "[XR0405] `@native` kernels require streaming writes `out[i] <- ...` indexed by the enclosing `for` loop variable; move random-access scatter/histograms (e.g. `tabulate`) to R".to_string(),
                );
            }
            scan_no_std_stmts(
                checker,
                value,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        HirExprKind::Call { callee, args, .. } => {
            if is_vec_alloc_call(checker, eid) {
                emit_xr0405(
                    checker,
                    expr.range,
                    None,
                    "[XR0405] `@native` vector allocations must be top-level `out <- numeric(length(x))` statements".to_string(),
                );
            }
            scan_no_std_stmts(
                checker,
                callee,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
            for a in args {
                if let Some(v) = a.value {
                    scan_no_std_stmts(
                        checker,
                        v,
                        param_names,
                        len_aliases,
                        out_buf,
                        loop_var,
                        false,
                    );
                }
            }
        }
        HirExprKind::Unary { expr: inner, .. } => {
            scan_no_std_stmts(
                checker,
                inner,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        HirExprKind::Binary { lhs, rhs, .. } | HirExprKind::Pipe { lhs, rhs, .. } => {
            scan_no_std_stmts(
                checker,
                lhs,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
            scan_no_std_stmts(
                checker,
                rhs,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            scan_no_std_stmts(
                checker,
                cond,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
            scan_no_std_stmts(
                checker,
                then_branch,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
            if let Some(eb) = else_branch {
                scan_no_std_stmts(
                    checker,
                    eb,
                    param_names,
                    len_aliases,
                    out_buf,
                    loop_var,
                    false,
                );
            }
        }
        HirExprKind::While { cond, body } => {
            scan_no_std_stmts(
                checker,
                cond,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
            scan_no_std_stmts(
                checker,
                body,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        HirExprKind::Repeat { body } => {
            scan_no_std_stmts(
                checker,
                body,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        HirExprKind::Return(Some(v)) => {
            scan_no_std_stmts(
                checker,
                v,
                param_names,
                len_aliases,
                out_buf,
                loop_var,
                false,
            );
        }
        _ => {}
    }
}
