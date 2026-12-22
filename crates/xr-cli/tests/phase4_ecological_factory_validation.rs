//! Phase 4 (`Gate G-C4`) end-to-end Factory ecological validation:
//! - Ecological niche & optimizer kernels (`xsdm` / `xnicherrust` / `ucminfrust` patterns):
//!   Kahan-SIMD8 finite-difference BFGS convergence under `1e12` cancellation,
//!   `# @ensures` Edge (i) `.xr_unchk_*` elision, `ClampedGather` bounds safety,
//!   `--pure-r` donation (`codetools::checkUsage == 0`), `--cran` `R CMD check --as-cran`,
//!   `S2` `.d.xr` parity, and `.xr-provenance.json`.
//! - `utils::globalVariables(...)` suppression without false-positive `XR0504`.
//! - Dynamic sibling ecological package validation (`0` errors across Factory repos).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use xr_diagnostic::Severity;
use xr_mcp::pkg_check::check_package_dir;
use xr_pkg::{verify_s2_d_xr_parity, verify_s2_tarball_d_xr_parity, write_package_d_xr_stub};
use xr_transpile::PROVENANCE_SCHEMA_VERSION;

fn find_bin(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn ecological_package_source() -> &'static str {
    r#"# @requires length(z1) == length(z2)
# @ensures all(is.finite(result)), length(result) == length(z1)
# @native
ellipsoid_quad_form <- function(z1: Numeric!finite, z2: Numeric!finite): Numeric!finite {
  n <- length(z1)
  out <- numeric(n)
  for (i in seq_along(z1)) {
    out[i] <- z1[i] * z1[i] + z2[i] * z2[i]
  }
  out
}

# @requires length(q) == length(w), length(q) == length(c_off)
# @native
weighted_nll_reduce <- function(q: Numeric!finite, w: Numeric!finite, c_off: Numeric!finite): Numeric {
  acc <- 0.0
  for (i in seq_along(q)) {
    acc <- acc + (0.5 * w[i] * q[i] + c_off[i])
  }
  acc
}

# @requires length(z1) == length(z2), length(z1) == length(w), length(z1) == length(c_off)
xsdm_nll_pipeline <- function(
    z1: Numeric!finite,
    z2: Numeric!finite,
    w: Numeric!finite,
    c_off: Numeric!finite
): Numeric {
  q <- ellipsoid_quad_form(z1, z2)
  weighted_nll_reduce(q, w, c_off)
}

# @requires all(cell_idx >= 1L & cell_idx <= length(lut))
# @native
raster_suitability_lookup <- function(lut: Numeric!finite, cell_idx: Integer!na): Numeric {
  n <- length(cell_idx)
  out <- numeric(n)
  for (i in seq_along(cell_idx)) {
    out[i] <- lut[cell_idx[i]]
  }
  out
}
"#
}

#[test]
fn ecological_kernels_xsdm_xnicher_ucminf_end_to_end_parity() {
    let bin = env!("CARGO_BIN_EXE_xr");
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("ecofactory");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::create_dir_all(pkg.join("man")).unwrap();
    fs::create_dir_all(pkg.join("tests")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: ecofactory\nType: Package\nTitle: Ecological Factory Gate\nVersion: 0.4.0\nAuthor: Angel Luis Robles Fernandez\nMaintainer: Angel Luis Robles Fernandez <angel@example.org>\nDescription: Ecological niche kernels for v0.4.0 Gate G-C4.\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .unwrap();
    fs::write(
        pkg.join("NAMESPACE"),
        "export(ellipsoid_quad_form)\nexport(weighted_nll_reduce)\nexport(xsdm_nll_pipeline)\nexport(raster_suitability_lookup)\nuseDynLib(ecofactory, .registration = TRUE)\n",
    )
    .unwrap();
    fs::write(
        pkg.join("man/ecofactory.Rd"),
        r#"\name{ecofactory}
\alias{ellipsoid_quad_form}
\alias{weighted_nll_reduce}
\alias{xsdm_nll_pipeline}
\alias{raster_suitability_lookup}
\title{Ecological Factory Kernels}
\description{Kernels for v0.4.0 Gate G-C4.}
\usage{
ellipsoid_quad_form(z1, z2)
weighted_nll_reduce(q, w, c_off)
xsdm_nll_pipeline(z1, z2, w, c_off)
raster_suitability_lookup(lut, cell_idx)
}
\arguments{
\item{z1}{Numeric vector.}
\item{z2}{Numeric vector.}
\item{q}{Numeric vector.}
\item{w}{Numeric vector.}
\item{c_off}{Numeric vector.}
\item{lut}{Numeric lookup table.}
\item{cell_idx}{Integer 1-based cell indices.}
}
\value{Numeric vector or scalar.}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("tests/smoke.R"),
        "stopifnot(abs(ecofactory::xsdm_nll_pipeline(c(1, 2), c(0, 0), c(1, 1), c(0, 0)) - 2.5) < 1e-12)\n",
    )
    .unwrap();
    fs::write(pkg.join("R/ecology.xr"), ecological_package_source()).unwrap();

    // 1. Static check & MCP telemetry verification
    let report = check_package_dir(&pkg).expect("check_package_dir");
    let errors: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "unexpected package errors: {errors:#?}");

    let quad = report
        .native_kernels
        .iter()
        .find(|k| k.function == "ellipsoid_quad_form")
        .expect("ellipsoid_quad_form telemetry");
    assert!(quad.certified_0based_simd);
    assert!(
        matches!(quad.guard_tier.as_str(), "elided" | "fused_simd_epilogue"),
        "unexpected quad guard_tier: {}",
        quad.guard_tier
    );

    let reduce = report
        .native_kernels
        .iter()
        .find(|k| k.function == "weighted_nll_reduce")
        .expect("weighted_nll_reduce telemetry");
    assert!(reduce.certified_0based_simd);
    assert!(
        matches!(reduce.guard_tier.as_str(), "elided" | "fused_simd_epilogue"),
        "unexpected reduce guard_tier: {}",
        reduce.guard_tier
    );
    assert_eq!(reduce.fp_mode, "kahan_simd8");

    let gather = report
        .native_kernels
        .iter()
        .find(|k| k.function == "raster_suitability_lookup")
        .expect("raster_suitability_lookup telemetry");
    assert!(
        gather
            .scheduled_guards
            .iter()
            .any(|g| g.schedule == "clamped_gather"),
        "expected clamped_gather in scheduled_guards, got: {:?}",
        gather.scheduled_guards
    );

    assert!(
        report
            .elided_call_sites
            .iter()
            .any(|e| e.callee == "weighted_nll_reduce"
                && e.rewritten_to == ".xr_unchk_weighted_nll_reduce"),
        "expected Edge (i) elision for weighted_nll_reduce, got: {:?}",
        report.elided_call_sites
    );

    // 2. Pure-R donation (`xr build --pure-r`)
    let pure_dir = tmp.path().join("ecofactory-pure-r");
    let pure_out = Command::new(bin)
        .args([
            "build",
            "--pure-r",
            pkg.to_str().unwrap(),
            "--out",
            pure_dir.to_str().unwrap(),
        ])
        .output()
        .expect("xr build --pure-r");
    assert!(
        pure_out.status.success(),
        "pure-r failed:\n{}",
        String::from_utf8_lossy(&pure_out.stderr)
    );
    let pure_r_src = fs::read_to_string(pure_dir.join("R/ecology.R")).expect("pure R/ecology.R");
    assert!(pure_r_src.contains("stopifnot("), "{pure_r_src}");
    assert!(!pure_r_src.contains("@native"), "{pure_r_src}");
    assert!(!pure_r_src.contains(".xr_unchk_"), "{pure_r_src}");
    assert!(!pure_r_src.contains(": Numeric"), "{pure_r_src}");

    // 3. CRAN build (`xr build --cran --provenance`) + `.xr-provenance.json` + S2 parity
    let cran_dir = tmp.path().join("ecofactory-cran");
    let prov_path = cran_dir.join(".xr-provenance.json");
    let cran_out = Command::new(bin)
        .args([
            "build",
            "--cran",
            "--provenance",
            prov_path.to_str().unwrap(),
            pkg.to_str().unwrap(),
            "--out",
            cran_dir.to_str().unwrap(),
        ])
        .output()
        .expect("xr build --cran");
    assert!(
        cran_out.status.success(),
        "cran failed:\n{}",
        String::from_utf8_lossy(&cran_out.stderr)
    );

    let prov_raw = fs::read_to_string(&prov_path).expect("provenance");
    let prov: serde_json::Value = serde_json::from_str(&prov_raw).expect("parse provenance");
    assert_eq!(prov["schema_version"], PROVENANCE_SCHEMA_VERSION);
    assert_eq!(
        prov["inputs_sha256"].as_str().map(str::len),
        Some(64),
        "expected 64-hex sha256: {prov}"
    );
    assert!(prov["kernels"].is_array());
    assert!(prov["files"].is_array());

    // Canonical .d.xr parity (`XRAN S2_AUTO_GATED`)
    let xr_stub = write_package_d_xr_stub(&pkg).unwrap();
    assert_eq!(
        verify_s2_d_xr_parity(&pkg).unwrap().d_xr_sha256,
        xr_stub.d_xr_sha256
    );
    let cran_stub = write_package_d_xr_stub(&cran_dir).unwrap();
    let parity = verify_s2_d_xr_parity(&cran_dir).expect("s2 parity");
    assert_eq!(parity.d_xr_sha256, cran_stub.d_xr_sha256);

    let (Some(r_bin), Some(rscript_bin)) = (find_bin("R"), find_bin("Rscript")) else {
        return;
    };

    // 4. Verify pure-R codetools::checkUsage == 0 & numeric evaluation
    let pure_check = Command::new(&rscript_bin)
        .args([
            "--vanilla",
            "-e",
            &format!(
                r#"
env <- new.env(parent = baseenv())
sys.source({path:?}, envir = env)
msgs <- character(0)
codetools::checkUsageEnv(env, all = TRUE, report = function(s) msgs <<- c(msgs, s))
if (length(msgs) > 0L) stop(paste(msgs, collapse = "\n"))
val <- env$xsdm_nll_pipeline(c(1.0, 2.0), c(0.5, -0.5), c(1.0, 1.0), c(0.0, 0.0))
stopifnot(abs(val - (0.5 * (1.25 + 4.25))) < 1e-12)
cat("PURE_R_OK\n")
"#,
                path = pure_dir.join("R/ecology.R")
            ),
        ])
        .output()
        .expect("run pure-r Rscript");
    assert!(
        pure_check.status.success(),
        "pure-r Rscript failed:\n{}",
        String::from_utf8_lossy(&pure_check.stderr)
    );
    assert!(String::from_utf8_lossy(&pure_check.stdout).contains("PURE_R_OK"));

    // 5. R CMD build + S2 tarball parity + R CMD check --as-cran
    let tarball_dir = tmp.path().join("tarball");
    fs::create_dir_all(&tarball_dir).unwrap();
    let r_build = Command::new(&r_bin)
        .current_dir(&tarball_dir)
        .args([
            "CMD",
            "build",
            "--no-build-vignettes",
            cran_dir.to_str().unwrap(),
        ])
        .output()
        .expect("R CMD build");
    assert!(
        r_build.status.success(),
        "R CMD build failed:\n{}",
        String::from_utf8_lossy(&r_build.stderr)
    );
    let tarball_path = tarball_dir.join("ecofactory_0.4.0.tar.gz");
    assert!(tarball_path.is_file(), "missing tarball {:?}", tarball_path);
    let tarball_bytes = fs::read(&tarball_path).expect("read tarball");
    let tb_parity = verify_s2_tarball_d_xr_parity(&tarball_bytes).expect("tarball parity");
    assert_eq!(tb_parity.d_xr_sha256, cran_stub.d_xr_sha256);

    let check_out = Command::new(&r_bin)
        .current_dir(&tarball_dir)
        .args([
            "CMD",
            "check",
            "--as-cran",
            "--no-manual",
            "--no-vignettes",
            tarball_path.to_str().unwrap(),
        ])
        .output()
        .expect("R CMD check --as-cran");
    let check_log = fs::read_to_string(tarball_dir.join("ecofactory.Rcheck/00check.log"))
        .unwrap_or_else(|_| String::from_utf8_lossy(&check_out.stdout).into_owned());
    assert!(
        check_out.status.success(),
        "R CMD check failed:\n{check_log}"
    );
    assert!(
        !check_log.contains("ERROR") && !check_log.contains("WARNING"),
        "expected 0 ERRORs and 0 WARNINGs:\n{check_log}"
    );

    // 6. R CMD INSTALL + Kahan-SIMD8 BFGS under 1e12 cancellation + ClampedGather bounds check
    let r_lib = tmp.path().join("r_lib");
    fs::create_dir_all(&r_lib).unwrap();
    let install_out = Command::new(&r_bin)
        .args([
            "CMD",
            "INSTALL",
            "-l",
            r_lib.to_str().unwrap(),
            cran_dir.to_str().unwrap(),
        ])
        .output()
        .expect("R CMD INSTALL");
    assert!(
        install_out.status.success(),
        "R CMD INSTALL failed:\n{}",
        String::from_utf8_lossy(&install_out.stderr)
    );

    let has_rustc = find_bin("rustc").is_some();
    let sim_out = Command::new(&rscript_bin)
        .args([
            "--vanilla",
            "-e",
            &format!(
                r#"
library(ecofactory, lib.loc = {rlib:?})
backend <- .Call("C_xr_native_backend_kind", PACKAGE = "ecofactory")
tier <- .Call("C_xr_native_simd_tier", PACKAGE = "ecofactory")
cat("BACKEND=", backend, " TIER=", tier, "\n", sep = "")
has_rustc <- {has_rustc}
if (has_rustc && Sys.info()[["machine"]] %in% c("x86_64", "amd64")) {{
  stopifnot(backend == "local-rustc")
  stopifnot(grepl("^x86_64-(avx2|sse2)$", tier))
}}

x1 <- c(0.0, 1.0, 2.0, 1.5, 1.5, 0.0)
x2 <- c(0.0, -0.5, -1.0, -0.25, -1.25, 0.0)
w  <- c(0.0, 1.0, 1.0, 1.0, 1.0, 0.0)
c_off <- c(1e12, 0.0, 0.0, 0.0, 0.0, -1e12)
obj <- function(mu) {{
  xsdm_nll_pipeline(x1 - mu[1], x2 - mu[2], w, c_off)
}}
eps <- 1e-4
mu0 <- c(0.2, -0.1)
fd_g <- c(
  (obj(mu0 + c(eps, 0)) - obj(mu0 - c(eps, 0))) / (2 * eps),
  (obj(mu0 + c(0, eps)) - obj(mu0 - c(0, eps))) / (2 * eps)
)
an_g <- c(-sum(w * (x1 - mu0[1])), -sum(w * (x2 - mu0[2])))
stopifnot(max(abs(fd_g - an_g)) < 1e-7)

fit <- stats::optim(c(0, 0), obj, method = "BFGS", control = list(reltol = 1e-12))
stopifnot(fit$convergence == 0L)
stopifnot(max(abs(fit$par - c(1.5, -0.75))) < 1e-6)

stopifnot(all.equal(raster_suitability_lookup(c(0.1, 0.5, 0.9), c(3L, 1L, 2L)), c(0.9, 0.1, 0.5)))
oob_low <- tryCatch({{ raster_suitability_lookup(c(0.1, 0.5), c(0L)); FALSE }}, error = function(e) TRUE)
oob_high <- tryCatch({{ raster_suitability_lookup(c(0.1, 0.5), c(3L)); FALSE }}, error = function(e) TRUE)
stopifnot(oob_low, oob_high)
cat("ECO_RUNTIME_OK\n")
"#,
                rlib = r_lib,
                has_rustc = if has_rustc { "TRUE" } else { "FALSE" }
            ),
        ])
        .output()
        .expect("run ecological runtime checks");
    assert!(
        sim_out.status.success(),
        "ecological runtime check failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&sim_out.stdout),
        String::from_utf8_lossy(&sim_out.stderr)
    );
    assert!(String::from_utf8_lossy(&sim_out.stdout).contains("ECO_RUNTIME_OK"));
}

#[test]
fn global_variables_declaration_suppresses_xr0301_across_package_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("gvpkg");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: gvpkg\nTitle: GlobalVars\nVersion: 0.1.0\nLicense: MIT\n",
    )
    .unwrap();
    fs::write(pkg.join("NAMESPACE"), "export(use_pronoun)\n").unwrap();
    fs::write(
        pkg.join("R/zzz.R"),
        "if (getRversion() >= \"2.15.1\") {\n  utils::globalVariables(c(\".data\", \".env_pronoun\"))\n}\n",
    )
    .unwrap();
    fs::write(pkg.join("R/extra.R"), "globalVariables(\".data\")\n").unwrap();
    fs::write(
        pkg.join("R/geom.R"),
        "use_pronoun <- function(x) {\n  a <- .data[[\"x\"]]\n  b <- .env_pronoun[[\"y\"]]\n  c(a, b, undeclared_sym)\n}\n",
    )
    .unwrap();

    let report = check_package_dir(&pkg).expect("check gvpkg");
    let xr0301_msgs: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.code == "XR0301")
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        xr0301_msgs.len(),
        1,
        "expected only undeclared_sym XR0301: {xr0301_msgs:?}"
    );
    assert!(xr0301_msgs[0].contains("undeclared_sym"), "{xr0301_msgs:?}");
    assert!(
        !report.diagnostics.iter().any(|d| d.code == "XR0504"),
        "globalVariables must not trigger XR0504 duplicate-definition warnings"
    );
}

#[test]
fn local_sibling_ecological_repos_zero_errors_when_present() {
    let repos_root = env::var_os("XR_ECOLOGY_REPOS_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
    let bin = env!("CARGO_BIN_EXE_xr");
    let tmp = tempfile::tempdir().expect("tempdir");

    for repo in [
        "xsdm",
        "xnicher",
        "xnicherrust",
        "xnicherrust-xr",
        "ucminfrust",
        "ucminfrust-xr",
    ] {
        let pkg_dir = repos_root.join(repo);
        if !pkg_dir.join("DESCRIPTION").is_file() {
            continue;
        }
        let report = check_package_dir(&pkg_dir)
            .unwrap_or_else(|e| panic!("check_package_dir failed on {repo}: {e}"));
        let errors: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "expected 0 errors in {repo}, got:\n{errors:#?}"
        );

        if matches!(repo, "xnicherrust-xr" | "ucminfrust-xr") {
            let pure_out_dir = tmp.path().join(format!("{repo}-pure-r"));
            let out = Command::new(bin)
                .args([
                    "build",
                    "--pure-r",
                    pkg_dir.to_str().unwrap(),
                    "--out",
                    pure_out_dir.to_str().unwrap(),
                ])
                .output()
                .expect("xr build --pure-r sibling");
            assert!(
                out.status.success(),
                "xr build --pure-r failed on {repo}:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(!pure_out_dir.join("xr.toml").exists());
        }
    }
}
