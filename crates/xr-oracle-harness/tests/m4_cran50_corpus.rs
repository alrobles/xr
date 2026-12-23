use xr_diagnostic::Severity;
use xr_hir::lower_program;
use xr_oracle_harness::{extract_cran_package_examples_with_meta, find_system_rscript};
use xr_stubgen::TOP_50_CRAN_PACKAGES;
use xr_syntax::{RParserOptions, parse};
use xr_transpile::transpile_xr_to_r;
use xr_types::check_program;

#[test]
fn cran50_corpus_has_under_two_percent_false_positive_errors() {
    let rscript = find_system_rscript().expect("Rscript must be on PATH");
    let strict = std::env::var_os("XR_STRICT_CRAN50").is_some();
    let meta = extract_cran_package_examples_with_meta(&rscript, TOP_50_CRAN_PACKAGES, 4, !strict)
        .expect("extract Rd examples");
    if meta.installed_requested >= 10 {
        assert!(
            !meta.used_base_fallback,
            "unexpected base fallback with >=10 CRAN pkgs"
        );
    }
    let examples = &meta.examples;
    assert!(
        examples.len() >= 100,
        "expected >= 100 runnable CRAN Rd examples, got {}",
        examples.len()
    );

    let mut parse_errors = 0usize;
    let mut type_error_examples = 0usize;
    let mut transpile_mismatch = 0usize;
    let mut first_errors: Vec<String> = Vec::new();

    for (label, code) in examples {
        // Prepend library(pkg) so the package's exported stubs & search path are active
        let pkg = label.split('/').next().unwrap_or("");
        let wrapped = format!("library({pkg})\n{code}");
        let parsed = parse(&wrapped, RParserOptions::default());
        if parsed.has_errors() {
            parse_errors += 1;
            if first_errors.len() < 5 {
                first_errors.push(format!("{label} PARSE: {:?}", parsed.diagnostics()));
            }
            continue;
        }
        let prog = lower_program(&parsed.syntax());
        let diags = check_program(label, &wrapped, 1, &prog);
        let errors: Vec<_> = diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        if !errors.is_empty() {
            type_error_examples += 1;
            if first_errors.len() < 5 {
                first_errors.push(format!(
                    "{label} TYPEERR: {}: {}",
                    errors[0].code, errors[0].message
                ));
            }
        }
        if transpile_xr_to_r(&wrapped).is_err() {
            transpile_mismatch += 1;
        }
    }

    let total = examples.len();
    let fp_count = parse_errors + type_error_examples + transpile_mismatch;
    let fp_rate = fp_count as f64 / total as f64;
    eprintln!(
        "CRAN-50 corpus: installed={}/{}, fallback={}, total={total}, parse_errors={parse_errors}, type_errors={type_error_examples}, transpile_err={transpile_mismatch}, fp_rate={:.2}%",
        meta.installed_requested,
        meta.requested_total,
        meta.used_base_fallback,
        fp_rate * 100.0
    );
    assert!(
        fp_rate < 0.02,
        "CRAN-50 false-positive rate {:.2}% exceeded 2.0% Gate G4 threshold! Sample errors: {first_errors:#?}",
        fp_rate * 100.0
    );
}

#[test]
fn recommended13_ci_subset_has_under_two_percent_false_positive_errors() {
    let rscript = find_system_rscript().expect("Rscript must be on PATH");
    let recommended13 = [
        "Matrix",
        "MASS",
        "survival",
        "nlme",
        "mgcv",
        "lattice",
        "boot",
        "cluster",
        "rpart",
        "nnet",
        "foreign",
        "KernSmooth",
        "spatial",
    ];
    let meta = extract_cran_package_examples_with_meta(&rscript, &recommended13, 4, true)
        .expect("extract recommended13 Rd examples");
    let mut fp_count = 0usize;
    let mut sample_errors = Vec::new();
    for (label, code) in &meta.examples {
        let pkg = label.split('/').next().unwrap_or("");
        let wrapped = format!("library({pkg})\n{code}");
        let parsed = parse(&wrapped, RParserOptions::default());
        if parsed.has_errors() {
            fp_count += 1;
            continue;
        }
        let prog = lower_program(&parsed.syntax());
        let diags = check_program(label, &wrapped, 1, &prog);
        let errs: Vec<_> = diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        if !errs.is_empty() {
            fp_count += 1;
            if sample_errors.len() < 5 {
                sample_errors.push(format!("{label}: {}: {}", errs[0].code, errs[0].message));
            }
        }
    }
    let fp_rate = fp_count as f64 / meta.examples.len() as f64;
    eprintln!(
        "Recommended-13 CI subset: total={}, fp_count={fp_count}, fp_rate={:.2}%",
        meta.examples.len(),
        fp_rate * 100.0
    );
    assert!(
        fp_rate < 0.02,
        "Recommended-13 CI subset FP rate {:.2}% exceeded 2.0%: {sample_errors:#?}",
        fp_rate * 100.0
    );
}
