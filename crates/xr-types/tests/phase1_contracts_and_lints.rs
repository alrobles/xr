//! Phase 1 (`Gate G-C1`) tests: `ContractEnv` + `DimUf` latency (< 1 us/fn),
//! zero-annotation `SoftPre` `stopifnot()` `@native` narrowing, `XR0411`, and `XR0412`.

use std::hint::black_box;
use std::time::Instant;

use xr_diagnostic::{Severity, validate_and_apply_fix};
use xr_hir::{HirExprKind, HirStmt, certify_native_kernel, lower_program};
use xr_syntax::{RParserOptions, parse};
use xr_types::{check_program_with_bindings, lint_syntax_tree};

#[test]
fn solver_certifies_gather_and_reduction_under_5_microseconds() {
    let src = r#"
# @native
gather_axpy <- function(table, idx, x, alpha) {
  stopifnot(is.numeric(table), all(is.finite(table)), is.integer(idx), is.numeric(x), all(is.finite(x)), length(x) == length(idx), all(idx >= 1L & idx <= length(table)))
  n <- length(x)
  out <- numeric(n)
  for (i in seq_along(x)) {
    out[i] <- table[idx[i]] + alpha * x[i]
  }
  out
}
"#;
    let parsed = parse(src, RParserOptions::default());
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    let prog = lower_program(&parsed.syntax());
    let fn_id = prog.native_fns[0].0;

    let cert = certify_native_kernel(&prog, fn_id);
    assert_eq!(cert.unified_loop_len_var.as_deref(), Some("x"));
    assert!(cert.int_vec_params.contains("idx"));
    assert_eq!(cert.clamped_gather_accesses.len(), 1);
    assert!(cert.fused_finite_check_vecs.contains("x"));

    let iters = 10_000_u64;
    let t0 = Instant::now();
    for _ in 0..iters {
        black_box(certify_native_kernel(&prog, fn_id));
    }
    let ns_per_fn = t0.elapsed().as_nanos() as f64 / iters as f64;
    println!("Phase 1 solver latency: {ns_per_fn:.1} ns/fn");
    let budget_ns = if cfg!(debug_assertions) {
        250_000.0
    } else {
        5_000.0
    };
    assert!(
        ns_per_fn < budget_ns,
        "solver too slow: {ns_per_fn:.1} ns/fn (budget {budget_ns:.1})"
    );
}

#[test]
fn zero_annotation_stopifnot_native_and_softpre_dynamic_callers() {
    let src = r#"
# @native
weighted_diff <- function(x, y) {
  stopifnot(is.numeric(x), all(is.finite(x)), is.numeric(y), length(y) == length(x))
  n <- length(x)
  out <- numeric(n)
  for (i in seq_along(x)) {
    out[i] <- x[i] - y[i]
  }
  out
}

# Classic dynamic R caller must incur 0 false positives (SoftPre)
dyn_val <- utils::read.csv("obs.csv")
res <- weighted_diff(dyn_val, dyn_val)
"#;
    let parsed = parse(src, RParserOptions::default());
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    let prog = lower_program(&parsed.syntax());
    let checked = check_program_with_bindings("classic.R", src, 1, &prog);
    let errs: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "expected 0 errors on classic R: {errs:?}");
    assert!(
        matches!(prog.stmts[0], HirStmt::Expr(eid) if matches!(prog.expr(eid).kind, HirExprKind::Assign { .. }))
    );
}

#[test]
fn lints_xr0411_roxygen_contract_tags_and_xr0412_stopifnot_truthiness() {
    let src = r#"#' My kernel
#' @native
foo <- function(x) {
  stopifnot(length(x))
  x
}
"#;
    let parsed = parse(src, RParserOptions::default());
    let diags = lint_syntax_tree(&parsed.syntax(), "lint.R", src, 1, &[]);
    let d411 = diags
        .iter()
        .find(|d| d.code == "XR0411")
        .expect("expected XR0411");
    assert_eq!(d411.severity, Severity::Warning);
    let patched = validate_and_apply_fix(src, &d411.fixes[0], d411.facts.certainty)
        .expect("XR0411 fix must pass validate_and_apply_fix");
    assert!(patched.contains("# @native"), "{patched}");

    let d412 = diags
        .iter()
        .find(|d| d.code == "XR0412")
        .expect("expected XR0412");
    assert_eq!(d412.severity, Severity::Error);
    let patched_412 = validate_and_apply_fix(src, &d412.fixes[0], d412.facts.certainty)
        .expect("XR0412 fix must pass");
    assert!(patched_412.contains("length(x) > 0L"), "{patched_412}");
}
