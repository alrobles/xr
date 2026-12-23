//! Phase 2 agent-pilot soundness & CRAN parity regression tests.

use xr_diagnostic::Severity;
use xr_mcp::check_source_with_timings;
use xr_transpile::{transpile_xr_for_cran, transpile_xr_with_native};

#[test]
fn cran_preserves_non_native_requires_and_finite_refinements() {
    let src = r#"
# @requires all(w >= 0.0)
shifted_quad_loss <- function(x: Numeric!finite, w: Numeric!finite): Numeric {
  sum(w * x * x)
}
"#;
    let bundle = transpile_xr_for_cran(src).expect("cran transpile");
    assert!(
        bundle.r_source.contains("stopifnot(all(w >= 0.0)"),
        "expected # @requires stopifnot in CRAN output:\n{}",
        bundle.r_source
    );
    assert!(
        bundle.r_source.contains("all(is.finite(x))")
            && bundle.r_source.contains("all(is.finite(w))"),
        "expected !finite stopifnot in CRAN output:\n{}",
        bundle.r_source
    );
}

#[test]
fn native_intvec_gather_enforces_integer_and_bounds_in_c_and_fallback() {
    let src = r#"
# @requires length(lut) >= 1L
# @requires all(cell_idx >= 1L), all(cell_idx <= length(lut))
# @native
project_lut <- function(lut: Numeric!finite, cell_idx: Integer!na, scale: Numeric!finite): Numeric!finite {
  out <- numeric(length(cell_idx))
  for (i in seq_along(cell_idx)) {
    out[i] <- lut[cell_idx[i]] * scale
  }
  out
}
"#;
    let bundle = transpile_xr_for_cran(src).expect("cran transpile");
    assert!(bundle.has_native);
    let k = &bundle.kernels[0];
    assert!(
        k.r_fallback_body.contains("is.integer(cell_idx)"),
        "expected is.integer(cell_idx) in fallback:\n{}",
        k.r_fallback_body
    );
    assert!(
        k.c_body.contains("lut_len")
            && (k.c_body.contains("__xr_oob = 1") || k.c_body.contains("> lut_len")),
        "expected C99 gather bounds check in c_body:\n{}",
        k.c_body
    );
    assert!(
        bundle.c_shim_c.contains("xr_is_fast_int_sexp(s_cell_idx)"),
        "expected fast int check in C shim"
    );
}

#[test]
fn native_custom_output_buffer_name_lowers_to_out_out() {
    let src = r#"
# @requires length(tmin) == length(tmax)
# @native
daily_gdd_kernel <- function(tmin: Numeric!finite, tmax: Numeric!finite): Numeric!finite {
  n <- length(tmin)
  gdd <- numeric(n)
  for (i in seq_along(tmin)) {
    gdd[i] <- 0.5 * (tmin[i] + tmax[i])
  }
  gdd
}
"#;
    let bundle = transpile_xr_with_native(src).expect("native transpile");
    assert!(bundle.has_native);
    let k = &bundle.kernels[0];
    assert!(
        k.rs_body.contains("out_out.get_unchecked_mut("),
        "expected out_out in Rust body:\n{}",
        k.rs_body
    );
    assert!(
        !k.rs_body.contains("gdd_out"),
        "unexpected gdd_out in Rust body:\n{}",
        k.rs_body
    );
    assert!(
        k.c_body.contains("out_out["),
        "expected out_out in C99 body:\n{}",
        k.c_body
    );
    assert!(
        !k.c_body.contains("gdd_out"),
        "unexpected gdd_out in C99 body:\n{}",
        k.c_body
    );
}

#[test]
fn native_check_rejects_multi_scratch_buffers_and_random_scatter() {
    let multi_buf_src = r#"
# @native
# @requires length(aic) > 0L
akaike_weights_kernel <- function(aic: Numeric!finite): Numeric {
  raw_w <- numeric(length(aic))
  for (i in seq_along(aic)) {
    raw_w[i] <- exp(-0.5 * aic[i])
  }
  weights <- numeric(length(aic))
  for (i in seq_along(raw_w)) {
    weights[i] <- raw_w[i]
  }
  weights
}
"#;
    let (diags1, _) = check_source_with_timings("multi.xr", multi_buf_src, 1);
    assert!(
        diags1
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "XR0405"),
        "expected XR0405 for multi-buffer scratch array, got: {diags1:?}"
    );

    let scatter_src = r#"
# @native
# @requires length(fold_ids) >= 4L
count_folds_native <- function(fold_ids: Numeric!finite, n_obs: Numeric!finite): Numeric {
  counts <- numeric(n_obs)
  for (i in seq_along(fold_ids)) {
    idx <- fold_ids[i]
    counts[idx] <- counts[idx] + 1.0
  }
  counts
}
"#;
    let (diags2, _) = check_source_with_timings("scatter.xr", scatter_src, 1);
    assert!(
        diags2
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "XR0405"),
        "expected XR0405 for random-access scatter, got: {diags2:?}"
    );
}

#[test]
fn native_hoists_branch_scalars_and_lowers_multistmt_scalar_kahan_reduction() {
    let branch_src = r#"
# @native
asym_map <- function(x: Numeric!finite, mu: Numeric!finite, s1: Numeric!finite, s2: Numeric!finite): Numeric!finite {
  out <- numeric(length(x))
  for (i in seq_along(x)) {
    if (x[i] >= mu) {
      z <- (x[i] - mu) / s1
    } else {
      z <- (x[i] - mu) / s2
    }
    out[i] <- exp(-0.5 * z * z)
  }
  out
}
"#;
    let bundle_b = transpile_xr_with_native(branch_src).expect("branch transpile");
    let kb = &bundle_b.kernels[0];
    assert!(
        kb.rs_body.contains("let mut z: f64 = 0.0_f64;"),
        "{}",
        kb.rs_body
    );
    assert!(kb.c_body.contains("double z = 0.0;"), "{}", kb.c_body);

    let red_src = r#"
# @native
# @requires length(x) == length(y), length(x) == length(w)
multistmt_nll <- function(x: Numeric!finite, y: Numeric!finite, w: Numeric!finite, mu: Numeric!finite, s1: Numeric!finite, s2: Numeric!finite): Numeric {
  acc <- 0.0
  for (i in seq_along(x)) {
    if (x[i] >= mu) {
      s <- s1
    } else {
      s <- s2
    }
    z <- (x[i] - mu) / s
    eta <- -0.5 * z * z
    acc <- acc + w[i] * (exp(eta) - y[i] * eta)
  }
  acc
}
"#;
    let bundle_r = transpile_xr_with_native(red_src).expect("red transpile");
    let kr = &bundle_r.kernels[0];
    assert_eq!(kr.out_len_expr_c, "1");
    assert_eq!(kr.out_len_expr_rs, "1usize");
    assert!(
        kr.rs_body
            .contains("xr_twosum_add(&mut acc, &mut __xr_comp,"),
        "{}",
        kr.rs_body
    );
    assert!(
        kr.rs_body
            .contains("*out_out.get_unchecked_mut(0) = (acc + __xr_comp)"),
        "{}",
        kr.rs_body
    );
    assert!(
        kr.c_body
            .contains("out_out[0] = (double)(acc + __xr_comp);"),
        "{}",
        kr.c_body
    );
}
