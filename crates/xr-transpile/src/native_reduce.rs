//! Codegen for certified `@native` scalar reductions (`D1-C` Kahan-SIMD8,
//! `FastSimd16`, and `Strict`) with 1-pass `FusedSimdEpilogue` non-finite checks.

use std::collections::BTreeSet;

use xr_hir::{ExprId, FpMode, HirProgram, KernelProofCert, ReductionKind};

use crate::native_expr::{TargetLang, lower_expr_target_ctx_elide};

pub(crate) fn render_reduction_bodies(
    prog: &HirProgram,
    source: &str,
    cert: &KernelProofCert,
    red: &ReductionKind,
    vec_set: &BTreeSet<String>,
    elide_guards: bool,
) -> (String, String) {
    let ReductionKind::SumExpr {
        loop_var,
        term_expr,
        bound_vec,
        ..
    } = red;

    let mut term_rs = lower_expr_target_ctx_elide(
        prog,
        source,
        *term_expr,
        TargetLang::Rust,
        vec_set,
        Some((loop_var, "__k")),
        Some(cert),
        elide_guards,
    );
    let mut term_c = lower_expr_target_ctx_elide(
        prog,
        source,
        *term_expr,
        TargetLang::C99,
        vec_set,
        Some((loop_var, "__k")),
        Some(cert),
        elide_guards,
    );

    // Replace `{vec}_in.get_unchecked(__k)` with direct pointer/lane load in Kahan/SIMD16
    let finite_vecs: Vec<&String> = if elide_guards {
        Vec::new()
    } else {
        cert.fused_finite_check_vecs.iter().collect()
    };
    let finite_check_rs = |idx_expr: &str| -> String {
        if finite_vecs.is_empty() {
            return String::new();
        }
        let mut s = String::new();
        for v in &finite_vecs {
            s.push_str(&format!(
                "            __bad |= (((*{v}_in.get_unchecked({idx_expr})).to_bits() & 0x7ff0_0000_0000_0000) == 0x7ff0_0000_0000_0000) as u64;\n"
            ));
        }
        s
    };

    let rs_body = match cert.fp_mode {
        FpMode::KahanSimd8 => {
            let mut lane_terms = String::new();
            for lane in 0..8 {
                let idx_s = format!("__base + {lane}");
                let t = term_rs.replace("__k", &idx_s);
                let fc = finite_check_rs(&idx_s);
                lane_terms.push_str(&fc);
                lane_terms.push_str(&format!(
                    "            xr_twosum_add(&mut __sum[{lane}], &mut __comp[{lane}], ({t}) as f64);\n"
                ));
            }
            let tail_t = term_rs.replace("__k", "__i");
            let tail_fc = finite_check_rs("__i");
            format!(
                r#"    let __n = {bound_vec}_in.len();
    let __chunks = __n / 8;
    let mut __sum = [0.0_f64; 8];
    let mut __comp = [0.0_f64; 8];
    let mut __bad: u64 = 0;
    unsafe {{
        for __c in 0..__chunks {{
            let __base = __c * 8;
{lane_terms}        }}
        let mut __tot = 0.0_f64;
        let mut __tot_c = 0.0_f64;
        for __l in 0..8 {{
            xr_twosum_add(&mut __tot, &mut __tot_c, __sum[__l]);
            __tot_c += __comp[__l];
        }}
        for __i in (__chunks * 8)..__n {{
{tail_fc}            xr_twosum_add(&mut __tot, &mut __tot_c, ({tail_t}) as f64);
        }}
        if __bad != 0 {{ return -3; }}
        *out_out.get_unchecked_mut(0) = __tot + __tot_c;
    }}
"#
            )
        }
        FpMode::FastSimd16 => {
            let mut lane_terms = String::new();
            for lane in 0..16 {
                let idx_s = format!("__base + {lane}");
                let t = term_rs.replace("__k", &idx_s);
                let fc = finite_check_rs(&idx_s);
                lane_terms.push_str(&fc);
                let arr = lane / 4;
                let k = lane % 4;
                lane_terms.push_str(&format!("            __a{arr}[{k}] += ({t}) as f64;\n"));
            }
            let tail_t = term_rs.replace("__k", "__i");
            let tail_fc = finite_check_rs("__i");
            format!(
                r#"    let __n = {bound_vec}_in.len();
    let __chunks = __n / 16;
    let mut __a0 = [0.0_f64; 4];
    let mut __a1 = [0.0_f64; 4];
    let mut __a2 = [0.0_f64; 4];
    let mut __a3 = [0.0_f64; 4];
    let mut __bad: u64 = 0;
    unsafe {{
        for __c in 0..__chunks {{
            let __base = __c * 16;
{lane_terms}        }}
        let mut __tail = 0.0_f64;
        for __i in (__chunks * 16)..__n {{
{tail_fc}            __tail += ({tail_t}) as f64;
        }}
        if __bad != 0 {{ return -3; }}
        let __s0 = (__a0[0] + __a1[0]) + (__a2[0] + __a3[0]);
        let __s1 = (__a0[1] + __a1[1]) + (__a2[1] + __a3[1]);
        let __s2 = (__a0[2] + __a1[2]) + (__a2[2] + __a3[2]);
        let __s3 = (__a0[3] + __a1[3]) + (__a2[3] + __a3[3]);
        *out_out.get_unchecked_mut(0) = ((__s0 + __s1) + (__s2 + __s3)) + __tail;
    }}
"#
            )
        }
        FpMode::Strict => {
            term_rs = term_rs.replace("__k", "__i");
            let fc = finite_check_rs("__i");
            format!(
                r#"    let __n = {bound_vec}_in.len();
    let mut __acc = 0.0_f64;
    let mut __bad: u64 = 0;
    unsafe {{
        for __i in 0..__n {{
{fc}            __acc += ({term_rs}) as f64;
        }}
        if __bad != 0 {{ return -3; }}
        *out_out.get_unchecked_mut(0) = __acc;
    }}
"#
            )
        }
    };

    term_c = term_c.replace("__k", "__i");
    let mut c_finite_check = String::new();
    for v in &finite_vecs {
        c_finite_check.push_str(&format!("        if (!isfinite({v}_in[__i])) return -3;\n"));
    }
    let c_body = match cert.fp_mode {
        FpMode::KahanSimd8 => format!(
            "    double __s = 0.0, __c = 0.0;\n    for (size_t __i = 0; __i < {bound_vec}_len; ++__i) {{\n{c_finite_check}        double __v = (double)({term_c});\n        double __t = __s + __v;\n        if (fabs(__s) >= fabs(__v)) __c += (__s - __t) + __v; else __c += (__v - __t) + __s;\n        __s = __t;\n    }}\n    out_out[0] = __s + __c;\n"
        ),
        FpMode::FastSimd16 | FpMode::Strict => format!(
            "    double __acc = 0.0;\n    for (size_t __i = 0; __i < {bound_vec}_len; ++__i) {{\n{c_finite_check}        __acc += (double)({term_c});\n    }}\n    out_out[0] = __acc;\n"
        ),
    };

    let mut rs_pre = String::new();
    let mut c_pre = String::new();
    for pv in &cert.pre_scan_finite_check_vecs {
        let is_small_const = cert
            .hoisted_entry_guards
            .iter()
            .any(|g| matches!(g, xr_hir::ContractAtom::LenEqConst(v, k) if v == pv && *k <= 64));
        if vec_set.contains(pv) && (!elide_guards || is_small_const) {
            rs_pre.push_str(&format!(
                "    {{\n        let mut __pre_bad: u64 = 0;\n        for &__v in {pv}_in {{\n            __pre_bad |= ((__v.to_bits() & 0x7ff0_0000_0000_0000) == 0x7ff0_0000_0000_0000) as u64;\n        }}\n        if __pre_bad != 0 {{ return -3; }}\n    }}\n"
            ));
            c_pre.push_str(&format!(
                "    for (size_t __pi = 0; __pi < {pv}_len; ++__pi) {{\n        if (!isfinite({pv}_in[__pi])) return -3;\n    }}\n"
            ));
        }
    }
    if !elide_guards {
        rs_pre.push_str(&crate::native_stmt::render_domain_elem_prescan(
            cert,
            vec_set,
            TargetLang::Rust,
        ));
        c_pre.push_str(&crate::native_stmt::render_domain_elem_prescan(
            cert,
            vec_set,
            TargetLang::C99,
        ));
    }

    let _ = ExprId(0);
    (format!("{rs_pre}{rs_body}"), format!("{c_pre}{c_body}"))
}
