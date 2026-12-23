//! Statement and block lowering for `@native` kernels (scope-hoisted scalars + multi-statement Kahan reductions).

use std::collections::BTreeSet;

use xr_hir::{ExprId, HirBinOp, HirExprKind, HirProgram, HirStmt, KernelProofCert};

use crate::native_expr::{
    TargetLang, lower_expr_target, lower_expr_target_ctx_elide, lower_for_seq, lower_subset_lhs,
    try_vectorize_r_for_loop,
};
use crate::native_tuple::MultiOutKind;

pub(crate) fn is_numeric_alloc_call(prog: &HirProgram, eid: ExprId) -> bool {
    let HirExprKind::Call { callee, .. } = &prog.expr(eid).kind else {
        return false;
    };
    matches!(
        &prog.expr(*callee).kind,
        HirExprKind::Ident(n) if matches!(n.as_str(), "numeric" | "double")
    )
}

fn collect_assigned_scalars(
    prog: &HirProgram,
    eid: ExprId,
    param_names: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    match &prog.expr(eid).kind {
        HirExprKind::Assign { target, value, .. } => {
            if !is_numeric_alloc_call(prog, *value) && !param_names.contains(target) {
                out.insert(target.clone());
            }
            collect_assigned_scalars(prog, *value, param_names, out);
        }
        HirExprKind::For { body, .. } | HirExprKind::While { body, .. } => {
            collect_assigned_scalars(prog, *body, param_names, out);
        }
        HirExprKind::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_assigned_scalars(prog, *then_branch, param_names, out);
            if let Some(eb) = else_branch {
                collect_assigned_scalars(prog, *eb, param_names, out);
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(sub) = *s {
                    collect_assigned_scalars(prog, sub, param_names, out);
                }
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_block_to_target(
    prog: &HirProgram,
    source: &str,
    body_id: ExprId,
    lang: TargetLang,
    params: &[(String, bool)],
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
    multi_out: Option<&MultiOutKind>,
) -> String {
    let param_names: BTreeSet<String> = params.iter().map(|(n, _)| n.clone()).collect();
    let mut locals: BTreeSet<String> = param_names.clone();
    let vec_set: BTreeSet<String> = params
        .iter()
        .filter(|(_, is_v)| *is_v)
        .map(|(n, _)| n.clone())
        .collect();
    let stmts = match &prog.expr(body_id).kind {
        HirExprKind::Block(s) => s.clone(),
        _ => vec![HirStmt::Expr(body_id)],
    };

    let skip = if matches!(lang, TargetLang::RFallback) {
        0
    } else {
        cert.map_or(0, |c| c.leading_stopifnot_stmts)
    };
    let mut out = String::new();
    if let Some(c) = cert {
        for pv in &c.pre_scan_finite_check_vecs {
            let is_small_const = c.hoisted_entry_guards.iter().any(
                |g| matches!(g, xr_hir::ContractAtom::LenEqConst(v, k) if v == pv && *k <= 64),
            );
            if vec_set.contains(pv) && (!elide_guards || is_small_const) {
                match lang {
                    TargetLang::Rust => out.push_str(&format!(
                        "    {{\n        let mut __pre_bad: u64 = 0;\n        for &__v in {pv}_in {{\n            __pre_bad |= ((__v.to_bits() & 0x7ff0_0000_0000_0000) == 0x7ff0_0000_0000_0000) as u64;\n        }}\n        if __pre_bad != 0 {{ return -3; }}\n    }}\n"
                    )),
                    TargetLang::C99 => out.push_str(&format!(
                        "    for (size_t __pi = 0; __pi < {pv}_len; ++__pi) {{\n        if (!isfinite({pv}_in[__pi])) return -3;\n    }}\n"
                    )),
                    TargetLang::RFallback => {}
                }
            }
        }
        if !elide_guards {
            out.push_str(&render_domain_elem_prescan(c, &vec_set, lang));
        }
    }

    if !matches!(lang, TargetLang::RFallback) {
        let mut hoisted_scalars = BTreeSet::new();
        for stmt in stmts.iter().skip(skip) {
            if let HirStmt::Expr(eid) = stmt {
                collect_assigned_scalars(prog, *eid, &param_names, &mut hoisted_scalars);
            }
        }
        for v in hoisted_scalars {
            locals.insert(v.clone());
            match lang {
                TargetLang::Rust => out.push_str(&format!("    let mut {v}: f64 = 0.0_f64;\n")),
                TargetLang::C99 => out.push_str(&format!("    double {v} = 0.0;\n")),
                TargetLang::RFallback => {}
            }
        }
        if let Some(mo) = multi_out {
            for acc in mo.accs() {
                match lang {
                    TargetLang::Rust => {
                        out.push_str(&format!("    let mut __xr_comp_{acc}: f64 = 0.0_f64;\n"))
                    }
                    TargetLang::C99 => {
                        out.push_str(&format!("    double __xr_comp_{acc} = 0.0;\n"))
                    }
                    TargetLang::RFallback => {}
                }
            }
        }
    }

    let empty_accs = BTreeSet::new();
    let accs = multi_out.map_or(&empty_accs, MultiOutKind::accs);
    for (idx, stmt) in stmts.iter().enumerate().skip(skip) {
        let HirStmt::Expr(eid) = stmt else {
            continue;
        };
        let is_last = idx + 1 == stmts.len();
        if is_last && multi_out.is_some() && !matches!(lang, TargetLang::RFallback) {
            continue;
        }
        out.push_str(&lower_stmt_target(
            prog,
            source,
            *eid,
            lang,
            &mut locals,
            &vec_set,
            is_last,
            None,
            false,
            cert,
            elide_guards,
            accs,
        ));
    }

    if let Some(mo) = multi_out {
        for acc in mo.accs() {
            match lang {
                TargetLang::Rust => {
                    out.push_str(&format!("    {acc} = ({acc} + __xr_comp_{acc}) as f64;\n"))
                }
                TargetLang::C99 => out.push_str(&format!("    {acc} += __xr_comp_{acc};\n")),
                TargetLang::RFallback => {}
            }
        }
        let exprs: Vec<ExprId> = match mo {
            MultiOutKind::ScalarTail { tail_expr, .. } => vec![*tail_expr],
            MultiOutKind::Tuple { exprs, .. } => exprs.clone(),
        };
        for (slot, expr_id) in exprs.iter().enumerate() {
            let expr_s = lower_expr_target_ctx_elide(
                prog,
                source,
                *expr_id,
                lang,
                &vec_set,
                None,
                cert,
                elide_guards,
            );
            match lang {
                TargetLang::Rust => out.push_str(&format!(
                    "    unsafe {{ *out_out.get_unchecked_mut({slot}) = ({expr_s}) as f64; }}\n"
                )),
                TargetLang::C99 => {
                    out.push_str(&format!("    out_out[{slot}] = (double)({expr_s});\n"))
                }
                TargetLang::RFallback => {}
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn lower_stmt_target(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    lang: TargetLang,
    locals: &mut BTreeSet<String>,
    vec_set: &BTreeSet<String>,
    is_last: bool,
    loop_0b: Option<(&str, &str)>,
    in_loop: bool,
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
    scalar_accs: &BTreeSet<String>,
) -> String {
    match &prog.expr(eid).kind {
        HirExprKind::Assign { target, value, .. } => {
            if is_numeric_alloc_call(prog, *value) {
                locals.insert(target.clone());
                return match lang {
                    TargetLang::RFallback => format!(
                        "  {target} <- {}\n",
                        lower_expr_target(prog, source, *value, lang, vec_set)
                    ),
                    TargetLang::Rust | TargetLang::C99 => String::new(),
                };
            }
            if !matches!(lang, TargetLang::RFallback)
                && (in_loop || loop_0b.is_some())
                && scalar_accs.contains(target)
                && let HirExprKind::Binary {
                    op: HirBinOp::Add,
                    lhs,
                    rhs,
                } = &prog.expr(*value).kind
            {
                let term_opt = if matches!(&prog.expr(*lhs).kind, HirExprKind::Ident(n) if n == target)
                {
                    Some(*rhs)
                } else if matches!(&prog.expr(*rhs).kind, HirExprKind::Ident(n) if n == target) {
                    Some(*lhs)
                } else {
                    None
                };
                if let Some(term_id) = term_opt {
                    let term_s = lower_expr_target_ctx_elide(
                        prog,
                        source,
                        term_id,
                        lang,
                        vec_set,
                        loop_0b,
                        cert,
                        elide_guards,
                    );
                    return match lang {
                        TargetLang::Rust => format!(
                            "    xr_twosum_add(&mut {target}, &mut __xr_comp_{target}, ({term_s}) as f64);\n"
                        ),
                        TargetLang::C99 => format!(
                            "    {{ double __v = (double)({term_s}); double __t = {target} + __v; if (fabs({target}) >= fabs(__v)) __xr_comp_{target} += ({target} - __t) + __v; else __xr_comp_{target} += (__v - __t) + {target}; {target} = __t; }}\n"
                        ),
                        TargetLang::RFallback => unreachable!(),
                    };
                }
            }
            let rhs = lower_expr_target_ctx_elide(
                prog,
                source,
                *value,
                lang,
                vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            match lang {
                TargetLang::Rust => {
                    if locals.insert(target.clone()) {
                        format!("    let mut {target}: f64 = ({rhs}) as f64;\n")
                    } else {
                        format!("    {target} = ({rhs}) as f64;\n")
                    }
                }
                TargetLang::C99 => {
                    if locals.insert(target.clone()) {
                        format!("    double {target} = (double)({rhs});\n")
                    } else {
                        format!("    {target} = (double)({rhs});\n")
                    }
                }
                TargetLang::RFallback => format!("  {target} <- {rhs}\n"),
            }
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind
                && let Some(idx_id) = args.first()
            {
                let rhs_str = lower_expr_target_ctx_elide(
                    prog,
                    source,
                    *value,
                    lang,
                    vec_set,
                    loop_0b,
                    cert,
                    elide_guards,
                );
                if matches!(lang, TargetLang::Rust)
                    && let Some(c) = cert
                    && c.proven_in_bounds_accesses.contains(&eid.0)
                    && let Some((lv, zvar)) = loop_0b
                    && matches!(&prog.expr(*idx_id).kind, HirExprKind::Ident(v) if v == lv)
                {
                    return format!(
                        "    unsafe {{ *out_out.get_unchecked_mut({zvar}) = ({rhs_str}) as f64; }}\n"
                    );
                }
                if matches!(lang, TargetLang::C99)
                    && let Some(c) = cert
                    && c.proven_in_bounds_accesses.contains(&eid.0)
                    && let Some((lv, zvar)) = loop_0b
                    && matches!(&prog.expr(*idx_id).kind, HirExprKind::Ident(v) if v == lv)
                {
                    return format!("    out_out[{zvar}] = (double)({rhs_str});\n");
                }
                let idx = lower_expr_target_ctx_elide(
                    prog,
                    source,
                    *idx_id,
                    lang,
                    vec_set,
                    loop_0b,
                    cert,
                    elide_guards,
                );
                return match lang {
                    TargetLang::Rust => format!(
                        "    {{\n        let idx0 = (({idx}) as usize).saturating_sub(1);\n        if idx0 >= out_out.len() {{ return -2; }}\n        out_out[idx0] = ({rhs_str}) as f64;\n    }}\n"
                    ),
                    TargetLang::C99 => {
                        format!("    out_out[(size_t)({idx}) - 1] = (double)({rhs_str});\n")
                    }
                    TargetLang::RFallback => format!("  {name}[{idx}] <- {rhs_str}\n"),
                };
            }
            String::new()
        }
        HirExprKind::Binary {
            op: HirBinOp::Other,
            lhs,
            rhs,
        } if matches!(&prog.expr(*lhs).kind, HirExprKind::Subset { .. }) => {
            let lhs_str = lower_subset_lhs(prog, source, *lhs, lang);
            let rhs_str = lower_expr_target_ctx_elide(
                prog,
                source,
                *rhs,
                lang,
                vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            match lang {
                TargetLang::Rust => format!("    {lhs_str} = ({rhs_str}) as f64;\n"),
                TargetLang::C99 => format!("    {lhs_str} = (double)({rhs_str});\n"),
                TargetLang::RFallback => format!("  {lhs_str} <- {rhs_str}\n"),
            }
        }
        HirExprKind::For { var, seq, body, .. } => {
            if matches!(lang, TargetLang::RFallback)
                && let Some(vec_code) = try_vectorize_r_for_loop(prog, source, var, *body, vec_set)
            {
                return vec_code;
            }
            locals.insert(var.clone());
            if !matches!(lang, TargetLang::RFallback)
                && let Some(c) = cert
                && let Some(ref bound_vec) = c.unified_loop_len_var
                && (!c.proven_in_bounds_accesses.is_empty() || !scalar_accs.is_empty())
            {
                let zvar = format!("{var}_0b");
                let body_str = lower_block_to_target_inner(
                    prog,
                    source,
                    *body,
                    lang,
                    locals,
                    vec_set,
                    Some((var, &zvar)),
                    true,
                    Some(c),
                    elide_guards,
                    scalar_accs,
                );
                let has_clamp = !c.clamped_gather_accesses.is_empty();
                let has_fin = !elide_guards && !c.fused_finite_check_vecs.is_empty();
                return match lang {
                    TargetLang::Rust => {
                        let mut pre = String::new();
                        if has_clamp {
                            let mut seen_tbls = BTreeSet::new();
                            for (geid, _) in &c.clamped_gather_accesses {
                                if let HirExprKind::Subset { base, .. } = &prog.expr(*geid).kind
                                    && let HirExprKind::Ident(bname) = &prog.expr(*base).kind
                                    && seen_tbls.insert(bname.clone())
                                {
                                    pre.push_str(&format!(
                                        "    if !{bound_vec}_in.is_empty() && {bname}_in.is_empty() {{ return -4; }}\n"
                                    ));
                                }
                            }
                            if !elide_guards {
                                pre.push_str("    let mut __xr_oob: u32 = 0;\n");
                            }
                        }
                        let mut fin_check = String::new();
                        if has_fin {
                            pre.push_str("    let mut __xr_bad_fin: u64 = 0;\n");
                            for fv in &c.fused_finite_check_vecs {
                                fin_check.push_str(&format!(
                                    "        unsafe {{ __xr_bad_fin |= (((*{fv}_in.get_unchecked({zvar})).to_bits() & 0x7ff0_0000_0000_0000) == 0x7ff0_0000_0000_0000) as u64; }}\n"
                                ));
                            }
                        }
                        let mut post = String::new();
                        if has_clamp && !elide_guards {
                            post.push_str("    if __xr_oob != 0 { return -4; }\n");
                        }
                        if has_fin {
                            post.push_str("    if __xr_bad_fin != 0 { return -3; }\n");
                        }
                        format!(
                            "{pre}    for {zvar} in 0usize..({bound_vec}_in.len()) {{\n{fin_check}{body_str}    }}\n{post}"
                        )
                    }
                    TargetLang::C99 => {
                        let mut pre = String::new();
                        if has_clamp {
                            let mut seen_tbls = BTreeSet::new();
                            for (geid, _) in &c.clamped_gather_accesses {
                                if let HirExprKind::Subset { base, .. } = &prog.expr(*geid).kind
                                    && let HirExprKind::Ident(bname) = &prog.expr(*base).kind
                                    && seen_tbls.insert(bname.clone())
                                {
                                    pre.push_str(&format!(
                                        "    if ({bound_vec}_len > 0 && {bname}_len == 0) return -4;\n"
                                    ));
                                }
                            }
                            if !elide_guards {
                                pre.push_str("    int __xr_oob = 0;\n");
                            }
                        }
                        let mut fin_check = String::new();
                        if has_fin {
                            for fv in &c.fused_finite_check_vecs {
                                fin_check.push_str(&format!(
                                    "        if (!isfinite({fv}_in[{zvar}])) return -3;\n"
                                ));
                            }
                        }
                        let post = if has_clamp && !elide_guards {
                            "    if (__xr_oob != 0) return -4;\n"
                        } else {
                            ""
                        };
                        format!(
                            "{pre}    for (size_t {zvar} = 0; {zvar} < {bound_vec}_len; ++{zvar}) {{\n{fin_check}{body_str}    }}\n{post}"
                        )
                    }
                    TargetLang::RFallback => unreachable!(),
                };
            }

            let (bound_rs, bound_c, seq_r) = lower_for_seq(prog, source, *seq);
            let body_str = lower_block_to_target_inner(
                prog,
                source,
                *body,
                lang,
                locals,
                vec_set,
                None,
                true,
                cert,
                elide_guards,
                scalar_accs,
            );
            match lang {
                TargetLang::Rust => format!(
                    "    for {var}_1b in 1usize..=({bound_rs}) {{\n    let {var}: f64 = {var}_1b as f64;\n{body_str}    }}\n"
                ),
                TargetLang::C99 => format!(
                    "    for (size_t {var}_1b = 1; {var}_1b <= ({bound_c}); ++{var}_1b) {{\n    double {var} = (double){var}_1b;\n{body_str}    }}\n"
                ),
                TargetLang::RFallback => format!("  for ({var} in {seq_r}) {{\n{body_str}  }}\n"),
            }
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let c_str = lower_expr_target_ctx_elide(
                prog,
                source,
                *cond,
                lang,
                vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            let t_str = lower_block_to_target_inner(
                prog,
                source,
                *then_branch,
                lang,
                locals,
                vec_set,
                loop_0b,
                in_loop,
                cert,
                elide_guards,
                scalar_accs,
            );
            let e_str = else_branch.map(|eb| {
                lower_block_to_target_inner(
                    prog,
                    source,
                    eb,
                    lang,
                    locals,
                    vec_set,
                    loop_0b,
                    in_loop,
                    cert,
                    elide_guards,
                    scalar_accs,
                )
            });
            match lang {
                TargetLang::Rust | TargetLang::C99 => {
                    if let Some(eb) = e_str {
                        format!("    if ({c_str}) {{\n{t_str}    }} else {{\n{eb}    }}\n")
                    } else {
                        format!("    if ({c_str}) {{\n{t_str}    }}\n")
                    }
                }
                TargetLang::RFallback => {
                    if let Some(eb) = e_str {
                        format!("  if ({c_str}) {{\n{t_str}  }} else {{\n{eb}  }}\n")
                    } else {
                        format!("  if ({c_str}) {{\n{t_str}  }}\n")
                    }
                }
            }
        }
        HirExprKind::Return(opt) => {
            if matches!(lang, TargetLang::RFallback) {
                let expr = opt
                    .map(|v| lower_expr_target(prog, source, v, lang, vec_set))
                    .unwrap_or_else(|| "NULL".to_string());
                format!("  return({expr})\n")
            } else if !is_last {
                if let Some(val_id) = opt {
                    let val_s = lower_expr_target_ctx_elide(
                        prog,
                        source,
                        *val_id,
                        lang,
                        vec_set,
                        loop_0b,
                        cert,
                        elide_guards,
                    );
                    match lang {
                        TargetLang::Rust => format!(
                            "    if !out_out.is_empty() {{ unsafe {{ *out_out.get_unchecked_mut(0) = ({val_s}) as f64; }} }}\n    return 0;\n"
                        ),
                        TargetLang::C99 => format!(
                            "    if (out_len > 0) out_out[0] = (double)({val_s});\n    return 0;\n"
                        ),
                        TargetLang::RFallback => unreachable!(),
                    }
                } else {
                    "    return 0;\n".to_string()
                }
            } else {
                String::new()
            }
        }
        _ if is_last && matches!(lang, TargetLang::RFallback) => {
            format!(
                "  return({})\n",
                lower_expr_target(prog, source, eid, lang, vec_set)
            )
        }
        _ => String::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_block_to_target_inner(
    prog: &HirProgram,
    source: &str,
    node_id: ExprId,
    lang: TargetLang,
    locals: &mut BTreeSet<String>,
    vec_set: &BTreeSet<String>,
    loop_0b: Option<(&str, &str)>,
    in_loop: bool,
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
    scalar_accs: &BTreeSet<String>,
) -> String {
    let stmts = match &prog.expr(node_id).kind {
        HirExprKind::Block(s) => s.clone(),
        _ => vec![HirStmt::Expr(node_id)],
    };
    let mut out = String::new();
    for s in stmts {
        if let HirStmt::Expr(eid) = s {
            out.push_str(&lower_stmt_target(
                prog,
                source,
                eid,
                lang,
                locals,
                vec_set,
                false,
                loop_0b,
                in_loop,
                cert,
                elide_guards,
                scalar_accs,
            ));
        }
    }
    out
}

pub(crate) fn render_domain_elem_prescan(
    cert: &KernelProofCert,
    vec_set: &BTreeSet<String>,
    lang: TargetLang,
) -> String {
    use xr_hir::{CmpOp, ContractAtom};
    let cmp_op = |op: CmpOp| -> &'static str {
        match op {
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Ge => ">=",
            CmpOp::Gt => ">",
        }
    };
    let mut out = String::new();
    for atom in &cert.domain_elem_guards {
        match atom {
            ContractAtom::ElemScalarCmp { vec_var, op, bound } if vec_set.contains(vec_var) => {
                let ops = cmp_op(*op);
                match lang {
                    TargetLang::Rust => out.push_str(&format!(
                        "    for &__v in {vec_var}_in {{ if !((__v as f64) {ops} {bound:?}_f64) {{ return -5; }} }}\n"
                    )),
                    TargetLang::C99 => out.push_str(&format!(
                        "    for (size_t __di = 0; __di < {vec_var}_len; ++__di) {{ if (!({vec_var}_in[__di] {ops} (double){bound:?})) return -5; }}\n"
                    )),
                    TargetLang::RFallback => {}
                }
            }
            ContractAtom::ElemVecCmp {
                lhs_vec,
                op,
                rhs_vec,
            } if vec_set.contains(lhs_vec) && vec_set.contains(rhs_vec) => {
                let ops = cmp_op(*op);
                match lang {
                    TargetLang::Rust => out.push_str(&format!(
                        "    for __di in 0usize..({lhs_vec}_in.len().min({rhs_vec}_in.len())) {{ if !(({lhs_vec}_in[__di] as f64) {ops} ({rhs_vec}_in[__di] as f64)) {{ return -5; }} }}\n"
                    )),
                    TargetLang::C99 => out.push_str(&format!(
                        "    for (size_t __di = 0; __di < {lhs_vec}_len && __di < {rhs_vec}_len; ++__di) {{ if (!({lhs_vec}_in[__di] {ops} {rhs_vec}_in[__di])) return -5; }}\n"
                    )),
                    TargetLang::RFallback => {}
                }
            }
            _ => {}
        }
    }
    out
}
