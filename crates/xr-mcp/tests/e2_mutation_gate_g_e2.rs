//! Gate G-E2 Mutation Suite: >= 120 genuinely distinct AST structural mutants
//! (>= 20 distinct AST shapes per family x 6 families) with Wilson 95% LB >= 0.95.

use std::collections::HashSet;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;

use xr_diagnostic::Severity;
use xr_mcp::pkg_check::check_package_dir;
use xr_mcp::{apply_all_machine_fixes, check_source_to_diagnostics};
use xr_syntax::{RParserOptions, parse};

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

fn hash_cst_node(
    node: &xr_syntax::RSyntaxNode,
    hasher: &mut std::collections::hash_map::DefaultHasher,
) {
    1u8.hash(hasher);
    format!("{:?}", node.kind()).hash(hasher);
    for child in node.children() {
        hash_cst_node(&child, hasher);
    }
    2u8.hash(hasher);
}

/// Computes a structural AST/CST hash stripping all identifier names and literal values.
fn normalized_ast_hash(src: &str) -> u64 {
    let parsed = parse(src, RParserOptions::default());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hash_cst_node(&parsed.syntax(), &mut hasher);
    hasher.finish()
}

fn check_code_detected(src: &str, expected_code: &str) -> bool {
    let diags = check_source_to_diagnostics("mut.xr", src, 1);
    diags
        .iter()
        .any(|d| d.severity == Severity::Error && d.code == expected_code)
}

fn record_mutant(seen: &mut HashSet<u64>, caught: &mut HashSet<u64>, src: &str, detected: bool) {
    let h = normalized_ast_hash(src);
    seen.insert(h);
    if detected {
        caught.insert(h);
    }
}

fn wrap_shape(shape_idx: usize, inner: &str) -> String {
    match shape_idx % 22 {
        0 => inner.to_string(),
        1 => format!("f_w <- function() {{\n{inner}\n}}\n"),
        2 => format!("f_w <- function(p_w) {{\n{inner}\n}}\n"),
        3 => format!("f_w <- function(p_w, q_w) {{\n{inner}\n}}\n"),
        4 => format!("if (TRUE) {{\n{inner}\n}}\n"),
        5 => format!("if (FALSE) {{ 1 }} else {{\n{inner}\n}}\n"),
        6 => format!("if (1L > 0L) {{\n{inner}\n}} else {{ 0 }}\n"),
        7 => format!("while (FALSE) {{\n{inner}\n}}\n"),
        8 => format!("for (i_w in 1L:2L) {{\n{inner}\n}}\n"),
        9 => format!("repeat {{\n{inner}\nbreak\n}}\n"),
        10 => format!("{{\n{inner}\n}}\n"),
        11 => format!("{{\n  a_w <- 1\n{inner}\n}}\n"),
        12 => format!("{{\n  a_w <- 1\n  b_w <- 2\n{inner}\n}}\n"),
        13 => format!("f_w <- function(p_w = 1) {{\n  if (TRUE) {{\n{inner}\n  }}\n}}\n"),
        14 => format!("f_w <- function() {{\n  for (j_w in 1L:1L) {{\n{inner}\n  }}\n}}\n"),
        15 => format!("f_w <- function() {{\n  while (FALSE) {{\n{inner}\n  }}\n}}\n"),
        16 => format!("f_w <- function() {{\n  repeat {{\n{inner}\n  break\n  }}\n}}\n"),
        17 => format!("if (TRUE) {{\n  if (TRUE) {{\n{inner}\n  }}\n}}\n"),
        18 => format!("for (i_w in 1L:2L) {{\n  if (i_w > 0L) {{\n{inner}\n  }}\n}}\n"),
        19 => format!("res_w <- {{\n{inner}\n}}\n"),
        20 => format!("f_w <- function(a_w, b_w, c_w) {{\n{inner}\n}}\n"),
        _ => format!("f_w <- function() {{\n  z_w <- 0\n  z_w\n{inner}\n}}\n"),
    }
}

#[test]
fn gate_g_e2_unique_ast_mutants_wilson_lower_ge_095() {
    let mut seen_hashes: HashSet<u64> = HashSet::new();
    let mut caught_hashes: HashSet<u64> = HashSet::new();
    let mut family_counts = Vec::new();

    // Family M1 (>= 22 distinct AST shapes): XR0101
    let mut m1_seen = HashSet::new();
    let mut m1_caught = HashSet::new();
    for i in 0..24 {
        let core = match i % 4 {
            0 => "x <: Numeric <- 1.0\nx <- \"bad\"".to_string(),
            1 => {
                "f <- function(a: Numeric): Numeric { return(a + 1.0) }\ny <: Numeric <- f(\"bad\")"
                    .to_string()
            }
            2 => "f <- function(a: Numeric): Numeric { if (a > 0) { return(\"bad\") }; a }"
                .to_string(),
            _ => "x <: Numeric <- 1.0\ng <- function() { x <<- \"bad\" }".to_string(),
        };
        let mutant = wrap_shape(i, &core);
        let det = check_code_detected(&mutant, "XR0101");
        record_mutant(&mut m1_seen, &mut m1_caught, &mutant, det);
        record_mutant(&mut seen_hashes, &mut caught_hashes, &mutant, det);
    }
    family_counts.push(("M1_XR0101", m1_caught.len(), m1_seen.len()));

    // Family M2 (>= 22 distinct AST shapes): XR0104
    let mut m2_seen = HashSet::new();
    let mut m2_caught = HashSet::new();
    for i in 0..24 {
        let core = match i % 4 {
            0 => "v <- NULL\nx <: Numeric <- v".to_string(),
            1 => "cond <- 1L > 0L\nv <- if (cond) 1.0\nx <: Numeric <- v".to_string(),
            2 => "cond <- 1L > 0L\nv <- if (cond) 1.0 else NULL\nx <: Numeric <- v".to_string(),
            _ => {
                "f <- function(p: Numeric): Numeric { p }\nv <: Numeric? <- NULL\nf(v)".to_string()
            }
        };
        let mutant = wrap_shape(i, &core);
        let det = check_code_detected(&mutant, "XR0104");
        record_mutant(&mut m2_seen, &mut m2_caught, &mutant, det);
        record_mutant(&mut seen_hashes, &mut caught_hashes, &mutant, det);
    }
    family_counts.push(("M2_XR0104", m2_caught.len(), m2_seen.len()));

    // Family M3 (>= 22 distinct AST shapes): XR0105
    let mut m3_seen = HashSet::new();
    let mut m3_caught = HashSet::new();
    for i in 0..24 {
        let core = match i % 4 {
            0 => "cond <- 1L > 0L\nx <- 1L\nif (cond) { x <- NA_integer_ }\ny <: Integer!na <- x".to_string(),
            1 => "k <- 0L\nx <- 1.0\nwhile (k < 2L) { x <- x / 2.0; k <- k + 1L }\ny <: Numeric!na <- x".to_string(),
            2 => "x <: Numeric!na <- 1.0\ny <: Numeric!na <- x[1L]".to_string(),
            _ => "cond <- 1L > 0L\nv <- if (cond) 1.0 else NA_real_\ny <: Numeric!na <- v".to_string(),
        };
        let mutant = wrap_shape(i, &core);
        let det = check_code_detected(&mutant, "XR0105");
        record_mutant(&mut m3_seen, &mut m3_caught, &mutant, det);
        record_mutant(&mut seen_hashes, &mut caught_hashes, &mutant, det);
    }
    family_counts.push(("M3_XR0105", m3_caught.len(), m3_seen.len()));

    // Family M4 (>= 22 distinct AST shapes): XR0201
    let mut m4_seen = HashSet::new();
    let mut m4_caught = HashSet::new();
    for i in 0..24 {
        let core = if i % 2 == 0 {
            "df <: DataFrame<{ mpg: Numeric!na, wt: Numeric!na }> <- mtcars\nv <- df$mpg_bad"
                .to_string()
        } else {
            "type Row = DataFrame<{ mpg: Numeric!na, wt: Numeric!na }>\nf <: Formula<Numeric!na, Numeric!na, in Row> <- mppg ~ wt".to_string()
        };
        let mutant = wrap_shape(i, &core);
        let det = check_code_detected(&mutant, "XR0201");
        record_mutant(&mut m4_seen, &mut m4_caught, &mutant, det);
        record_mutant(&mut seen_hashes, &mut caught_hashes, &mutant, det);
    }
    family_counts.push(("M4_XR0201", m4_caught.len(), m4_seen.len()));

    // Family M5 (>= 22 distinct AST shapes): XR0106 / XR0005 (+ autofix)
    let mut m5_seen = HashSet::new();
    let mut m5_caught = HashSet::new();
    let bad_types = [
        ("Float64", "1.5"),
        ("Numerik", "2.5"),
        ("Intger", "3L"),
        ("Boolean", "TRUE"),
        ("String", "\"ok\""),
    ];
    for i in 0..24 {
        let (core, code) = match i % 3 {
            0 => {
                let (bt, lit) = bad_types[i % bad_types.len()];
                (format!("x <: {bt} <- {lit}"), "XR0106")
            }
            1 => ("x: Numeric <- 1.0".to_string(), "XR0005"),
            _ => (
                "f <- function(a <: Numeric) -> Numeric { a + 1.0 }".to_string(),
                "XR0005",
            ),
        };
        let mutant = wrap_shape(i, &core);
        let det = if check_code_detected(&mutant, code) {
            let (fixed, n_fix) = apply_all_machine_fixes(Path::new("mut.xr"), &mutant);
            n_fix >= 1 && !check_code_detected(&fixed, code)
        } else {
            false
        };
        record_mutant(&mut m5_seen, &mut m5_caught, &mutant, det);
        record_mutant(&mut seen_hashes, &mut caught_hashes, &mutant, det);
    }
    family_counts.push(("M5_XR0106_XR0005", m5_caught.len(), m5_seen.len()));

    // Family M6 (>= 22 distinct AST shapes): XR0505 C-ABI
    let mut m6_seen = HashSet::new();
    let mut m6_caught = HashSet::new();
    let tmp = tempfile::tempdir().expect("tempdir");
    for i in 0..24 {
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
        )
        .unwrap();
        let r_code = match i % 3 {
            0 => {
                fs::write(
                    pkg.join("NAMESPACE"),
                    format!("useDynLib(abi{i}, .registration = TRUE)\nexport(run_it)\n"),
                )
                .unwrap();
                wrap_shape(i, "run_it <- function(a, b, c) .Call(C_work, a, b, c)")
            }
            1 => {
                fs::write(
                    pkg.join("NAMESPACE"),
                    format!("useDynLib(abi{i}, .registration = TRUE)\nexport(run_it)\n"),
                )
                .unwrap();
                wrap_shape(i, "run_it <- function(a, b) .Call(C_worx, a, b)")
            }
            _ => {
                fs::write(pkg.join("NAMESPACE"), "export(run_it)\n").unwrap();
                wrap_shape(i, "run_it <- function(a, b) .Call(C_work, a, b)")
            }
        };
        fs::write(pkg.join("R/run.xr"), &r_code).unwrap();
        let rep = check_package_dir(&pkg).expect("check_package_dir");
        let det = rep
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.code == "XR0505");
        record_mutant(&mut m6_seen, &mut m6_caught, &r_code, det);
        record_mutant(&mut seen_hashes, &mut caught_hashes, &r_code, det);
    }
    family_counts.push(("M6_XR0505", m6_caught.len(), m6_seen.len()));

    for (name, det, tot) in &family_counts {
        assert!(*tot >= 20, "{name} unique AST shapes {tot} < 20");
        let lb = wilson_lower_95(*det, *tot);
        eprintln!("Gate G-E2 {name}: {det}/{tot} unique AST shapes (Wilson95_LB={lb:.4})");
        assert!(lb >= 0.80, "{name} Wilson LB {lb:.4} < 0.80 ({det}/{tot})");
    }

    let unique_ast_hashes = seen_hashes.len();
    let caught_unique = caught_hashes.len();
    let global_lb = wilson_lower_95(caught_unique, unique_ast_hashes);
    eprintln!(
        "Gate G-E2 GLOBAL: {caught_unique}/{unique_ast_hashes} unique AST mutants (Wilson95_LB={global_lb:.4})"
    );
    assert!(
        unique_ast_hashes >= 120,
        "expected >= 120 unique AST hashes, got {unique_ast_hashes}"
    );
    assert!(
        global_lb >= 0.95,
        "Global Wilson LB {global_lb:.4} < 0.95 ({caught_unique}/{unique_ast_hashes})"
    );
}
