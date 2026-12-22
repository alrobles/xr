use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::{XrType, check_program, check_program_with_bindings};

#[test]
fn typed_formula_and_scoped_contracts_validate_columns_and_types() {
    let valid = r#"
type Cars = DataFrame<{ mpg: Numeric!na, wt: Numeric!finite, cyl: Numeric!finite }>
f <: Formula<Numeric!na, Numeric!na, in Cars> <- mpg ~ wt + cyl
my_filter <- function(df: D, pred: Scoped<Logical, D>): D {
  df
}
res <- my_filter(mtcars, mpg > 20)
"#;
    let parsed = parse(valid, RParserOptions::default());
    assert!(
        !parsed.has_errors(),
        "parse error: {:?}",
        parsed.diagnostics()
    );
    let prog = lower_program(&parsed.syntax());
    let checked = check_program_with_bindings("contracts.xr", valid, 1, &prog);
    assert!(
        checked.diagnostics.is_empty(),
        "unexpected diagnostics on valid Formula/Scoped contract: {:?}",
        checked.diagnostics
    );
    let res_ty = checked
        .bindings
        .iter()
        .find(|(n, _)| n == "res")
        .map(|(_, t)| t);
    assert!(
        matches!(res_ty, Some(XrType::DataFrame(_))),
        "expected DataFrame return from TypeVar D, got {res_ty:?}"
    );

    let invalid = r#"
type Cars = DataFrame<{ mpg: Numeric!na, wt: Numeric!na, name: Character!na }>
bad_col <: Formula<Numeric!na, Numeric!na, in Cars> <- mppg ~ wt
bad_type <: Formula<Numeric!na, Numeric!na, in Cars> <- name ~ wt
my_filter <- function(df: D, pred: Scoped<Logical, D>): D {
  df
}
bad_scoped <- my_filter(mtcars, 42)
"#;
    let parsed_bad = parse(invalid, RParserOptions::default());
    let prog_bad = lower_program(&parsed_bad.syntax());
    let diags = check_program("bad_contracts.xr", invalid, 1, &prog_bad);
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"XR0201"), "expected XR0201, got {codes:?}");
    assert!(codes.contains(&"XR0101"), "expected XR0101, got {codes:?}");
}

#[test]
fn standalone_formula_library_namespace_and_dollar_assign_column() {
    let src = r#"
library(dplyr)
f <- y ~ x1 + x2
df <- data.frame(a = 1:3)
df$b <- c(10, 20, 30)
total <- sum(df$b)
pkg_val <- stats::median(c(1, 2, 3))
"#;
    let parsed = parse(src, RParserOptions::default());
    assert!(!parsed.has_errors());
    let prog = lower_program(&parsed.syntax());
    let diags = check_program("m4_ergo.xr", src, 1, &prog);
    assert!(
        diags.is_empty(),
        "expected zero false positives on standalone formula, library(), pkg::fn, and df$b <- ...: {diags:?}"
    );
}

#[test]
fn library_string_named_scoped_formula_call_and_contravariance() {
    let src = r#"
library("stats")
type FullRow = DataFrame<{ a: Numeric, b: Numeric, c: Character }>
type NarrowRow = DataFrame<{ a: Numeric }>
type WideMod = Formula<Numeric, Numeric, in FullRow>
type NarrowMod = Formula<Numeric, Numeric, in NarrowRow>

filter_rows <- function(df: FullRow, cond: Scoped<Logical, FullRow>): FullRow { df }
df <- data.frame(a = 1:3, b = 4:6, c = c("x", "y", "z"))
ok_named <- filter_rows(df, cond = a > 1)
bad_named <- filter_rows(df, cond = c)
bad_formula <- lm(log(mpg_typo) ~ scale(wt), data = mtcars)

f_contra <- function(m: WideMod): Numeric { 1 }
accept_narrow <- function(m: NarrowMod): Numeric { f_contra(m) }
"#;
    let parsed = parse(src, RParserOptions::default());
    assert!(!parsed.has_errors());
    let prog = lower_program(&parsed.syntax());
    let diags = check_program("m4_p0_contracts.xr", src, 1, &prog);
    assert_eq!(
        diags.iter().filter(|d| d.code == "XR0201").count(),
        1,
        "expected 1 XR0201 for log(mpg_typo), got: {diags:?}"
    );
    assert!(
        diags.iter().any(|d| d.code == "XR0101")
            && diags.iter().filter(|d| d.code == "XR0101").all(|d| d
                .primary_span
                .utf8_1based
                .start_line
                == 11),
        "expected XR0101 only on line 11 (`cond = c`), and 0 on `f_contra(m)`: {diags:?}"
    );
}

#[test]
fn typed_formula_var_contravariance_and_single_scoped_error() {
    let ok_src = r#"
type NarrowRow = DataFrame<{ y: Numeric, x: Numeric }>
type WideRow = DataFrame<{ y: Numeric, x: Numeric, z: Numeric }>
accept_wide <- function(f: Formula<Numeric, Numeric, in WideRow>): Numeric { 1 }
f_narrow <: Formula<Numeric, Numeric, in NarrowRow> <- y ~ x
r_ok <- accept_wide(f_narrow)
"#;
    let parsed_ok = parse(ok_src, RParserOptions::default());
    assert!(!parsed_ok.has_errors());
    let prog_ok = lower_program(&parsed_ok.syntax());
    let diags_ok = check_program("contra_ok.xr", ok_src, 1, &prog_ok);
    assert_eq!(
        diags_ok.iter().filter(|d| d.code == "XR0101").count(),
        0,
        "contravariant Formula<NarrowRow> -> Formula<WideRow> must pass with 0 XR0101: {diags_ok:?}"
    );

    let bad_src = r#"
type NarrowRow = DataFrame<{ y: Numeric, x: Numeric }>
type WideRow = DataFrame<{ y: Numeric, x: Numeric, z: Numeric }>
accept_narrow <- function(f: Formula<Numeric, Numeric, in NarrowRow>): Numeric { 1 }
f_wide <: Formula<Numeric, Numeric, in WideRow> <- y ~ x + z
r_bad <- accept_narrow(f_wide)
"#;
    let parsed_bad = parse(bad_src, RParserOptions::default());
    assert!(!parsed_bad.has_errors());
    let prog_bad = lower_program(&parsed_bad.syntax());
    let diags_bad = check_program("contra_bad.xr", bad_src, 1, &prog_bad);
    assert_eq!(
        diags_bad.iter().filter(|d| d.code == "XR0101").count(),
        1,
        "Formula<WideRow> -> Formula<NarrowRow> must emit exactly 1 XR0101: {diags_bad:?}"
    );

    let scoped_src = r#"
type NarrowRow = DataFrame<{ y: Numeric, x: Numeric }>
use_scoped <- function(df: NarrowRow, val: Scoped<Numeric, NarrowRow>): Numeric { 1 }
df <- data.frame(y = 1:3, x = 4:6)
bad_s <- use_scoped(df, "oops")
"#;
    let parsed_sc = parse(scoped_src, RParserOptions::default());
    assert!(!parsed_sc.has_errors());
    let prog_sc = lower_program(&parsed_sc.syntax());
    let diags_sc = check_program("scoped_single.xr", scoped_src, 1, &prog_sc);
    assert_eq!(
        diags_sc.iter().filter(|d| d.code == "XR0101").count(),
        1,
        "Scoped mismatch must emit exactly 1 XR0101 (not 2): {diags_sc:?}"
    );
}
