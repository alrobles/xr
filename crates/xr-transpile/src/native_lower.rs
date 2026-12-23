//! `@native -> XPtr` lowering to `#![no_std]` Rust + C `EXTPTRSXP` shim + `ifelse`-free vectorized R fallback.

use std::collections::BTreeSet;

use xr_hir::{
    ContractAtom, ExprId, HirExprKind, HirProgram, HirStmt, certify_native_kernel, lower_program,
};
use xr_syntax::{RParserOptions, parse};

use crate::erasure::transpile_xr_to_r;
use crate::fmt::format_xr_source;
use crate::native_emit::{
    render_c_fallback, render_c_shim, render_makevars, render_r_wrapper, render_r_wrapper_cran,
    render_rust_kernels,
};
use crate::native_expr::{TargetLang, build_native_fallback_stopifnot, slice_raw_source};
use crate::native_reduce::render_reduction_bodies;
use crate::native_stmt::lower_block_to_target;
use crate::native_tuple::{
    collect_matrix_params, collect_vector_params, detect_fixed_out_len, detect_multi_out_return,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    RealVec,
    IntVec,
    RealMat,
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
    pub proven_finite_scalars: BTreeSet<String>,
    pub hoisted_entry_guards: Vec<ContractAtom>,
    pub domain_elem_guards: Vec<ContractAtom>,
    pub residual_requires_clauses: Vec<String>,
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
    let pre_injected = crate::pure_r::inject_contract_stopifnot_non_native(source, !cran_mode)?;
    let source = pre_injected.as_str();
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
    let mut mat_vars = BTreeSet::new();
    collect_matrix_params(prog, *body, &mut mat_vars);
    for p in params {
        if let Some(ref ty) = p.ty
            && is_matrix_type_expr(ty)
        {
            mat_vars.insert(p.name.clone());
        }
    }
    for m in &mat_vars {
        vec_vars.insert(m.clone());
    }
    let param_specs: Vec<(String, bool)> = params
        .iter()
        .map(|p| (p.name.clone(), vec_vars.contains(&p.name)))
        .collect();
    let param_kinds: Vec<ParamKind> = param_specs
        .iter()
        .map(|(n, is_v)| {
            if !*is_v {
                ParamKind::Scalar
            } else if mat_vars.contains(n) {
                ParamKind::RealMat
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

    let multi_out = if cert.scalar_reduction.is_none() {
        detect_multi_out_return(prog, *body, &param_specs)
    } else {
        None
    };
    let fixed_buf_len = detect_fixed_out_len(prog, source, *body);
    let is_scalar_return =
        cert.scalar_reduction.is_some() || multi_out.is_some() || fixed_buf_len.is_some();
    let first_vec = param_specs
        .iter()
        .find(|(_, is_v)| *is_v)
        .map(|(n, _)| n.as_str())
        .unwrap_or("n");
    let out_vec = cert.unified_loop_len_var.as_deref().unwrap_or(first_vec);
    let out_len_expr_rs = if let Some(ref mo) = multi_out {
        format!("{}usize", mo.out_len())
    } else if let Some(k) = fixed_buf_len {
        format!("{k}usize")
    } else if vec_vars.is_empty() || cert.scalar_reduction.is_some() {
        "1usize".to_string()
    } else {
        format!("{out_vec}_len")
    };
    let out_len_expr_c = if let Some(ref mo) = multi_out {
        format!("{}", mo.out_len())
    } else if let Some(k) = fixed_buf_len {
        format!("{k}")
    } else if vec_vars.is_empty() || cert.scalar_reduction.is_some() {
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
                    multi_out.as_ref(),
                ),
                lower_block_to_target(
                    prog,
                    source,
                    *body,
                    TargetLang::C99,
                    &param_specs,
                    Some(&cert),
                    elide_guards,
                    multi_out.as_ref(),
                ),
            )
        }
    };
    let (rs_body, c_body) = lower_bodies(false);
    let (rs_unchk_body, c_unchk_body) = lower_bodies(true);
    let fallback_guard =
        build_native_fallback_stopifnot(prog, source, fn_id, &param_specs, &param_kinds, &cert);
    let r_fallback_raw = lower_block_to_target(
        prog,
        source,
        *body,
        TargetLang::RFallback,
        &param_specs,
        None,
        false,
        None,
    );
    let r_fallback_body = format!("{fallback_guard}{r_fallback_raw}");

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
        proven_finite_scalars: cert.proven_finite_scalars,
        hoisted_entry_guards: cert.hoisted_entry_guards,
        domain_elem_guards: cert.domain_elem_guards,
        residual_requires_clauses: cert.residual_requires_clauses,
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

fn is_matrix_type_expr(ty: &xr_hir::HirTypeExpr) -> bool {
    match ty {
        xr_hir::HirTypeExpr::Named { name, .. } => name == "Matrix",
        xr_hir::HirTypeExpr::Finite { inner, .. } | xr_hir::HirTypeExpr::NoNa { inner, .. } => {
            is_matrix_type_expr(inner)
        }
        _ => false,
    }
}
