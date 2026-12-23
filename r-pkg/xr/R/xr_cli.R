#' Locate the `xr` CLI binary
#'
#' Checks `getOption("xr.bin")`, `Sys.getenv("XR_BIN")`, `PATH`, and the
#' `tools::R_user_dir("xr", "cache")` installation directory.
#'
#' @param required Logical; if `TRUE`, throws an error when `xr` cannot be found.
#' @return Normalized path to the `xr` executable, or `""` if not found and `required = FALSE`.
#' @export
xr_path <- function(required = FALSE) {
  exe_name <- if (.Platform$OS.type == "windows") "xr.exe" else "xr"
  candidates <- c(
    getOption("xr.bin", ""),
    Sys.getenv("XR_BIN", ""),
    unname(Sys.which("xr")),
    file.path(tools::R_user_dir("xr", "cache"), "bin", exe_name)
  )
  for (cand in candidates) {
    if (is.character(cand) && length(cand) == 1L && nzchar(cand) && file.exists(cand)) {
      return(normalizePath(cand, winslash = "/", mustWork = FALSE))
    }
  }
  if (isTRUE(required)) {
    stop(
      "Could not find the 'xr' binary. Run `install_xr()` or install via ",
      "https://alrobles.github.io/xr/install.sh",
      call. = FALSE
    )
  }
  ""
}

#' Check whether `xr` is available
#'
#' @return Logical scalar indicating whether an `xr` executable was located.
#' @export
xr_available <- function() {
  nzchar(xr_path(required = FALSE))
}

xr_detect_target <- function() {
  sys <- Sys.info()[["sysname"]]
  mach <- Sys.info()[["machine"]]
  if (identical(sys, "Linux") && mach %in% c("x86_64", "amd64")) {
    return(list(target = "x86_64-unknown-linux-gnu", ext = "tar.gz"))
  }
  if (identical(sys, "Darwin") && mach %in% c("arm64", "aarch64")) {
    return(list(target = "aarch64-apple-darwin", ext = "tar.gz"))
  }
  if (identical(.Platform$OS.type, "windows") && mach %in% c("x86-64", "x86_64", "amd64")) {
    return(list(target = "x86_64-pc-windows-msvc", ext = "zip"))
  }
  stop(
    sprintf("No prebuilt xr archive for %s/%s; install via cargo.", sys, mach),
    call. = FALSE
  )
}

#' Install the MIT-licensed `xr` CLI binary into user cache
#'
#' Downloads the prebuilt release archive (or reads from `archive_dir` when
#' testing offline), verifies its SHA-256 checksum, and installs `xr` and
#' `xr-worker` into `dest_dir/bin`.
#'
#' @param version Release tag (e.g. `"v0.7.0"`).
#' @param dest_dir Target directory (defaults to `tools::R_user_dir("xr", "cache")`).
#' @param repo GitHub repository (`"alrobles/xr"`).
#' @param archive_dir Optional local directory containing archives and `SHA256SUMS*.txt`.
#' @param quiet Logical; suppress progress messages.
#' @return Normalized path to the installed `xr` binary.
#' @export
install_xr <- function(
    version = "v0.7.0",
    dest_dir = tools::R_user_dir("xr", "cache"),
    repo = "alrobles/xr",
    archive_dir = NULL,
    quiet = FALSE
) {
  spec <- xr_detect_target()
  ver <- sub("^v", "", version)
  archive_name <- sprintf("xr-v%s-%s.%s", ver, spec$target, spec$ext)
  pkg_dir_name <- sprintf("xr-v%s-%s", ver, spec$target)
  sums_name <- sprintf("SHA256SUMS-%s.txt", spec$target)

  tmp <- tempfile("xr-install-")
  dir.create(tmp, recursive = TRUE, showWarnings = FALSE)
  on.exit(unlink(tmp, recursive = TRUE, force = TRUE), add = TRUE)

  archive_path <- file.path(tmp, archive_name)
  sums_path <- file.path(tmp, "SHA256SUMS.txt")

  if (!is.null(archive_dir)) {
    src_arch <- file.path(archive_dir, archive_name)
    if (!file.exists(src_arch)) {
      stop(sprintf("Missing archive: %s", src_arch), call. = FALSE)
    }
    file.copy(src_arch, archive_path, overwrite = TRUE)
    src_sums <- file.path(archive_dir, sums_name)
    if (!file.exists(src_sums)) {
      src_sums <- file.path(archive_dir, "SHA256SUMS.txt")
    }
    if (!file.exists(src_sums)) {
      stop(sprintf("Missing SHA256SUMS in %s", archive_dir), call. = FALSE)
    }
    file.copy(src_sums, sums_path, overwrite = TRUE)
  } else {
    base_url <- sprintf("https://github.com/%s/releases/download/v%s", repo, ver)
    utils::download.file(
      paste0(base_url, "/", archive_name),
      archive_path,
      mode = "wb",
      quiet = quiet
    )
    sums_ok <- tryCatch({
      utils::download.file(
        paste0(base_url, "/", sums_name),
        sums_path,
        mode = "wb",
        quiet = quiet
      )
      TRUE
    }, error = function(e) FALSE)
    if (!sums_ok) {
      utils::download.file(
        paste0(base_url, "/SHA256SUMS.txt"),
        sums_path,
        mode = "wb",
        quiet = quiet
      )
    }
  }

  sums_lines <- readLines(sums_path, warn = FALSE)
  matched <- sums_lines[grepl(paste0("[[:space:]]\\*?", archive_name, "$"), sums_lines)]
  if (length(matched) == 0L) {
    stop(sprintf("Checksum entry for %s not found in SHA256SUMS", archive_name), call. = FALSE)
  }
  expected_sha <- tolower(strsplit(trimws(matched[1L]), "[[:space:]]+")[[1L]][1L])
  actual_sha <- xr_sha256_file(archive_path)
  if (!identical(expected_sha, actual_sha)) {
    stop(
      sprintf("SHA-256 mismatch for %s: expected %s, got %s", archive_name, expected_sha, actual_sha),
      call. = FALSE
    )
  }

  if (identical(spec$ext, "zip")) {
    utils::unzip(archive_path, exdir = tmp)
  } else {
    utils::untar(archive_path, exdir = tmp)
  }

  extract_root <- file.path(tmp, pkg_dir_name)
  exe_sfx <- if (.Platform$OS.type == "windows") ".exe" else ""
  bin_dir <- file.path(dest_dir, "bin")
  dir.create(bin_dir, recursive = TRUE, showWarnings = FALSE)

  for (b in c("xr", "xr-worker")) {
    src_b <- file.path(extract_root, "bin", paste0(b, exe_sfx))
    dst_b <- file.path(bin_dir, paste0(b, exe_sfx))
    if (!file.exists(src_b)) {
      stop(sprintf("Archive missing bin/%s%s", b, exe_sfx), call. = FALSE)
    }
    file.copy(src_b, dst_b, overwrite = TRUE)
    if (!identical(.Platform$OS.type, "windows")) {
      Sys.chmod(dst_b, mode = "0755")
    }
  }

  stubs_src <- file.path(extract_root, "stubs")
  if (dir.exists(stubs_src)) {
    stubs_dst <- file.path(dest_dir, "stubs")
    dir.create(stubs_dst, recursive = TRUE, showWarnings = FALSE)
    file.copy(list.files(stubs_src, full.names = TRUE), stubs_dst, recursive = TRUE, overwrite = TRUE)
  }

  xr_bin <- normalizePath(file.path(bin_dir, paste0("xr", exe_sfx)), winslash = "/", mustWork = FALSE)
  options(xr.bin = xr_bin)
  if (!isTRUE(quiet)) {
    message(sprintf("Installed xr (%s) to %s", version, xr_bin))
  }
  xr_bin
}

xr_sha256_file <- function(path) {
  if ("sha256sum" %in% getNamespaceExports("tools")) {
    fn <- getExportedValue("tools", "sha256sum")
    return(tolower(unname(fn(path))))
  }
  if (nzchar(Sys.which("sha256sum"))) {
    out <- system2(Sys.which("sha256sum"), args = shQuote(path), stdout = TRUE)
    return(tolower(strsplit(trimws(out[1L]), "[[:space:]]+")[[1L]][1L]))
  }
  if (nzchar(Sys.which("shasum"))) {
    out <- system2(Sys.which("shasum"), args = c("-a", "256", shQuote(path)), stdout = TRUE)
    return(tolower(strsplit(trimws(out[1L]), "[[:space:]]+")[[1L]][1L]))
  }
  if (identical(.Platform$OS.type, "windows") && nzchar(Sys.which("powershell"))) {
    cmd <- sprintf(
      "(Get-FileHash -Algorithm SHA256 -LiteralPath '%s').Hash",
      gsub("'", "''", path)
    )
    out <- system2(
      Sys.which("powershell"),
      args = c("-NoProfile", "-Command", shQuote(cmd)),
      stdout = TRUE
    )
    return(tolower(trimws(out[1L])))
  }
  stop("No SHA-256 utility available to verify archive checksum.", call. = FALSE)
}

xr_run_cli <- function(args) {
  bin <- xr_path(required = TRUE)
  out <- suppressWarnings(system2(bin, args = args, stdout = TRUE, stderr = TRUE))
  status <- attr(out, "status")
  if (is.null(status)) {
    status <- 0L
  }
  list(status = as.integer(status), output = paste(out, collapse = "\n"))
}

#' Run `xr check` on an R/xr file or package directory
#'
#' @param path File or package directory to check.
#' @param format Output format (`"human"` or `"agent-json"`).
#' @param extra_args Character vector of additional CLI flags.
#' @return A list with `status` (integer exit code) and `output` (character).
#' @export
xr_check <- function(path = ".", format = c("human", "agent-json"), extra_args = character()) {
  format <- match.arg(format)
  xr_run_cli(c("check", "--format", format, extra_args, path))
}

#' Format an `.xr` or `.R` file using `xr fmt`
#'
#' @param path File or directory to format.
#' @param check Logical; if `TRUE`, pass `--check` instead of modifying files.
#' @return A list with `status` and `output`.
#' @export
xr_fmt <- function(path = ".", check = FALSE) {
  args <- c("fmt", if (isTRUE(check)) "--check", path)
  xr_run_cli(args)
}

#' Transpile an `.xr` file to pure CRAN-compatible R
#'
#' @param input Input `.xr` file path.
#' @param output Optional output `.R` file path.
#' @return A list with `status` and `output`.
#' @export
xr_transpile_pure_r <- function(input, output = NULL) {
  args <- c("transpile", "--pure-r", input)
  if (!is.null(output)) {
    args <- c(args, "--out", output)
  }
  xr_run_cli(args)
}

#' Build a CRAN-ready package target via `xr build --cran`
#'
#' @param pkg_dir Package root directory.
#' @param out_dir Optional output directory.
#' @return A list with `status` and `output`.
#' @export
xr_build_cran <- function(pkg_dir = ".", out_dir = NULL) {
  args <- c("build", "--cran", pkg_dir)
  if (!is.null(out_dir)) {
    args <- c(args, "--out", out_dir)
  }
  xr_run_cli(args)
}

#' Generate CRAN `man/*.Rd` files via `xr doc rd`
#'
#' @param pkg_dir Package root directory.
#' @param out_dir Optional output directory (defaults to `man/`).
#' @return A list with `status` and `output`.
#' @export
xr_doc_rd <- function(pkg_dir = ".", out_dir = NULL) {
  args <- c("doc", "rd", pkg_dir)
  if (!is.null(out_dir)) {
    args <- c(args, "--out", out_dir)
  }
  xr_run_cli(args)
}

#' Build a static pkgdown-style documentation website via `xr site build`
#'
#' @param dir Project or package directory.
#' @param out_dir Output directory for the generated static site.
#' @param no_eval Logical; pass `--no-eval` to skip live chunk evaluation.
#' @return A list with `status` and `output`.
#' @export
xr_site_build <- function(dir = ".", out_dir = "site", no_eval = FALSE) {
  args <- c("site", "build", dir, "--out", out_dir, if (isTRUE(no_eval)) "--no-eval")
  xr_run_cli(args)
}

#' Scaffold a GitHub Actions workflow using `alrobles/xr`
#'
#' @param dir Repository root directory.
#' @param version `xr` action tag (e.g. `"v0.7.0"`).
#' @return Path to the created `.github/workflows/xr-check.yml` file (invisibly).
#' @export
use_xr_github_action <- function(dir = ".", version = "v0.7.0") {
  wf_dir <- file.path(dir, ".github", "workflows")
  dir.create(wf_dir, recursive = TRUE, showWarnings = FALSE)
  wf_path <- file.path(wf_dir, "xr-check.yml")
  content <- c(
    "name: xr check",
    "",
    "on:",
    "  push:",
    "    branches: [main, master]",
    "  pull_request:",
    "",
    "jobs:",
    "  xr-check:",
    "    runs-on: ubuntu-latest",
    "    steps:",
    "      - uses: actions/checkout@v4",
    sprintf("      - uses: alrobles/xr@%s", version),
    "        with:",
    sprintf("          version: \"%s\"", version),
    "          path: \".\""
  )
  writeLines(content, wf_path)
  invisible(wf_path)
}
