//! Expression and vectorized R-fallback lowering helpers for `@native` kernels.

use std::collections::BTreeSet;

use xr_hir::{
    ExprId, HirBinOp, HirExprKind, HirLitKind, HirProgram, HirStmt, HirUnOp, KernelProofCert,
};

#[derive(Clone, Copy)]
pub(crate) enum TargetLang {
    Rust,
    C99,
    RFallback,
}

pub(crate) fn try_vectorize_r_for_loop(
    prog: &HirProgram,
    source: &str,
    loop_var: &str,
    body_id: ExprId,
    vec_set: &BTreeSet<String>,
) -> Option<String> {
    let stmts = match &prog.expr(body_id).kind {
        HirExprKind::Block(s) => s.as_slice(),
        _ => return None,
    };
    if stmts.len() != 1 {
        return None;
    }
    let HirStmt::Expr(eid) = stmts[0] else {
        return None;
    };
    let (out_name, args, rhs) = match &prog.expr(eid).kind {
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            let HirExprKind::Ident(out_name) = &prog.expr(*base).kind else {
                return None;
            };
            (out_name, args.as_slice(), *value)
        }
        HirExprKind::Binary {
            op: HirBinOp::Other,
            lhs,
            rhs,
        } => {
            let HirExprKind::Subset { base, args, .. } = &prog.expr(*lhs).kind else {
                return None;
            };
            let HirExprKind::Ident(out_name) = &prog.expr(*base).kind else {
                return None;
            };
            (out_name, args.as_slice(), *rhs)
        }
        _ => return None,
    };
    if args.len() != 1
        || !matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(idx) if idx == loop_var)
    {
        return None;
    }
    let mut vec_ctx = vec_set.clone();
    vec_ctx.insert(loop_var.to_string());
    if let HirExprKind::If {
        cond,
        then_branch,
        else_branch: Some(eb),
    } = &prog.expr(rhs).kind
    {
        let c_vec = lower_vec_r_expr(prog, source, *cond, loop_var);
        let t_vec = lower_vec_r_expr(
            prog,
            source,
            extract_single_expr(prog, *then_branch),
            loop_var,
        );
        let e_vec = lower_vec_r_expr(prog, source, extract_single_expr(prog, *eb), loop_var);
        return Some(format!(
            "  .xr_m <- ({c_vec})\n  if (anyNA(.xr_m)) stop(\"missing value where TRUE/FALSE needed\")\n  {out_name} <- numeric(length(.xr_m))\n  if (any(.xr_m)) {out_name}[.xr_m] <- ({t_vec})[if (length({t_vec}) == 1L) 1L else .xr_m]\n  if (any(!.xr_m)) {out_name}[!.xr_m] <- ({e_vec})[if (length({e_vec}) == 1L) 1L else !.xr_m]\n"
        ));
    }
    let rhs_vec = lower_vec_r_expr(prog, source, rhs, loop_var);
    Some(format!("  {out_name} <- {rhs_vec}\n"))
}

fn extract_single_expr(prog: &HirProgram, eid: ExprId) -> ExprId {
    if let HirExprKind::Block(stmts) = &prog.expr(eid).kind
        && let Some(HirStmt::Expr(inner)) = stmts.last()
    {
        return *inner;
    }
    eid
}

fn lower_vec_r_expr(prog: &HirProgram, source: &str, eid: ExprId, loop_var: &str) -> String {
    match &prog.expr(eid).kind {
        HirExprKind::Subset { base, args, .. } => {
            if args.len() == 1
                && matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(v) if v == loop_var)
            {
                lower_vec_r_expr(prog, source, *base, loop_var)
            } else {
                let b = lower_vec_r_expr(prog, source, *base, loop_var);
                let a_s: Vec<String> = args
                    .iter()
                    .map(|a| lower_vec_r_expr(prog, source, *a, loop_var))
                    .collect();
                format!("{b}[{}]", a_s.join(", "))
            }
        }
        HirExprKind::Unary { op, expr } => {
            let inner = lower_vec_r_expr(prog, source, *expr, loop_var);
            match op {
                HirUnOp::Neg => format!("(-({inner}))"),
                HirUnOp::Not => format!("(!({inner}))"),
                _ => inner,
            }
        }
        HirExprKind::Binary { op, lhs, rhs } => {
            let l = lower_vec_r_expr(prog, source, *lhs, loop_var);
            let r = lower_vec_r_expr(prog, source, *rhs, loop_var);
            let op_s = extract_raw_op(prog, source, *op, *lhs, *rhs);
            format!("({l} {op_s} {r})")
        }
        HirExprKind::Call { callee, args, .. } => {
            let cname = lower_vec_r_expr(prog, source, *callee, loop_var);
            let argv: Vec<String> = args
                .iter()
                .filter_map(|a| a.value.map(|v| lower_vec_r_expr(prog, source, v, loop_var)))
                .collect();
            format!("{cname}({})", argv.join(", "))
        }
        _ => slice_raw_source(prog, source, eid),
    }
}

pub(crate) fn build_native_fallback_stopifnot(
    prog: &HirProgram,
    source: &str,
    fn_id: ExprId,
    params: &[(String, bool)],
    param_kinds: &[crate::native_lower::ParamKind],
    cert: &KernelProofCert,
) -> String {
    let aliases = crate::pure_r::collect_type_aliases(prog);
    let mut clauses =
        crate::pure_r::collect_fn_synthesized_stopifnot_clauses(prog, source, fn_id, &aliases);
    let mut push_unique = |cl: String| {
        let norm = cl.split_whitespace().collect::<Vec<_>>().join(" ");
        if !clauses
            .iter()
            .any(|c| c.split_whitespace().collect::<Vec<_>>().join(" ") == norm)
        {
            clauses.push(cl);
        }
    };
    for ((pname, _), kind) in params.iter().zip(param_kinds.iter()) {
        match kind {
            crate::native_lower::ParamKind::IntVec => {
                push_unique(format!("is.integer({pname})"));
                push_unique(format!("!is.object({pname})"));
            }
            crate::native_lower::ParamKind::RealMat => {
                push_unique(format!("is.matrix({pname})"));
                if cert.proven_finite_params.contains(pname) {
                    push_unique(format!("is.numeric({pname})"));
                    push_unique(format!("!is.object({pname})"));
                }
            }
            crate::native_lower::ParamKind::Scalar => {
                push_unique(format!("length({pname}) == 1L"));
                push_unique(format!("is.null(dim({pname}))"));
                if cert.proven_finite_params.contains(pname) {
                    push_unique(format!("is.numeric({pname})"));
                    push_unique(format!("!is.object({pname})"));
                }
            }
            crate::native_lower::ParamKind::RealVec => {
                if cert.proven_finite_params.contains(pname) {
                    push_unique(format!("is.numeric({pname})"));
                    push_unique(format!("!is.object({pname})"));
                }
            }
        }
    }
    if clauses.is_empty() {
        String::new()
    } else {
        format!("  stopifnot({})\n", clauses.join(", "))
    }
}

pub(crate) fn lower_subset_lhs(
    prog: &HirProgram,
    source: &str,
    lhs: ExprId,
    lang: TargetLang,
) -> String {
    if let HirExprKind::Subset { base, args, .. } = &prog.expr(lhs).kind
        && let HirExprKind::Ident(name) = &prog.expr(*base).kind
        && let Some(idx_id) = args.first()
    {
        let idx = lower_expr_target(prog, source, *idx_id, lang, &BTreeSet::new());
        return match lang {
            TargetLang::Rust => format!("out_out[(({idx}) as usize).saturating_sub(1)]"),
            TargetLang::C99 => format!("out_out[(size_t)({idx}) - 1]"),
            TargetLang::RFallback => format!("{name}[{idx}]"),
        };
    }
    slice_raw_source(prog, source, lhs)
}

pub(crate) fn lower_for_seq(
    prog: &HirProgram,
    source: &str,
    seq: ExprId,
) -> (String, String, String) {
    let dim_call_expr = |eid: ExprId| -> Option<(String, String)> {
        if let HirExprKind::Call { callee, args, .. } = &prog.expr(eid).kind
            && let HirExprKind::Ident(c) = &prog.expr(*callee).kind
            && let Some(first) = args.first().and_then(|a| a.value)
            && let HirExprKind::Ident(v) = &prog.expr(first).kind
        {
            match c.as_str() {
                "length" => return Some((format!("{v}_len"), format!("{v}_len"))),
                "nrow" => return Some((format!("{v}_nrow"), format!("{v}_nrow"))),
                "ncol" => return Some((format!("{v}_ncol"), format!("{v}_ncol"))),
                _ => {}
            }
        }
        None
    };
    match &prog.expr(seq).kind {
        HirExprKind::Binary {
            op: HirBinOp::Seq,
            rhs,
            ..
        } => {
            if let Some((rs_d, c_d)) = dim_call_expr(*rhs) {
                return (rs_d, c_d, slice_raw_source(prog, source, seq));
            }
            let r_rs = lower_expr_target(prog, source, *rhs, TargetLang::Rust, &BTreeSet::new());
            let r_c = lower_expr_target(prog, source, *rhs, TargetLang::C99, &BTreeSet::new());
            (
                format!("({r_rs}) as usize"),
                format!("(size_t)({r_c})"),
                slice_raw_source(prog, source, seq),
            )
        }
        HirExprKind::Call { callee, args, .. }
            if matches!(
                &prog.expr(*callee).kind,
                HirExprKind::Ident(c) if matches!(c.as_str(), "seq_along" | "seq_len")
            ) =>
        {
            if let Some(first) = args.first().and_then(|a| a.value) {
                if let HirExprKind::Ident(v) = &prog.expr(first).kind {
                    let is_seq_along = matches!(
                        &prog.expr(*callee).kind,
                        HirExprKind::Ident(c) if c == "seq_along"
                    );
                    if is_seq_along {
                        return (
                            format!("{v}_len"),
                            format!("{v}_len"),
                            slice_raw_source(prog, source, seq),
                        );
                    }
                    return (
                        format!("({v}) as usize"),
                        format!("(size_t)({v})"),
                        slice_raw_source(prog, source, seq),
                    );
                }
                if let Some((rs_d, c_d)) = dim_call_expr(first) {
                    return (rs_d, c_d, slice_raw_source(prog, source, seq));
                }
            }
            (
                "0usize".into(),
                "0".into(),
                slice_raw_source(prog, source, seq),
            )
        }
        _ => (
            "0usize".into(),
            "0".into(),
            slice_raw_source(prog, source, seq),
        ),
    }
}

pub(crate) fn lower_expr_target(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    lang: TargetLang,
    vec_set: &BTreeSet<String>,
) -> String {
    lower_expr_target_ctx(prog, source, eid, lang, vec_set, None, None)
}

pub(crate) fn lower_expr_target_ctx(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    lang: TargetLang,
    vec_set: &BTreeSet<String>,
    loop_0b: Option<(&str, &str)>,
    cert: Option<&KernelProofCert>,
) -> String {
    lower_expr_target_ctx_elide(prog, source, eid, lang, vec_set, loop_0b, cert, false)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_expr_target_ctx_elide(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    lang: TargetLang,
    _vec_set: &BTreeSet<String>,
    loop_0b: Option<(&str, &str)>,
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
) -> String {
    match &prog.expr(eid).kind {
        HirExprKind::Literal(lit) => match lit {
            HirLitKind::Logical { .. } => {
                let raw = slice_raw_source(prog, source, eid);
                match lang {
                    TargetLang::Rust | TargetLang::C99 => {
                        if raw == "TRUE" || raw == "T" {
                            "true".to_string()
                        } else {
                            "false".to_string()
                        }
                    }
                    TargetLang::RFallback => raw,
                }
            }
            HirLitKind::Int { .. } => {
                let raw = slice_raw_source(prog, source, eid);
                let clean = raw.trim_end_matches('L');
                match lang {
                    TargetLang::Rust => format!("{clean}.0_f64"),
                    TargetLang::C99 => format!("((double){clean})"),
                    TargetLang::RFallback => raw,
                }
            }
            HirLitKind::Double { .. } => {
                let raw = slice_raw_source(prog, source, eid);
                match lang {
                    TargetLang::Rust => {
                        if raw == "Inf" {
                            "f64::INFINITY".to_string()
                        } else if raw == "NaN" || raw == "NA_real_" {
                            "f64::NAN".to_string()
                        } else if raw.contains('.') || raw.contains('e') || raw.contains('E') {
                            format!("{raw}_f64")
                        } else {
                            format!("{raw}.0_f64")
                        }
                    }
                    TargetLang::C99 => {
                        if raw == "Inf" {
                            "INFINITY".to_string()
                        } else if raw == "NaN" || raw == "NA_real_" {
                            "NAN".to_string()
                        } else {
                            raw
                        }
                    }
                    TargetLang::RFallback => raw,
                }
            }
            _ => slice_raw_source(prog, source, eid),
        },
        HirExprKind::Ident(n) => {
            if let Some((lv, zvar)) = loop_0b
                && n == lv
            {
                return match lang {
                    TargetLang::Rust => format!("(({zvar} + 1) as f64)"),
                    TargetLang::C99 => format!("((double)({zvar} + 1))"),
                    TargetLang::RFallback => n.clone(),
                };
            }
            if matches!(lang, TargetLang::Rust | TargetLang::C99) && n == "pi" {
                "3.14159265358979323846".to_string()
            } else if matches!(lang, TargetLang::Rust) && n == "Inf" {
                "f64::INFINITY".to_string()
            } else if matches!(lang, TargetLang::C99) && n == "Inf" {
                "INFINITY".to_string()
            } else if matches!(lang, TargetLang::Rust) && (n == "NaN" || n == "NA_real_") {
                "f64::NAN".to_string()
            } else if matches!(lang, TargetLang::C99) && (n == "NaN" || n == "NA_real_") {
                "NAN".to_string()
            } else {
                n.clone()
            }
        }
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind
                && args.len() == 2
            {
                let r_idx = lower_expr_target_ctx_elide(
                    prog,
                    source,
                    args[0],
                    lang,
                    _vec_set,
                    loop_0b,
                    cert,
                    elide_guards,
                );
                let c_idx = lower_expr_target_ctx_elide(
                    prog,
                    source,
                    args[1],
                    lang,
                    _vec_set,
                    loop_0b,
                    cert,
                    elide_guards,
                );
                return match lang {
                    TargetLang::Rust => format!(
                        "{{ let __r0 = (({r_idx}) as usize).saturating_sub(1); let __c0 = (({c_idx}) as usize).saturating_sub(1); if __r0 >= {name}_nrow || __c0 >= {name}_ncol {{ return -2; }} {name}_in[__r0 + __c0 * {name}_nrow] }}"
                    ),
                    TargetLang::C99 => format!(
                        "(((size_t)({r_idx}) < 1 || (size_t)({r_idx}) > {name}_nrow || (size_t)({c_idx}) < 1 || (size_t)({c_idx}) > {name}_ncol) ? 0.0 : {name}_in[((size_t)({r_idx}) - 1) + ((size_t)({c_idx}) - 1) * {name}_nrow])"
                    ),
                    TargetLang::RFallback => format!("{name}[{r_idx}, {c_idx}]"),
                };
            }
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind
                && let Some(idx_id) = args.first()
            {
                if matches!(lang, TargetLang::Rust)
                    && let Some(c) = cert
                {
                    if let Some((_, idx_vec)) = c
                        .clamped_gather_accesses
                        .iter()
                        .find(|(geid, _)| *geid == eid)
                        && let Some((_, zvar)) = loop_0b
                    {
                        if elide_guards {
                            return format!(
                                "*{name}_in.get_unchecked((*{idx_vec}_in.get_unchecked({zvar}) as usize).wrapping_sub(1))"
                            );
                        }
                        return format!(
                            "{{ let __z = (*{idx_vec}_in.get_unchecked({zvar}) as u32).wrapping_sub(1); __xr_oob |= (__z >= {name}_in.len() as u32) as u32; *{name}_in.get_unchecked((__z as usize).min({name}_in.len() - 1)) }}"
                        );
                    }
                    if c.proven_in_bounds_accesses.contains(&eid.0)
                        && let Some((lv, zvar)) = loop_0b
                        && matches!(&prog.expr(*idx_id).kind, HirExprKind::Ident(v) if v == lv)
                    {
                        return format!("*{name}_in.get_unchecked({zvar})");
                    }
                }
                if matches!(lang, TargetLang::C99)
                    && let Some(c) = cert
                {
                    if let Some((_, idx_vec)) = c
                        .clamped_gather_accesses
                        .iter()
                        .find(|(geid, _)| *geid == eid)
                        && let Some((_, zvar)) = loop_0b
                    {
                        if elide_guards {
                            return format!("{name}_in[(size_t)({idx_vec}_in[{zvar}] - 1)]");
                        }
                        return format!(
                            "({idx_vec}_in[{zvar}] < 1 || (size_t){idx_vec}_in[{zvar}] > {name}_len ? (__xr_oob = 1, {name}_in[0]) : {name}_in[(size_t)({idx_vec}_in[{zvar}] - 1)])"
                        );
                    }
                    if c.proven_in_bounds_accesses.contains(&eid.0)
                        && let Some((lv, zvar)) = loop_0b
                        && matches!(&prog.expr(*idx_id).kind, HirExprKind::Ident(v) if v == lv)
                    {
                        return format!("{name}_in[{zvar}]");
                    }
                }
                let idx = lower_expr_target_ctx_elide(
                    prog,
                    source,
                    *idx_id,
                    lang,
                    _vec_set,
                    loop_0b,
                    cert,
                    elide_guards,
                );
                return match lang {
                    TargetLang::Rust => format!(
                        "{{ let idx0 = (({idx}) as usize).saturating_sub(1); if idx0 >= {name}_in.len() {{ return -2; }} {name}_in[idx0] }}"
                    ),
                    TargetLang::C99 => format!(
                        "(((size_t)({idx}) < 1 || (size_t)({idx}) > {name}_len) ? 0.0 : {name}_in[(size_t)({idx}) - 1])"
                    ),
                    TargetLang::RFallback => format!("{name}[{idx}]"),
                };
            }
            slice_raw_source(prog, source, eid)
        }
        HirExprKind::Unary { op, expr } => {
            let inner = lower_expr_target_ctx_elide(
                prog,
                source,
                *expr,
                lang,
                _vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            match op {
                HirUnOp::Neg => format!("(-({inner}))"),
                HirUnOp::Not => format!("(!({inner}))"),
                _ => inner,
            }
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch: Some(eb),
        } => {
            let c = lower_expr_target_ctx_elide(
                prog,
                source,
                *cond,
                lang,
                _vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            let t = lower_expr_target_ctx_elide(
                prog,
                source,
                extract_single_expr(prog, *then_branch),
                lang,
                _vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            let e = lower_expr_target_ctx_elide(
                prog,
                source,
                extract_single_expr(prog, *eb),
                lang,
                _vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            match lang {
                TargetLang::Rust => format!("(if ({c}) {{ {t} }} else {{ {e} }})"),
                TargetLang::C99 => format!("(({c}) ? ({t}) : ({e}))"),
                TargetLang::RFallback => format!("if ({c}) {t} else {e}"),
            }
        }
        HirExprKind::Binary { op, lhs, rhs } => {
            let l = lower_expr_target_ctx_elide(
                prog,
                source,
                *lhs,
                lang,
                _vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            let r = lower_expr_target_ctx_elide(
                prog,
                source,
                *rhs,
                lang,
                _vec_set,
                loop_0b,
                cert,
                elide_guards,
            );
            let op_s = extract_raw_op(prog, source, *op, *lhs, *rhs);
            match lang {
                TargetLang::Rust if op_s == "^" => format!("pow({l}, {r})"),
                TargetLang::C99 if op_s == "^" => format!("pow({l}, {r})"),
                TargetLang::Rust | TargetLang::C99 if op_s == "&" => format!("({l} && {r})"),
                TargetLang::Rust | TargetLang::C99 if op_s == "|" => format!("({l} || {r})"),
                _ => format!("({l} {op_s} {r})"),
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            let cname = slice_raw_source(prog, source, *callee);
            let argv: Vec<String> = args
                .iter()
                .filter_map(|a| {
                    a.value.map(|v| {
                        lower_expr_target_ctx_elide(
                            prog,
                            source,
                            v,
                            lang,
                            _vec_set,
                            loop_0b,
                            cert,
                            elide_guards,
                        )
                    })
                })
                .collect();
            match lang {
                TargetLang::RFallback => format!("{cname}({})", argv.join(", ")),
                TargetLang::Rust => match cname.as_str() {
                    "length" if argv.len() == 1 => format!("({}_len as f64)", argv[0]),
                    "nrow" if argv.len() == 1 => format!("({}_nrow as f64)", argv[0]),
                    "ncol" if argv.len() == 1 => format!("({}_ncol as f64)", argv[0]),
                    "abs" if argv.len() == 1 => {
                        format!(
                            "f64::from_bits(({}).to_bits() & 0x7fff_ffff_ffff_ffff)",
                            argv[0]
                        )
                    }
                    "is.finite" if argv.len() == 1 => format!("({}).is_finite()", argv[0]),
                    "is.na" | "is.nan" if argv.len() == 1 => format!("({}).is_nan()", argv[0]),
                    "max" | "pmax" if argv.len() == 2 => format!(
                        "{{ let (__a, __b) = ({}, {}); if __a.is_nan() {{ __a }} else if __b.is_nan() {{ __b }} else if __a > __b {{ __a }} else {{ __b }} }}",
                        argv[0], argv[1]
                    ),
                    "min" | "pmin" if argv.len() == 2 => format!(
                        "{{ let (__a, __b) = ({}, {}); if __a.is_nan() {{ __a }} else if __b.is_nan() {{ __b }} else if __a < __b {{ __a }} else {{ __b }} }}",
                        argv[0], argv[1]
                    ),
                    _ => format!("{cname}({})", argv.join(", ")),
                },
                TargetLang::C99 => match cname.as_str() {
                    "length" if argv.len() == 1 => format!("((double){}_len)", argv[0]),
                    "nrow" if argv.len() == 1 => format!("((double){}_nrow)", argv[0]),
                    "ncol" if argv.len() == 1 => format!("((double){}_ncol)", argv[0]),
                    "abs" if argv.len() == 1 => format!("fabs({})", argv[0]),
                    "is.finite" if argv.len() == 1 => format!("(isfinite({}) != 0)", argv[0]),
                    "is.na" | "is.nan" if argv.len() == 1 => format!("(isnan({}) != 0)", argv[0]),
                    "max" | "pmax" if argv.len() == 2 => {
                        format!("((({0}) > ({1})) ? ({0}) : ({1}))", argv[0], argv[1])
                    }
                    "min" | "pmin" if argv.len() == 2 => {
                        format!("((({0}) < ({1})) ? ({0}) : ({1}))", argv[0], argv[1])
                    }
                    _ => format!("{cname}({})", argv.join(", ")),
                },
            }
        }
        _ => slice_raw_source(prog, source, eid),
    }
}

pub(crate) fn slice_raw_source(prog: &HirProgram, source: &str, eid: ExprId) -> String {
    let r = prog.expr(eid).range;
    source
        .get(usize::from(r.start())..usize::from(r.end()))
        .unwrap_or("")
        .trim()
        .to_string()
}

pub(crate) fn extract_raw_op(
    prog: &HirProgram,
    source: &str,
    op: HirBinOp,
    lhs: ExprId,
    rhs: ExprId,
) -> String {
    match op {
        HirBinOp::Add => "+".to_string(),
        HirBinOp::Sub => "-".to_string(),
        HirBinOp::Mul => "*".to_string(),
        HirBinOp::Div => "/".to_string(),
        HirBinOp::Pow => "^".to_string(),
        HirBinOp::Seq => ":".to_string(),
        HirBinOp::MatMul => "%*%".to_string(),
        HirBinOp::Cmp | HirBinOp::Logic | HirBinOp::Other => {
            let s = usize::from(prog.expr(lhs).range.end());
            let e = usize::from(prog.expr(rhs).range.start());
            if let Some(mid) = source.get(s..e) {
                for tok in [
                    ">=", "<=", "==", "!=", "&&", "||", "&", "|", ">", "<", "%%", "%/%",
                ] {
                    if mid.contains(tok) {
                        return tok.to_string();
                    }
                }
            }
            "+".to_string()
        }
    }
}
