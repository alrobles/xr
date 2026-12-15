#!/usr/bin/env Rscript
# Generates crates/xr-diagnostic/data/base_r_manifest_v1.json: a frozen,
# deterministic snapshot of the symbols exposed by the 7 base packages that R
# attaches by default. Pure base R only (no external CRAN packages).
#
# Usage:
#   Rscript --vanilla scripts/gen_base_manifest.R <output.json>

args <- commandArgs(trailingOnly = TRUE)
if (length(args) < 1L) {
  stop("usage: Rscript --vanilla scripts/gen_base_manifest.R <output.json>")
}
out_path <- args[[1L]]

pkgs <- c("base", "methods", "datasets", "utils", "grDevices", "graphics", "stats")

json_escape <- function(x) {
  x <- gsub("\\", "\\\\", x, fixed = TRUE)
  x <- gsub('"', '\\"', x, fixed = TRUE)
  x <- gsub("\n", "\\n", x, fixed = TRUE)
  x <- gsub("\r", "\\r", x, fixed = TRUE)
  x <- gsub("\t", "\\t", x, fixed = TRUE)
  x <- gsub("\b", "\\b", x, fixed = TRUE)
  x <- gsub("\f", "\\f", x, fixed = TRUE)
  # Escape any remaining ASCII control characters as \u00XX.
  chars <- strsplit(x, "", fixed = TRUE)[[1L]]
  out <- vapply(chars, function(ch) {
    cp <- utf8ToInt(enc2utf8(ch))
    if (length(cp) == 1L && cp < 32L) sprintf("\\u%04x", cp) else ch
  }, "")
  paste(out, collapse = "")
}

symbol_kind_of <- function(sym, pkg, lazy_names, env, attached_env) {
  if (sym %in% lazy_names || pkg == "datasets") {
    return("LazyData")
  }
  binding_env <- if (exists(sym, envir = env, inherits = FALSE)) {
    env
  } else if (!is.null(attached_env) &&
             exists(sym, envir = attached_env, inherits = FALSE)) {
    attached_env
  } else {
    return("Unknown")
  }
  if (bindingIsActive(sym, binding_env)) {
    return("ActiveBinding")
  }
  t <- typeof(get(sym, envir = binding_env, inherits = FALSE))
  switch(t,
         special = "Special",
         builtin = "Builtin",
         closure = "Closure",
         promise = "Promise",
         "LazyData")
}

entries <- list()
for (pkg in pkgs) {
  attached_env <- tryCatch(
    as.environment(paste0("package:", pkg)),
    error = function(e) NULL
  )
  attached_names <- if (is.null(attached_env)) {
    character(0)
  } else {
    ls(attached_env, all.names = TRUE)
  }
  exported_names <- if (pkg == "base") {
    ls(baseenv(), all.names = TRUE)
  } else {
    getNamespaceExports(pkg)
  }
  ns <- asNamespace(pkg)
  lazy_names <- if (!is.null(ns$.__NAMESPACE__.$lazydata)) {
    ls(ns$.__NAMESPACE__.$lazydata, all.names = TRUE)
  } else {
    character(0)
  }

  all_names <- sort(unique(c(attached_names, exported_names)))
  env <- if (pkg == "base") baseenv() else ns
  for (sym in all_names) {
    entries[[length(entries) + 1L]] <- list(
      symbol = sym,
      package = pkg,
      symbol_kind = symbol_kind_of(sym, pkg, lazy_names, env, attached_env),
      exported = sym %in% exported_names,
      attached = sym %in% attached_names
    )
  }
}

# Deterministic ordering by (package, symbol).
ord <- order(vapply(entries, `[[`, "", "package"),
             vapply(entries, `[[`, "", "symbol"))
entries <- entries[ord]

json_quote <- function(s) paste0('"', json_escape(s), '"')
json_bool <- function(b) if (b) "true" else "false"

lines <- c(
  "{",
  paste0('  "schema_version": "xr.base_manifest.v1",'),
  paste0('  "packages": [',
         paste(vapply(pkgs, json_quote, ""), collapse = ", "),
         "],"),
  '  "entries": ['
)
entry_lines <- vapply(entries, function(e) {
  paste0(
    '    {"symbol": ', json_quote(e$symbol),
    ', "package": ', json_quote(e$package),
    ', "symbol_kind": ', json_quote(e$symbol_kind),
    ', "exported": ', json_bool(e$exported),
    ', "attached": ', json_bool(e$attached), "}"
  )
}, "")
lines <- c(lines,
           paste(entry_lines, collapse = ",\n"),
           "  ]",
           "}")

dir.create(dirname(out_path), recursive = TRUE, showWarnings = FALSE)
writeLines(lines, out_path, useBytes = TRUE)
cat(sprintf("wrote %d entries to %s\n", length(entries), out_path))
