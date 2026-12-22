//! Phase 0 tests: `Numeric!finite`, IEEE-754 `NoNa` soundness, and `AssignSubset` flow-kill.

use xr_diagnostic::DiagnosticIr;
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::check_program_with_bindings;

fn run_check(source: &str) -> Vec<DiagnosticIr> {
    let parsed = parse(source, RParserOptions::default());
    assert!(
        !parsed.has_errors(),
        "parse errors: {:?}",
        parsed.diagnostics()
    );
    let prog = lower_program(&parsed.syntax());
    check_program_with_bindings("phase0.xr", source, 1, &prog).diagnostics
}

#[test]
fn finite_refinement_subtyping_and_soundness() {
    let ok = "x <: Numeric!finite <- 3.5\ny <: Numeric!na <- x\ni <: Integer!na <- 4L\nz <: Numeric!finite <- i\n";
    let ok_diags = run_check(ok);
    assert!(ok_diags.is_empty(), "expected 0 diagnostics: {ok_diags:?}");

    let bad = "n <: Numeric!na <- Inf\nf <: Numeric!finite <- n\n";
    let bad_diags = run_check(bad);
    assert!(
        bad_diags.iter().any(|d| d.code == "XR0105"),
        "Numeric!na must not satisfy Numeric!finite: {bad_diags:?}"
    );
}

#[test]
fn ieee754_nona_arithmetic_catches_inf_minus_inf_and_zero_times_inf() {
    let bad = "a <: Numeric!na <- Inf\nb <: Numeric!na <- -Inf\nr1 <: Numeric!na <- a + b\nr2 <: Numeric!na <- a - a\nr3 <: Numeric!na <- a * 0.0\n";
    let diags = run_check(bad);
    let xr0105 = diags.iter().filter(|d| d.code == "XR0105").count();
    assert_eq!(xr0105, 3, "expected 3 XR0105 diagnostics: {diags:?}");

    let ok = "a <: Numeric!na <- Inf\nf <: Numeric!finite <- 2.0\nr1 <: Numeric!na <- a + f\nr2 <: Numeric!na <- f * 21.0\n";
    let ok_diags = run_check(ok);
    assert!(ok_diags.is_empty(), "expected 0 diagnostics: {ok_diags:?}");
}

#[test]
fn assign_subset_kills_narrowed_nona_refinement() {
    let src = r#"
f <- function(x: Numeric) {
  if (!is.na(x)) {
    x[1L] <- NA_real_
    y <: Numeric!na <- x
    y
  }
}
"#;
    let diags = run_check(src);
    assert!(
        diags.iter().any(|d| d.code == "XR0105"),
        "expected XR0105 after subset mutation x[1L] <- NA_real_: {diags:?}"
    );
}

#[test]
fn assign_subset_kills_ascribed_param_finite_refinement() {
    let src = r#"
f <- function(x: Numeric!finite): Numeric!finite {
  x[1L] <- NA_real_
  x
}

g <- function(x: Numeric!finite): Numeric!finite {
  if (TRUE) {
    x[1L] <- Inf
  }
  x
}
"#;
    let diags = run_check(src);
    let xr0105 = diags.iter().filter(|d| d.code == "XR0105").count();
    assert_eq!(
        xr0105, 2,
        "expected 2 XR0105 after subset mutation on ascribed Numeric!finite params: {diags:?}"
    );
}
