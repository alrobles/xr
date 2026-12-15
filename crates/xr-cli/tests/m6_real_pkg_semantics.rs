//! M6 real CRAN package semantics tests: `Enhances:`, `Suggests:` `pkg::fn`, and `df[[col]]`.

use std::fs;

use xr_diagnostic::Severity;
use xr_mcp::check_source_with_timings;
use xr_mcp::pkg_check::check_package_dir;
use xr_pkg::DescriptionFile;

#[test]
fn m6_cran_enhances_and_suggests_namespace_ref_allowed() {
    let raw_desc = "Package: ecolpkg\nTitle: Ecology Demo\nVersion: 0.1.0\nDescription: Demo.\nLicense: MIT\nImports: stats\nSuggests: clue\nEnhances: future\n";
    let desc = DescriptionFile::parse(raw_desc).expect("parse DESCRIPTION");
    assert_eq!(desc.enhances, vec!["future"]);
    assert!(desc.has_any_dep("clue"));
    assert!(desc.has_any_dep("future"));
    assert!(!desc.has_runtime_dep("clue"));

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    fs::create_dir_all(root.join("R")).unwrap();
    fs::write(root.join("DESCRIPTION"), raw_desc).unwrap();
    fs::write(root.join("NAMESPACE"), "export(solve_demo)\n").unwrap();
    fs::write(
        root.join("R/demo.R"),
        "solve_demo <- function(x) {\n  if (requireNamespace(\"clue\", quietly = TRUE)) {\n    return(clue::solve_LSAP(x))\n  }\n  future::plan()\n}\n",
    )
    .unwrap();

    let rep = check_package_dir(root).expect("check_package_dir");
    let errs: Vec<_> = rep
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:#?}");
}

#[test]
fn m6_double_bracket_extracts_column_or_dynamic_not_dataframe() {
    let src = r#"
df <: DataFrame<{ a: Numeric!na, b: Character!na }> <- data.frame(a = c(1.0, 2.0), b = c("x", "y"))
col_a <: Numeric!na <- df[["a"]]
dyn_col <- df[[1]]
f <- function(x: Numeric) { x + 1.0 }
f(col_a)
f(dyn_col)
"#;
    let (diags, _) = check_source_with_timings("test.xr", src, 1);
    let errs: Vec<_> = diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:#?}");
}
