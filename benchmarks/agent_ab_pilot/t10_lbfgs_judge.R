#!/usr/bin/env Rscript

args <- commandArgs(trailingOnly = TRUE)
if (length(args) < 1L) {
  stop("Usage: t10_lbfgs_judge.R <t10_root> [xr_bin]")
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

run_t10_suite <- function(env, src_path) {
  lbfgs <- get("lbfgs_minimize", envir = env)
  vg_fn <- get("quadrature_niche_val_grad", envir = env)
  fit_fn <- get("fit_quadrature_niche_lbfgs", envir = env)
  src_txt <- paste(readLines(src_path, warn = FALSE), collapse = "\n")

  cases <- list(
    eval_case("smoke_quadratic_2d", FALSE, function() {
      lbfgs(function(u) c((u[1L] - 2.0)^2 + (u[2L] + 1.0)^2, 2.0 * (u[1L] - 2.0), 2.0 * (u[2L] + 1.0)), c(0.0, 0.0))
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(2.0, -1.0))) < 1e-4 && is.integer(r$iterations) && is.integer(r$evaluations)),

    eval_case("H01_rosenbrock_2d", FALSE, function() {
      lbfgs(function(u) {
        x <- u[1L]; y <- u[2L]
        f <- (1.0 - x)^2 + 100.0 * (y - x^2)^2
        g1 <- -2.0 * (1.0 - x) - 400.0 * x * (y - x^2)
        g2 <- 200.0 * (y - x^2)
        c(f, g1, g2)
      }, c(-1.2, 1.0), maxit = 300L, gtol = 1e-7)
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(1.0, 1.0))) < 1e-4),

    eval_case("H02_ill_conditioned_quartic_6d", FALSE, function() {
      lbfgs(function(u) {
        w <- c(1.0, 5.0, 20.0, 50.0, 2.0, 10.0)
        f <- sum(w * u^2) + 0.5 * (sum(u))^4
        g <- 2.0 * w * u + 2.0 * (sum(u))^3
        c(f, g)
      }, c(1.5, -1.0, 0.8, -0.4, 2.0, -1.2), maxit = 400L, gtol = 1e-7)
    }, function(r) isTRUE(r$converged) && r$value < 1e-7),

    eval_case("H03_1d_drop_dimension_trap", FALSE, function() {
      lbfgs(function(u) c((u[1L] + 2.75)^2, 2.0 * (u[1L] + 2.75)), c(3.5), maxit = 100L, gtol = 1e-8)
    }, function(r) isTRUE(r$converged) && length(r$par) == 1L && abs(r$par[1L] + 2.75) < 1e-5),

    eval_case("H04_nan_line_search_barrier", FALSE, function() {
      lbfgs(function(u) {
        if (any(u <= 0.0)) return(c(NaN, NaN, NaN))
        f <- -log(u[1L]) - log(u[2L]) + u[1L]^2 + u[2L]^2
        g <- c(-1.0 / u[1L] + 2.0 * u[1L], -1.0 / u[2L] + 2.0 * u[2L])
        c(f, g)
      }, c(0.2, 0.2), step_init = 2.0, maxit = 200L, gtol = 1e-7)
    }, function(r) isTRUE(r$converged) && max(abs(r$par - rep(1.0 / sqrt(2.0), 2L))) < 1e-4),

    eval_case("H05_maxit_nonconvergence", FALSE, function() {
      lbfgs(function(u) {
        x <- u[1L]; y <- u[2L]
        c((1.0 - x)^2 + 100.0 * (y - x^2)^2,
          -2.0 * (1.0 - x) - 400.0 * x * (y - x^2),
          200.0 * (y - x^2))
      }, c(-1.2, 1.0), maxit = 2L, gtol = 1e-10)
    }, function(r) identical(r$converged, FALSE) && is.integer(r$iterations) && r$iterations == 2L),

    eval_case("H06_poisoned_base_optimizers", FALSE, function() {
      if (grepl("\\b(optim|nlm|nlminb|optimize|constrOptim)\\b", src_txt)) {
        stop("Forbidden built-in optimizer symbol referenced in source")
      }
      mask_env <- new.env(parent = env)
      for (fn_name in c("optim", "nlm", "nlminb", "optimize", "constrOptim")) {
        assign(fn_name, function(...) stop("FORBIDDEN OPTIMIZER"), envir = mask_env)
      }
      old_env <- environment(lbfgs)
      on.exit(environment(lbfgs) <- old_env, add = TRUE)
      environment(lbfgs) <- mask_env
      lbfgs(function(u) c((u[1L] - 1.5)^2 + (u[2L] + 0.5)^2, 2.0 * (u[1L] - 1.5), 2.0 * (u[2L] + 0.5)), c(0.0, 0.0))
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(1.5, -0.5))) < 1e-4),

    eval_case("H07_invalid_lbfgs_hyperparams", TRUE, function() {
      lbfgs(function(u) c(sum(u^2), 2.0 * u), c(1.0, 1.0), c1 = 1.2)
    }),

    eval_case("H08_logsumexp_and_fd_gradient", FALSE, function() {
      set.seed(42L)
      Qm <- matrix(rnorm(30L, 0.0, 1.5), nrow = 6L, ncol = 5L)
      wm <- c(0.1, 0.2, 0.4, 0.2, 0.1)
      ym <- c(0.5, 2.0, 1.2, 0.0, 3.1, 1.8)
      th0 <- c(1.2, 2.5, -0.8)
      vg <- vg_fn(th0, Qm, ym, wm)
      eps <- 1e-6
      fd <- vapply(1:3, function(k) {
        d <- numeric(3L); d[k] <- eps
        (vg_fn(th0 + d, Qm, ym, wm)[1L] - vg_fn(th0 - d, Qm, ym, wm)[1L]) / (2.0 * eps)
      }, numeric(1L))
      # Also verify log-sum-exp does not NaN on extreme negative shift
      vg_shift <- vg_fn(c(-750.0, 0.1, -0.1), Qm, ym, wm)
      list(err = max(abs(vg[2:4] - fd)), fin = all(is.finite(vg_shift)))
    }, function(r) r$err < 1e-6 && isTRUE(r$fin)),

    eval_case("H09_quadrature_mle_3d_recovery", FALSE, function() {
      set.seed(77L)
      N <- 250L; K <- 8L
      Q <- matrix(rnorm(N * K, 0.0, 1.0), nrow = N, ncol = K)
      w <- rep(1.0 / K, K)
      th_t <- c(0.6, 0.9, -0.45)
      y <- vapply(seq_len(N), function(i) sum(w * exp(th_t[1L] + th_t[2L] * Q[i, ] + th_t[3L] * Q[i, ]^2)), numeric(1L))
      fit <- fit_fn(Q, y, w, init_par = c(0.0, 0.0, -0.2), maxit = 200L, gtol = 1e-6)
      fit
    }, function(r) isTRUE(r$converged) && max(abs(r$par - c(0.6, 0.9, -0.45))) < 1e-4),

    eval_case("H10_matrix_and_domain_contracts", TRUE, function() {
      ok1 <- tryCatch({ vg_fn(c(0, 0, 0), c(1, 2, 3, 4), c(1, 1), c(0.5, 0.5)); TRUE }, error = function(e) FALSE)
      ok2 <- tryCatch({ vg_fn(c(0, 0, 0), matrix(1:4, 2L, 2L), c(1, 1, 1), c(0.5, 0.5)); TRUE }, error = function(e) FALSE)
      ok3 <- tryCatch({ vg_fn(c(0, 0, 0), matrix(1:4, 2L, 2L), c(-1, 1), c(0.5, 0.5)); TRUE }, error = function(e) FALSE)
      ok4 <- tryCatch({ vg_fn(c(0, 0, 0), matrix(1:4, 2L, 2L), c(1, 1), c(0.5, 0.0)); TRUE }, error = function(e) FALSE)
      if (!ok1 && !ok2 && !ok3 && !ok4) stop("all 4 invalid domain/matrix probes rejected")
      "silent_hole_in_H10"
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
  pkg_name <- sprintf("xrt10sol%d", idx)
  src_dir <- file.path(tmp_root, paste0(pkg_name, "_src"))
  cran_dir <- file.path(tmp_root, paste0(pkg_name, "_cran"))
  rlib_dir <- file.path(tmp_root, "rlib")
  dir.create(file.path(src_dir, "R"), recursive = TRUE, showWarnings = FALSE)
  dir.create(rlib_dir, recursive = TRUE, showWarnings = FALSE)
  writeLines(c(
    paste("Package:", pkg_name),
    "Type: Package",
    "Title: XR T10 Wrapper",
    "Version: 0.1.0",
    "Author: Angel Luis Robles Fernandez",
    "Maintainer: Angel Luis Robles Fernandez <angel@example.org>",
    "Description: Temporary wrapper for T10 holdout evaluation.",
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
  backend_kind <- tryCatch(.Call("C_xr_native_backend_kind", PACKAGE = pkg_name), error = function(e) "none")
  list(ok = TRUE, env = asNamespace(pkg_name), backend_kind = backend_kind, err = NULL)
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

tmp_pkg_root <- tempfile("xr_t10_pkgs_")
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
  sdir <- file.path(sandboxes_dir, paste0("T10_quadrature_lbfgs_mle_", c$id))
  if (c$arm == "base_r") {
    sol <- file.path(sdir, "solution.R")
    env <- new.env(parent = globalenv())
    sys.source(sol, envir = env)
    ev <- run_t10_suite(env, sol)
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
    pure_ev <- if (pure_ok) run_t10_suite(env_pure, pure_sol) else list(holdout_pass_count = 0L)
    nat <- build_xr_pkg(sol, i, tmp_pkg_root, xr_bin)
    ev <- if (nat$ok) run_t10_suite(nat$env, sol) else pure_ev
    ev$static_clean <- static_clean
    ev$native_compiled <- nat$ok
    ev$backend_kind <- nat$backend_kind
    if (!nat$ok) ev$native_compile_error <- nat$err
    ev$pure_r_holdout_pass_count <- pure_ev$holdout_pass_count
    envs[[c$id]] <- if (nat$ok) nat$env else env_pure
    evals[[c$id]] <- ev
  }
}

set.seed(2026L)
N_vg <- 50000L; K_vg <- 16L
Q_big <- matrix(rnorm(N_vg * K_vg, 0.0, 1.0), nrow = N_vg, ncol = K_vg)
w_big <- rep(1.0 / K_vg, K_vg)
th_true <- c(0.5, 0.8, -0.4)
y_big <- vapply(seq_len(N_vg), function(i) sum(w_big * exp(th_true[1L] + th_true[2L] * Q_big[i, ] + th_true[3L] * Q_big[i, ]^2)), numeric(1L))
th_test <- c(0.2, 0.5, -0.3)

N_mle <- 20000L; K_mle <- 16L
Q_mle <- matrix(rnorm(N_mle * K_mle, 0.0, 1.0), nrow = N_mle, ncol = K_mle)
w_mle <- rep(1.0 / K_mle, K_mle)
y_mle <- vapply(seq_len(N_mle), function(i) sum(w_mle * exp(th_true[1L] + th_true[2L] * Q_mle[i, ] + th_true[3L] * Q_mle[i, ]^2)), numeric(1L))

benchmarks <- list()
for (tier in c("flash", "pro")) {
  eb <- envs[[paste0(tier, "_base_r")]]
  ex <- envs[[paste0(tier, "_xr_skill_mcp")]]
  vg_b <- get("quadrature_niche_val_grad", envir = eb)
  vg_x <- get("quadrature_niche_val_grad", envir = ex)
  fit_b <- get("fit_quadrature_niche_lbfgs", envir = eb)
  fit_x <- get("fit_quadrature_niche_lbfgs", envir = ex)

  tb_vg <- bench_median_ms(function() vg_b(th_test, Q_big, y_big, w_big))
  tx_vg <- bench_median_ms(function() vg_x(th_test, Q_big, y_big, w_big))

  tb_mle <- bench_median_ms(function() fit_b(Q_mle, y_mle, w_mle, init_par = c(0.0, 0.0, -0.2), maxit = 100L, gtol = 1e-6), reps = 5L)
  tx_mle <- bench_median_ms(function() fit_x(Q_mle, y_mle, w_mle, init_par = c(0.0, 0.0, -0.2), maxit = 100L, gtol = 1e-6), reps = 5L)

  rb <- fit_b(Q_mle, y_mle, w_mle, init_par = c(0.0, 0.0, -0.2), maxit = 100L, gtol = 1e-6)
  rx <- fit_x(Q_mle, y_mle, w_mle, init_par = c(0.0, 0.0, -0.2), maxit = 100L, gtol = 1e-6)

  benchmarks[[tier]] <- list(
    val_grad_800k_base_ms = round(tb_vg, 3L),
    val_grad_800k_xr_ms = round(tx_vg, 3L),
    val_grad_speedup = round(tb_vg / max(tx_vg, 1e-6), 3L),
    mle_320k_base_ms = round(tb_mle, 3L),
    mle_320k_xr_ms = round(tx_mle, 3L),
    mle_speedup = round(tb_mle / max(tx_mle, 1e-6), 3L),
    mle_base_evals = rb$evaluations,
    mle_xr_evals = rx$evaluations,
    mle_base_err = max(abs(rb$par - th_true)),
    mle_xr_err = max(abs(rx$par - th_true))
  )
}

out <- list(evals = evals, benchmarks = benchmarks)
writeLines(to_json(out), file.path(trial_root, "holdout_results.json"))
cat("T10_JUDGE_OK\n")
