//! Code emitters for `@native -> XPtr` (`#![no_std]` Rust, `gctorture`-safe C shim, C99 fallback, Makevars, and R wrapper).

use xr_hir::{CmpOp, ContractAtom};

use crate::native_lower::{NativeKernelSpec, ParamKind};

fn format_sig_with_defaults(k: &NativeKernelSpec) -> String {
    k.params
        .iter()
        .enumerate()
        .map(|(idx, (name, _))| {
            if let Some(Some(def)) = k.param_defaults.get(idx) {
                format!("{name} = {def}")
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn render_r_wrapper(k: &NativeKernelSpec) -> String {
    let pnames: Vec<&str> = k.params.iter().map(|(n, _)| n.as_str()).collect();
    let sig_plain = pnames.join(", ");
    let sig_defaults = format_sig_with_defaults(k);
    let sig_with_xptr = if sig_defaults.is_empty() {
        ".xptr = NULL".to_string()
    } else {
        format!("{sig_defaults}, .xptr = NULL")
    };
    let call_args = if pnames.is_empty() {
        ".xptr".to_string()
    } else {
        format!(".xptr, {sig_plain}")
    };
    let comma_args = if pnames.is_empty() {
        String::new()
    } else {
        format!(", {sig_plain}")
    };
    let name = &k.fn_name;
    let residual_guard = if k.residual_requires_clauses.is_empty() {
        String::new()
    } else {
        format!("  stopifnot({})\n", k.residual_requires_clauses.join(", "))
    };
    format!(
        r#"{name} <- function({sig_with_xptr}) {{
{residual_guard}  if (is.null(.xptr) && is.loaded("C_xr_native_{name}_xptr")) {{
    .xptr <- .Call("C_xr_native_{name}_xptr")
  }}
  if (!is.null(.xptr) && is.loaded("C_xr_native_{name}_invoke")) {{
    .xr_res <- .Call("C_xr_native_{name}_invoke", {call_args})
    if (!is.null(.xr_res)) return(.xr_res)
  }}
  .xr_fallback_{name}({sig_plain})
}}
{name}_make_xptr <- function() .Call("C_xr_native_{name}_xptr")
.xr_unchk_{name} <- function({sig_defaults}) {{
  if (is.loaded("C_xr_native_{name}_unchk")) {{
    .xr_res <- .Call("C_xr_native_{name}_unchk"{comma_args})
    if (!is.null(.xr_res)) return(.xr_res)
  }}
  .xr_fallback_{name}({sig_plain})
}}
.xr_fallback_{name} <- function({sig_defaults}) {{
{body}}}"#,
        body = k.r_fallback_body
    )
}

pub(crate) fn render_r_wrapper_cran(k: &NativeKernelSpec) -> String {
    let pnames: Vec<&str> = k.params.iter().map(|(n, _)| n.as_str()).collect();
    let sig_plain = pnames.join(", ");
    let sig_defaults = format_sig_with_defaults(k);
    let comma_args = if pnames.is_empty() {
        String::new()
    } else {
        format!(", {sig_plain}")
    };
    let name = &k.fn_name;
    let residual_guard = if k.residual_requires_clauses.is_empty() {
        String::new()
    } else {
        format!("  stopifnot({})\n", k.residual_requires_clauses.join(", "))
    };
    format!(
        r#"{name} <- function({sig_defaults}) {{
{residual_guard}  if (is.loaded("C_xr_native_{name}_direct")) {{
    .xr_res <- .Call("C_xr_native_{name}_direct"{comma_args})
    if (!is.null(.xr_res)) return(.xr_res)
  }}
  .xr_fallback_{name}({sig_plain})
}}
.xr_unchk_{name} <- function({sig_defaults}) {{
  if (is.loaded("C_xr_native_{name}_unchk")) {{
    .xr_res <- .Call("C_xr_native_{name}_unchk"{comma_args})
    if (!is.null(.xr_res)) return(.xr_res)
  }}
  .xr_fallback_{name}({sig_plain})
}}
.xr_fallback_{name} <- function({sig_defaults}) {{
{body}}}"#,
        body = k.r_fallback_body
    )
}

pub(crate) fn render_rust_kernels(kernels: &[NativeKernelSpec]) -> String {
    crate::native_cpuid::render_rust_kernels_multiversion(kernels)
}

pub(crate) fn render_c_shim(kernels: &[NativeKernelSpec]) -> String {
    render_c_shim_for_pkg(kernels, None)
}

fn cmp_op_c(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Eq => "==",
        CmpOp::Ne => "!=",
        CmpOp::Ge => ">=",
        CmpOp::Gt => ">",
    }
}

fn is_scalar_or_len1(k: &NativeKernelSpec, name: &str) -> bool {
    k.params.iter().any(|(n, iv)| n == name && !*iv)
        || (k.params.iter().any(|(n, iv)| n == name && *iv)
            && k.hoisted_entry_guards
                .iter()
                .any(|g| matches!(g, ContractAtom::LenEqConst(lv, 1) if lv == name)))
}

fn render_hoisted_c_guards(k: &NativeKernelSpec) -> String {
    let mut s = String::new();
    for sc in &k.proven_finite_scalars {
        if k.params.iter().any(|(n, iv)| n == sc && !*iv) {
            s.push_str(&format!(
                "    if (!R_FINITE(xr_as_scalar_real(s_{sc}))) Rf_error(\"Contract violation: is.finite({sc}) is not TRUE\");\n"
            ));
        }
    }
    for g in &k.hoisted_entry_guards {
        match g {
            ContractAtom::LenEq(a, b) => {
                let a_is_vec = k.params.iter().any(|(n, v)| n == a && *v);
                let b_is_vec = k.params.iter().any(|(n, v)| n == b && *v);
                if a_is_vec && b_is_vec {
                    s.push_str(&format!(
                        "    if (XLENGTH(s_{a}) != XLENGTH(s_{b})) Rf_error(\"Contract violation: length({a}) == length({b}) is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::LenGe(v, min_len) => {
                if k.params.iter().any(|(n, iv)| n == v && *iv) {
                    s.push_str(&format!(
                        "    if (XLENGTH(s_{v}) < {min_len}) Rf_error(\"Contract violation: length({v}) >= {min_len} is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::LenEqConst(v, exact_len) => {
                if k.params.iter().any(|(n, _)| n == v) {
                    s.push_str(&format!(
                        "    if (XLENGTH(s_{v}) != {exact_len}) Rf_error(\"Contract violation: length({v}) == {exact_len} is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::NoDim(v) => {
                if k.params.iter().any(|(n, _)| n == v) {
                    s.push_str(&format!(
                        "    if (Rf_getAttrib(s_{v}, R_DimSymbol) != R_NilValue) Rf_error(\"Contract violation: is.null(dim({v})) is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::LenEqMatDim {
                vec_var,
                mat_var,
                is_ncol,
            } => {
                let vec_ok = k.params.iter().any(|(n, v)| n == vec_var && *v);
                let mat_ok = k.params.iter().any(|(n, v)| n == mat_var && *v);
                if vec_ok && mat_ok {
                    let (dim_fn, dim_name) = if *is_ncol {
                        ("Rf_ncols", "ncol")
                    } else {
                        ("Rf_nrows", "nrow")
                    };
                    s.push_str(&format!(
                        "    if (XLENGTH(s_{vec_var}) != (R_xlen_t){dim_fn}(s_{mat_var})) Rf_error(\"Contract violation: length({vec_var}) == {dim_name}({mat_var}) is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::MatDimGe {
                mat_var,
                is_ncol,
                min_val,
            } => {
                if k.params.iter().any(|(n, v)| n == mat_var && *v) {
                    let (dim_fn, dim_name) = if *is_ncol {
                        ("Rf_ncols", "ncol")
                    } else {
                        ("Rf_nrows", "nrow")
                    };
                    s.push_str(&format!(
                        "    if ((R_xlen_t){dim_fn}(s_{mat_var}) < {min_val}) Rf_error(\"Contract violation: {dim_name}({mat_var}) >= {min_val} is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::MatDimEqConst {
                mat_var,
                is_ncol,
                val,
            } => {
                if k.params.iter().any(|(n, v)| n == mat_var && *v) {
                    let (dim_fn, dim_name) = if *is_ncol {
                        ("Rf_ncols", "ncol")
                    } else {
                        ("Rf_nrows", "nrow")
                    };
                    s.push_str(&format!(
                        "    if ((R_xlen_t){dim_fn}(s_{mat_var}) != {val}) Rf_error(\"Contract violation: {dim_name}({mat_var}) == {val} is not TRUE\");\n"
                    ));
                }
            }
            ContractAtom::ScalarCmp { var, op, bound } if is_scalar_or_len1(k, var) => {
                let op_s = cmp_op_c(*op);
                s.push_str(&format!(
                    "    if (XLENGTH(s_{var}) < 1 || !(xr_as_scalar_real(s_{var}) {op_s} {bound:?})) Rf_error(\"Contract violation: {var} {op_s} {bound:?} is not TRUE\");\n"
                ));
            }
            ContractAtom::ScalarVarCmp { lhs, op, rhs }
                if is_scalar_or_len1(k, lhs) && is_scalar_or_len1(k, rhs) =>
            {
                let op_s = cmp_op_c(*op);
                s.push_str(&format!(
                    "    if (XLENGTH(s_{lhs}) < 1 || XLENGTH(s_{rhs}) < 1 || !(xr_as_scalar_real(s_{lhs}) {op_s} xr_as_scalar_real(s_{rhs}))) Rf_error(\"Contract violation: {lhs} {op_s} {rhs} is not TRUE\");\n"
                ));
            }
            _ => {}
        }
    }
    s
}

pub(crate) fn render_c_shim_for_pkg(
    kernels: &[NativeKernelSpec],
    pkg_c_init: Option<&str>,
) -> String {
    let mut out = String::from(
        r#"#include <R.h>
#include <Rinternals.h>
#include <Rversion.h>
#include <R_ext/Rdynload.h>
#include <R_ext/Visibility.h>
#include <stdint.h>
#include <stddef.h>

extern int xr_native_backend_id(void);
extern int xr_native_init_dispatch(void);
extern int xr_native_simd_tier(void);
extern int xr_native_select_simd_tier(int requested);

static const char *xr_tier_label(int tier) {
    if (tier == 2) return "x86_64-avx2";
    if (tier == 1) {
#if defined(__aarch64__) || defined(_M_ARM64)
        return "aarch64-neon";
#else
        return "x86_64-sse2";
#endif
    }
    return "c99-fallback";
}

SEXP C_xr_native_backend_kind(void) {
    int id = xr_native_backend_id();
    const char *kind = "c99-fallback";
    if (id == 1) {
#ifdef XR_NATIVE_PREBUILT
        kind = "prebuilt-rust";
#else
        kind = "local-rustc";
#endif
    }
    return Rf_mkString(kind);
}

SEXP C_xr_native_simd_tier(void) {
    return Rf_mkString(xr_tier_label(xr_native_simd_tier()));
}

SEXP C_xr_native_select_simd_tier(SEXP s_req) {
    int req = Rf_asInteger(s_req);
    return Rf_mkString(xr_tier_label(xr_native_select_simd_tier(req)));
}

static void xr_native_noop_fin(SEXP xptr) { (void)xptr; }

#if defined(R_VERSION) && R_VERSION >= R_Version(4, 5, 0)
static SEXP xr_check_structural_attr_cb(SEXP tag, SEXP val, void *data) {
    (void)val;
    if (tag != R_DimSymbol && tag != R_DimNamesSymbol && tag != R_NamesSymbol) {
        *(int *)data = 0;
        return tag;
    }
    return NULL;
}
static int xr_has_any_attrib(SEXP s) {
    return ANY_ATTRIB(s) != 0;
}
static int xr_is_structural_only(SEXP s) {
    if (!ANY_ATTRIB(s)) return 1;
    int ok = 1;
    R_mapAttrib(s, xr_check_structural_attr_cb, &ok);
    return ok;
}
#else
static int xr_has_any_attrib(SEXP s) {
    return ATTRIB(s) != R_NilValue;
}
static int xr_is_structural_only(SEXP s) {
    for (SEXP a = ATTRIB(s); a != R_NilValue; a = CDR(a)) {
        SEXP tag = TAG(a);
        if (tag != R_DimSymbol && tag != R_DimNamesSymbol && tag != R_NamesSymbol) return 0;
    }
    return 1;
}
#endif

static int xr_is_fast_num_sexp(SEXP s) {
    if (Rf_isObject(s) || Rf_isS4(s)) return 0;
    int t = TYPEOF(s);
    if (t != REALSXP && t != INTSXP) return 0;
    return xr_is_structural_only(s);
}

static int xr_is_fast_int_sexp(SEXP s) {
    if (Rf_isObject(s) || Rf_isS4(s)) return 0;
    return TYPEOF(s) == INTSXP && xr_is_structural_only(s);
}

static int xr_is_fast_mat_sexp(SEXP s) {
    if (Rf_isObject(s) || Rf_isS4(s)) return 0;
    int t = TYPEOF(s);
    if (t != REALSXP && t != INTSXP) return 0;
    return Rf_isMatrix(s) && xr_is_structural_only(s);
}

static int xr_is_fast_scalar_sexp(SEXP s) {
    if (Rf_isObject(s) || Rf_isS4(s)) return 0;
    int t = TYPEOF(s);
    if (t != REALSXP && t != INTSXP) return 0;
    return XLENGTH(s) == 1 && !xr_has_any_attrib(s);
}

static SEXP xr_check_conformable_and_pick_attrib(int nvecs, const SEXP *vecs, R_xlen_t out_len, int *should_bounce) {
    SEXP first_dim = R_NilValue;
    SEXP dim_src = R_NilValue;
    SEXP names_src = R_NilValue;
    for (int i = 0; i < nvecs; ++i) {
        SEXP v = vecs[i];
        SEXP dv = Rf_getAttrib(v, R_DimSymbol);
        if (dv != R_NilValue) {
            if (XLENGTH(v) != out_len) { *should_bounce = 1; return R_NilValue; }
            if (first_dim == R_NilValue) {
                first_dim = dv;
                dim_src = v;
            } else {
                if (XLENGTH(dv) != XLENGTH(first_dim)) Rf_error("non-conformable arrays");
                const int *d1 = INTEGER_RO(first_dim), *d2 = INTEGER_RO(dv);
                for (R_xlen_t k = 0; k < XLENGTH(dv); ++k) {
                    if (d1[k] != d2[k]) Rf_error("non-conformable arrays");
                }
            }
        } else if (names_src == R_NilValue && XLENGTH(v) == out_len && xr_has_any_attrib(v)) {
            names_src = v;
        }
    }
    return (dim_src != R_NilValue) ? dim_src : names_src;
}

static const double *xr_as_real_vec_ro(SEXP s, SEXP *tmp_prot, int *nprot) {
    if (TYPEOF(s) == REALSXP) {
        *tmp_prot = R_NilValue;
        return REAL_RO(s);
    }
    R_xlen_t n = XLENGTH(s);
    SEXP buf = PROTECT(Rf_allocVector(REALSXP, n));
    *nprot += 1;
    *tmp_prot = buf;
    double *dst = REAL(buf);
    if (TYPEOF(s) == INTSXP) {
        const int *src = INTEGER_RO(s);
        for (R_xlen_t i = 0; i < n; ++i) dst[i] = (src[i] == NA_INTEGER) ? NA_REAL : (double)src[i];
    } else {
        const int *src = LOGICAL_RO(s);
        for (R_xlen_t i = 0; i < n; ++i) dst[i] = (src[i] == NA_LOGICAL) ? NA_REAL : (double)src[i];
    }
    return REAL_RO(buf);
}

static double xr_as_scalar_real(SEXP s) {
    if (TYPEOF(s) == REALSXP) return REAL_RO(s)[0];
    if (TYPEOF(s) == INTSXP) {
        int v = INTEGER_RO(s)[0];
        return (v == NA_INTEGER) ? NA_REAL : (double)v;
    }
    int v = LOGICAL_RO(s)[0];
    return (v == NA_LOGICAL) ? NA_REAL : (double)v;
}

"#,
    );

    let mut reg_entries = vec![
        "    {\"C_xr_native_backend_kind\", (DL_FUNC) &C_xr_native_backend_kind, 0}".to_string(),
        "    {\"C_xr_native_simd_tier\", (DL_FUNC) &C_xr_native_simd_tier, 0}".to_string(),
        "    {\"C_xr_native_select_simd_tier\", (DL_FUNC) &C_xr_native_select_simd_tier, 1}"
            .to_string(),
    ];

    for k in kernels {
        let mut c_sig = Vec::new();
        let mut sexps = Vec::new();
        let mut vec_names = Vec::new();
        let mut fast_checks = String::new();
        let mut vec_extracts = String::new();
        let mut call_args = Vec::new();

        for ((p, _), kind) in k.params.iter().zip(k.param_kinds.iter()) {
            sexps.push(format!("SEXP s_{p}"));
            match kind {
                ParamKind::RealVec => {
                    c_sig.push(format!("const double *{p}_ptr, size_t {p}_len"));
                    fast_checks.push_str(&format!(
                        "    if (!xr_is_fast_num_sexp(s_{p})) return R_NilValue;\n"
                    ));
                    vec_names.push(format!("s_{p}"));
                    vec_extracts.push_str(&format!(
                        "    SEXP tmp_{p} = R_NilValue;\n    const double *p_{p} = xr_as_real_vec_ro(s_{p}, &tmp_{p}, &nprot);\n    size_t l_{p} = (size_t)XLENGTH(s_{p});\n"
                    ));
                    call_args.push(format!("p_{p}, l_{p}"));
                }
                ParamKind::IntVec => {
                    c_sig.push(format!("const int32_t *{p}_ptr, size_t {p}_len"));
                    fast_checks.push_str(&format!(
                        "    if (!xr_is_fast_int_sexp(s_{p})) return R_NilValue;\n"
                    ));
                    vec_names.push(format!("s_{p}"));
                    vec_extracts.push_str(&format!(
                        "    const int32_t *p_{p} = (const int32_t *)INTEGER_RO(s_{p});\n    size_t l_{p} = (size_t)XLENGTH(s_{p});\n"
                    ));
                    call_args.push(format!("p_{p}, l_{p}"));
                }
                ParamKind::RealMat => {
                    c_sig.push(format!(
                        "const double *{p}_ptr, size_t {p}_nrow, size_t {p}_ncol"
                    ));
                    fast_checks.push_str(&format!(
                        "    if (!xr_is_fast_mat_sexp(s_{p})) return R_NilValue;\n"
                    ));
                    vec_extracts.push_str(&format!(
                        "    SEXP tmp_{p} = R_NilValue;\n    const double *p_{p} = xr_as_real_vec_ro(s_{p}, &tmp_{p}, &nprot);\n    size_t nr_{p} = (size_t)Rf_nrows(s_{p});\n    size_t nc_{p} = (size_t)Rf_ncols(s_{p});\n"
                    ));
                    call_args.push(format!("p_{p}, nr_{p}, nc_{p}"));
                }
                ParamKind::Scalar => {
                    c_sig.push(format!("double {p}"));
                    fast_checks.push_str(&format!(
                        "    if (!xr_is_fast_scalar_sexp(s_{p})) return R_NilValue;\n"
                    ));
                    vec_extracts
                        .push_str(&format!("    double v_{p} = xr_as_scalar_real(s_{p});\n"));
                    call_args.push(format!("v_{p}"));
                }
            }
        }
        c_sig.push("double *out_ptr, size_t out_len".to_string());
        let c_sig_s = c_sig.join(", ");
        let sexps_no_xptr = if sexps.is_empty() {
            "void".to_string()
        } else {
            sexps.join(", ")
        };
        let sexps_with_xptr = if sexps.is_empty() {
            "SEXP xptr".to_string()
        } else {
            format!("SEXP xptr, {}", sexps.join(", "))
        };
        let fwd_args = if k.params.is_empty() {
            String::new()
        } else {
            let s_list: Vec<String> = k.params.iter().map(|(p, _)| format!("s_{p}")).collect();
            format!(", {}", s_list.join(", "))
        };
        let impl_sig = format!(
            "xr_fn_{name} fn{fwd_sig}",
            name = k.fn_name,
            fwd_sig = if sexps.is_empty() {
                String::new()
            } else {
                format!(", {}", sexps.join(", "))
            }
        );
        let hoisted_guards = render_hoisted_c_guards(k);
        let attrib_block = if k.is_scalar_return || vec_names.is_empty() {
            "    SEXP attrib_src = R_NilValue;\n".to_string()
        } else {
            let arr_init = vec_names.join(", ");
            format!(
                "    const SEXP vecs[] = {{ {arr_init} }};\n    int should_bounce = 0;\n    SEXP attrib_src = xr_check_conformable_and_pick_attrib({nv}, vecs, out_len, &should_bounce);\n    if (should_bounce) return R_NilValue;\n",
                nv = vec_names.len()
            )
        };

        out.push_str(&format!(
            r#"extern int xr_native_{name}({c_sig_s});
extern int xr_native_{name}_unchk({c_sig_s});
typedef int (*xr_fn_{name})({c_sig_s});

static SEXP xr_native_{name}_impl({impl_sig}) {{
{fast_checks}{hoisted_guards}    R_xlen_t out_len = (R_xlen_t)({out_len});
{attrib_block}    int nprot = 1;
    SEXP out = PROTECT(Rf_allocVector(REALSXP, out_len));
{vec_extracts}    double xr_dummy_out = 0.0;
    double *p_out = (out_len == 0) ? &xr_dummy_out : REAL(out);
    int rc = fn({call_args}, p_out, (size_t)out_len);
    if (rc == -3) {{
        UNPROTECT(nprot);
        Rf_error("Contract violation: all(is.finite(...)) is not TRUE");
    }}
    if (rc == -4) {{
        UNPROTECT(nprot);
        Rf_error("Contract violation: index out of bounds or NA_integer_");
    }}
    if (rc == -5) {{
        UNPROTECT(nprot);
        Rf_error("Contract violation: vector domain constraint failed");
    }}
    if (rc != 0) {{
        UNPROTECT(nprot);
        Rf_error("@native kernel returned %d", rc);
    }}
    if (attrib_src != R_NilValue) SHALLOW_DUPLICATE_ATTRIB(out, attrib_src);
    UNPROTECT(nprot);
    return out;
}}

SEXP C_xr_native_{name}_xptr(void) {{
    SEXP tag = Rf_install("xr_native_kernel_v1");
    SEXP xp = PROTECT(R_MakeExternalPtr((void *)(uintptr_t)&xr_native_{name}, tag, R_NilValue));
    R_RegisterCFinalizerEx(xp, xr_native_noop_fin, TRUE);
    UNPROTECT(1);
    return xp;
}}

SEXP C_xr_native_{name}_invoke({sexps_with_xptr}) {{
    SEXP tag = Rf_install("xr_native_kernel_v1");
    if (TYPEOF(xptr) != EXTPTRSXP || R_ExternalPtrTag(xptr) != tag) Rf_error("invalid @native XPtr");
    xr_fn_{name} fn = (xr_fn_{name})(uintptr_t)R_ExternalPtrAddr(xptr);
    if (!fn) Rf_error("NULL @native XPtr");
    return xr_native_{name}_impl(fn{fwd_args});
}}

SEXP C_xr_native_{name}_direct({sexps_no_xptr}) {{
    return xr_native_{name}_impl(&xr_native_{name}{fwd_args});
}}

SEXP C_xr_native_{name}_unchk({sexps_no_xptr}) {{
    return xr_native_{name}_impl(&xr_native_{name}_unchk{fwd_args});
}}

"#,
            name = k.fn_name,
            out_len = k.out_len_expr_c,
            call_args = call_args.join(", "),
        ));

        let n_params = k.params.len();
        reg_entries.push(format!(
            "    {{\"C_xr_native_{name}_direct\", (DL_FUNC) &C_xr_native_{name}_direct, {n_params}}}",
            name = k.fn_name
        ));
        reg_entries.push(format!(
            "    {{\"C_xr_native_{name}_unchk\", (DL_FUNC) &C_xr_native_{name}_unchk, {n_params}}}",
            name = k.fn_name
        ));
        reg_entries.push(format!(
            "    {{\"C_xr_native_{name}_invoke\", (DL_FUNC) &C_xr_native_{name}_invoke, {n_inv}}}",
            name = k.fn_name,
            n_inv = n_params + 1
        ));
        reg_entries.push(format!(
            "    {{\"C_xr_native_{name}_xptr\", (DL_FUNC) &C_xr_native_{name}_xptr, 0}}",
            name = k.fn_name
        ));
    }

    if let Some(pkg_sym) = pkg_c_init {
        out.push_str(&format!(
            "static const R_CallMethodDef CallEntries[] = {{\n{entries},\n    {{NULL, NULL, 0}}\n}};\n\nvoid attribute_visible R_init_{pkg_sym}(DllInfo *dll) {{\n    xr_native_init_dispatch();\n    R_registerRoutines(dll, NULL, CallEntries, NULL, NULL);\n    R_useDynamicSymbols(dll, FALSE);\n}}\n",
            entries = reg_entries.join(",\n")
        ));
    }

    out
}

pub(crate) fn render_c_fallback(kernels: &[NativeKernelSpec]) -> String {
    let mut out = String::from(
        "#include <math.h>\n#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\nint xr_native_backend_id(void) { return 2; }\nint xr_native_init_dispatch(void) { return 0; }\nint xr_native_simd_tier(void) { return 0; }\nint xr_native_select_simd_tier(int requested) { (void)requested; return 0; }\n\n",
    );
    for k in kernels {
        let mut c_params = Vec::new();
        let mut mat_len_binds = String::new();
        for ((p, _), kind) in k.params.iter().zip(k.param_kinds.iter()) {
            match kind {
                ParamKind::RealVec => {
                    c_params.push(format!("const double *{p}_in, size_t {p}_len"))
                }
                ParamKind::IntVec => {
                    c_params.push(format!("const int32_t *{p}_in, size_t {p}_len"))
                }
                ParamKind::RealMat => {
                    c_params.push(format!(
                        "const double *{p}_in, size_t {p}_nrow, size_t {p}_ncol"
                    ));
                    mat_len_binds.push_str(&format!("    size_t {p}_len = {p}_nrow * {p}_ncol;\n"));
                }
                ParamKind::Scalar => c_params.push(format!("double {p}")),
            }
        }
        c_params.push("double *__restrict__ out_out, size_t out_len".to_string());
        let params_s = c_params.join(", ");
        out.push_str(&format!(
            "int xr_native_{name}({params_s}) {{\n    if (out_len > 0 && !out_out) return -1;\n{mat_len_binds}{body}    return 0;\n}}\n\nint xr_native_{name}_unchk({params_s}) {{\n    if (out_len > 0 && !out_out) return -1;\n{mat_len_binds}{unchk_body}    return 0;\n}}\n\n",
            name = k.fn_name,
            body = k.c_body,
            unchk_body = k.c_unchk_body,
        ));
    }
    out
}

pub(crate) fn render_makevars(win: bool) -> String {
    if win {
        "ifneq ($(wildcard prebuilt/windows-x86_64-gnu/libxr_native_kernels.a),)\nPKG_CPPFLAGS = -DXR_NATIVE_PREBUILT=1\nendif\nPKG_LIBS = libxr_native_kernels.a -lm\nall: $(SHLIB)\n$(SHLIB): libxr_native_kernels.a\nlibxr_native_kernels.a: xr_native_kernels.rs xr_native_c_fallback.c\n\t@if [ -f prebuilt/windows-x86_64-gnu/libxr_native_kernels.a ]; then cp prebuilt/windows-x86_64-gnu/libxr_native_kernels.a $@; elif command -v rustc >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-gnu; then rustc --edition=2021 --crate-type=staticlib --target x86_64-pc-windows-gnu -C opt-level=3 -C panic=abort -o $@ xr_native_kernels.rs; else $(CC) $(CFLAGS) -O3 -ffp-contract=off -c xr_native_c_fallback.c -o xr_native_c_fallback.o && $(AR) rcs $@ xr_native_c_fallback.o; fi\n".to_string()
    } else {
        "XR_OS := $(shell uname -s | tr '[:upper:]' '[:lower:]' | sed 's/^darwin$$/macos/')\nXR_ARCH := $(shell uname -m | sed 's/^arm64$$/aarch64/')\nXR_TARGET_ID := $(XR_OS)-$(XR_ARCH)\nifneq ($(wildcard prebuilt/$(XR_TARGET_ID)/libxr_native_kernels.a),)\nPKG_CPPFLAGS = -DXR_NATIVE_PREBUILT=1\nendif\nPKG_LIBS = libxr_native_kernels.a -lm\nall: $(SHLIB)\n$(SHLIB): libxr_native_kernels.a\nlibxr_native_kernels.a: xr_native_kernels.rs xr_native_c_fallback.c\n\t@OS=$$(uname -s | tr '[:upper:]' '[:lower:]'); [ \"$$OS\" = \"darwin\" ] && OS=macos; ARCH=$$(uname -m); [ \"$$ARCH\" = \"arm64\" ] && ARCH=aarch64; TARGET_ID=\"$${OS}-$${ARCH}\"; if [ -f \"prebuilt/$$TARGET_ID/libxr_native_kernels.a\" ]; then cp \"prebuilt/$$TARGET_ID/libxr_native_kernels.a\" $@; elif command -v rustc >/dev/null 2>&1; then rustc --edition=2021 --crate-type=staticlib -C opt-level=3 -C panic=abort -o $@ xr_native_kernels.rs; else $(CC) $(CFLAGS) -O3 -ffp-contract=off -c xr_native_c_fallback.c -o xr_native_c_fallback.o && $(AR) rcs $@ xr_native_c_fallback.o; fi\n".to_string()
    }
}

pub(crate) fn render_makevars_cran(win: bool) -> String {
    if win {
        "PKG_LIBS = libxr_native_kernels.a -lm\nall: $(SHLIB)\n$(SHLIB): libxr_native_kernels.a\nlibxr_native_kernels.a: rust/xr_native_kernels.rs rust/xr_native_c_fallback.c\n\t@if [ -f prebuilt/windows-x86_64-gnu/libxr_native_kernels.a ]; then cp prebuilt/windows-x86_64-gnu/libxr_native_kernels.a $@; elif command -v rustc >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-gnu; then rustc --edition=2021 --crate-type=staticlib --target x86_64-pc-windows-gnu -C opt-level=3 -C panic=abort -o $@ rust/xr_native_kernels.rs; else $(CC) $(CFLAGS) -O3 -ffp-contract=off -c rust/xr_native_c_fallback.c -o rust/xr_native_c_fallback.o && $(AR) rcs $@ rust/xr_native_c_fallback.o; fi\n".to_string()
    } else {
        "PKG_LIBS = libxr_native_kernels.a -lm\nall: $(SHLIB)\n$(SHLIB): libxr_native_kernels.a\nlibxr_native_kernels.a: rust/xr_native_kernels.rs rust/xr_native_c_fallback.c\n\t@OS=$$(uname -s | tr '[:upper:]' '[:lower:]'); [ \"$$OS\" = \"darwin\" ] && OS=macos; ARCH=$$(uname -m); [ \"$$ARCH\" = \"arm64\" ] && ARCH=aarch64; TARGET_ID=\"$${OS}-$${ARCH}\"; if [ -f \"prebuilt/$$TARGET_ID/libxr_native_kernels.a\" ]; then cp \"prebuilt/$$TARGET_ID/libxr_native_kernels.a\" $@; elif command -v rustc >/dev/null 2>&1; then rustc --edition=2021 --crate-type=staticlib -C opt-level=3 -C panic=abort -o $@ rust/xr_native_kernels.rs; else $(CC) $(CFLAGS) -O3 -ffp-contract=off -c rust/xr_native_c_fallback.c -o rust/xr_native_c_fallback.o && $(AR) rcs $@ rust/xr_native_c_fallback.o; fi\n".to_string()
    }
}
