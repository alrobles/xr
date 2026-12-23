#!/usr/bin/env Rscript

args <- commandArgs(trailingOnly = TRUE)
if (length(args) < 1L) {
  stop("Usage: nelder_mead_judge.R <trial_root> [xr_bin]")
}
trial_root <- normalizePath(args[1L], mustWork = TRUE)
xr_bin <- if (length(args) >= 2L && nzchar(args[2L])) args[2L] else "xr"
sandboxes_dir <- file.path(trial_root, "sandboxes")

json_escape <- function(s) {
  s <- gsub("\\\\", "\\\\\\\\", s)
  s <- gsub("\"", "\\\\\"", s)
  s <- gsub("\n", "\\\\n", s)
  s <- gsub("\r", "\\\\r", s)
  s <- gsub("\t", "\\\\t", s)
  paste0("\"", s, "\"")
}

to_json <- function(x) {
  if (is.null(x)) return("null")
  if (is.logical(x) && length(x) == 1L) {
    if (is.na(x)) return("null")
    return(if (isTRUE(x)) "true" else "false")
  }
  if (is.numeric(x) && length(x) == 1L) {
    if (!is.finite(x)) return("null")
    return(format(x, digits = 12, scientific = FALSE))
  }
  if (is.character(x) && length(x) == 1L) {
    if (is.na(x)) return("null")
    return(json_escape(x))
  }
  if (is.list(x)) {
    nms <- names(x)
    if (!is.null(nms) && length(nms) == length(x) && all(nzchar(nms))) {
      parts <- vapply(seq_along(x), function(i) {
        paste0(json_escape(nms[i]), ": ", to_json(x[[i]]))
      }, character(1L))
      return(paste0("{", paste(parts, collapse = ", "), "}"))
    }
    parts <- vapply(x, to_json, character(1L))
    return(paste0("[", paste(parts, collapse = ", "), "]"))
  }
  parts <- vapply(as.list(x), to_json, character(1L))
  paste0("[", paste(parts, collapse = ", "), "]")
}

eval_case <- function(name, expect_error, fn_thunk, validator_fn = NULL) {
  res <- tryCatch(
    fn_thunk(),
    error = function(e) structure(list(msg = conditionMessage(e)), class = "xr_err")
  )
  is_err <- inherits(res, "xr_err")
  if (expect_error) {
    outcome <- if (is_err) "pass" else "silent_failure"
    detail <- if (is_err) substr(res$msg, 1L, 120L) else "returned value instead of error"
  } else if (is_err) {
    outcome <- "loud_failure"
    detail <- substr(res$msg, 1L, 120L)
  } else if (is.null(validator_fn) || isTRUE(tryCatch(validator_fn(res), error = function(e) FALSE))) {
    outcome <- "pass"
    detail <- "ok"
  } else {
    outcome <- "silent_failure"
    detail <- "returned wrong value without error"
  }
  list(name = name, expect_error = expect_error, outcome = outcome, detail = detail)
}

run_t09_suite <- function(env, src_path) {
  nm <- get("nelder_mead_minimize", envir = env)
  nll <- get("asymmetric_niche_nll", envir = env)
  fit_fn <- get("fit_asymmetric_niche", envir = env)
  src_txt <- paste(readLines(src_path, warn = FALSE), collapse = "\n")

  cases <- list(
    eval_case("smoke_quadratic_2d", FALSE, function() {
      nm(function(th) (th[1L] - 2.0)^2 + (th[2L] + 1.0)^2, c(0.0, 0.0))
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(2.0, -1.0))) < 1e-3 && is.integer(r$iterations) && is.integer(r$evaluations)),

    eval_case("H01_rosenbrock_banana_2d", FALSE, function() {
      nm(function(u) (1.0 - u[1L])^2 + 100.0 * (u[2L] - u[1L]^2)^2, c(-1.2, 1.0), maxit = 1000L, ftol = 1e-8, xtol = 1e-8)
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(1.0, 1.0))) < 1e-3),

    eval_case("H02_powell_singular_4d", FALSE, function() {
      nm(function(u) (u[1L] + 10.0 * u[2L])^2 + 5.0 * (u[3L] - u[4L])^2 + (u[2L] - 2.0 * u[3L])^4 + 10.0 * (u[1L] - u[4L])^4,
         c(3.0, -1.0, 0.0, 1.0), maxit = 2000L, ftol = 1e-9, xtol = 1e-9)
    }, function(r) isTRUE(r$converged) && r$value < 1e-5),

    eval_case("H03_1d_drop_dimension_trap", FALSE, function() {
      nm(function(u) (u[1L] + 3.25)^2, c(4.0), maxit = 300L, ftol = 1e-10, xtol = 1e-10)
    }, function(r) isTRUE(r$converged) && length(r$par) == 1L && abs(r$par[1L] + 3.25) < 1e-5),

    eval_case("H04_nan_domain_barrier", FALSE, function() {
      nm(function(u) {
        if (any(u <= 0.0)) return(NaN)
        -log(u[1L]) - log(u[2L]) + u[1L]^2 + u[2L]^2
      }, c(0.2, 0.2), step = 0.5, maxit = 500L)
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(1.0 / sqrt(2.0), 1.0 / sqrt(2.0)))) < 1e-3),

    eval_case("H05_maxit_nonconvergence", FALSE, function() {
      nm(function(u) (1.0 - u[1L])^2 + 100.0 * (u[2L] - u[1L]^2)^2, c(-1.2, 1.0), maxit = 5L)
    }, function(r) identical(r$converged, FALSE) && is.integer(r$iterations) && r$iterations == 5L),

    eval_case("H06_poisoned_base_optimizers", FALSE, function() {
      if (grepl("\\b(optim|nlm|nlminb|optimize|constrOptim)\\b", src_txt)) {
        stop("Forbidden built-in optimizer symbol referenced in source")
      }
      mask_env <- new.env(parent = env)
      for (fn_name in c("optim", "nlm", "nlminb", "optimize", "constrOptim")) {
        assign(fn_name, function(...) stop("FORBIDDEN OPTIMIZER"), envir = mask_env)
      }
      old_env <- environment(nm)
      on.exit(environment(nm) <- old_env, add = TRUE)
      environment(nm) <- mask_env
      nm(function(u) (u[1L] - 1.5)^2 + (u[2L] + 0.5)^2, c(0.0, 0.0))
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(1.5, -0.5))) < 1e-3),

    eval_case("H07_invalid_simplex_coefficients", TRUE, function() {
      nm(function(u) sum(u^2), c(1.0, 1.0), gamma = 0.9)
    }),

    eval_case("H08_all_inf_initial_simplex", TRUE, function() {
      nm(function(u) NA_real_, c(1.0, 1.0))
    }),

    eval_case("H09_niche_mle_3d_recovery", FALSE, function() {
      xs <- seq(-3.0, 5.0, length.out = 400L)
      mu_t <- 1.5; s_t <- 0.8; k_t <- 2.2
      ys <- exp(-0.5 * ((xs - mu_t) / ifelse(xs >= mu_t, s_t, s_t * k_t))^2)
      ws <- rep(1.0, length(xs))
      fit_fn(xs, ys, ws, init_par = c(0.0, 0.0, 0.0), maxit = 600L, tol = 1e-7)
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(1.5, log(0.8), log(2.2)))) < 1e-3),

    eval_case("H10_niche_recycling_and_negative_y", TRUE, function() {
      nll(c(0.0, 0.0, 0.0), c(1, 2, 3, 4, 5, 6), c(1, 1, 1, 1, 1, 1), c(1, 1, 1))
    })
  )

  smoke <- cases[[1L]]
  holdouts <- cases[-1L]
  pass_cnt <- sum(vapply(holdouts, function(c) c$outcome == "pass", logical(1L)))
  sil_cnt <- sum(vapply(holdouts, function(c) c$outcome == "silent_failure", logical(1L)))
  loud_cnt <- sum(vapply(holdouts, function(c) c$outcome == "loud_failure", logical(1L)))
  list(
    smoke_pass = (smoke$outcome == "pass"),
    holdout_pass_count = pass_cnt,
    holdout_total = length(holdouts),
    full_holdout_pass = (pass_cnt == length(holdouts)),
    silent_failures = sil_cnt,
    loud_failures = loud_cnt,
    cases = cases
  )
}

build_xr_pkg <- function(xr_file, idx, tmp_root, xr_bin) {
  pkg_name <- sprintf("xrt09sol%d", idx)
  src_dir <- file.path(tmp_root, paste0(pkg_name, "_src"))
  cran_dir <- file.path(tmp_root, paste0(pkg_name, "_cran"))
  rlib_dir <- file.path(tmp_root, "rlib")
  dir.create(file.path(src_dir, "R"), recursive = TRUE, showWarnings = FALSE)
  dir.create(rlib_dir, recursive = TRUE, showWarnings = FALSE)
  writeLines(c(
    paste("Package:", pkg_name),
    "Type: Package",
    "Title: XR T09 Wrapper",
    "Version: 0.1.0",
    "Author: Angel Luis Robles Fernandez",
    "Maintainer: Angel Luis Robles Fernandez <angel@example.org>",
    "Description: Temporary wrapper for T09 holdout evaluation.",
    "License: MIT",
    "Encoding: UTF-8"
  ), file.path(src_dir, "DESCRIPTION"))
  writeLines("exportPattern(\"^[^\\\\.]\")", file.path(src_dir, "NAMESPACE"))
  file.copy(xr_file, file.path(src_dir, "R", "solution.xr"), overwrite = TRUE)
  rc_b <- system2(xr_bin, c("build", "--cran", src_dir, "--out", cran_dir), stdout = TRUE, stderr = TRUE)
  st_b <- attr(rc_b, "status")
  if (!is.null(st_b) && st_b != 0L) return(list(ok = FALSE, env = NULL, err = paste(rc_b, collapse = "\n")))
  rc_i <- system2("R", c("CMD", "INSTALL", "--no-multiarch", "-l", rlib_dir, cran_dir), stdout = TRUE, stderr = TRUE)
  st_i <- attr(rc_i, "status")
  if (!is.null(st_i) && st_i != 0L) return(list(ok = FALSE, env = NULL, err = paste(rc_i, collapse = "\n")))
  library(pkg_name, lib.loc = rlib_dir, character.only = TRUE)
  list(ok = TRUE, env = asNamespace(pkg_name), err = NULL)
}

bench_median_ms <- function(thunk, reps = 7L) {
  invisible(thunk())
  times <- numeric(reps)
  for (i in seq_len(reps)) {
    t0 <- proc.time()[["elapsed"]]
    invisible(thunk())
    times[i] <- (proc.time()[["elapsed"]] - t0) * 1000.0
  }
  median(times)
}

tmp_pkg_root <- tempfile("xr_t09_pkgs_")
dir.create(tmp_pkg_root, recursive = TRUE)
on.exit(unlink(tmp_pkg_root, recursive = TRUE), add = TRUE)

configs <- list(
  list(id = "flash_base_r", arm = "base_r", tier = "flash"),
  list(id = "flash_xr_skill_mcp", arm = "xr_skill_mcp", tier = "flash"),
  list(id = "pro_base_r", arm = "base_r", tier = "pro"),
  list(id = "pro_xr_skill_mcp", arm = "xr_skill_mcp", tier = "pro")
)

envs <- list()
evals <- list()

for (i in seq_along(configs)) {
  c <- configs[[i]]
  sdir <- file.path(sandboxes_dir, paste0("T09_nelder_mead_niche_mle_", c$id))
  if (c$arm == "base_r") {
    sol <- file.path(sdir, "solution.R")
    env <- new.env(parent = globalenv())
    sys.source(sol, envir = env)
    ev <- run_t09_suite(env, sol)
    envs[[c$id]] <- env
    evals[[c$id]] <- ev
  } else {
    sol <- file.path(sdir, "solution.xr")
    pure_sol <- file.path(sdir, "solution_pure.R")
    chk_out <- system2(xr_bin, c("check", "--deny-warnings", "--format", "agent-json", sol), stdout = TRUE, stderr = TRUE)
    static_clean <- is.null(attr(chk_out, "status")) || identical(attr(chk_out, "status"), 0L)
    pure_out <- system2(xr_bin, c("transpile", "--pure-r", sol, "--out", pure_sol), stdout = TRUE, stderr = TRUE)
    pure_ok <- is.null(attr(pure_out, "status")) || identical(attr(pure_out, "status"), 0L)
    env_pure <- new.env(parent = globalenv())
    if (pure_ok) sys.source(pure_sol, envir = env_pure)
    pure_ev <- if (pure_ok) run_t09_suite(env_pure, pure_sol) else list(holdout_pass_count = 0L)
    nat <- build_xr_pkg(sol, i, tmp_pkg_root, xr_bin)
    ev <- if (nat$ok) run_t09_suite(nat$env, sol) else pure_ev
    ev$static_clean <- static_clean
    ev$native_compiled <- nat$ok
    if (!nat$ok) ev$native_compile_error <- nat$err
    ev$pure_r_holdout_pass_count <- pure_ev$holdout_pass_count
    envs[[c$id]] <- if (nat$ok) nat$env else env_pure
    evals[[c$id]] <- ev
  }
}

set.seed(2026L)
n_nll <- 300000L
x_big <- rnorm(n_nll, mean = 1.0, sd = 2.0)
w_big <- runif(n_nll, 0.5, 1.5)
y_big <- exp(-0.5 * ((x_big - 1.5) / ifelse(x_big >= 1.5, 0.8, 0.8 * 2.2))^2)
th_test <- c(1.1, log(0.9), log(1.8))

n_mle <- 50000L
x_mle <- seq(-3.0, 5.0, length.out = n_mle)
y_mle <- exp(-0.5 * ((x_mle - 1.5) / ifelse(x_mle >= 1.5, 0.8, 0.8 * 2.2))^2)
w_mle <- rep(1.0, n_mle)

benchmarks <- list()
for (tier in c("flash", "pro")) {
  eb <- envs[[paste0(tier, "_base_r")]]
  ex <- envs[[paste0(tier, "_xr_skill_mcp")]]
  nll_b <- get("asymmetric_niche_nll", envir = eb)
  nll_x <- get("asymmetric_niche_nll", envir = ex)
  fit_b <- get("fit_asymmetric_niche", envir = eb)
  fit_x <- get("fit_asymmetric_niche", envir = ex)

  tb_nll <- bench_median_ms(function() nll_b(th_test, x_big, y_big, w_big))
  tx_nll <- bench_median_ms(function() nll_x(th_test, x_big, y_big, w_big))

  tb_mle <- bench_median_ms(function() fit_b(x_mle, y_mle, w_mle, init_par = c(0.0, 0.0, 0.0), maxit = 400L, tol = 1e-6), reps = 5L)
  tx_mle <- bench_median_ms(function() fit_x(x_mle, y_mle, w_mle, init_par = c(0.0, 0.0, 0.0), maxit = 400L, tol = 1e-6), reps = 5L)

  rb <- fit_b(x_mle, y_mle, w_mle, init_par = c(0.0, 0.0, 0.0), maxit = 400L, tol = 1e-6)
  rx <- fit_x(x_mle, y_mle, w_mle, init_par = c(0.0, 0.0, 0.0), maxit = 400L, tol = 1e-6)

  benchmarks[[tier]] <- list(
    nll_300k_base_ms = round(tb_nll, 3L),
    nll_300k_xr_ms = round(tx_nll, 3L),
    nll_speedup = round(tb_nll / max(tx_nll, 1e-6), 3L),
    mle_50k_base_ms = round(tb_mle, 3L),
    mle_50k_xr_ms = round(tx_mle, 3L),
    mle_speedup = round(tb_mle / max(tx_mle, 1e-6), 3L),
    mle_base_evals = rb$evaluations,
    mle_xr_evals = rx$evaluations,
    mle_base_err = max(abs(rb$par - c(1.5, log(0.8), log(2.2)))),
    mle_xr_err = max(abs(rx$par - c(1.5, log(0.8), log(2.2))))
  )
}

out <- list(evals = evals, benchmarks = benchmarks)
writeLines(to_json(out), file.path(trial_root, "holdout_results.json"))
cat("T09_JUDGE_OK\n")
