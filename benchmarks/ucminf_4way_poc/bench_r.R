#!/usr/bin/env Rscript
.libPaths(c(Sys.getenv("XR_BENCH_R_LIB", "/tmp/r-bench-lib"), .libPaths()))
suppressPackageStartupMessages({
  library(ucminfcpp)
  library(ucminfrust)
})
compiler::enableJIT(3)

args <- commandArgs(trailingOnly = TRUE)
out_csv <- if (length(args) >= 1L) args[1L] else "/tmp/bench_r_results.csv"

set.seed(42L)
# W1: Ecological Demographic Niche NLL (N=15,000 sites, P=6 covariates -> D=28 params)
n_sites_w1 <- 15000L
p_w1 <- 6L
X_raw <- matrix(rnorm(n_sites_w1 * p_w1), nrow = n_sites_w1, ncol = p_w1)
build_design <- function(X) {
  p <- ncol(X)
  cols <- list(rep(1.0, nrow(X)))
  for (j in seq_len(p)) cols[[length(cols) + 1L]] <- X[, j]
  for (j in seq_len(p)) cols[[length(cols) + 1L]] <- X[, j]^2
  for (j in seq_len(p - 1L)) {
    for (k in (j + 1L):p) {
      cols[[length(cols) + 1L]] <- X[, j] * X[, k]
    }
  }
  do.call(cbind, cols)
}
X_feat <- build_design(X_raw)
d_w1 <- ncol(X_feat)
beta_true <- seq(-0.3, 0.3, length.out = d_w1)
eta_true <- as.vector(X_feat %*% beta_true)
y_w1 <- rbinom(n_sites_w1, 1L, 1.0 / (1.0 + exp(-eta_true)))
l2_w1 <- 1e-3

w1_fn <- function(par) {
  eta <- as.vector(X_feat %*% par)
  sp <- ifelse(eta >= 0, eta + log1p(exp(-eta)), log1p(exp(eta)))
  mean(sp - y_w1 * eta) + 0.5 * l2_w1 * sum(par * par)
}
w1_gr <- function(par) {
  eta <- as.vector(X_feat %*% par)
  prob <- ifelse(eta >= 0, 1.0 / (1.0 + exp(-eta)), { ep <- exp(eta); ep / (1.0 + ep) })
  as.vector(crossprod(X_feat, prob - y_w1)) / n_sites_w1 + l2_w1 * par
}
par0_w1 <- rep(0.0, d_w1)
ctrl_w1 <- list(grtol = 1e-7, xtol = 1e-12, stepmax = 1.0, maxeval = 500L)

# W2: 40D Coupled Rosenbrock-Trig (M=2,000 spectral modes, gr=NULL forward FD -> intensive FFI)
d_w2 <- 40L
modes_w2 <- seq_len(2000L) * 0.001
w2_fn <- function(x) {
  t1 <- x[-1L] - x[-d_w2]^2
  t2 <- 1.0 - x[-d_w2]
  base <- sum(100.0 * t1 * t1 + t2 * t2)
  s1 <- sum(x * sin(seq_len(d_w2)))
  pen <- mean(cos(modes_w2 * s1)^2)
  base + 0.05 * pen
}
par0_w2 <- rep(-1.2, d_w2)
ctrl_w2 <- list(grtol = 1e-6, xtol = 1e-12, stepmax = 1.0, maxeval = 120L, grad = "forward")

# W3a: Native XPtr EcoDemo SDM (N=25,000, D=28, 25 multi-starts per replicate)
n_sites_w3 <- 25000L
X_w3 <- matrix(rnorm(n_sites_w3 * p_w1), nrow = n_sites_w3, ncol = p_w1)
y_w3 <- as.double(rbinom(n_sites_w3, 1L, 0.45))
xp_sdm_rust <- ucminfrust::make_ecodemo_sdm_xptr(X_w3, y_w3, l2 = 1e-3)
starts_w3a <- lapply(seq_len(25L), function(k) rep(0.02 * (k - 13L), d_w1))

# W3b: Native XPtr Rosenbrock 100D (50 solves per replicate)
xp_ros_rust <- ucminfrust::make_rosenbrock_nd_xptr(100L)
par0_w3b <- rep(-1.2, 100L)

rows <- list()
record <- function(stack, workload, rep_id, elapsed_s, res) {
  rows[[length(rows) + 1L]] <<- data.frame(
    stack = stack,
    workload = workload,
    rep = rep_id,
    elapsed_ms = elapsed_s * 1000.0,
    value = res$value,
    convergence = res$convergence,
    neval = res$info[["neval"]],
    maxgradient = res$info[["maxgradient"]],
    stringsAsFactors = FALSE
  )
}

# Warmup (5)
for (w in 1:5) {
  invisible(ucminfcpp::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1))
  invisible(ucminfrust::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1))
  invisible(ucminfcpp::ucminf(par0_w2, w2_fn, control = ctrl_w2))
  invisible(ucminfrust::ucminf(par0_w2, w2_fn, control = ctrl_w2))
  invisible(ucminfrust::ucminf_xptr(starts_w3a[[1L]], xp_sdm_rust, control = ctrl_w1))
  invisible(ucminfrust::ucminf_xptr(par0_w3b, xp_ros_rust, control = list(maxeval = 1000L)))
}

# Parity check before timing
p_cpp_w1 <- ucminfcpp::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1)
p_rst_w1 <- ucminfrust::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1)
stopifnot(p_cpp_w1$convergence == p_rst_w1$convergence,
          abs(p_cpp_w1$value - p_rst_w1$value) <= 1e-10 * (1 + abs(p_cpp_w1$value)),
          max(abs(p_cpp_w1$par - p_rst_w1$par)) < 1e-8)

p_cpp_w2 <- ucminfcpp::ucminf(par0_w2, w2_fn, control = ctrl_w2)
p_rst_w2 <- ucminfrust::ucminf(par0_w2, w2_fn, control = ctrl_w2)
stopifnot(p_cpp_w2$convergence == p_rst_w2$convergence,
          abs(p_cpp_w2$value - p_rst_w2$value) <= 1e-10 * (1 + abs(p_cpp_w2$value)))

n_reps <- 30L
for (r in seq_len(n_reps)) {
  if (r %% 2L == 1L) {
    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfcpp::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfcpp", "W1_ecodemo_analytic", r, t1 - t0, res)
    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfrust::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfrust", "W1_ecodemo_analytic", r, t1 - t0, res)

    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfcpp::ucminf(par0_w2, w2_fn, control = ctrl_w2); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfcpp", "W2_rosen_trig_fd40", r, t1 - t0, res)
    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfrust::ucminf(par0_w2, w2_fn, control = ctrl_w2); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfrust", "W2_rosen_trig_fd40", r, t1 - t0, res)
  } else {
    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfrust::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfrust", "W1_ecodemo_analytic", r, t1 - t0, res)
    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfcpp::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfcpp", "W1_ecodemo_analytic", r, t1 - t0, res)

    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfrust::ucminf(par0_w2, w2_fn, control = ctrl_w2); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfrust", "W2_rosen_trig_fd40", r, t1 - t0, res)
    gc(FALSE); t0 <- proc.time()[["elapsed"]]; res <- ucminfcpp::ucminf(par0_w2, w2_fn, control = ctrl_w2); t1 <- proc.time()[["elapsed"]]
    record("R+ucminfcpp", "W2_rosen_trig_fd40", r, t1 - t0, res)
  }

  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  for (s in starts_w3a) res_s <- ucminfrust::ucminf_xptr(s, xp_sdm_rust, control = ctrl_w1)
  t1 <- proc.time()[["elapsed"]]
  record("R+ucminfrust", "W3a_xptr_ecodemo_25x", r, t1 - t0, res_s)

  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  for (k in 1:50) res_b <- ucminfrust::ucminf_xptr(par0_w3b, xp_ros_rust, control = list(maxeval = 1000L))
  t1 <- proc.time()[["elapsed"]]
  record("R+ucminfrust", "W3b_xptr_rosen100_50x", r, t1 - t0, res_b)
}

df <- do.call(rbind, rows)
write.csv(df, out_csv, row.names = FALSE)
cat("Wrote R benchmark results to", out_csv, "\n")
