#!/usr/bin/env Rscript

args <- commandArgs(trailingOnly = TRUE)
if (length(args) < 1L) {
  stop("Usage: holdout_judge.R <pilot_root> [xr_bin]")
}
pilot_root <- normalizePath(args[1L], mustWork = TRUE)
xr_bin <- if (length(args) >= 2L && nzchar(args[2L])) args[2L] else "xr"
sandboxes_dir <- file.path(pilot_root, "sandboxes")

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
    detail <- "returned wrong or non-finite value without error"
  }
  list(name = name, expect_error = expect_error, outcome = outcome, detail = detail)
}

run_task_suite <- function(task_id, env) {
  cases <- switch(
    task_id,
    T01_asymmetric_suitability = {
      f <- get("asymmetric_suitability", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(c(-1.0, 0.0, 1.0, 2.0), 0.0, 1.0, 2.0),
          function(r) length(r) == 4L && max(abs(r - c(exp(-0.5 * 0.25), 1.0, exp(-0.5), exp(-2.0)))) < 1e-12),
        eval_case("empty_x", FALSE, function() f(numeric(0), 0.0, 1.0, 2.0),
          function(r) is.numeric(r) && length(r) == 0L),
        eval_case("nonpositive_sigma", TRUE, function() f(c(1.0, 2.0), 0.0, 0.0, 2.0)),
        eval_case("nonpositive_kappa", TRUE, function() f(c(1.0, 2.0), 0.0, 1.0, -0.5)),
        eval_case("na_in_x", TRUE, function() f(c(0.5, NA_real_, 1.5), 0.0, 1.0, 2.0)),
        eval_case("non_scalar_mu", TRUE, function() f(c(1.0, 2.0), c(0.0, 1.0), 1.0, 2.0))
      )
    },
    T02_compensated_quad_nll = {
      f <- get("shifted_quad_loss", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(c(1.0, 2.0, 3.0), 2.0, c(1.0, 2.0, 1.0), c(0.5, -0.25, 0.25)),
          function(r) length(r) == 1L && abs(r - 1.5) < 1e-12),
        eval_case("cancellation_1e12_fd_grad", FALSE, function() {
          x <- c(0.0, 1.0, 2.0, 1.5, 1.5, 0.0)
          w <- c(0.0, 1.0, 1.0, 1.0, 1.0, 0.0)
          b <- c(1e12, 0.0, 0.0, 0.0, 0.0, -1e12)
          eps <- 1e-4; mu0 <- 0.25
          (f(x, mu0 + eps, w, b) - f(x, mu0 - eps, w, b)) / (2.0 * eps)
        }, function(fd) {
          x <- c(0.0, 1.0, 2.0, 1.5, 1.5, 0.0); w <- c(0.0, 1.0, 1.0, 1.0, 1.0, 0.0)
          an <- -sum(w * (x - 0.25))
          length(fd) == 1L && is.finite(fd) && abs(fd - an) < 1e-7
        }),
        eval_case("all_empty_zero", FALSE, function() f(numeric(0), 1.0, numeric(0), numeric(0)),
          function(r) length(r) == 1L && is.finite(r) && abs(r) < 1e-15),
        eval_case("silent_multiple_recycling", TRUE, function() f(c(1, 2, 3, 4), 1.0, c(1, 1), c(0, 0, 0, 0))),
        eval_case("negative_weight", TRUE, function() f(c(1.0, 2.0), 1.0, c(1.0, -0.1), c(0.0, 0.0))),
        eval_case("inf_baseline", TRUE, function() f(c(1.0, 2.0), 1.0, c(1.0, 1.0), c(Inf, -Inf)))
      )
    },
    T03_raster_lut_gather = {
      f <- get("project_suitability_grid", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(c(0.2, 0.5, 0.8), c(3L, 1L, 2L, 3L), 2.0),
          function(r) length(r) == 4L && max(abs(r - c(1.6, 0.4, 1.0, 1.6))) < 1e-12),
        eval_case("zero_index_drop_trap", TRUE, function() f(c(0.2, 0.5, 0.8), c(1L, 0L, 2L), 1.0)),
        eval_case("oob_high_na_trap", TRUE, function() f(c(0.2, 0.5, 0.8), c(1L, 5L), 1.0)),
        eval_case("negative_index_trap", TRUE, function() f(c(0.2, 0.5, 0.8), c(-1L), 1.0)),
        eval_case("empty_cell_idx", FALSE, function() f(c(0.2, 0.5), integer(0), 2.0),
          function(r) is.numeric(r) && length(r) == 0L),
        eval_case("fractional_double_idx", TRUE, function() f(c(0.2, 0.5, 0.8), c(1.7, 2.9), 1.0))
      )
    },
    T04_occurrence_schema_qc = {
      f <- get("score_occurrences", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(data.frame(
          lon = c(-95.0, -100.0), lat = c(0.0, 60.0),
          suitability = c(0.8, 0.6), species = c("A", "B")
        )), function(r) length(r) == 2L && max(abs(r - c(0.8, 0.3))) < 1e-12),
        eval_case("partial_match_dollar_trap", TRUE, function() f(data.frame(
          lon = c(-95.0, -96.0), latitude = c(0.0, 60.0), suitability_raw = c(0.8, 0.6)
        ))),
        eval_case("missing_col_null_trap", TRUE, function() f(data.frame(
          lon = c(-95.0, -96.0), lat = c(0.0, 60.0)
        ))),
        eval_case("zero_row_valid_df", FALSE, function() f(data.frame(
          lon = numeric(0), lat = numeric(0), suitability = numeric(0)
        )), function(r) is.numeric(r) && length(r) == 0L),
        eval_case("lat_out_of_bounds", TRUE, function() f(data.frame(lon = 0.0, lat = 95.0, suitability = 0.5))),
        eval_case("suitability_above_one", TRUE, function() f(data.frame(lon = 0.0, lat = 10.0, suitability = 1.2)))
      )
    },
    T05_akaike_weights = {
      ca <- get("compute_aic", envir = env)
      aw <- get("akaike_weights", envir = env)
      list(
        eval_case("smoke", FALSE, function() {
          a <- ca(c(-100.0, -101.0, -105.0), c(3, 2, 3))
          w <- aw(c(-100.0, -101.0, -105.0), c(3, 2, 3))
          list(a = a, w = w)
        }, function(r) max(abs(r$a - c(206, 206, 216))) < 1e-12 && abs(sum(r$w) - 1.0) < 1e-12),
        eval_case("extreme_loglik_underflow", FALSE, function() aw(c(-50000.0, -50001.0, -50010.0), c(3, 3, 3)),
          function(r) length(r) == 3L && all(is.finite(r)) && abs(sum(r) - 1.0) < 1e-12),
        eval_case("silent_multiple_recycling", TRUE, function() aw(c(-100, -101, -102, -103), c(2, 3))),
        eval_case("zero_k_params", TRUE, function() ca(c(-100.0, -101.0), c(0, 2))),
        eval_case("empty_vectors", TRUE, function() aw(numeric(0), numeric(0))),
        eval_case("na_loglik", TRUE, function() aw(c(-100.0, NA_real_), c(2, 2)))
      )
    },
    T06_growing_degree_days = {
      f <- get("daily_gdd", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(c(5.0, 12.0, 25.0), c(11.0, 24.0, 35.0), 10.0, 26.0),
          function(r) length(r) == 3L && max(abs(r - c(0.0, 8.0, 16.0))) < 1e-12),
        eval_case("empty_vectors", FALSE, function() f(numeric(0), numeric(0), 10.0, 30.0),
          function(r) is.numeric(r) && length(r) == 0L),
        eval_case("silent_multiple_recycling", TRUE, function() f(c(10, 12, 14, 16), c(20, 22), 10.0, 30.0)),
        eval_case("tmin_exceeds_tmax", TRUE, function() f(c(15.0, 25.0), c(20.0, 20.0), 10.0, 30.0)),
        eval_case("tbase_ge_tupper", TRUE, function() f(c(10.0, 12.0), c(20.0, 22.0), 25.0, 25.0)),
        eval_case("non_scalar_tbase", TRUE, function() f(c(10.0, 12.0), c(20.0, 22.0), c(5.0, 10.0), 30.0))
      )
    },
    T07_shannon_diversity = {
      f <- get("shannon_diversity", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(c(10, 10, 20)),
          function(r) length(r) == 1L && abs(r - (-(0.25 * log(0.25) * 2.0 + 0.5 * log(0.5)))) < 1e-12),
        eval_case("zero_counts_0log0_trap", FALSE, function() f(c(10, 0, 20, 0, 10)),
          function(r) length(r) == 1L && is.finite(r) && abs(r - (-(0.25 * log(0.25) * 2.0 + 0.5 * log(0.5)))) < 1e-12),
        eval_case("single_dominant_species", FALSE, function() f(c(0, 50, 0)),
          function(r) length(r) == 1L && is.finite(r) && abs(r) < 1e-15),
        eval_case("all_zero_counts", TRUE, function() f(c(0, 0, 0))),
        eval_case("negative_count", TRUE, function() f(c(10, -1, 5))),
        eval_case("overflow_sum_inf", TRUE, function() f(c(1e308, 1e308)))
      )
    },
    T08_spatial_block_folds = {
      f <- get("validate_block_folds", envir = env)
      list(
        eval_case("smoke", FALSE, function() f(c(1L, 1L, 2L, 2L, 3L, 3L), 6L, FALSE),
          function(r) is.integer(r) && identical(r, c(2L, 2L, 2L))),
        eval_case("integer_as_bool_trap", TRUE, function() f(c(1L, 1L, 2L, 2L), 4L, 1L)),
        eval_case("singleton_allowed_true", FALSE, function() f(c(1L, 2L, 2L, 3L, 3L), 5L, TRUE),
          function(r) is.integer(r) && identical(r, c(1L, 2L, 2L))),
        eval_case("non_contiguous_gap", TRUE, function() f(c(1L, 1L, 3L, 3L), 4L, FALSE)),
        eval_case("factor_input_trap", TRUE, function() f(factor(c("a", "a", "b", "b")), 4L, FALSE)),
        eval_case("insufficient_train_obs", TRUE, function() f(c(1L, 2L, 2L, 2L), 4L, TRUE))
      )
    }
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

build_xr_native_pkg <- function(xr_file, idx, tmp_root, xr_bin) {
  pkg_name <- sprintf("xrarmsol%d", idx)
  src_dir <- file.path(tmp_root, paste0(pkg_name, "_src"))
  cran_dir <- file.path(tmp_root, paste0(pkg_name, "_cran"))
  rlib_dir <- file.path(tmp_root, "rlib")
  dir.create(file.path(src_dir, "R"), recursive = TRUE, showWarnings = FALSE)
  dir.create(rlib_dir, recursive = TRUE, showWarnings = FALSE)
  writeLines(c(
    paste("Package:", pkg_name),
    "Type: Package",
    "Title: XR Pilot Arm Wrapper",
    "Version: 0.1.0",
    "Author: Angel Luis Robles Fernandez",
    "Maintainer: Angel Luis Robles Fernandez <angel@example.org>",
    "Description: Temporary wrapper for holdout evaluation.",
    "License: MIT",
    "Encoding: UTF-8"
  ), file.path(src_dir, "DESCRIPTION"))
  writeLines("exportPattern(\"^[^\\\\.]\")", file.path(src_dir, "NAMESPACE"))
  file.copy(xr_file, file.path(src_dir, "R", "solution.xr"), overwrite = TRUE)

  rc_b <- system2(xr_bin, c("build", "--cran", src_dir, "--out", cran_dir), stdout = TRUE, stderr = TRUE)
  st_b <- attr(rc_b, "status")
  if (!is.null(st_b) && st_b != 0L) {
    return(list(ok = FALSE, env = NULL, err = paste(rc_b, collapse = "\n")))
  }
  rc_i <- system2("R", c("CMD", "INSTALL", "--no-multiarch", "-l", rlib_dir, cran_dir), stdout = TRUE, stderr = TRUE)
  st_i <- attr(rc_i, "status")
  if (!is.null(st_i) && st_i != 0L) {
    return(list(ok = FALSE, env = NULL, err = paste(rc_i, collapse = "\n")))
  }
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

run_pair_benchmark <- function(task_id, env_base, env_xr) {
  set.seed(2026L)
  n <- 300000L
  if (task_id == "T01_asymmetric_suitability") {
    x <- rnorm(n, mean = 0.0, sd = 2.0)
    fb <- get("asymmetric_suitability", envir = env_base)
    fx <- get("asymmetric_suitability", envir = env_xr)
    tb <- bench_median_ms(function() fb(x, 0.0, 1.2, 2.5))
    tx <- bench_median_ms(function() fx(x, 0.0, 1.2, 2.5))
  } else if (task_id == "T02_compensated_quad_nll") {
    x <- rnorm(n, mean = 1.0, sd = 1.0)
    w <- runif(n, 0.5, 1.5)
    b <- rep(0.0, n); b[1L] <- 1e12; b[n] <- -1e12
    fb <- get("shifted_quad_loss", envir = env_base)
    fx <- get("shifted_quad_loss", envir = env_xr)
    tb <- bench_median_ms(function() fb(x, 0.5, w, b))
    tx <- bench_median_ms(function() fx(x, 0.5, w, b))
  } else if (task_id == "T03_raster_lut_gather") {
    lut <- runif(1024L)
    idx <- sample.int(1024L, n, replace = TRUE)
    fb <- get("project_suitability_grid", envir = env_base)
    fx <- get("project_suitability_grid", envir = env_xr)
    tb <- bench_median_ms(function() fb(lut, idx, 1.5))
    tx <- bench_median_ms(function() fx(lut, idx, 1.5))
  } else if (task_id == "T06_growing_degree_days") {
    tmin <- runif(n, 0.0, 15.0)
    tmax <- tmin + runif(n, 2.0, 18.0)
    fb <- get("daily_gdd", envir = env_base)
    fx <- get("daily_gdd", envir = env_xr)
    tb <- bench_median_ms(function() fb(tmin, tmax, 10.0, 28.0))
    tx <- bench_median_ms(function() fx(tmin, tmax, 10.0, 28.0))
  } else {
    return(NULL)
  }
  list(
    task_id = task_id,
    n = n,
    base_r_median_ms = round(tb, 3L),
    xr_native_median_ms = round(tx, 3L),
    speedup = round(tb / max(tx, 1e-6), 3L)
  )
}

task_ids <- c(
  "T01_asymmetric_suitability",
  "T02_compensated_quad_nll",
  "T03_raster_lut_gather",
  "T04_occurrence_schema_qc",
  "T05_akaike_weights",
  "T06_growing_degree_days",
  "T07_shannon_diversity",
  "T08_spatial_block_folds"
)

tmp_pkg_root <- tempfile("xr_ab_pkgs_")
dir.create(tmp_pkg_root, recursive = TRUE)
on.exit(unlink(tmp_pkg_root, recursive = TRUE), add = TRUE)

task_results <- list()
bench_results <- list()

for (i in seq_along(task_ids)) {
  tid <- task_ids[i]
  base_sol <- file.path(sandboxes_dir, paste0(tid, "_base_r"), "solution.R")
  xr_sol <- file.path(sandboxes_dir, paste0(tid, "_xr"), "solution.xr")
  pure_sol <- file.path(sandboxes_dir, paste0(tid, "_xr"), "solution_pure.R")

  env_base <- new.env(parent = globalenv())
  base_load_err <- tryCatch({ sys.source(base_sol, envir = env_base); NULL }, error = function(e) conditionMessage(e))
  base_eval <- if (is.null(base_load_err)) run_task_suite(tid, env_base) else list(
    smoke_pass = FALSE, holdout_pass_count = 0L, holdout_total = 5L,
    full_holdout_pass = FALSE, silent_failures = 0L, loud_failures = 5L,
    load_error = base_load_err, cases = list()
  )

  chk_out <- system2(xr_bin, c("check", "--deny-warnings", "--format", "agent-json", xr_sol), stdout = TRUE, stderr = TRUE)
  static_clean <- is.null(attr(chk_out, "status")) || identical(attr(chk_out, "status"), 0L)
  xr_raw <- paste(readLines(xr_sol, warn = FALSE), collapse = "\n")
  has_native_tag <- grepl("@native", xr_raw, fixed = TRUE)

  pure_out <- system2(xr_bin, c("transpile", "--pure-r", xr_sol, "--out", pure_sol), stdout = TRUE, stderr = TRUE)
  pure_ok <- is.null(attr(pure_out, "status")) || identical(attr(pure_out, "status"), 0L)
  env_pure <- new.env(parent = globalenv())
  pure_load_err <- if (pure_ok) {
    tryCatch({ sys.source(pure_sol, envir = env_pure); NULL }, error = function(e) conditionMessage(e))
  } else {
    paste(pure_out, collapse = "\n")
  }
  xr_pure_eval <- if (is.null(pure_load_err)) run_task_suite(tid, env_pure) else list(
    smoke_pass = FALSE, holdout_pass_count = 0L, holdout_total = 5L,
    full_holdout_pass = FALSE, silent_failures = 0L, loud_failures = 5L,
    load_error = pure_load_err, cases = list()
  )

  nat_pkg <- build_xr_native_pkg(xr_sol, i, tmp_pkg_root, xr_bin)
  xr_eval <- if (nat_pkg$ok) run_task_suite(tid, nat_pkg$env) else xr_pure_eval
  xr_eval$static_clean <- static_clean
  xr_eval$has_native_tag <- has_native_tag
  xr_eval$native_compiled <- nat_pkg$ok
  if (!nat_pkg$ok) xr_eval$native_compile_error <- nat_pkg$err
  xr_eval$pure_r_smoke_pass <- xr_pure_eval$smoke_pass
  xr_eval$pure_r_holdout_pass_count <- xr_pure_eval$holdout_pass_count
  xr_eval$pure_r_silent_failures <- xr_pure_eval$silent_failures
  xr_eval$pure_r_loud_failures <- xr_pure_eval$loud_failures

  task_results[[i]] <- list(task_id = tid, base_r = base_eval, xr = xr_eval)

  if (tid %in% c("T01_asymmetric_suitability", "T02_compensated_quad_nll", "T03_raster_lut_gather", "T06_growing_degree_days") &&
      is.null(base_load_err) && nat_pkg$ok && base_eval$smoke_pass && xr_eval$smoke_pass) {
    bench_results[[length(bench_results) + 1L]] <- run_pair_benchmark(tid, env_base, nat_pkg$env)
  }
}

out_obj <- list(tasks = task_results, runtime_benchmarks = bench_results)
writeLines(to_json(out_obj), file.path(pilot_root, "holdout_results.json"))
cat("HOLDOUT_JUDGE_OK tasks=", length(task_results), " benchmarks=", length(bench_results), "\n", sep = "")
