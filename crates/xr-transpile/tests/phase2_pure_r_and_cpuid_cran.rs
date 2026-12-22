//! Phase 2 (`Gate G-C2`) tests:
//! - Zero-residue `--pure-r` donation (`# @requires -> stopifnot()`, `.xr_unchk_*` rewrite, `codetools::checkUsage == 0`)
//! - Portable CRAN `cpuid` AVX2/SSE2 multi-versioning (`#[target_feature(enable = "avx2,fma")]`, `__cpuid`, `_xgetbv`)
//! - `.xr_unchk_*` internal fast-path without `R CMD check --as-cran` `NOTEs`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use xr_transpile::{build_cran_target, transpile_xr_to_pure_r};

fn find_r_bin() -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join("R");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_rscript_bin() -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join("Rscript");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[test]
fn pure_r_donation_has_zero_residue_deduplicates_stopifnot_and_passes_codetools() {
    let xr_src = r#"type ScoreVec = Numeric!finite
#' Habitat suitability score
#' @param temp Numeric vector.
#' @param opt Numeric scalar.
#' @param span Positive scalar.
#' @export
# @requires all(is.finite(temp)), length(opt) == 1L, span > 0
# @ensures all(result >= 0)
# @native
suitability <- function(temp: ScoreVec, opt: Numeric = 0, span: Numeric = 1): ScoreVec {
  stopifnot(all(is.finite(temp)))
  n <: Integer <- length(temp)
  out <- numeric(n)
  for (i in seq_along(temp)) { # elementwise kernel
    z <- (temp[i] - opt) / span
    out[i] <- 1.0 / (1.0 + exp(-z))
  }
  out
}

#' @export
score_twice <- function(x: ScoreVec): Numeric {
  .xr_unchk_suitability(x, 0, 1)
}
"#;

    let pure = transpile_xr_to_pure_r(xr_src).expect("pure-r transpile");
    for forbidden in [
        "@native",
        "@requires",
        "@ensures",
        "#line",
        ".xptr",
        ".xr_",
        "C_xr_native",
        "type ScoreVec",
        "<:",
        ": ScoreVec",
        ": Numeric",
    ] {
        assert!(
            !pure.contains(forbidden),
            "residue `{forbidden}` found in:\n{pure}"
        );
    }
    assert!(pure.contains("#' @export"), "{pure}");
    assert!(pure.contains("# elementwise kernel"), "{pure}");
    assert!(pure.contains("stopifnot("), "{pure}");
    assert!(pure.contains("length(opt) == 1L"), "{pure}");
    assert!(pure.contains("span > 0"), "{pure}");
    assert_eq!(
        pure.matches("all(is.finite(temp))").count(),
        1,
        "deduplication failed:\n{pure}"
    );
    assert!(
        pure.contains("suitability(x, 0, 1)"),
        ".xr_unchk_ not rewritten:\n{pure}"
    );

    let Some(rscript_bin) = find_rscript_bin() else {
        return;
    };
    let tmp = tempfile::tempdir().expect("tempdir");
    let test_r = format!(
        r#"{pure}
stopifnot(identical(names(formals(suitability)), c("temp", "opt", "span")))
stopifnot(all(abs(suitability(c(-1, 0, 1)) - c(0.26894142, 0.5, 0.73105858)) < 1e-6))
stopifnot(identical(score_twice(c(-1, 0, 1)), suitability(c(-1, 0, 1))))
err <- tryCatch(suitability(c(1, 2), span = -1), error = function(e) conditionMessage(e))
stopifnot(grepl("span > 0", err))
if (requireNamespace("codetools", quietly = TRUE)) {{
  msgs <- character()
  codetools::checkUsage(suitability, report = function(s) msgs <<- c(msgs, s))
  codetools::checkUsage(score_twice, report = function(s) msgs <<- c(msgs, s))
  stopifnot(length(msgs) == 0L)
}}
cat("PURE_R_GATE_PASS\n")
"#
    );
    let r_path = tmp.path().join("pure_r_test.R");
    fs::write(&r_path, test_r).unwrap();
    let out = Command::new(&rscript_bin)
        .args(["--vanilla", r_path.to_str().unwrap()])
        .output()
        .expect("run pure_r_test.R");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stdout.contains("PURE_R_GATE_PASS"),
        "pure_r_test.R failed:\nstdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn cran_cpuid_multiversion_unchk_and_as_cran_zero_notes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("ecopkg2");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::create_dir_all(pkg.join("man")).unwrap();

    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: ecopkg2\nType: Package\nTitle: Phase 2 CRAN cpuid & unchk Test\nVersion: 0.1.0\nAuthors@R: person(\"Angel\", \"Robles\", email = \"angel@example.org\", role = c(\"aut\", \"cre\"))\nDescription: Verifies portable cpuid SIMD multi-versioning and .xr_unchk_* with zero CRAN NOTEs.\nLicense: MIT + file LICENSE\nEncoding: UTF-8\n",
    )
    .unwrap();
    fs::write(
        pkg.join("LICENSE"),
        "YEAR: 2026\nCOPYRIGHT HOLDER: Angel Robles\n",
    )
    .unwrap();
    fs::write(
        pkg.join("NAMESPACE"),
        "export(kahan_sum)\nexport(gather_axpy)\nexport(pipeline_fast)\n",
    )
    .unwrap();

    let kernels_r = r#"#' Kahan-SIMD8 vector sum
#' @param x Finite numeric vector.
#' @return Scalar sum.
#' @export
# @native
kahan_sum <- function(x: Numeric!finite) : Numeric {
  s <- 0.0
  for (i in seq_along(x)) {
    s <- s + x[i]
  }
  s
}

#' Clamped gather AXPY
#' @param table Lookup vector.
#' @param idx 1-based integer index vector.
#' @param x Numeric vector.
#' @param alpha Positive scalar multiplier.
#' @return Numeric vector.
#' @export
# @native
gather_axpy <- function(table, idx, x, alpha) {
  stopifnot(is.numeric(table), all(is.finite(table)), is.integer(idx), is.numeric(x), all(is.finite(x)), length(x) == length(idx), all(idx >= 1L & idx <= length(table)), alpha > 0)
  n <- length(x)
  out <- numeric(n)
  for (i in seq_along(x)) {
    out[i] <- table[idx[i]] + alpha * x[i]
  }
  out
}

#' Internal unchecked pipeline caller
#' @param x Finite numeric vector.
#' @return Scalar sum via zero-guard internal fast path.
#' @export
pipeline_fast <- function(x) {
  stopifnot(is.numeric(x), all(is.finite(x)))
  .xr_unchk_kahan_sum(x)
}
"#;
    fs::write(pkg.join("R/kernels.R"), kernels_r).unwrap();

    for (fn_name, usage, args_doc) in [
        ("kahan_sum", "kahan_sum(x)", "\\item{x}{Numeric vector.}"),
        (
            "gather_axpy",
            "gather_axpy(table, idx, x, alpha)",
            "\\item{table}{Numeric table.}\n\\item{idx}{Integer indices.}\n\\item{x}{Numeric vector.}\n\\item{alpha}{Positive scalar.}",
        ),
        (
            "pipeline_fast",
            "pipeline_fast(x)",
            "\\item{x}{Numeric vector.}",
        ),
    ] {
        fs::write(
            pkg.join(format!("man/{fn_name}.Rd")),
            format!(
                "\\name{{{fn_name}}}\n\\alias{{{fn_name}}}\n\\title{{{fn_name}}}\n\\usage{{{usage}}}\n\\arguments{{\n{args_doc}\n}}\n\\description{{Phase 2 test kernel.}}\n"
            ),
        )
        .unwrap();
    }

    let cran_dir = tmp.path().join("ecopkg2-cran");
    let report = build_cran_target(&pkg, Some(&cran_dir)).expect("build cran");
    assert_eq!(report.transpiled_files, 1);

    let mv = fs::read_to_string(cran_dir.join("src/Makevars")).unwrap();
    let mv_win = fs::read_to_string(cran_dir.join("src/Makevars.win")).unwrap();
    assert!(
        !mv.contains("target-cpu=native") && !mv.contains("march=native"),
        "{mv}"
    );
    assert!(
        !mv_win.contains("target-cpu=native") && !mv_win.contains("march=native"),
        "{mv_win}"
    );

    let rs_src = fs::read_to_string(cran_dir.join("src/rust/xr_native_kernels.rs")).unwrap();
    assert!(
        rs_src.contains("target_feature(enable = \"avx2,fma\")"),
        "{rs_src}"
    );
    assert!(rs_src.contains("__cpuid"), "{rs_src}");
    assert!(rs_src.contains("_xgetbv"), "{rs_src}");
    assert!(rs_src.contains("xr_native_kahan_sum_unchk"), "{rs_src}");

    let c_shim = fs::read_to_string(cran_dir.join("src/xr_native_shim.c")).unwrap();
    assert!(c_shim.contains("C_xr_native_simd_tier"), "{c_shim}");
    assert!(c_shim.contains("C_xr_native_select_simd_tier"), "{c_shim}");
    assert!(c_shim.contains("C_xr_native_kahan_sum_unchk"), "{c_shim}");

    let (Some(r_bin), Some(rscript_bin)) = (find_r_bin(), find_rscript_bin()) else {
        return;
    };
    let build_dir = tmp.path().join("r-build");
    fs::create_dir_all(&build_dir).unwrap();
    let r_build = Command::new(&r_bin)
        .current_dir(&build_dir)
        .args(["CMD", "build", "--no-build-vignettes"])
        .arg(&cran_dir)
        .output()
        .unwrap();
    assert!(
        r_build.status.success(),
        "R CMD build failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_build.stdout),
        String::from_utf8_lossy(&r_build.stderr)
    );
    let tarball = fs::read_dir(&build_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|s| s.to_str()) == Some("gz"))
        .expect("tarball");

    let r_check = Command::new(&r_bin)
        .current_dir(&build_dir)
        .env("_R_CHECK_CRAN_INCOMING_", "FALSE")
        .env("_R_CHECK_CRAN_INCOMING_REMOTE_", "FALSE")
        .env("_R_CHECK_SYSTEM_CLOCK_", "FALSE")
        .env("_R_CHECK_FORCE_SUGGESTS_", "FALSE")
        .args(["CMD", "check", "--as-cran", "--no-manual"])
        .arg(&tarball)
        .output()
        .unwrap();
    let check_out = String::from_utf8_lossy(&r_check.stdout);
    let check_err = String::from_utf8_lossy(&r_check.stderr);
    assert!(
        r_check.status.success(),
        "R CMD check --as-cran failed:\nstdout={check_out}\nstderr={check_err}"
    );
    let check_log =
        fs::read_to_string(build_dir.join("ecopkg2.Rcheck/00check.log")).unwrap_or_default();
    assert!(
        !check_log.contains("ERROR") && !check_log.contains("WARNING"),
        "expected 0 ERRORs and 0 WARNINGs in R CMD check --as-cran:\n{check_log}"
    );
    assert!(
        check_log.contains("checking R code for possible problems ... OK"),
        "expected 0 R code NOTEs (no visible binding / .xr_unchk_*):\n{check_log}"
    );
    assert!(
        check_log.contains("checking foreign function calls ... OK"),
        "expected clean foreign function calls:\n{check_log}"
    );
    assert!(
        check_log.contains("checking Rd \\usage sections ... OK")
            && check_log.contains("checking for code/documentation mismatches ... OK"),
        "expected clean Rd/documentation:\n{check_log}"
    );

    let r_lib = tmp.path().join("rlib");
    fs::create_dir_all(&r_lib).unwrap();
    let r_inst = Command::new(&r_bin)
        .args(["CMD", "INSTALL", "-l", r_lib.to_str().unwrap()])
        .arg(&tarball)
        .output()
        .unwrap();
    assert!(
        r_inst.status.success(),
        "R CMD INSTALL failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_inst.stdout),
        String::from_utf8_lossy(&r_inst.stderr)
    );

    let verify_r = format!(
        r#".libPaths(c("{rlib}", .libPaths()))
library(ecopkg2)
backend_kind <- .Call("C_xr_native_backend_kind", PACKAGE = "ecopkg2")
tier_auto <- .Call("C_xr_native_simd_tier", PACKAGE = "ecopkg2")
stopifnot(backend_kind %in% c("local-rustc", "prebuilt-rust"))
if (identical(Sys.info()[["machine"]], "x86_64")) {{
  stopifnot(tier_auto %in% c("x86_64-avx2", "x86_64-sse2"))
}}
xc <- c(1e12, rep(1e-4, 10000L), -1e12)
tbl <- seq(0.5, 64.0, by = 0.5)
idx <- rep(1:128L, 4L)
xv <- rep(2.0, 512L)
res_avx <- kahan_sum(xc)
res_unchk <- pipeline_fast(xc)
res_g <- gather_axpy(tbl, idx, xv, 0.25)
stopifnot(abs(res_avx - 1.0) < 1e-12, abs(res_unchk - 1.0) < 1e-12)

tier_base <- .Call("C_xr_native_select_simd_tier", 1L, PACKAGE = "ecopkg2")
stopifnot(tier_base != "x86_64-avx2")
stopifnot(identical(kahan_sum(xc), res_avx))
stopifnot(identical(pipeline_fast(xc), res_unchk))
stopifnot(identical(gather_axpy(tbl, idx, xv, 0.25), res_g))

if (requireNamespace("codetools", quietly = TRUE)) {{
  msgs <- character()
  codetools::checkUsagePackage("ecopkg2", report = function(s) msgs <<- c(msgs, s))
  stopifnot(length(msgs) == 0L)
}}
cat("CRAN_CPUID_UNCHK_PASS tier_auto=", tier_auto, " tier_base=", tier_base, "\n", sep = "")
"#,
        rlib = r_lib.to_string_lossy().replace('\\', "/")
    );
    let verify_path = tmp.path().join("verify_cpuid.R");
    fs::write(&verify_path, verify_r).unwrap();
    let vout = Command::new(&rscript_bin)
        .args(["--vanilla", verify_path.to_str().unwrap()])
        .output()
        .unwrap();
    let vstdout = String::from_utf8_lossy(&vout.stdout);
    let vstderr = String::from_utf8_lossy(&vout.stderr);
    assert!(
        vout.status.success() && vstdout.contains("CRAN_CPUID_UNCHK_PASS"),
        "verify_cpuid.R failed:\nstdout={vstdout}\nstderr={vstderr}"
    );
}
