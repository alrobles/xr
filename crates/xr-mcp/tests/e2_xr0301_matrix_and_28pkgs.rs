//! Gate G-E2: Labeled XR0301 Precision/Recall Matrix (60 cases) & 28-Package Ported Corpus (0 errors).

use std::fs;
use std::path::PathBuf;

use xr_diagnostic::Severity;
use xr_mcp::check_source_to_diagnostics;
use xr_mcp::pkg_check::check_package_dir;

#[test]
fn gate_g_e2_xr0301_labeled_precision_recall_matrix() {
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut tn = 0usize;
    let mut fn_ = 0usize;

    // 30 True Positives: genuinely unbound symbols
    for i in 0..30 {
        let src = match i % 3 {
            0 => format!("x <- unbound_sym_{i} + 1\n"),
            1 => format!("f <- function(a) {{ a + missing_helper_{i}(1) }}\n"),
            _ => format!("if (TRUE) {{ z <- 1 }}\nres <- ghost_var_{i}\n"),
        };
        let diags = check_source_to_diagnostics("tp.xr", &src, 1);
        if diags.iter().any(|d| d.code == "XR0301") {
            tp += 1;
        } else {
            fn_ += 1;
        }
    }

    // 30 True Negatives: valid phi-join, one-armed if, while, repeat, for, <<-, backticks, subset
    for i in 0..30 {
        let src = match i % 6 {
            0 => format!("if ({i}L > 0L) {{ v <- 1 }} else {{ v <- 2 }}\ny <- v + 1\n"),
            1 => format!("if ({i}L > 0L) {{ guarded <- 10 }}\ny <- guarded + 1\n"),
            2 => "k <- 0L; while (k < 3L) { acc <- k; k <- k + 1L }\nz <- acc + k\n".to_string(),
            3 => "repeat { done <- 1L; break }\nz <- done\n".to_string(),
            4 => "for (idx in 1L:3L) { out <- idx }\nz <- out + idx\n".to_string(),
            _ => "df <: DataFrame<{ mpg: Numeric!na }> <- mtcars\ns <- subset(df, mpg > 20)\nf <- `[[`(df, \"mpg\")\n".to_string(),
        };
        let diags = check_source_to_diagnostics("tn.xr", &src, 1);
        if diags.iter().any(|d| d.code == "XR0301") {
            fp += 1;
        } else {
            tn += 1;
        }
        match i % 6 {
            1 | 2 | 4 => assert!(
                diags
                    .iter()
                    .any(|d| d.code == "XR0307" && d.severity == Severity::Warning),
                "expected XR0307 warning for case {}: {diags:?}",
                i % 6
            ),
            _ => assert!(
                !diags.iter().any(|d| d.code == "XR0307"),
                "unexpected XR0307 warning for case {}: {diags:?}",
                i % 6
            ),
        }
    }

    // Also verify package-level TN: useDynLib(.registration=TRUE) + data/*.rda
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("cleanpkg");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::create_dir_all(pkg.join("data")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: cleanpkg\nVersion: 0.1.0\nTitle: Clean\nDescription: Clean.\nLicense: MIT\n",
    )
    .unwrap();
    fs::write(
        pkg.join("NAMESPACE"),
        "useDynLib(cleanpkg, .registration = TRUE)\nexport(run_ok)\n",
    )
    .unwrap();
    fs::write(
        pkg.join("src/init.c"),
        "static const R_CallMethodDef CallEntries[] = { {\"C_fast\", (DL_FUNC)&C_fast, 1}, {NULL, NULL, 0} };\n",
    ).unwrap();
    fs::write(pkg.join("data/sample_tbl.rda"), b"stub").unwrap();
    fs::write(
        pkg.join("R/run.xr"),
        "run_ok <- function(x) { d <- sample_tbl; .Call(C_fast, x) }\n",
    )
    .unwrap();
    let pkg_rep = check_package_dir(&pkg).unwrap();
    assert!(
        !pkg_rep
            .diagnostics
            .iter()
            .any(|d| d.code == "XR0301" || d.severity == Severity::Error),
        "unexpected package diagnostics: {:?}",
        pkg_rep.diagnostics
    );

    let precision = tp as f64 / (tp + fp) as f64;
    let recall = tp as f64 / (tp + fn_) as f64;
    let f1 = 2.0 * precision * recall / (precision + recall);
    eprintln!(
        "XR0301 Matrix: TP={tp} FP={fp} TN={tn} FN={fn_} Prec={precision:.4} Rec={recall:.4} F1={f1:.4}"
    );
    assert!(precision >= 0.95, "precision {precision:.4} < 0.95");
    assert!(recall >= 0.95, "recall {recall:.4} < 0.95");
}

#[test]
fn gate_g_e2_28_ported_packages_zero_errors() {
    // 1. Self-contained 28-package synthetic corpus (always runs on 3-OS CI)
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..28 {
        let pkg = tmp.path().join(format!("synth_{i}.xr"));
        fs::create_dir_all(pkg.join("R")).unwrap();
        fs::create_dir_all(pkg.join("src")).unwrap();
        fs::write(
            pkg.join("DESCRIPTION"),
            format!("Package: synth{i}.xr\nVersion: 0.1.0\nTitle: Synth\nDescription: Synth.\nLicense: MIT\n"),
        ).unwrap();
        fs::write(
            pkg.join("NAMESPACE"),
            format!("useDynLib(synth{i}.xr, .registration = TRUE)\nexport(fn_{i})\n"),
        )
        .unwrap();
        fs::write(
            pkg.join("src/init.c"),
            "static const R_CallMethodDef CallEntries[] = { {\"C_step\", (DL_FUNC)&C_step, 1}, {NULL, NULL, 0} };\n",
        ).unwrap();
        fs::write(
            pkg.join("R/main.xr"),
            format!("fn_{i} <- function(x: Numeric) {{ if (length(x) > 0L) {{ y <- x + 1 }} else {{ y <- 0 }}; .Call(C_step, y) }}\n"),
        ).unwrap();
        let rep = check_package_dir(&pkg).unwrap();
        let errs: Vec<_> = rep
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(errs.is_empty(), "synth_{i} had errors: {errs:?}");
    }

    // 2. Vendored 28-package corpus (fail-closed on every CI run)
    let corpus_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("corpus28");
    assert!(
        corpus_dir.is_dir(),
        "missing vendored corpus28 directory at {}",
        corpus_dir.display()
    );
    let mut real_pkgs: Vec<PathBuf> = fs::read_dir(&corpus_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("DESCRIPTION").is_file())
        .collect();
    real_pkgs.sort();
    assert_eq!(real_pkgs.len(), 28, "expected 28 vendored corpus packages");

    let mut total_errors = 0usize;
    let mut total_xr0301 = 0usize;
    for p in &real_pkgs {
        let rep = check_package_dir(p).unwrap();
        let errs: Vec<_> = rep
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        let c301 = rep
            .diagnostics
            .iter()
            .filter(|d| d.code == "XR0301")
            .count();
        total_errors += errs.len();
        total_xr0301 += c301;
        assert!(
            errs.is_empty(),
            "Package {} produced errors: {errs:#?}",
            p.display()
        );
    }
    eprintln!(
        "Real 28/28 Workspace Packages: total_errors={total_errors}, total_XR0301={total_xr0301}"
    );
}
