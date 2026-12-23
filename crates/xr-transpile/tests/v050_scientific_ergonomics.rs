//! v0.5.0 Scientific Ergonomics tests:
//! - Single-function @native domain & length contracts
//! - Interprocedural closure `.xr_unchk_*` invariant elision
//! - 2D Matrix<Numeric!finite> zero-copy indexing (`M[r, c]`, `nrow`, `ncol`)
//! - 2-pass sequential scalar reductions (`logsumexp`) & fused stack `(val, grad)` tuple returns

use std::fs;
use std::process::Command;

use xr_diagnostic::Severity;
use xr_mcp::check_source_with_timings;
use xr_transpile::{build_cran_target, transpile_xr_with_native};

#[test]
fn closure_elision_and_single_function_native_compile_and_enforce() {
    let src = r#"
# @native
# @requires !is.object(x), length(theta) == 3L, length(x) == length(y), length(x) == length(w), all(y >= 0.0), all(w > 0.0)
niche_nll <- function(theta: Numeric!finite, x: Numeric!finite, y: Numeric!finite, w: Numeric!finite): Numeric {
  mu <- theta[1L]
  sigma <- exp(theta[2L])
  kappa <- exp(theta[3L])
  if (!is.finite(sigma) || !is.finite(kappa)) {
    return(Inf)
  }
  acc <- 0.0
  for (i in seq_along(x)) {
    s <- if (x[i] >= mu) sigma else sigma * kappa
    eta <- -0.5 * ((x[i] - mu) / s)^2
    acc <- acc + w[i] * (exp(eta) - y[i] * eta)
  }
  acc
}

# @requires length(init) == 3L, length(x) == length(y), length(x) == length(w), all(y >= 0.0), all(w > 0.0)
eval_closure <- function(x: Numeric!finite, y: Numeric!finite, w: Numeric!finite, init: Numeric!finite): Numeric {
  fn <- function(th) niche_nll(th, x, y, w)
  fn(init)
}
"#;
    let (diags, _) = check_source_with_timings("nll_closure.xr", src, 1);
    assert!(
        !diags.iter().any(|d| d.severity == Severity::Error),
        "unexpected errors: {diags:?}"
    );
    let bundle = transpile_xr_with_native(src).expect("transpile closure");
    assert!(bundle.has_native);
    assert!(
        bundle.elided_calls_count >= 1,
        "expected closure `.xr_unchk_niche_nll` elision, got count={}\nr_source:\n{}",
        bundle.elided_calls_count,
        bundle.r_source
    );
    assert!(
        bundle.r_source.contains(".xr_unchk_niche_nll(th, x, y, w)"),
        "expected rewritten closure call:\n{}",
        bundle.r_source
    );
    assert!(
        bundle.c_shim_c.contains("XLENGTH(s_theta) != 3"),
        "expected hoisted length(theta) == 3 C guard"
    );
    assert!(
        bundle.rust_kernels_rs.contains("return -5;"),
        "expected domain elem guard -5 in checked Rust kernel"
    );

    let t03_t06_src = r#"
# @native
# @requires length(lut) >= 1L, all(idx >= 1L), all(idx <= length(lut))
lut_gather <- function(lut: Numeric!finite, idx: Integer!na): Numeric {
  out <- numeric(length(idx))
  for (i in seq_along(idx)) {
    out[i] <- lut[idx[i]]
  }
  out
}

# @native
# @requires length(tbase) == 1L, length(tupper) == 1L, tbase < tupper
gdd_span <- function(x: Numeric!finite, tbase: Numeric!finite, tupper: Numeric!finite): Numeric {
  tb <- tbase[1L]
  tu <- tupper[1L]
  out <- numeric(length(x))
  for (i in seq_along(x)) {
    out[i] <- if (x[i] < tu) x[i] - tb else tu - tb
  }
  out
}
"#;
    let t03_t06_bundle = transpile_xr_with_native(t03_t06_src).expect("transpile t03/t06");
    assert!(
        t03_t06_bundle
            .rust_kernels_rs
            .contains("(__v as f64) >= 1.0_f64"),
        "expected f64 cast for IntVec domain prescan"
    );
    assert!(
        t03_t06_bundle
            .c_shim_c
            .contains("xr_as_scalar_real(s_tbase) < xr_as_scalar_real(s_tupper)"),
        "expected ScalarVarCmp C guard for LenEqConst(1) params"
    );
}

#[test]
fn matrix_2d_logsumexp_2pass_and_fused_val_grad_tuple_run_in_r() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("sciv050");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: sciv050\nType: Package\nTitle: v050\nVersion: 0.5.0\nAuthor: Angel Luis Robles Fernandez\nMaintainer: Angel Luis Robles Fernandez <angel@example.org>\nDescription: v050 test\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .unwrap();
    fs::write(
        pkg.join("NAMESPACE"),
        "export(mat_quad_val_grad, logsumexp_2pass)\n",
    )
    .unwrap();
    fs::write(
        pkg.join("R/kernels.xr"),
        r#"
# @native
# @requires length(theta) == 2L, length(y) == nrow(Q)
mat_quad_val_grad <- function(Q: Matrix<Numeric!finite>, y: Numeric!finite, theta: Numeric!finite): Numeric {
  b0 <- theta[1L]
  b1 <- theta[2L]
  nll <- 0.0
  g0 <- 0.0
  g1 <- 0.0
  nr <- nrow(Q)
  nc <- ncol(Q)
  for (i in 1L:nr) {
    s_i <- 0.0
    for (j in 1L:nc) {
      s_i <- s_i + Q[i, j]
    }
    eta <- b0 + b1 * (s_i / nc)
    diff <- eta - y[i]
    nll <- nll + 0.5 * diff * diff
    g0 <- g0 + diff
    g1 <- g1 + diff * (s_i / nc)
  }
  c(nll, g0, g1)
}

# @native
# @requires length(x) >= 1L
logsumexp_2pass <- function(x: Numeric!finite): Numeric {
  m <- x[1L]
  for (i in seq_along(x)) {
    if (x[i] > m) {
      m <- x[i]
    }
  }
  s <- 0.0
  for (i in seq_along(x)) {
    s <- s + exp(x[i] - m)
  }
  m + log(s)
}
"#,
    )
    .unwrap();

    let (diags, _) = check_source_with_timings(
        "kernels.xr",
        &fs::read_to_string(pkg.join("R/kernels.xr")).unwrap(),
        1,
    );
    assert!(
        !diags.iter().any(|d| d.severity == Severity::Error),
        "unexpected errors: {diags:?}"
    );

    let cran = tmp.path().join("sciv050_cran");
    build_cran_target(&pkg, Some(&cran)).expect("cran build");
    let rlib = tmp.path().join("rlib");
    fs::create_dir_all(&rlib).unwrap();
    let inst = Command::new("R")
        .args([
            "CMD",
            "INSTALL",
            "--no-multiarch",
            "-l",
            rlib.to_str().unwrap(),
            cran.to_str().unwrap(),
        ])
        .output()
        .expect("R CMD INSTALL");
    assert!(
        inst.status.success(),
        "R CMD INSTALL failed:\n{}\n{}",
        String::from_utf8_lossy(&inst.stdout),
        String::from_utf8_lossy(&inst.stderr)
    );

    let rlib_r = rlib.to_string_lossy().replace('\\', "/");
    let verify_script = tmp.path().join("verify_v050.R");
    fs::write(
        &verify_script,
        format!(
            r#"
.libPaths(c("{rlib_r}", .libPaths()))
library(sciv050)
cat("STEP1_LIB\n"); flush.console()
stopifnot(.Call("C_xr_native_backend_kind", PACKAGE = "sciv050") != "c99-fallback")
cat("STEP2_BACKEND\n"); flush.console()
Q <- matrix(c(1.0, 2.0, 3.0, 4.0, 5.0, 6.0), nrow = 3L, ncol = 2L)
y <- c(1.0, 2.0, 3.0)
th <- c(0.5, 1.0)
vg <- mat_quad_val_grad(Q, y, th)
cat("STEP3_MAT\n"); flush.console()
rmean <- rowMeans(Q)
d <- th[1L] + th[2L] * rmean - y
exp_vg <- c(0.5 * sum(d * d), sum(d), sum(d * rmean))
stopifnot(length(vg) == 3L, is.null(names(vg)), max(abs(vg - exp_vg)) < 1e-12)
Q_na <- Q; Q_na[2L, 1L] <- NA_real_
err_na <- tryCatch({{ mat_quad_val_grad(Q_na, y, th); "" }}, error = function(e) conditionMessage(e))
stopifnot(nzchar(err_na))
err_len_y <- tryCatch({{ mat_quad_val_grad(Q, c(1.0, 2.0), th); "" }}, error = function(e) conditionMessage(e))
stopifnot(nzchar(err_len_y))
err_len_th <- tryCatch({{ mat_quad_val_grad(Q, y, c(0.5)); "" }}, error = function(e) conditionMessage(e))
stopifnot(nzchar(err_len_th))
cat("STEP4_ERR\n"); flush.console()
lse <- logsumexp_2pass(c(-1000.0, -999.0, -1001.0))
stopifnot(abs(lse - (-999.0 + log(exp(-1.0) + 1.0 + exp(-2.0)))) < 1e-12)
cat("V050_SCI_OK\n")
"#,
        ),
    )
    .unwrap();

    let verify = Command::new("Rscript")
        .arg("--vanilla")
        .arg(&verify_script)
        .output()
        .expect("run Rscript verify");
    assert!(
        verify.status.success(),
        "R verification failed (status={:?}):\nstdout={}\nstderr={}",
        verify.status,
        String::from_utf8_lossy(&verify.stdout),
        String::from_utf8_lossy(&verify.stderr)
    );
    assert!(String::from_utf8_lossy(&verify.stdout).contains("V050_SCI_OK"));
}
