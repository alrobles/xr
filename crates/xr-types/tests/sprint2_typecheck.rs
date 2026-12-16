//! Sprint 2 HIR lowering, Tier-0 stubs, gradual typechecker, and diagnostic schema tests.

use xr_diagnostic::fix_engine::validate_and_apply_fix;
use xr_diagnostic::{Certainty, DiagnosticIr};
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::{XrType, check_program, check_program_with_bindings, lint_syntax_tree};

fn run_check(source: &str) -> Vec<DiagnosticIr> {
    let parsed = parse(source, RParserOptions::default());
    assert!(
        !parsed.has_errors(),
        "unexpected syntax errors: {:?}",
        parsed.diagnostics()
    );
    let prog = lower_program(&parsed.syntax());
    let diags = check_program("test.xr", source, 1, &prog);

    let schema_str = include_str!("../../../docs/schemas/xr.diagnostic.v1.json");
    let schema_json: serde_json::Value = serde_json::from_str(schema_str).unwrap();
    let validator = jsonschema::validator_for(&schema_json).unwrap();
    for d in &diags {
        let val = serde_json::to_value(d).unwrap();
        assert!(
            validator.is_valid(&val),
            "diagnostic failed schema: {val:?}"
        );
    }
    diags
}

#[test]
fn detects_nullable_xr0104_and_allows_is_null_narrowing() {
    let bad = "x <: Numeric? <- NULL\nsum(x)\n";
    let diags = run_check(bad);
    assert!(
        diags.iter().any(|d| d.code == "XR0104"),
        "expected XR0104: {diags:?}"
    );

    let good = "x <: Numeric? <- NULL\nif (!is.null(x)) {\n  mean(x)\n}\n";
    let ok_diags = run_check(good);
    assert!(
        ok_diags.is_empty(),
        "narrowed branch should have 0 diags: {ok_diags:?}"
    );
}

#[test]
fn detects_na_refinement_loss_xr0105_on_div_and_subset() {
    let src = "x <: Numeric!na <- 1\ny <: Numeric!na <- x / 2\nv <: Numeric!na <- x[1L]\n";
    let diags = run_check(src);
    let xr0105_count = diags.iter().filter(|d| d.code == "XR0105").count();
    assert_eq!(xr0105_count, 2, "expected 2 XR0105 diagnostics: {diags:?}");
}

#[test]
fn detects_type_mismatch_xr0101_and_dynamic_search_path_xr0301() {
    let src = "n <: Numeric <- \"oops\"\nz <- unknown_pkg_sym(1)\n";
    let diags = run_check(src);
    assert!(
        diags.iter().any(|d| d.code == "XR0101"),
        "expected XR0101: {diags:?}"
    );
    let sp = diags
        .iter()
        .find(|d| d.code == "XR0301")
        .expect("expected XR0301");
    assert_eq!(sp.facts.certainty, Certainty::PossibleDynamicSearchPath);
    assert!(sp.fixes.is_empty());
}

#[test]
fn trivalent_dataframe_closed_vs_open_and_trivia_safe_fix() {
    let closed_bad = "# Keep comment 🧬\ndf <: DataFrame<{ id: Integer!na, score: Numeric!na }> <- iris\ndf$scroe\n";
    let diags = run_check(closed_bad);
    let err = diags
        .iter()
        .find(|d| d.code == "XR0201")
        .expect("expected XR0201");
    assert_eq!(err.fixes.len(), 1);
    let patched = validate_and_apply_fix(closed_bad, &err.fixes[0], err.facts.certainty)
        .expect("fix must preserve comments and reparse cleanly");
    assert!(patched.contains("df$score"));
    assert!(patched.contains("# Keep comment 🧬"));

    let open_ok =
        "open_df <: DataFrame<{ Sepal.Length: Numeric!na, ..R }> <- iris\nopen_df$extra_col\n";
    let open_diags = run_check(open_ok);
    assert!(
        open_diags.is_empty(),
        "open row ..R must not emit XR0201: {open_diags:?}"
    );
}

#[test]
fn zero_annotation_dataframe_and_matrix_inference() {
    // 1. Plain R data.frame(...) infers closed RowSchema and catches column typos
    let df_src = "df <- data.frame(id = 1:3, score = c(10.5, 20.0, 30.2))\nbad <- df$scroe\n";
    let diags = run_check(df_src);
    let err = diags
        .iter()
        .find(|d| d.code == "XR0201")
        .expect("expected XR0201 for df$scroe without manual DataFrame annotation");
    assert_eq!(err.fixes.len(), 1);
    let patched = validate_and_apply_fix(df_src, &err.fixes[0], err.facts.certainty)
        .expect("autofix df$scroe -> df$score");
    assert!(patched.contains("df$score"));

    // 2. Plain R matrix addition infers Matrix<Numeric!na> with zero diagnostics
    let mat_src = "set.seed(42)\nA <- matrix(rnorm(9), nrow = 3, ncol = 3)\nB <- matrix(rnorm(9), 3, 3)\nC <- A + B\nprint(C)\n";
    let parsed = parse(mat_src, RParserOptions::default());
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    let prog = lower_program(&parsed.syntax());
    let checked = check_program_with_bindings("mat.xr", mat_src, 1, &prog);
    assert!(
        checked.diagnostics.is_empty(),
        "expected 0 diagnostics for plain matrix code: {:?}",
        checked.diagnostics
    );
    for name in ["A", "B", "C"] {
        let (_, ty) = checked
            .bindings
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("missing binding {name}"));
        assert!(
            matches!(ty, XrType::Matrix(_)),
            "expected Matrix type for {name}, got {ty:?}"
        );
    }
}

#[test]
fn native_lintr_jarl_rules_xr0401_to_xr0408_with_autofix() {
    let messy = concat!(
        "x = 1\n",
        "a <- x == NA\n",
        "b <- x != NULL\n",
        "c_nan <- x == NaN\n",
        "flag <- T\n",
        "ok_f <- F\n",
        "idx <- 1:length(x)\n",
        "is_num <- class(x) == \"numeric\"\n",
        "has_na <- any(is.na(x))\n",
        "a <- 1; b <- 2;\n",
    );
    let parsed = parse(messy, RParserOptions::default());
    assert!(!parsed.has_errors());
    let diags = lint_syntax_tree(&parsed.syntax(), "lint.xr", messy, 1, &[]);

    let schema_str = include_str!("../../../docs/schemas/xr.diagnostic.v1.json");
    let schema_json: serde_json::Value = serde_json::from_str(schema_str).unwrap();
    let validator = jsonschema::validator_for(&schema_json).unwrap();
    for d in &diags {
        let val = serde_json::to_value(d).unwrap();
        assert!(validator.is_valid(&val), "lint diag failed schema: {val:?}");
    }

    for expected_code in [
        "XR0401", "XR0402", "XR0403", "XR0404", "XR0406", "XR0407", "XR0408", "XR0409", "XR0410",
    ] {
        assert!(
            diags.iter().any(|d| d.code == expected_code),
            "missing {expected_code} in {diags:?}"
        );
    }

    // Apply all fixes iteratively and verify 0 lints remain
    let mut current = messy.to_string();
    for _ in 0..12 {
        let p = parse(&current, RParserOptions::default());
        let ds = lint_syntax_tree(&p.syntax(), "lint.xr", &current, 1, &[]);
        let Some(d) = ds.first() else { break };
        current = validate_and_apply_fix(&current, &d.fixes[0], d.facts.certainty)
            .expect("apply lint autofix");
    }
    let p_final = parse(&current, RParserOptions::default());
    assert!(
        lint_syntax_tree(&p_final.syntax(), "lint.xr", &current, 1, &[]).is_empty(),
        "expected 0 lints after autofix, remaining in:\n{current}"
    );
    assert!(current.contains("x <- 1"));
    assert!(current.contains("is.na(x)"));
    assert!(current.contains("!is.null(x)"));
    assert!(current.contains("is.nan(x)"));
    assert!(current.contains("TRUE"));
    assert!(current.contains("FALSE"));
    assert!(current.contains("seq_along(x)"));
    assert!(current.contains("inherits(x, \"numeric\")"));
    assert!(current.contains("anyNA(x)"));
    assert!(current.contains("a <- 1\nb <- 2\n"));

    let type_decl_semi = "type Alias = Numeric; z <- 1L\n";
    let p_type = parse(type_decl_semi, RParserOptions::default());
    assert!(
        lint_syntax_tree(&p_type.syntax(), "t.xr", type_decl_semi, 1, &[])
            .into_iter()
            .all(|d| d.code != "XR0409"),
        "XR_TYPE_DECL ';' must not trigger XR0409"
    );

    let scoped_tf =
        "fn_tf <- function(T, F = 1) {\n  for (local_i in 1:2) { T + F }\n}\nfree_tf <- T & F\n";
    let p_tf = parse(scoped_tf, RParserOptions::default());
    let tf_diags = lint_syntax_tree(&p_tf.syntax(), "tf.xr", scoped_tf, 1, &[]);
    assert_eq!(
        tf_diags.iter().filter(|d| d.code == "XR0404").count(),
        2,
        "only free T & F outside function(T, F) must emit XR0404: {tf_diags:?}"
    );
}

#[test]
fn tier0_iris_mtcars_and_pipe_two_phase_lm_validation() {
    let ok = "x <- iris$Sepal.Length\nfit <- mtcars |> lm(mpg ~ wt, data = _)\n";
    let ok_diags = run_check(ok);
    assert!(
        ok_diags.is_empty(),
        "tier0 iris & mtcars lm should pass: {ok_diags:?}"
    );

    let bad_lm = "fit <- mtcars |> lm(mpg ~ wt_typo, data = _)\n";
    let bad_diags = run_check(bad_lm);
    assert!(
        bad_diags.iter().any(|d| d.code == "XR0201"),
        "expected XR0201 in lm formula: {bad_diags:?}"
    );

    let bad_pipe = "1 |> sum(_, _)\n";
    let pipe_diags = run_check(bad_pipe);
    assert!(
        pipe_diags.iter().any(|d| d.code == "XR0102"),
        "expected XR0102 for multi '_': {pipe_diags:?}"
    );
}
