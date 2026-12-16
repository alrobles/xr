//! `@native -> XPtr` lowering to `#![no_std]` Rust + C `EXTPTRSXP` shim + `ifelse`-free vectorized R fallback.

use std::collections::BTreeSet;

use xr_hir::{
    ExprId, HirBinOp, HirExprKind, HirLitKind, HirProgram, HirStmt, HirUnOp, lower_program,
};
use xr_syntax::{RParserOptions, parse};

use crate::erasure::transpile_xr_to_r;
use crate::native_emit::{
    render_c_fallback, render_c_shim, render_makevars, render_r_wrapper, render_rust_kernels,
};

#[derive(Debug, Clone)]
pub struct NativeKernelSpec {
    pub fn_name: String,
    pub params: Vec<(String, bool)>, // (name, is_vector)
    pub out_len_expr_rs: String,
    pub out_len_expr_c: String,
    pub rs_body: String,
    pub c_body: String,
    pub r_fallback_body: String,
    pub span_start: usize,
    pub span_end: usize,
}

#[derive(Debug, Clone, Default)]
pub struct NativeBundleOutput {
    pub has_native: bool,
    pub r_source: String,
    pub kernels: Vec<NativeKernelSpec>,
    pub rust_kernels_rs: String,
    pub c_shim_c: String,
    pub c_fallback_c: String,
    pub makevars: String,
    pub makevars_win: String,
}

#[derive(Clone, Copy)]
enum TargetLang {
    Rust,
    C99,
    RFallback,
}

pub fn transpile_xr_with_native(source: &str) -> anyhow::Result<NativeBundleOutput> {
    transpile_xr_with_native_named(source, "<input.xr>")
}

pub fn transpile_xr_with_native_named(
    source: &str,
    source_name: &str,
) -> anyhow::Result<NativeBundleOutput> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        let errs = xr_syntax::collect_parse_errors(&parsed)
            .into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>()
            .join("; ");
        anyhow::bail!("parse errors: {errs}");
    }

    let safe_name = source_name.replace('\\', "/").replace('"', "\\\"");
    let prog = lower_program(&parsed.syntax());
    if prog.native_fns.is_empty() {
        let r_body = transpile_xr_to_r(source).map_err(|errs| {
            anyhow::anyhow!(
                "transpile errors: {}",
                errs.into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })?;
        return Ok(NativeBundleOutput {
            has_native: false,
            r_source: format!("#line 1 \"{safe_name}\"\n{r_body}"),
            ..Default::default()
        });
    }

    let mut kernels = Vec::new();
    for &(fn_id, attr_range) in &prog.native_fns {
        if let Some(spec) =
            extract_native_kernel(&prog, source, fn_id, usize::from(attr_range.start()))
        {
            kernels.push(spec);
        }
    }

    let mut patched_source = source.to_string();
    // Replace @native function definitions from back to front so byte offsets remain valid.
    let mut ordered = kernels.clone();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.span_start));
    for k in &ordered {
        let wrapper = render_r_wrapper(k);
        let next_line = source[..k.span_end].bytes().filter(|&b| b == b'\n').count() + 1;
        let replacement = format!("{wrapper}\n#line {next_line} \"{safe_name}\"\n");
        patched_source.replace_range(k.span_start..k.span_end, &replacement);
    }

    let r_body = transpile_xr_to_r(&patched_source).map_err(|errs| {
        anyhow::anyhow!(
            "transpile errors after @native lowering: {} | SOURCE:\n{}",
            errs.into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; "),
            patched_source
        )
    })?;
    let r_source = format!("#line 1 \"{safe_name}\"\n{r_body}");

    Ok(NativeBundleOutput {
        has_native: !kernels.is_empty(),
        r_source,
        rust_kernels_rs: render_rust_kernels(&kernels),
        c_shim_c: render_c_shim(&kernels),
        c_fallback_c: render_c_fallback(&kernels),
        makevars: render_makevars(false),
        makevars_win: render_makevars(true),
        kernels,
    })
}

fn extract_native_kernel(
    prog: &HirProgram,
    source: &str,
    fn_id: ExprId,
    attr_start: usize,
) -> Option<NativeKernelSpec> {
    let mut assign_name = None;
    let mut assign_end = None;
    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt
            && let HirExprKind::Assign { target, value, .. } = &prog.expr(*eid).kind
            && *value == fn_id
        {
            assign_name = Some(target.clone());
            assign_end = Some(usize::from(prog.expr(*eid).range.end()));
            break;
        }
    }
    let fn_name = assign_name?;
    let span_end = assign_end?;
    let HirExprKind::Function { params, body, .. } = &prog.expr(fn_id).kind else {
        return None;
    };

    let mut vec_vars = BTreeSet::new();
    collect_vector_params(prog, *body, &mut vec_vars);
    let param_specs: Vec<(String, bool)> = params
        .iter()
        .map(|p| (p.name.clone(), vec_vars.contains(&p.name)))
        .collect();

    let first_vec = param_specs
        .iter()
        .find(|(_, is_v)| *is_v)
        .map(|(n, _)| n.as_str())
        .unwrap_or("n");
    let out_len_expr_rs = if vec_vars.is_empty() {
        "1usize".to_string()
    } else {
        format!("{first_vec}_len")
    };
    let out_len_expr_c = if vec_vars.is_empty() {
        "1".to_string()
    } else {
        format!("(size_t)Rf_length(c_{first_vec})")
    };

    let rs_body = lower_block_to_target(prog, source, *body, TargetLang::Rust, &param_specs);
    let c_body = lower_block_to_target(prog, source, *body, TargetLang::C99, &param_specs);
    let r_fallback_body =
        lower_block_to_target(prog, source, *body, TargetLang::RFallback, &param_specs);

    Some(NativeKernelSpec {
        fn_name,
        params: param_specs,
        out_len_expr_rs,
        out_len_expr_c,
        rs_body,
        c_body,
        r_fallback_body,
        span_start: attr_start,
        span_end,
    })
}

fn collect_vector_params(prog: &HirProgram, expr_id: ExprId, vecs: &mut BTreeSet<String>) {
    match &prog.expr(expr_id).kind {
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind {
                vecs.insert(name.clone());
            }
            for a in args {
                collect_vector_params(prog, *a, vecs);
            }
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
        HirExprKind::For { seq, body, .. } => {
            collect_vector_params(prog, *seq, vecs);
            collect_vector_params(prog, *body, vecs);
        }
        HirExprKind::While { cond, body } => {
            collect_vector_params(prog, *cond, vecs);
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

fn lower_block_to_target(
    prog: &HirProgram,
    source: &str,
    body_id: ExprId,
    lang: TargetLang,
    params: &[(String, bool)],
) -> String {
    let mut locals: BTreeSet<String> = params.iter().map(|(n, _)| n.clone()).collect();
    let vec_set: BTreeSet<String> = params
        .iter()
        .filter(|(_, is_v)| *is_v)
        .map(|(n, _)| n.clone())
        .collect();
    let stmts = match &prog.expr(body_id).kind {
        HirExprKind::Block(s) => s.clone(),
        _ => vec![HirStmt::Expr(body_id)],
    };

    let mut out = String::new();
    for (idx, stmt) in stmts.iter().enumerate() {
        let HirStmt::Expr(eid) = stmt else {
            continue;
        };
        let is_last = idx + 1 == stmts.len();
        out.push_str(&lower_stmt_target(
            prog,
            source,
            *eid,
            lang,
            &mut locals,
            &vec_set,
            is_last,
        ));
    }
    out
}

fn is_numeric_alloc_call(prog: &HirProgram, eid: ExprId) -> bool {
    let HirExprKind::Call { callee, .. } = &prog.expr(eid).kind else {
        return false;
    };
    matches!(
        &prog.expr(*callee).kind,
        HirExprKind::Ident(n) if matches!(n.as_str(), "numeric" | "double")
    )
}

fn lower_stmt_target(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    lang: TargetLang,
    locals: &mut BTreeSet<String>,
    vec_set: &BTreeSet<String>,
    is_last: bool,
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
            let rhs = lower_expr_target(prog, source, *value, lang, vec_set);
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
        HirExprKind::Binary {
            op: HirBinOp::Other,
            lhs,
            rhs,
        } if matches!(&prog.expr(*lhs).kind, HirExprKind::Subset { .. }) => {
            if matches!(lang, TargetLang::Rust)
                && let HirExprKind::Subset { base, args, .. } = &prog.expr(*lhs).kind
                && let HirExprKind::Ident(name) = &prog.expr(*base).kind
                && let Some(idx_id) = args.first()
            {
                let idx = lower_expr_target(prog, source, *idx_id, lang, vec_set);
                let rhs_str = lower_expr_target(prog, source, *rhs, lang, vec_set);
                return format!(
                    "    {{\n        let idx0 = (({idx}) as usize).saturating_sub(1);\n        if idx0 >= {name}_out.len() {{ return -2; }}\n        {name}_out[idx0] = ({rhs_str}) as f64;\n    }}\n"
                );
            }
            let lhs_str = lower_subset_lhs(prog, source, *lhs, lang);
            let rhs_str = lower_expr_target(prog, source, *rhs, lang, vec_set);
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
            let (bound_rs, bound_c, seq_r) = lower_for_seq(prog, source, *seq);
            let body_str = lower_block_to_target_inner(prog, source, *body, lang, locals, vec_set);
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
            let c_str = lower_expr_target(prog, source, *cond, lang, vec_set);
            let t_str =
                lower_block_to_target_inner(prog, source, *then_branch, lang, locals, vec_set);
            let e_str = else_branch
                .map(|eb| lower_block_to_target_inner(prog, source, eb, lang, locals, vec_set));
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

fn lower_block_to_target_inner(
    prog: &HirProgram,
    source: &str,
    node_id: ExprId,
    lang: TargetLang,
    locals: &mut BTreeSet<String>,
    vec_set: &BTreeSet<String>,
) -> String {
    let stmts = match &prog.expr(node_id).kind {
        HirExprKind::Block(s) => s.clone(),
        _ => vec![HirStmt::Expr(node_id)],
    };
    let mut out = String::new();
    for s in stmts {
        if let HirStmt::Expr(eid) = s {
            out.push_str(&lower_stmt_target(
                prog, source, eid, lang, locals, vec_set, false,
            ));
        }
    }
    out
}

fn try_vectorize_r_for_loop(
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
    let HirExprKind::Binary {
        op: HirBinOp::Other,
        lhs,
        rhs,
    } = &prog.expr(eid).kind
    else {
        return None;
    };
    let HirExprKind::Subset { base, args, .. } = &prog.expr(*lhs).kind else {
        return None;
    };
    let HirExprKind::Ident(out_name) = &prog.expr(*base).kind else {
        return None;
    };
    if args.len() != 1
        || !matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(idx) if idx == loop_var)
    {
        return None;
    }
    // Lower elementwise expressions stripping `[i]` indexing from vector operands.
    let mut vec_ctx = vec_set.clone();
    vec_ctx.insert(loop_var.to_string());
    if let HirExprKind::If {
        cond,
        then_branch,
        else_branch: Some(eb),
    } = &prog.expr(*rhs).kind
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
            "  __xr_m <- ({c_vec})\n  {out_name} <- numeric(length(__xr_m))\n  if (any(__xr_m)) {out_name}[__xr_m] <- ({t_vec})[if (length({t_vec}) == 1L) 1L else __xr_m]\n  if (any(!__xr_m)) {out_name}[!__xr_m] <- ({e_vec})[if (length({e_vec}) == 1L) 1L else !__xr_m]\n"
        ));
    }
    let rhs_vec = lower_vec_r_expr(prog, source, *rhs, loop_var);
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
        HirExprKind::Subset { base, args, .. }
            if args.len() == 1
                && matches!(&prog.expr(args[0]).kind, HirExprKind::Ident(v) if v == loop_var) =>
        {
            lower_vec_r_expr(prog, source, *base, loop_var)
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

fn lower_subset_lhs(prog: &HirProgram, source: &str, lhs: ExprId, lang: TargetLang) -> String {
    if let HirExprKind::Subset { base, args, .. } = &prog.expr(lhs).kind
        && let HirExprKind::Ident(name) = &prog.expr(*base).kind
        && let Some(idx_id) = args.first()
    {
        let idx = lower_expr_target(prog, source, *idx_id, lang, &BTreeSet::new());
        return match lang {
            TargetLang::Rust => format!("{name}_out[(({idx}) as usize).saturating_sub(1)]"),
            TargetLang::C99 => format!("{name}_out[(size_t)({idx}) - 1]"),
            TargetLang::RFallback => format!("{name}[{idx}]"),
        };
    }
    slice_raw_source(prog, source, lhs)
}

fn lower_for_seq(prog: &HirProgram, source: &str, seq: ExprId) -> (String, String, String) {
    match &prog.expr(seq).kind {
        HirExprKind::Binary {
            op: HirBinOp::Seq,
            rhs,
            ..
        } => {
            let r_rs = lower_expr_target(prog, source, *rhs, TargetLang::Rust, &BTreeSet::new());
            let r_c = lower_expr_target(prog, source, *rhs, TargetLang::C99, &BTreeSet::new());
            (
                format!("({r_rs}) as usize"),
                format!("(size_t)({r_c})"),
                slice_raw_source(prog, source, seq),
            )
        }
        HirExprKind::Call { callee, args, .. } if matches!(&prog.expr(*callee).kind, HirExprKind::Ident(c) if c == "seq_along") =>
        {
            if let Some(first) = args.first().and_then(|a| a.value)
                && let HirExprKind::Ident(v) = &prog.expr(first).kind
            {
                return (
                    format!("{v}_len"),
                    format!("{v}_len"),
                    slice_raw_source(prog, source, seq),
                );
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

fn lower_expr_target(
    prog: &HirProgram,
    source: &str,
    eid: ExprId,
    lang: TargetLang,
    _vec_set: &BTreeSet<String>,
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
                        if raw.contains('.') || raw.contains('e') || raw.contains('E') {
                            format!("{raw}_f64")
                        } else {
                            format!("{raw}.0_f64")
                        }
                    }
                    TargetLang::C99 | TargetLang::RFallback => raw,
                }
            }
            _ => slice_raw_source(prog, source, eid),
        },
        HirExprKind::Ident(n) => {
            if matches!(lang, TargetLang::Rust | TargetLang::C99) && n == "pi" {
                "3.14159265358979323846".to_string()
            } else {
                n.clone()
            }
        }
        HirExprKind::Subset { base, args, .. } => {
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind
                && let Some(idx_id) = args.first()
            {
                let idx = lower_expr_target(prog, source, *idx_id, lang, _vec_set);
                return match lang {
                    TargetLang::Rust => format!(
                        "{{ let idx0 = (({idx}) as usize).saturating_sub(1); if idx0 >= {name}_in.len() {{ return -2; }} {name}_in[idx0] }}"
                    ),
                    TargetLang::C99 => format!("{name}_in[(size_t)({idx}) - 1]"),
                    TargetLang::RFallback => format!("{name}[{idx}]"),
                };
            }
            slice_raw_source(prog, source, eid)
        }
        HirExprKind::Unary { op, expr } => {
            let inner = lower_expr_target(prog, source, *expr, lang, _vec_set);
            match op {
                HirUnOp::Neg => format!("(-({inner}))"),
                HirUnOp::Not => format!("(!({inner}))"),
                _ => inner,
            }
        }
        HirExprKind::Binary { op, lhs, rhs } => {
            let l = lower_expr_target(prog, source, *lhs, lang, _vec_set);
            let r = lower_expr_target(prog, source, *rhs, lang, _vec_set);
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
                    a.value
                        .map(|v| lower_expr_target(prog, source, v, lang, _vec_set))
                })
                .collect();
            match lang {
                TargetLang::RFallback => format!("{cname}({})", argv.join(", ")),
                TargetLang::Rust | TargetLang::C99 => match cname.as_str() {
                    "length" if argv.len() == 1 => match lang {
                        TargetLang::Rust => format!("({}_len as f64)", argv[0]),
                        TargetLang::C99 => format!("((double){}_len)", argv[0]),
                        TargetLang::RFallback => unreachable!(),
                    },
                    "abs" if argv.len() == 1 => format!("fabs({})", argv[0]),
                    "max" | "pmax" if argv.len() == 2 => {
                        format!("(({0} > {1}) ? {0} : {1})", argv[0], argv[1])
                    }
                    "min" | "pmin" if argv.len() == 2 => {
                        format!("(({0} < {1}) ? {0} : {1})", argv[0], argv[1])
                    }
                    _ => format!("{cname}({})", argv.join(", ")),
                },
            }
        }
        _ => slice_raw_source(prog, source, eid),
    }
}

fn slice_raw_source(prog: &HirProgram, source: &str, eid: ExprId) -> String {
    let r = prog.expr(eid).range;
    source
        .get(usize::from(r.start())..usize::from(r.end()))
        .unwrap_or("")
        .trim()
        .to_string()
}

fn extract_raw_op(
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
