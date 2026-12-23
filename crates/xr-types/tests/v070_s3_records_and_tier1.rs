use xr_diagnostic::Severity;
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::{
    XrType, check_program, check_program_with_bindings, cran_stubs::all_embedded_stub_sources,
};

#[test]
fn list_and_s3_record_contracts_and_tier1_stats() {
    let ok_src = r#"
fit <- optim(c(0, 0), function(p) sum(p * p))
best_par <: Numeric!finite <- fit$par
conv <: Integer!na <- fit$convergence
ht <- t.test(c(1.0, 2.0, 3.0, 4.0))
pval <: Numeric!na <- ht$p.value

rec <- list(par = 1.5, ok = TRUE)
p_val <: Numeric!finite <- rec[["par"]]
obj <: S3<"my_fit", { par: Numeric!finite }> <- structure(list(par = 2.0), class = "my_fit")
p2 <: Numeric!finite <- obj$par
"#;
    let parsed = parse(ok_src, RParserOptions::default());
    assert!(
        !parsed.has_errors(),
        "parse errors: {:?}",
        parsed.diagnostics()
    );
    let prog = lower_program(&parsed.syntax());
    let checked = check_program_with_bindings("ok_s3.xr", ok_src, 1, &prog);
    let errs: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");

    let bad_src = r#"
closed_fit <: List<{ par: Numeric!finite, convergence: Integer!na }> <- list(par = 1.0, convergence = 0L)
x <- closed_fit$convergenc
"#;
    let bad_parsed = parse(bad_src, RParserOptions::default());
    let bad_prog = lower_program(&bad_parsed.syntax());
    let bad_diags = check_program("bad_s3.xr", bad_src, 1, &bad_prog);
    let xr0201 = bad_diags
        .iter()
        .find(|d| d.code == "XR0201")
        .expect("expected XR0201 on closed List typo");
    assert!(
        xr0201
            .fixes
            .iter()
            .any(|f| f.edits.iter().any(|e| e.replacement == "convergence")),
        "expected convergence fix-it, got: {xr0201:?}"
    );
}

#[test]
fn s3_class_mismatch_between_terra_and_sf_is_caught() {
    let src = r#"
library(terra)
library(sf)
r <- rast()
v <- st_read("points.shp")
r_crop <- crop(r, ext(v))
bad <- crop(v, ext(r))
"#;
    let parsed = parse(src, RParserOptions::default());
    assert!(!parsed.has_errors());
    let prog = lower_program(&parsed.syntax());
    let diags = check_program("spatial.xr", src, 1, &prog);
    let errs: Vec<_> = diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert_eq!(
        errs.len(),
        1,
        "expected exactly 1 S3 class mismatch error on crop(sf, ...), got: {errs:?}"
    );
    assert_eq!(errs[0].code, "XR0101");
}

#[test]
fn all_embedded_tier1_and_cran50_stubs_parse_and_check_cleanly() {
    for (pkg, src) in all_embedded_stub_sources() {
        let parsed = parse(src, RParserOptions::default());
        assert!(
            !parsed.has_errors(),
            "stub {pkg} had parse errors: {:?}",
            parsed.diagnostics()
        );
        let prog = lower_program(&parsed.syntax());
        let diags = check_program(&format!("{pkg}.d.xr"), src, 1, &prog);
        let errs: Vec<_> = diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(errs.is_empty(), "stub {pkg} had errors: {errs:?}");
    }
}

#[test]
fn record_lub_joins_common_fields_and_s3_class() {
    let src = r#"
a <- if (TRUE) {
  structure(list(x = 1.0, y = 2L), class = "my_cls")
} else {
  structure(list(x = 3.0, z = "hi"), class = "my_cls")
}
x_val <: Numeric!finite <- a$x
"#;
    let parsed = parse(src, RParserOptions::default());
    let prog = lower_program(&parsed.syntax());
    let checked = check_program_with_bindings("lub.xr", src, 1, &prog);
    let errs: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    let a_ty = checked
        .bindings
        .iter()
        .find(|(n, _)| n == "a")
        .map(|(_, t)| t);
    assert!(matches!(
        a_ty,
        Some(XrType::Record {
            s3_class: Some(cls),
            ..
        }) if cls == "my_cls"
    ));
}
