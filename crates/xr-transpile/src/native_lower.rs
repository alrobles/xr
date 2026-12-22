//! `@native -> XPtr` lowering to `#![no_std]` Rust + C `EXTPTRSXP` shim + `ifelse`-free vectorized R fallback.

use std::collections::BTreeSet;

use xr_hir::{
    ContractAtom, ExprId, HirBinOp, HirExprKind, HirProgram, HirStmt, KernelProofCert,
    certify_native_kernel, lower_program,
};
use xr_syntax::{RParserOptions, parse};

use crate::erasure::transpile_xr_to_r;
use crate::fmt::format_xr_source;
use crate::native_emit::{
    render_c_fallback, render_c_shim, render_makevars, render_r_wrapper, render_r_wrapper_cran,
    render_rust_kernels,
};
use crate::native_expr::{
    TargetLang, collect_vector_params, lower_expr_target, lower_expr_target_ctx_elide,
    lower_for_seq, lower_subset_lhs, slice_raw_source, try_vectorize_r_for_loop,
};
use crate::native_reduce::render_reduction_bodies;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    RealVec,
    IntVec,
    Scalar,
}

#[derive(Debug, Clone)]
pub struct NativeKernelSpec {
    pub fn_name: String,
    pub params: Vec<(String, bool)>, // (name, is_vector)
    pub param_kinds: Vec<ParamKind>,
    pub param_defaults: Vec<Option<String>>,
    pub is_scalar_return: bool,
    pub fp_mode: String,
    pub guard_tier: String,
    pub certified_0based_simd: bool,
    pub hoisted_entry_guards: Vec<ContractAtom>,
    pub out_len_expr_rs: String,
    pub out_len_expr_c: String,
    pub rs_body: String,
    pub rs_unchk_body: String,
    pub c_body: String,
    pub c_unchk_body: String,
    pub r_fallback_body: String,
    pub span_start: usize,
    pub span_end: usize,
}

#[derive(Debug, Clone, Default)]
pub struct NativeBundleOutput {
    pub has_native: bool,
    pub elided_calls_count: usize,
    pub r_source: String,
    pub kernels: Vec<NativeKernelSpec>,
    pub rust_kernels_rs: String,
    pub c_shim_c: String,
    pub c_fallback_c: String,
    pub makevars: String,
    pub makevars_win: String,
}

pub fn transpile_xr_with_native(source: &str) -> anyhow::Result<NativeBundleOutput> {
    transpile_xr_with_native_named(source, "<input.xr>")
}

pub fn transpile_xr_with_native_named(
    source: &str,
    source_name: &str,
) -> anyhow::Result<NativeBundleOutput> {
    transpile_xr_with_native_impl(source, source_name, false)
}

/// Transpiles `.xr` or annotated `.R` for CRAN packages: omits `#line` directives,
/// preserves parameter defaults without `.xptr`, and formats via `format_xr_source`.
pub fn transpile_xr_for_cran(source: &str) -> anyhow::Result<NativeBundleOutput> {
    transpile_xr_with_native_impl(source, "<cran>", true)
}

fn transpile_xr_with_native_impl(
    source: &str,
    source_name: &str,
    cran_mode: bool,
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
        let r_source = if cran_mode {
            format_xr_source(&r_body).map_err(|e| anyhow::anyhow!("format errors: {e:?}"))?
        } else {
            format!("#line 1 \"{safe_name}\"\n{r_body}")
        };
        return Ok(NativeBundleOutput {
            has_native: false,
            r_source,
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

    let elided_sites = xr_hir::certify_elided_call_sites(&prog, source);
    let mut patched_source = source.to_string();
    let mut patch_edits: Vec<(usize, usize, String)> = Vec::new();
    for k in &kernels {
        let wrapper = if cran_mode {
            render_r_wrapper_cran(k)
        } else {
            render_r_wrapper(k)
        };
        let replacement = if cran_mode {
            format!("{wrapper}\n")
        } else {
            let next_line = source[..k.span_end].bytes().filter(|&b| b == b'\n').count() + 1;
            format!("{wrapper}\n#line {next_line} \"{safe_name}\"\n")
        };
        patch_edits.push((k.span_start, k.span_end, replacement));
    }
    let mut elided_calls_count = 0usize;
    for site in &elided_sites {
        let s_start = usize::from(site.callee_range.start());
        let s_end = usize::from(site.callee_range.end());
        let inside_native = kernels
            .iter()
            .any(|k| s_start >= k.span_start && s_end <= k.span_end);
        if !inside_native {
            patch_edits.push((s_start, s_end, site.rewritten_callee.clone()));
            elided_calls_count += 1;
        }
    }
    patch_edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (s, e, rep) in patch_edits {
        patched_source.replace_range(s..e, &rep);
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
    let r_source = if cran_mode {
        format_xr_source(&r_body).map_err(|e| anyhow::anyhow!("format errors: {e:?}"))?
    } else {
        format!("#line 1 \"{safe_name}\"\n{r_body}")
    };

    Ok(NativeBundleOutput {
        has_native: !kernels.is_empty(),
        elided_calls_count,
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

    let cert = certify_native_kernel(prog, fn_id);
    let mut vec_vars = BTreeSet::new();
    collect_vector_params(prog, *body, &mut vec_vars);
    let param_specs: Vec<(String, bool)> = params
        .iter()
        .map(|p| (p.name.clone(), vec_vars.contains(&p.name)))
        .collect();
    let param_kinds: Vec<ParamKind> = param_specs
        .iter()
        .map(|(n, is_v)| {
            if !*is_v {
                ParamKind::Scalar
            } else if cert.int_vec_params.contains(n) {
                ParamKind::IntVec
            } else {
                ParamKind::RealVec
            }
        })
        .collect();
    let param_defaults: Vec<Option<String>> = params
        .iter()
        .map(|p| p.default.map(|d| slice_raw_source(prog, source, d)))
        .collect();

    let is_scalar_return = cert.scalar_reduction.is_some();
    let first_vec = param_specs
        .iter()
        .find(|(_, is_v)| *is_v)
        .map(|(n, _)| n.as_str())
        .unwrap_or("n");
    let out_vec = cert.unified_loop_len_var.as_deref().unwrap_or(first_vec);
    let out_len_expr_rs = if vec_vars.is_empty() || is_scalar_return {
        "1usize".to_string()
    } else {
        format!("{out_vec}_len")
    };
    let out_len_expr_c = if vec_vars.is_empty() || is_scalar_return {
        "1".to_string()
    } else {
        format!("XLENGTH(s_{out_vec})")
    };

    let vec_set: BTreeSet<String> = param_specs
        .iter()
        .filter(|(_, is_v)| *is_v)
        .map(|(n, _)| n.clone())
        .collect();
    let lower_bodies = |elide_guards: bool| -> (String, String) {
        if let Some(ref red) = cert.scalar_reduction {
            render_reduction_bodies(prog, source, &cert, red, &vec_set, elide_guards)
        } else {
            (
                lower_block_to_target(
                    prog,
                    source,
                    *body,
                    TargetLang::Rust,
                    &param_specs,
                    Some(&cert),
                    elide_guards,
                ),
                lower_block_to_target(
                    prog,
                    source,
                    *body,
                    TargetLang::C99,
                    &param_specs,
                    Some(&cert),
                    elide_guards,
                ),
            )
        }
    };
    let (rs_body, c_body) = lower_bodies(false);
    let (rs_unchk_body, c_unchk_body) = lower_bodies(true);
    let r_fallback_body = lower_block_to_target(
        prog,
        source,
        *body,
        TargetLang::RFallback,
        &param_specs,
        None,
        false,
    );

    let (guard_tier_s, certified_0based_simd) = xr_hir::classify_kernel_guard_tier(&cert);
    let fp_mode = xr_hir::fp_mode_label(cert.fp_mode).to_string();

    Some(NativeKernelSpec {
        fn_name,
        params: param_specs,
        param_kinds,
        param_defaults,
        is_scalar_return,
        fp_mode,
        guard_tier: guard_tier_s.to_string(),
        certified_0based_simd,
        hoisted_entry_guards: cert.hoisted_entry_guards,
        out_len_expr_rs,
        out_len_expr_c,
        rs_body,
        rs_unchk_body,
        c_body,
        c_unchk_body,
        r_fallback_body,
        span_start: attr_start,
        span_end,
    })
}

fn lower_block_to_target(
    prog: &HirProgram,
    source: &str,
    body_id: ExprId,
    lang: TargetLang,
    params: &[(String, bool)],
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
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

    let skip = if matches!(lang, TargetLang::RFallback) {
        0
    } else {
        cert.map_or(0, |c| c.leading_stopifnot_stmts)
    };
    let mut out = String::new();
    if !elide_guards && let Some(c) = cert {
        for pv in &c.pre_scan_finite_check_vecs {
            if vec_set.contains(pv) {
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
    }
    for (idx, stmt) in stmts.iter().enumerate().skip(skip) {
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
            None,
            cert,
            elide_guards,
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
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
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
                        "    unsafe {{ *{name}_out.get_unchecked_mut({zvar}) = ({rhs_str}) as f64; }}\n"
                    );
                }
                if matches!(lang, TargetLang::C99)
                    && let Some(c) = cert
                    && c.proven_in_bounds_accesses.contains(&eid.0)
                    && let Some((lv, zvar)) = loop_0b
                    && matches!(&prog.expr(*idx_id).kind, HirExprKind::Ident(v) if v == lv)
                {
                    return format!("    {name}_out[{zvar}] = (double)({rhs_str});\n");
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
                        "    {{\n        let idx0 = (({idx}) as usize).saturating_sub(1);\n        if idx0 >= {name}_out.len() {{ return -2; }}\n        {name}_out[idx0] = ({rhs_str}) as f64;\n    }}\n"
                    ),
                    TargetLang::C99 => {
                        format!("    {name}_out[(size_t)({idx}) - 1] = (double)({rhs_str});\n")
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
                && !c.proven_in_bounds_accesses.is_empty()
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
                    Some(c),
                    elide_guards,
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
                        let mut fin_check = String::new();
                        if has_fin {
                            for fv in &c.fused_finite_check_vecs {
                                fin_check.push_str(&format!(
                                    "        if (!isfinite({fv}_in[{zvar}])) return -3;\n"
                                ));
                            }
                        }
                        format!(
                            "    for (size_t {zvar} = 0; {zvar} < {bound_vec}_len; ++{zvar}) {{\n{fin_check}{body_str}    }}\n"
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
                cert,
                elide_guards,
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
                cert,
                elide_guards,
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
                    cert,
                    elide_guards,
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
    cert: Option<&KernelProofCert>,
    elide_guards: bool,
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
                cert,
                elide_guards,
            ));
        }
    }
    out
}
