library(xr)

stopifnot(is.logical(xr_available()), length(xr_available()) == 1L)
stopifnot(is.character(xr_path(required = FALSE)))

tmp <- tempfile("xr-rpkg-test-")
dir.create(tmp, recursive = TRUE)
on.exit(unlink(tmp, recursive = TRUE, force = TRUE), add = TRUE)

wf <- use_xr_github_action(tmp, version = "v0.7.0")
stopifnot(file.exists(wf))
wf_lines <- readLines(wf, warn = FALSE)
stopifnot(any(grepl("alrobles/xr@v0.7.0", wf_lines, fixed = TRUE)))

if (xr_available()) {
  sample_xr <- file.path(tmp, "demo.xr")
  writeLines("add_one <- function(x: Numeric!finite): Numeric!na { x + 1.0 }", sample_xr)
  chk <- xr_check(sample_xr, format = "agent-json")
  stopifnot(chk$status == 0L)
  out_r <- file.path(tmp, "demo.R")
  tr <- xr_transpile_pure_r(sample_xr, out_r)
  stopifnot(tr$status == 0L, file.exists(out_r))
}

if (!identical(.Platform$OS.type, "windows") &&
    Sys.info()[["sysname"]] %in% c("Linux", "Darwin") &&
    Sys.info()[["machine"]] %in% c("x86_64", "amd64", "arm64", "aarch64")) {
  target <- if (identical(Sys.info()[["sysname"]], "Darwin")) {
    "aarch64-apple-darwin"
  } else {
    "x86_64-unknown-linux-gnu"
  }
  pkg_dir_name <- sprintf("xr-v0.7.0-%s", target)
  stage_root <- file.path(tmp, "stage")
  stage_pkg <- file.path(stage_root, pkg_dir_name)
  dir.create(file.path(stage_pkg, "bin"), recursive = TRUE)
  dir.create(file.path(stage_pkg, "stubs", "tier0"), recursive = TRUE)
  writeLines("#!/bin/sh\necho 'xr 0.7.0'\n", file.path(stage_pkg, "bin", "xr"))
  writeLines("#!/bin/sh\nexit 0\n", file.path(stage_pkg, "bin", "xr-worker"))
  Sys.chmod(file.path(stage_pkg, "bin", "xr"), "0755")
  Sys.chmod(file.path(stage_pkg, "bin", "xr-worker"), "0755")
  writeLines("# core\n", file.path(stage_pkg, "stubs", "tier0", "core.d.xr"))

  arch_dir <- file.path(tmp, "archives")
  dir.create(arch_dir, recursive = TRUE)
  tar_name <- sprintf("%s.tar.gz", pkg_dir_name)
  tar_path <- file.path(arch_dir, tar_name)
  old_wd <- setwd(stage_root)
  utils::tar(tar_path, files = pkg_dir_name, compression = "gzip", tar = "internal")
  setwd(old_wd)

  sha <- xr:::xr_sha256_file(tar_path)
  sums_path <- file.path(arch_dir, sprintf("SHA256SUMS-%s.txt", target))
  writeLines(sprintf("%s  %s", sha, tar_name), sums_path)

  old_opt <- getOption("xr.bin")
  on.exit(options(xr.bin = old_opt), add = TRUE)
  dest_dir <- file.path(tmp, "cache_install")
  installed <- install_xr(
    version = "v0.7.0",
    dest_dir = dest_dir,
    archive_dir = arch_dir,
    quiet = TRUE
  )
  stopifnot(file.exists(installed))

  writeLines(sprintf("%s  %s", paste(rep("0", 64L), collapse = ""), tar_name), sums_path)
  tamper_failed <- tryCatch({
    install_xr(
      version = "v0.7.0",
      dest_dir = dest_dir,
      archive_dir = arch_dir,
      quiet = TRUE
    )
    FALSE
  }, error = function(e) TRUE)
  stopifnot(tamper_failed)
}
