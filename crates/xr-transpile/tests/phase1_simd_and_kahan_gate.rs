//! Phase 1 (`Gate G-C1`) runtime & SIMD codegen tests:
//! - Certified `0..n` `usize` loops (`get_unchecked`, zero `saturating_sub`, zero `return -2`)
//! - `D1-C` Kahan-SIMD8 non-FMA `TwoSum` cancellation immunity vs `fast` / naive sum
//! - 1-pass `FusedSimdEpilogue` non-finite trap + `ClampedGather` zero-copy `INTSXP` + hoisted guards.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use xr_transpile::transpile_xr_with_native;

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
fn phase1_zero_overhead_simd_kahan_and_clamped_gather_gate() {
    let src = r#"
# @native
kahan_sum <- function(x: Numeric!finite) : Numeric {
  s <- 0.0
  for (i in seq_along(x)) {
    s <- s + x[i]
  }
  s
}

# @native(fp = "fast")
fast_sum <- function(x: Numeric!finite) : Numeric {
  s <- 0.0
  for (i in seq_along(x)) {
    s <- s + x[i]
  }
  s
}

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
"#;
    let bundle = transpile_xr_with_native(src).expect("transpile phase1");
    assert!(bundle.has_native);
    assert!(
        bundle.rust_kernels_rs.contains("get_unchecked"),
        "{}",
        bundle.rust_kernels_rs
    );
    assert!(
        !bundle.rust_kernels_rs.contains("saturating_sub(1)"),
        "certified 0..n kernel must not emit saturating_sub(1):\n{}",
        bundle.rust_kernels_rs
    );
    assert!(
        !bundle.rust_kernels_rs.contains("return -2"),
        "certified kernel must not emit inner-loop return -2:\n{}",
        bundle.rust_kernels_rs
    );
    assert!(
        bundle.rust_kernels_rs.contains("xr_twosum_add"),
        "{}",
        bundle.rust_kernels_rs
    );
    assert!(
        bundle.c_shim_c.contains("INTEGER_RO(s_idx)"),
        "{}",
        bundle.c_shim_c
    );

    let (Some(r_bin), Some(rscript_bin)) = (find_r_bin(), find_rscript_bin()) else {
        return;
    };
    let tmp = tempfile::tempdir().expect("tempdir");
    // Enable target-cpu=native on local test build to prove TwoSum survives +fma!
    let mv = bundle.makevars.replace(
        "-C opt-level=3 -C panic=abort",
        "-C opt-level=3 -C target-cpu=native -C panic=abort",
    );
    let mv_win = bundle.makevars_win.replace(
        "-C opt-level=3 -C panic=abort",
        "-C opt-level=3 -C target-cpu=native -C panic=abort",
    );
    fs::write(
        tmp.path().join("xr_native_kernels.rs"),
        &bundle.rust_kernels_rs,
    )
    .unwrap();
    fs::write(tmp.path().join("xr_native_shim.c"), &bundle.c_shim_c).unwrap();
    fs::write(
        tmp.path().join("xr_native_c_fallback.c"),
        &bundle.c_fallback_c,
    )
    .unwrap();
    fs::write(tmp.path().join("Makevars"), mv).unwrap();
    fs::write(tmp.path().join("Makevars.win"), mv_win).unwrap();

    let dll_name = if cfg!(windows) {
        "xr_native.dll"
    } else {
        "xr_native.so"
    };
    let shlib = Command::new(&r_bin)
        .current_dir(tmp.path())
        .args(["CMD", "SHLIB", "-o", dll_name, "xr_native_shim.c"])
        .output()
        .expect("SHLIB");
    assert!(
        shlib.status.success(),
        "SHLIB failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&shlib.stdout),
        String::from_utf8_lossy(&shlib.stderr)
    );

    let r_test = format!(
        r#"dyn.load("{dll}")
{r_src}

# 1. D1-C Kahan-SIMD8 survives catastrophic cancellation even under +fma
xc <- c(1e12, rep(1e-4, 10000L), -1e12)
ks <- kahan_sum(xc)
fs <- fast_sum(xc)
stopifnot(abs(ks - 1.0) < 1e-12)
stopifnot(abs(fs - 1.0) > 1e-5)
xc_lane <- c(1e12, rep(1e-4, 9998L), -1e12)
stopifnot(abs(kahan_sum(xc_lane) - 0.9998) < 1e-12)

# 2. Scalar reduction on matrix returns bare scalar (drops dim)
m <- matrix(as.double(1:6), 2, 3)
stopifnot(identical(kahan_sum(m), 21.0), is.null(dim(kahan_sum(m))))

# 3. 1-pass FusedSimdEpilogue catches NA/Inf cleanly
err_na <- tryCatch(kahan_sum(c(1.0, NA_real_, 3.0)), error = function(e) conditionMessage(e))
err_inf <- tryCatch(kahan_sum(c(1.0, Inf, 3.0)), error = function(e) conditionMessage(e))
stopifnot(grepl("Contract violation", err_na), grepl("Contract violation", err_inf))

# 4. Zero-copy INTSXP ClampedGather + hoisted guards (including small lookup table)
tbl <- seq(0.5, 256.0, by = 0.5)
idx <- 1:512L
xv <- rep(2.0, 512L)
stopifnot(all.equal(gather_axpy(tbl, idx, xv, 0.25), tbl[idx] + 0.25 * xv, tolerance = 1e-12))

small_tbl <- c(1.5, 2.5, 3.5, 4.5)
idx_mod <- ((0:511L) %% 4L) + 1L
stopifnot(all.equal(gather_axpy(small_tbl, idx_mod, xv, 0.25), small_tbl[idx_mod] + 0.25 * xv, tolerance = 1e-12))
err_tbl_na <- tryCatch(gather_axpy(c(1.5, NA_real_, 3.5, 4.5), idx_mod, xv, 0.25), error = function(e) conditionMessage(e))
stopifnot(grepl("Contract violation", err_tbl_na))

err_oob0 <- tryCatch(gather_axpy(tbl, c(1L, 0L), c(1.0, 2.0), 0.25), error = function(e) conditionMessage(e))
err_oobhi <- tryCatch(gather_axpy(tbl, c(1L, 999L), c(1.0, 2.0), 0.25), error = function(e) conditionMessage(e))
err_oobna <- tryCatch(gather_axpy(tbl, c(1L, NA_integer_), c(1.0, 2.0), 0.25), error = function(e) conditionMessage(e))
err_len <- tryCatch(gather_axpy(tbl, 1:3L, c(1.0, 2.0), 0.25), error = function(e) conditionMessage(e))
err_alpha <- tryCatch(gather_axpy(tbl, 1:2L, c(1.0, 2.0), -1.0), error = function(e) conditionMessage(e))
stopifnot(
  grepl("Contract violation", err_oob0),
  grepl("Contract violation", err_oobhi),
  grepl("Contract violation", err_oobna),
  grepl("Contract violation", err_len),
  grepl("Contract violation", err_alpha)
)
cat("PHASE1_GATE_GC1_PASS\n")
"#,
        dll = dll_name,
        r_src = bundle.r_source
    );
    fs::write(tmp.path().join("gate_c1.R"), r_test).unwrap();

    let out = Command::new(&rscript_bin)
        .current_dir(tmp.path())
        .args(["--vanilla", "gate_c1.R"])
        .output()
        .expect("run gate_c1.R");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stdout.contains("PHASE1_GATE_GC1_PASS"),
        "gate_c1.R failed:\nstdout={stdout}\nstderr={stderr}"
    );
}
