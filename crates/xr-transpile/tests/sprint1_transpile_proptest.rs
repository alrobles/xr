//! Sprint 1 parser, type-erasure, formatter, and differential R oracle tests.

use proptest::prelude::*;
use xr_syntax::{RParserOptions, collect_parse_errors, parse};
use xr_transpile::{format_xr_source, transpile_xr_to_r};

#[test]
fn parses_and_erases_all_seven_xr_productions_and_edge_cases() {
    let cases = [
        // 1 & 2: TypedParam + TypedFunction + Unicode + tabs + CRLF
        "# análisis 🧬\r\nf <- function(x: Numeric!na = 1, ...: Character?): Numeric {\r\n\tx + 1\r\n}\r\n",
        // 3: TypedFor
        "for (i: Integer in 1:5) {\n\ti\n}\n",
        // 4: LocalTypedBind
        "total <: Numeric <- 0\n",
        // 5: TypeDecl with and without semicolon + legacy R `type` identifier
        "type Alias = Numeric; x <- 1\ntype <- \"l\"\nplot(1:3, type = \"b\")\n",
        // 6: TurbofishCall
        "res <- identity::<Numeric>(42)\n",
        // 7: TypeExpr: DataFrame, Formula, Scoped, Nullability guards across newlines
        "type DF = DataFrame<{ id: Integer!na, label: Character?, ..R }>\ntype Mod = Formula<Numeric, Numeric, in DF>\ntype Sc = Scoped<Numeric, DF>\ntype A = Numeric\n?mean\ntype B = Numeric\n!TRUE\n",
        // SplitGreaterEqual re-lex inside TypeParams and LocalTypedBind (`>=` -> `>` + `=`)
        "type V<T>=Vector<T>\nx <: Vector<Integer>=1\n",
    ];

    let rscript = xr_oracle_harness::find_system_rscript();

    for (idx, src) in cases.iter().enumerate() {
        let erased = transpile_xr_to_r(src)
            .unwrap_or_else(|e| panic!("case {idx} failed to parse/transpile: {e:?}"));
        assert_eq!(
            erased.lines().count(),
            src.lines().count(),
            "case {idx} changed line count"
        );

        let reparsed = parse(&erased, RParserOptions::default());
        assert!(
            !reparsed.has_errors(),
            "case {idx} erased R failed to parse: {:?}\n{erased}",
            collect_parse_errors(&reparsed)
        );

        if let Some(ref r_bin) = rscript {
            let count = xr_oracle_harness::parse_expression_count(r_bin, &erased)
                .unwrap_or_else(|e| panic!("Rscript failed on case {idx}: {e}\n{erased}"));
            assert!(count >= 1, "case {idx} expected >= 1 R expression");
        }
    }
}

#[test]
fn rejects_syntax_guard_violations_with_xr_codes() {
    let newline_turbofish = "f::<\n  Numeric\n>(1)\n";
    let errs = transpile_xr_to_r(newline_turbofish).expect_err("newline in turbofish must fail");
    assert!(
        errs.iter().any(|e| e.message.contains("XR0002")),
        "expected XR0002, got {errs:?}"
    );

    let newline_local = "x <: \nNumeric <- 1\n";
    let errs_local = transpile_xr_to_r(newline_local).expect_err("newline in <: must fail");
    assert!(
        errs_local.iter().any(|e| e.message.contains("XR0002")),
        "expected XR0002, got {errs_local:?}"
    );

    let unbraced_return = "f <- function(x: Numeric): Numeric x + 1\n";
    let errs_ret = transpile_xr_to_r(unbraced_return).expect_err("unbraced return type must fail");
    assert!(
        errs_ret.iter().any(|e| e.message.contains("XR0003")),
        "expected XR0003, got {errs_ret:?}"
    );

    let eq_in_call = "foo(x <: Numeric = 1)\n";
    let errs_eq = transpile_xr_to_r(eq_in_call).expect_err("= in call <: bind must fail");
    assert!(
        errs_eq.iter().any(|e| e.message.contains("XR0004")),
        "expected XR0004, got {errs_eq:?}"
    );
}

fn arb_xr_program() -> impl Strategy<Value = (String, usize)> {
    (
        prop::bool::ANY,
        prop::bool::ANY,
        prop::bool::ANY,
        prop::sample::select(vec!["Numeric", "Integer!na", "Character?", "DataFrame<{ id: Integer, ..R }>"]),
        prop::sample::select(vec!["\n", "\r\n"]),
        prop::sample::select(vec!["", "\t"]),
    )
        .prop_map(|(use_semi, use_crlf_comment, use_turbofish, ty, nl, indent)| {
            let semi = if use_semi { ";" } else { "" };
            let comment = if use_crlf_comment { "# 🧬 dato" } else { "# ok" };
            let call_line = if use_turbofish {
                format!("{indent}y <- identity::<{ty}>(1L)")
            } else {
                format!("{indent}y <: {ty} <- 1L")
            };
            let src = format!(
                "{comment}{nl}type Alias = {ty}{semi} z <- 1L{nl}f <- function(x: {ty} = 1L): Numeric {{{nl}{call_line}{nl}{indent}x{nl}}}{nl}"
            );
            // Expected top-level R expressions: `z <- 1L` and `f <- function(...) { ... }` = 2
            (src, 2)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn prop_erasure_and_formatter_invariants((src, _expected_exprs) in arb_xr_program()) {
        let erased = transpile_xr_to_r(&src).expect("generated .xr must transpile");
        prop_assert_eq!(erased.lines().count(), src.lines().count());

        let reparsed = parse(&erased, RParserOptions::default());
        prop_assert!(!reparsed.has_errors());

        let fmt1 = format_xr_source(&src).expect("format pass 1");
        let fmt2 = format_xr_source(&fmt1).expect("format pass 2");
        prop_assert_eq!(fmt1, fmt2, "formatter must be idempotent");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_differential_rscript_parse_matches_expected((src, expected_exprs) in arb_xr_program()) {
        let Some(r_bin) = xr_oracle_harness::find_system_rscript() else {
            return Ok(());
        };
        let erased = transpile_xr_to_r(&src).expect("generated .xr must transpile");
        let count = xr_oracle_harness::parse_expression_count(&r_bin, &erased)
            .expect("Rscript --vanilla parse must succeed");
        prop_assert_eq!(count, expected_exprs);
    }
}

#[test]
fn formats_horizontal_operators_and_vertical_pipeline_alignment() {
    let messy =
        "x<-1+2*3\ndf<-data.frame(\nid=1:3,\npeso=c(70,80,90)\n)\nres<-mtcars|>\nsubset(mpg>20)\n";
    let formatted = format_xr_source(messy).expect("format messy R");
    let expected = concat!(
        "x <- 1 + 2 * 3\n",
        "df <- data.frame(\n",
        "  id = 1:3,\n",
        "  peso = c(70, 80, 90)\n",
        ")\n",
        "res <- mtcars |>\n",
        "  subset(mpg > 20)\n",
    );
    assert_eq!(formatted, expected);
    assert_eq!(format_xr_source(&formatted).expect("idempotent"), expected);
}

#[test]
fn formats_files_with_comments_and_expands_single_line_braces() {
    let src = "# %% cell1\nclean_mpg <- function(x = 1) {  x * 2}\nfit <- df|>lm(mpg~wt,data=_)\n";
    let formatted = format_xr_source(src).expect("format with comments");
    let expected = concat!(
        "# %% cell1\n",
        "clean_mpg <- function(x = 1) {\n",
        "  x * 2\n",
        "}\n",
        "fit <- df |> lm(mpg ~ wt, data = _)\n",
    );
    assert_eq!(formatted, expected);
    assert_eq!(format_xr_source(&formatted).expect("idempotent"), expected);
}
