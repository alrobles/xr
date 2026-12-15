//! Gate G-E2 Mutation Suite: 450 deterministic seeded mutations (75 x 6 families)
//! with 95% Wilson score lower bound >= 0.95 globally and per family.

use std::fs;
use std::path::Path;

use xr_diagnostic::Severity;
use xr_mcp::pkg_check::check_package_dir;
use xr_mcp::{apply_all_machine_fixes, check_source_to_diagnostics};

fn wilson_lower_95(successes: usize, total: usize) -> f64 {
    let n = total as f64;
    let p = (successes as f64) / n;
    let z = 1.959_963_984_540_054_f64;
    let z2 = z * z;
    let denom = 1.0 + z2 / n;
    let center = p + z2 / (2.0 * n);
    let rad = z * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt();
    (center - rad) / denom
}

fn check_code_detected(src: &str, expected_code: &str) -> bool {
    let diags = check_source_to_diagnostics("mut.xr", src, 1);
    diags
        .iter()
        .any(|d| d.severity == Severity::Error && d.code == expected_code)
}

fn check_clean(src: &str) -> bool {
    let diags = check_source_to_diagnostics("base.xr", src, 1);
    !diags.iter().any(|d| d.severity == Severity::Error)
}

#[test]
fn gate_g_e2_450_seeded_mutations_wilson_lower_ge_095() {
    let mut total_detected = 0usize;
    let mut total_mutants = 0usize;
    let mut family_scores = Vec::new();

    // Family M1 (75): XR0101 — <: invariance, call mismatch, return mismatch, <<- invariance
    let mut m1 = 0usize;
    for i in 0..75 {
        let base = format!(
            "x <: Numeric <- {i}.0\nf <- function(a: Numeric): Numeric {{ return(a + 1.0) }}\ny <: Numeric <- f(x)\n"
        );
        assert!(check_clean(&base), "M1 baseline failed at {i}");
        let mutant = match i % 4 {
            0 => format!("x <: Numeric <- {i}.0\nx <- \"bad_{i}\"\n"),
            1 => format!(
                "f <- function(a: Numeric): Numeric {{ return(a + 1.0) }}\ny <: Numeric <- f(\"bad_{i}\")\n"
            ),
            2 => format!(
                "f <- function(a: Numeric): Numeric {{ if (a > 0) {{ return(\"bad_{i}\") }}; a }}\n"
            ),
            _ => format!("x <: Numeric <- {i}.0\ng <- function() {{ x <<- \"bad_{i}\" }}\n"),
        };
        if check_code_detected(&mutant, "XR0101") {
            m1 += 1;
        }
    }
    family_scores.push(("M1_XR0101", m1, 75));
    total_detected += m1;
    total_mutants += 75;

    // Family M2 (75): XR0104 — Nullable / NULL / one-armed if / if-else phi-join(T, NULL)
    let mut m2 = 0usize;
    for i in 0..75 {
        let base = format!("cond <- {i}L > 0L\nv <: Numeric? <- if (cond) {i}.0 else NULL\n");
        assert!(check_clean(&base), "M2 baseline failed at {i}");
        let mutant = match i % 4 {
            0 => "v <- NULL\nx <: Numeric <- v\n".to_string(),
            1 => format!("cond <- {i}L > 0L\nv <- if (cond) {i}.0\nx <: Numeric <- v\n"),
            2 => format!("cond <- {i}L > 0L\nv <- if (cond) {i}.0 else NULL\nx <: Numeric <- v\n"),
            _ => "f <- function(p: Numeric): Numeric { p }\nv <: Numeric? <- NULL\nf(v)\n"
                .to_string(),
        };
        if check_code_detected(&mutant, "XR0104") {
            m2 += 1;
        }
    }
    family_scores.push(("M2_XR0104", m2, 75));
    total_detected += m2;
    total_mutants += 75;

    // Family M3 (75): XR0105 — NA / div / subset / if-else phi-join / while & for widening
    let mut m3 = 0usize;
    for i in 0..75 {
        let base = format!("cond <- {i}L > 0L\nv <: Numeric <- if (cond) {i}.0 else 2.0\n");
        assert!(check_clean(&base), "M3 baseline failed at {i}");
        let mutant = match i % 4 {
            0 => format!(
                "cond <- {i}L > 0L\nx <- 1L\nif (cond) {{ x <- NA_integer_ }}\ny <: Integer!na <- x\n"
            ),
            1 => "k <- 0L\nx <- 1.0\nwhile (k < 2L) { x <- x / 2.0; k <- k + 1L }\ny <: Numeric!na <- x\n".to_string(),
            2 => format!("x <: Numeric!na <- {i}.0\ny <: Numeric!na <- x[1L]\n"),
            _ => format!(
                "cond <- {i}L > 0L\nv <- if (cond) 1.0 else NA_real_\ny <: Numeric!na <- v\n"
            ),
        };
        if check_code_detected(&mutant, "XR0105") {
            m3 += 1;
        }
    }
    family_scores.push(("M3_XR0105", m3, 75));
    total_detected += m3;
    total_mutants += 75;

    // Family M4 (75): XR0201 — Closed DataFrame missing column & TypedFormula mismatch
    let mut m4 = 0usize;
    for i in 0..75 {
        let base = "df <: DataFrame<{ mpg: Numeric!na, wt: Numeric!na }> <- mtcars\nv <: Numeric!na <- df$mpg\n";
        assert!(check_clean(base), "M4 baseline failed at {i}");
        let mutant = if i % 2 == 0 {
            format!(
                "df <: DataFrame<{{ mpg: Numeric!na, wt: Numeric!na }}> <- mtcars\nv <- df$mpg_bad_{i}\n"
            )
        } else {
            format!(
                "type Row = DataFrame<{{ mpg: Numeric!na, wt: Numeric!na }}>\nf <: Formula<Numeric!na, Numeric!na, in Row> <- mppg_{i} ~ wt\n"
            )
        };
        if check_code_detected(&mutant, "XR0201") {
            m4 += 1;
        }
    }
    family_scores.push(("M4_XR0201", m4, 75));
    total_detected += m4;
    total_mutants += 75;

    // Family M5 (75): XR0106 unknown/misspelled type + XR0005 wrong bind/return op (+ autofix)
    let mut m5 = 0usize;
    let bad_types = [
        ("Float64", "1.5"),
        ("Numerik", "2.5"),
        ("Intger", "3L"),
        ("Boolean", "TRUE"),
        ("String", "\"ok\""),
    ];
    for i in 0..75 {
        let base =
            format!("x <: Numeric <- {i}.0\nf <- function(a: Numeric): Numeric {{ a + 1.0 }}\n");
        assert!(check_clean(&base), "M5 baseline failed at {i}");
        let (mutant, code) = match i % 3 {
            0 => {
                let (bt, lit) = bad_types[i % bad_types.len()];
                (format!("x <: {bt} <- {lit}\n"), "XR0106")
            }
            1 => (format!("x: Numeric <- {i}.0\n"), "XR0005"),
            _ => (
                format!("f <- function(a <: Numeric) -> Numeric {{ a + {i}.0 }}\n"),
                "XR0005",
            ),
        };
        if check_code_detected(&mutant, code) {
            let (fixed, n_fix) = apply_all_machine_fixes(Path::new("mut.xr"), &mutant);
            if n_fix >= 1 && check_clean(&fixed) {
                m5 += 1;
            }
        }
    }
    family_scores.push(("M5_XR0106_XR0005", m5, 75));
    total_detected += m5;
    total_mutants += 75;

    // Family M6 (75): XR0505 C-ABI .Call() wrong arity / unregistered symbol / missing useDynLib
    let mut m6 = 0usize;
    let tmp = tempfile::tempdir().expect("tempdir");
    for i in 0..75 {
        let pkg = tmp.path().join(format!("abi_{i}"));
        fs::create_dir_all(pkg.join("R")).unwrap();
        fs::create_dir_all(pkg.join("src")).unwrap();
        fs::write(
            pkg.join("DESCRIPTION"),
            format!(
                "Package: abi{i}\nVersion: 0.1.0\nTitle: ABI\nDescription: ABI.\nLicense: MIT\n"
            ),
        )
        .unwrap();
        fs::write(
            pkg.join("src/init.c"),
            "static const R_CallMethodDef CallEntries[] = {\n  {\"C_work\", (DL_FUNC)&C_work, 2},\n  {NULL, NULL, 0}\n};\n",
        ).unwrap();
        match i % 3 {
            0 => {
                fs::write(
                    pkg.join("NAMESPACE"),
                    format!("useDynLib(abi{i}, .registration = TRUE)\nexport(run_it)\n"),
                )
                .unwrap();
                fs::write(
                    pkg.join("R/run.xr"),
                    "run_it <- function(a, b, c) .Call(C_work, a, b, c)\n",
                )
                .unwrap();
            }
            1 => {
                fs::write(
                    pkg.join("NAMESPACE"),
                    format!("useDynLib(abi{i}, .registration = TRUE)\nexport(run_it)\n"),
                )
                .unwrap();
                fs::write(
                    pkg.join("R/run.xr"),
                    "run_it <- function(a, b) .Call(C_worx, a, b)\n",
                )
                .unwrap();
            }
            _ => {
                fs::write(pkg.join("NAMESPACE"), "export(run_it)\n").unwrap();
                fs::write(
                    pkg.join("R/run.xr"),
                    "run_it <- function(a, b) .Call(C_work, a, b)\n",
                )
                .unwrap();
            }
        }
        let rep = check_package_dir(&pkg).expect("check_package_dir");
        if rep
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "XR0505")
        {
            m6 += 1;
        }
    }
    family_scores.push(("M6_XR0505", m6, 75));
    total_detected += m6;
    total_mutants += 75;

    for (name, det, tot) in &family_scores {
        let lb = wilson_lower_95(*det, *tot);
        eprintln!("Gate G-E2 {name}: {det}/{tot} (Wilson95_LB={lb:.4})");
        assert!(lb >= 0.95, "{name} Wilson LB {lb:.4} < 0.95 ({det}/{tot})");
    }
    let global_lb = wilson_lower_95(total_detected, total_mutants);
    eprintln!("Gate G-E2 GLOBAL: {total_detected}/{total_mutants} (Wilson95_LB={global_lb:.4})");
    assert!(total_mutants >= 300);
    assert!(global_lb >= 0.95, "Global Wilson LB {global_lb:.4} < 0.95");
}
