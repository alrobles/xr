//! Out-of-process differential oracle against external `Rscript` (ADR-003).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Locates `Rscript` across `XR_RSCRIPT`, `PATH`, Windows CRAN/Registry roots, and macOS/POSIX paths.
#[must_use]
pub fn find_system_rscript() -> Option<PathBuf> {
    xr_worker::find_rscript_bin()
}

/// Parses `source` out-of-process with `Rscript --vanilla` and returns the top-level expression count.
pub fn parse_expression_count(rscript: &Path, source: &str) -> anyhow::Result<usize> {
    let dir = tempfile::tempdir()?;
    let target = dir.path().join("oracle.R");
    fs::write(&target, source)?;

    let mut cmd = Command::new(rscript);
    cmd.env_clear();
    for key in xr_worker::allowed_worker_env_keys() {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    let out = cmd
        .arg("--vanilla")
        .arg("-e")
        .arg("args <- commandArgs(trailingOnly = TRUE); exprs <- parse(file = args[1], keep.source = TRUE); cat(length(exprs))")
        .arg(&target)
        .output()?;

    anyhow::ensure!(
        out.status.success(),
        "Rscript parse failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count_str = String::from_utf8(out.stdout)?;
    Ok(count_str.trim().parse::<usize>()?)
}

#[derive(Debug, Clone)]
pub struct CranCorpusExtraction {
    pub installed_requested: usize,
    pub requested_total: usize,
    pub used_base_fallback: bool,
    pub examples: Vec<(String, String)>,
}

/// Extracts runnable Rd example scripts from installed CRAN packages via out-of-process `Rscript`.
pub fn extract_cran_package_examples(
    rscript: &Path,
    packages: &[&str],
    max_per_pkg: usize,
) -> anyhow::Result<Vec<(String, String)>> {
    Ok(extract_cran_package_examples_with_meta(rscript, packages, max_per_pkg, true)?.examples)
}

/// Extracts runnable Rd examples while reporting installed CRAN coverage and whether
/// base-R fallback was used (failing if `allow_base_fallback == false` and `< 10` CRAN pkgs exist).
pub fn extract_cran_package_examples_with_meta(
    rscript: &Path,
    packages: &[&str],
    max_per_pkg: usize,
    allow_base_fallback: bool,
) -> anyhow::Result<CranCorpusExtraction> {
    let r_script = r#"
args <- commandArgs(trailingOnly = TRUE)
max_per <- as.integer(args[1L])
allow_fb <- identical(args[2L], "1")
pkgs <- args[-(1:2)]
inst <- rownames(installed.packages())
avail <- intersect(pkgs, inst)
installed_cnt <- length(avail)
used_fb <- 0L
if (installed_cnt < 10L) {
  if (!allow_fb) {
    stop(sprintf("strict CRAN corpus requires >=10 installed CRAN packages, found %d", installed_cnt))
  }
  used_fb <- 1L
  avail <- unique(c(avail, "stats", "utils", "datasets", "graphics", "grDevices", "methods", "grid"))
  max_per <- 40L
}
if (used_fb == 0L && installed_cnt * max_per < 160L) {
  max_per <- as.integer(ceiling(160 / max(installed_cnt, 1L)))
}
cat(sprintf("META\t%d\t%d\t%d\n", installed_cnt, length(pkgs), used_fb))
hex_enc <- function(txt) {
  raw_bytes <- charToRaw(enc2utf8(paste(txt, collapse = "\n")))
  paste(sprintf("%02x", as.integer(raw_bytes)), collapse = "")
}
for (pkg in avail) {
  db <- tryCatch(tools::Rd_db(pkg), error = function(e) NULL)
  if (is.null(db)) next
  cnt <- 0L
  for (nm in names(db)) {
    if (cnt >= max_per) break
    tc <- textConnection("rd_buf", open = "w", local = TRUE)
    ok <- tryCatch({
      tools::Rd2ex(db[[nm]], out = tc, commentDontrun = TRUE, commentDonttest = TRUE)
      TRUE
    }, error = function(e) FALSE)
    close(tc)
    if (!ok || length(rd_buf) == 0L) next
    code <- paste(rd_buf, collapse = "\n")
    if (!nzchar(trimws(code))) next
    parsed_ok <- tryCatch({
      exprs <- parse(text = code, keep.source = FALSE)
      length(exprs) > 0L
    }, error = function(e) FALSE)
    if (!parsed_ok) next
    cat(sprintf("%s/%s\t%s\n", pkg, nm, hex_enc(code)))
    cnt <- cnt + 1L
  }
}
"#;
    let mut script_file = tempfile::Builder::new().suffix(".R").tempfile()?;
    script_file.write_all(r_script.as_bytes())?;
    script_file.flush()?;
    let mut cmd = Command::new(rscript);
    cmd.env_clear();
    for key in xr_worker::allowed_worker_env_keys() {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    let out = cmd
        .arg("--vanilla")
        .arg(script_file.path())
        .arg(max_per_pkg.to_string())
        .arg(if allow_base_fallback { "1" } else { "0" })
        .args(packages)
        .output()?;
    anyhow::ensure!(
        out.status.success(),
        "Rscript Rd extraction failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut installed_requested = 0usize;
    let mut requested_total = packages.len();
    let mut used_base_fallback = false;
    let mut examples = Vec::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("META\t") {
            let parts: Vec<&str> = rest.split('\t').collect();
            if parts.len() == 3 {
                installed_requested = parts[0].parse().unwrap_or(0);
                requested_total = parts[1].parse().unwrap_or(packages.len());
                used_base_fallback = parts[2] == "1";
            }
            continue;
        }
        let Some((label, hex_code)) = line.split_once('\t') else {
            continue;
        };
        let bytes = (0..hex_code.len())
            .step_by(2)
            .filter_map(|i| {
                hex_code
                    .get(i..i + 2)
                    .and_then(|b| u8::from_str_radix(b, 16).ok())
            })
            .collect::<Vec<u8>>();
        if let Ok(code) = String::from_utf8(bytes) {
            examples.push((label.to_string(), code));
        }
    }
    Ok(CranCorpusExtraction {
        installed_requested,
        requested_total,
        used_base_fallback,
        examples,
    })
}
