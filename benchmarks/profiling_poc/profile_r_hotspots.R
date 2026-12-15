#!/usr/bin/env Rscript
suppressPackageStartupMessages({
  library(jsonlite)
})

args <- commandArgs(trailingOnly = TRUE)
out_json <- if (length(args) >= 1L) args[1L] else "/tmp/xr_r_hotspots.json"
r_bench_lib <- if (length(args) >= 2L) args[2L] else "/tmp/r-bench-lib"
xr_r_lib <- if (length(args) >= 3L) args[3L] else "/tmp/xr-4way-consumer/.xr/r-lib"

.libPaths(c(r_bench_lib, xr_r_lib, .libPaths()))
suppressPackageStartupMessages({
  library(ucminfcpp)
  library(ucminfrust)
  library(ucminfcpp.xr)
  library(ucminfrust.xr)
})
compiler::enableJIT(3)

set.seed(42L)
n_sites <- 15000L
p <- 6L
X_raw <- matrix(rnorm(n_sites * p), nrow = n_sites, ncol = p)
build_design <- function(X) {
  nc <- ncol(X)
  cols <- list(rep(1.0, nrow(X)))
  for (j in seq_len(nc)) cols[[length(cols) + 1L]] <- X[, j]
  for (j in seq_len(nc)) cols[[length(cols) + 1L]] <- X[, j]^2
  for (j in seq_len(nc - 1L)) {
    for (k in (j + 1L):nc) {
      cols[[length(cols) + 1L]] <- X[, j] * X[, k]
    }
  }
  do.call(cbind, cols)
}
X_feat <- build_design(X_raw)
d_w1 <- ncol(X_feat)
beta_true <- seq(-0.3, 0.3, length.out = d_w1)
eta_true <- as.vector(X_feat %*% beta_true)
y_w1 <- rbinom(n_sites, 1L, 1.0 / (1.0 + exp(-eta_true)))
l2_w1 <- 1e-3
par0_w1 <- rep(0.0, d_w1)
ctrl_w1 <- list(grtol = 1e-7, xtol = 1e-12, stepmax = 1.0, maxeval = 500L)

# Baseline W1 functions (with ifelse triple-allocation)
w1_fn <- function(par) {
  eta <- as.vector(X_feat %*% par)
  sp <- ifelse(eta >= 0, eta + log1p(exp(-eta)), log1p(exp(eta)))
  mean(sp - y_w1 * eta) + 0.5 * l2_w1 * sum(par * par)
}
w1_gr <- function(par) {
  eta <- as.vector(X_feat %*% par)
  prob <- ifelse(eta >= 0, 1.0 / (1.0 + exp(-eta)), { ep <- exp(eta); ep / (1.0 + ep) })
  as.vector(crossprod(X_feat, prob - y_w1)) / n_sites + l2_w1 * par
}

# Allocation-reduced branchless W1 functions (exact math without ifelse)
w1_fn_branchless <- function(par) {
  eta <- as.vector(X_feat %*% par)
  sp <- pmax.int(eta, 0.0) + log1p(exp(-abs(eta)))
  mean(sp - y_w1 * eta) + 0.5 * l2_w1 * sum(par * par)
}
w1_gr_branchless <- function(par) {
  eta <- as.vector(X_feat %*% par)
  prob <- plogis(eta)
  as.vector(crossprod(X_feat, prob - y_w1)) / n_sites + l2_w1 * par
}

# Verify numerical equivalence
r_base <- ucminfrust::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1)
r_fast <- ucminfrust::ucminf(par0_w1, w1_fn_branchless, w1_gr_branchless, control = ctrl_w1)
stopifnot(
  r_base$convergence == r_fast$convergence,
  abs(r_base$value - r_fast$value) <= 1e-12
)

# Micro-profile W1 sub-operations over 1,750 calls (50 solves * 35 evals)
n_calls <- 1750L
par_test <- r_base$par
eta_test <- as.vector(X_feat %*% par_test)
prob_test <- plogis(eta_test)

time_loop <- function(expr_fn, n_iter) {
  gc(FALSE)
  t0 <- proc.time()[["elapsed"]]
  for (i in seq_len(n_iter)) expr_fn()
  t1 <- proc.time()[["elapsed"]]
  (t1 - t0) * 1000.0
}

# Warmup
for (i in 1:50) {
  invisible(w1_fn(par_test))
  invisible(w1_gr(par_test))
  invisible(w1_fn_branchless(par_test))
  invisible(w1_gr_branchless(par_test))
}

ms_dgemv_1750 <- time_loop(function() as.vector(X_feat %*% par_test), n_calls)
ms_ifelse_fn_1750 <- time_loop(function() {
  sp <- ifelse(eta_test >= 0, eta_test + log1p(exp(-eta_test)), log1p(exp(eta_test)))
  mean(sp - y_w1 * eta_test)
}, n_calls)
ms_ifelse_gr_1750 <- time_loop(function() {
  ifelse(eta_test >= 0, 1.0 / (1.0 + exp(-eta_test)), { ep <- exp(eta_test); ep / (1.0 + ep) })
}, n_calls)
ms_branchless_fn_1750 <- time_loop(function() {
  sp <- pmax.int(eta_test, 0.0) + log1p(exp(-abs(eta_test)))
  mean(sp - y_w1 * eta_test)
}, n_calls)
ms_branchless_gr_1750 <- time_loop(function() {
  plogis(eta_test)
}, n_calls)
ms_crossprod_1750 <- time_loop(function() {
  as.vector(crossprod(X_feat, prob_test - y_w1)) / n_sites
}, n_calls)

# Full W1 solve comparison (25 reps)
w1_base_ms <- numeric(25L)
w1_fast_ms <- numeric(25L)
for (r in seq_len(25L)) {
  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  invisible(ucminfrust::ucminf(par0_w1, w1_fn, w1_gr, control = ctrl_w1))
  w1_base_ms[r] <- (proc.time()[["elapsed"]] - t0) * 1000.0

  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  invisible(ucminfrust::ucminf(par0_w1, w1_fn_branchless, w1_gr_branchless, control = ctrl_w1))
  w1_fast_ms[r] <- (proc.time()[["elapsed"]] - t0) * 1000.0
}

# W2b: Pure FFI callback crossing microbenchmark (D=40, cheap sum(x*x), central FD)
d_w2b <- 40L
par0_w2b <- rep(1.5, d_w2b)
ctrl_w2b <- list(grtol = 1e-8, xtol = 1e-12, maxeval = 200L, grad = "central")

call_count <- 0L
w2b_counted_fn <- function(x) {
  call_count <<- call_count + 1L
  sum(x * x)
}
w2b_fn <- function(x) sum(x * x)

call_count <- 0L
res_cnt_cpp <- ucminfcpp::ucminf(par0_w2b, w2b_counted_fn, control = ctrl_w2b)
crossings_cpp <- call_count
call_count <- 0L
res_cnt_rst <- ucminfrust::ucminf(par0_w2b, w2b_counted_fn, control = ctrl_w2b)
crossings_rst <- call_count

# Warmup
for (w in 1:5) {
  invisible(ucminfcpp::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  invisible(ucminfrust::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  invisible(ucminfcpp.xr::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  invisible(ucminfrust.xr::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
}

n_w2b <- 15L
w2b_batch <- 100L
w2b_times <- list(
  "R+ucminfcpp" = numeric(n_w2b),
  "R+ucminfrust" = numeric(n_w2b),
  "xr+ucminfcpp-xr" = numeric(n_w2b),
  "xr+ucminfrust-xr" = numeric(n_w2b)
)
for (r in seq_len(n_w2b)) {
  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  for (b in seq_len(w2b_batch)) invisible(ucminfcpp::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  w2b_times[["R+ucminfcpp"]][r] <- (proc.time()[["elapsed"]] - t0) * 1000.0

  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  for (b in seq_len(w2b_batch)) invisible(ucminfrust::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  w2b_times[["R+ucminfrust"]][r] <- (proc.time()[["elapsed"]] - t0) * 1000.0

  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  for (b in seq_len(w2b_batch)) invisible(ucminfcpp.xr::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  w2b_times[["xr+ucminfcpp-xr"]][r] <- (proc.time()[["elapsed"]] - t0) * 1000.0

  gc(FALSE); t0 <- proc.time()[["elapsed"]]
  for (b in seq_len(w2b_batch)) invisible(ucminfrust.xr::ucminf(par0_w2b, w2b_fn, control = ctrl_w2b))
  w2b_times[["xr+ucminfrust-xr"]][r] <- (proc.time()[["elapsed"]] - t0) * 1000.0
}

w2b_summary <- lapply(names(w2b_times), function(nm) {
  vals <- w2b_times[[nm]]
  med_ms <- median(vals) / w2b_batch
  cross <- if (grepl("rust", nm)) crossings_rst else crossings_cpp
  list(
    stack = nm,
    median_ms_per_solve = round(med_ms, 4),
    iqr_ms_batch = round(IQR(vals), 3),
    crossings = cross,
    us_per_crossing = round((med_ms * 1000.0) / cross, 3)
  )
})

out <- list(
  w1_hotspots_50_solves = list(
    n_calls = n_calls,
    dgemv_ms = ms_dgemv_1750,
    ifelse_fn_ms = ms_ifelse_fn_1750,
    ifelse_gr_ms = ms_ifelse_gr_1750,
    branchless_fn_ms = ms_branchless_fn_1750,
    branchless_gr_ms = ms_branchless_gr_1750,
    crossprod_ms = ms_crossprod_1750,
    w1_solve_baseline_median_ms = median(w1_base_ms),
    w1_solve_branchless_median_ms = median(w1_fast_ms),
    branchless_speedup_x = median(w1_base_ms) / median(w1_fast_ms)
  ),
  w2b_pure_ffi = list(
    d = d_w2b,
    crossings_cpp = crossings_cpp,
    crossings_rust = crossings_rst,
    f_star_cpp = res_cnt_cpp$value,
    f_star_rust = res_cnt_rst$value,
    stacks = w2b_summary
  )
)

writeLines(toJSON(out, auto_unbox = TRUE, pretty = TRUE), out_json)
cat("Wrote", out_json, "\n")
