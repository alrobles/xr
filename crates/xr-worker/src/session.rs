//! Persistent out-of-process `Rscript --vanilla` worker (`ADR-003`: 0% `libR`)
//! with `Command::env_clear()`, `worker_generation`, `.xr -> .R` live evaluation,
//! and `PROMSXP`-safe `.GlobalEnv` inspection.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use std::time::Instant;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use xr_transpile::transpile_xr_to_r;

use crate::data::{
    DataFramePage, WorkerProvenance, parse_provenance_response, parse_slice_response,
};
use crate::r_locator::{allowed_worker_env_keys, find_rscript_bin};

const WORKER_BOOTSTRAP_R: &str = r##"
local({
options(
  help_type = "text",
  menu.graphics = FALSE,
  chmhelp = FALSE,
  browser = "false",
  pager = function(files, header, title, delete.file) {
    for (f in files) {
      if (file.exists(f)) {
        txt <- readLines(f, warn = FALSE, encoding = "UTF-8")
        txt <- gsub(".\b", "", txt, perl = TRUE)
        cat(paste(txt, collapse = "\n"), "\n", sep = "")
      }
    }
    if (isTRUE(delete.file)) unlink(files)
  }
)
.xr_hex_encode <- function(txt) {
  raw_bytes <- charToRaw(enc2utf8(paste(txt, collapse = "\n")))
  paste(sprintf("%02x", as.integer(raw_bytes)), collapse = "")
}
.xr_hex_decode <- function(hex_str) {
  if (!nzchar(hex_str)) return("")
  pairs <- substring(hex_str, seq(1L, nchar(hex_str), by = 2L), seq(2L, nchar(hex_str), by = 2L))
  rawToChar(as.raw(strtoi(pairs, 16L)))
}
.xr_safe_env <- new.env(parent = emptyenv())
.xr_safe_env$evaluated <- character(0)
.xr_has_rlang <- requireNamespace("rlang", quietly = TRUE)

.xr_eval_target_name <- function(expr) {
  if (!is.call(expr) || length(expr) < 2L) return(NULL)
  op <- as.character(expr[[1L]])[1L]
  if (op %in% c("<-", "=")) {
    lhs <- expr[[2L]]
    if (is.symbol(lhs)) return(list(name = as.character(lhs), eager = TRUE))
  } else if (op %in% c("delayedAssign", "makeActiveBinding")) {
    arg <- expr[[2L]]
    if (is.character(arg) && length(arg) == 1L) return(list(name = arg, eager = FALSE))
    if (is.symbol(arg)) return(list(name = as.character(arg), eager = FALSE))
  }
  NULL
}

.xr_plot_state <- new.env(parent = emptyenv())
.xr_plot_state$opened <- FALSE
.xr_plot_state$tf <- ""
.xr_plot_state$kind <- ""
options(device = function(...) {
  tf <- tempfile(pattern = "xr_plot_", fileext = ".svg")
  before_dev <- grDevices::dev.cur()
  if (requireNamespace("svglite", quietly = TRUE)) {
    suppressWarnings(tryCatch(svglite::svglite(file = tf, width = 7, height = 4.6, bg = "#ffffff"), error = function(e) NULL))
  }
  if (grDevices::dev.cur() <= before_dev && !identical(.Platform$OS.type, "windows") && isTRUE(capabilities("cairo"))) {
    suppressWarnings(tryCatch(grDevices::svg(filename = tf, width = 7, height = 4.6, bg = "#ffffff"), error = function(e) NULL))
  }
  if (grDevices::dev.cur() > before_dev) {
    tryCatch(grDevices::dev.control(displaylist = "enable"), error = function(e) NULL)
    .xr_plot_state$tf <- tf
    .xr_plot_state$kind <- "svg"
    .xr_plot_state$opened <- TRUE
  } else {
    tf_pdf <- tempfile(pattern = "xr_plot_", fileext = ".pdf")
    suppressWarnings(tryCatch(grDevices::pdf(file = tf_pdf, width = 7, height = 4.6, bg = "#ffffff", compress = FALSE, colormodel = "rgb", useKerning = FALSE, useDingbats = FALSE), error = function(e) NULL))
    if (grDevices::dev.cur() > before_dev) {
      tryCatch(grDevices::dev.control(displaylist = "enable"), error = function(e) NULL)
      .xr_plot_state$tf <- tf_pdf
      .xr_plot_state$kind <- "pdf"
      .xr_plot_state$opened <- TRUE
    }
  }
})

.xr_con <- file("stdin", open = "r")
while (TRUE) {
  line <- readLines(.xr_con, n = 1L, warn = FALSE)
  if (length(line) == 0L) break
  parts <- strsplit(line, "\t", fixed = TRUE)[[1L]]
  cmd <- parts[1L]
  req_id <- if (length(parts) >= 2L) parts[2L] else "0"
  payload_hex <- if (length(parts) >= 3L) parts[3L] else ""
  if (identical(cmd, "QUIT")) break

  if (identical(cmd, "EVAL")) {
    code <- .xr_hex_decode(payload_hex)
    err_msg <- NULL
    err_loc <- ""
    out_lines <- character(0)
    svg_text <- ""
    .xr_plot_state$opened <- FALSE
    .xr_plot_state$tf <- ""
    .xr_plot_state$kind <- ""
    res <- tryCatch({
      out_lines <- capture.output({
        exprs <- parse(text = code, keep.source = TRUE)
        withCallingHandlers({
          for (e in exprs) {
            tgt <- .xr_eval_target_name(e)
            if (!is.null(tgt)) {
              .xr_safe_env$evaluated <- setdiff(.xr_safe_env$evaluated, tgt$name)
            }
            val <- withVisible(eval(e, envir = .GlobalEnv))
            if (isTRUE(val$visible)) print(val$value)
            if (!is.null(tgt) && isTRUE(tgt$eager)) {
              .xr_safe_env$evaluated <- unique(c(.xr_safe_env$evaluated, tgt$name))
            }
          }
        }, error = function(e) {
          calls <- sys.calls()
          for (ci in rev(seq_along(calls))) {
            sr <- attr(calls[[ci]], "srcref")
            if (!is.null(sr)) {
              fn <- tryCatch(getSrcFilename(sr, full.names = FALSE), error = function(ex) "")
              ln <- tryCatch(getSrcLocation(sr, "line"), error = function(ex) 1L)
              cl <- tryCatch(getSrcLocation(sr, "column"), error = function(ex) 1L)
              ct <- paste(deparse(calls[[ci]]), collapse = " ")
              err_loc <<- sprintf(" [srcref %s:%d:%d call=%s]", if (length(fn) && nzchar(fn[1L])) fn[1L] else "<eval>", as.integer(ln[1L]), as.integer(cl[1L]), substr(ct, 1L, 120L))
              break
            }
          }
        })
      })
      .xr_safe_env$evaluated <- intersect(.xr_safe_env$evaluated, ls(envir = .GlobalEnv, all.names = TRUE))
      TRUE
    }, interrupt = function(c) {
      .xr_safe_env$evaluated <- intersect(.xr_safe_env$evaluated, ls(envir = .GlobalEnv, all.names = TRUE))
      err_msg <<- "Cómputo interrumpido por el usuario (SIGINT)"
      FALSE
    }, error = function(e) {
      .xr_safe_env$evaluated <- intersect(.xr_safe_env$evaluated, ls(envir = .GlobalEnv, all.names = TRUE))
      partial <- if (length(out_lines) > 0L) paste0(" | stdout: ", paste(out_lines, collapse = "\n")) else ""
      err_msg <<- paste0(conditionMessage(e), err_loc, partial)
      FALSE
    })
    if (isTRUE(.xr_plot_state$opened)) {
      has_plot <- tryCatch(!is.null(recordPlot()[[1L]]), error = function(e) FALSE)
      tryCatch(dev.off(), error = function(e) NULL)
      if (isTRUE(has_plot) && nzchar(.xr_plot_state$tf) && file.exists(.xr_plot_state$tf)) {
        if (identical(.xr_plot_state$kind, "svg")) {
          svg_text <- .xr_hex_encode(paste(readLines(.xr_plot_state$tf, warn = FALSE, encoding = "UTF-8"), collapse = "\n"))
        } else {
          raw_pdf <- readBin(.xr_plot_state$tf, "raw", n = file.info(.xr_plot_state$tf)$size)
          svg_text <- paste(sprintf("%02x", as.integer(raw_pdf)), collapse = "")
        }
      }
      if (nzchar(.xr_plot_state$tf) && file.exists(.xr_plot_state$tf)) unlink(.xr_plot_state$tf)
      .xr_plot_state$opened <- FALSE
      .xr_plot_state$tf <- ""
      .xr_plot_state$kind <- ""
    }
    if (isTRUE(res)) {
      cat(sprintf("XR_OK\t%s\t%s\t%s\n", req_id, .xr_hex_encode(paste(out_lines, collapse = "\n")), svg_text))
    } else {
      cat(sprintf("XR_ERR\t%s\t%s\n", req_id, .xr_hex_encode(err_msg)))
    }
    flush(stdout())
  } else if (identical(cmd, "INSPECT")) {
    nms <- ls(envir = .GlobalEnv, all.names = FALSE)
    rows <- character(0)
    for (nm in nms) {
      is_act <- tryCatch(base::bindingIsActive(nm, .GlobalEnv), error = function(e) FALSE)
      if (isTRUE(is_act)) {
        rows <- c(rows, paste(nm, "active_binding", "FALSE", "-", sep = "|"))
        next
      }
      if (.xr_has_rlang) {
        is_lazy <- tryCatch(isTRUE(rlang::env_binding_are_lazy(.GlobalEnv, nm)[[1L]]), error = function(e) TRUE)
        if (isTRUE(is_lazy)) {
          rows <- c(rows, paste(nm, "unevaluated_promise", "FALSE", "-", sep = "|"))
          next
        }
        val <- get(nm, envir = .GlobalEnv, inherits = FALSE)
        rows <- c(rows, paste(nm, paste(class(val), collapse = "/"), "FALSE", typeof(val), sep = "|"))
      } else if (nm %in% .xr_safe_env$evaluated) {
        val <- get(nm, envir = .GlobalEnv, inherits = FALSE)
        rows <- c(rows, paste(nm, paste(class(val), collapse = "/"), "FALSE", typeof(val), sep = "|"))
      } else {
        rows <- c(rows, paste(nm, "unverified_lazy", "FALSE", "-", sep = "|"))
      }
    }
    cat(sprintf("XR_OK\t%s\t%s\n", req_id, .xr_hex_encode(paste(rows, collapse = "\n"))))
    flush(stdout())
  } else if (identical(cmd, "SLICE")) {
    spec <- strsplit(.xr_hex_decode(payload_hex), "\t", fixed = TRUE)[[1L]]
    nm <- spec[1L]
    offset <- max(0L, as.integer(spec[2L]))
    limit <- min(500L, max(1L, as.integer(spec[3L])))
    prefer_shm <- length(spec) >= 4L && identical(spec[4L], "1")
    slice_err <- NULL
    slice_out <- tryCatch({
      in_global <- exists(nm, envir = .GlobalEnv, inherits = FALSE)
      if (isTRUE(in_global)) {
        if (isTRUE(tryCatch(base::bindingIsActive(nm, .GlobalEnv), error = function(e) FALSE))) {
          stop("refusing to force active binding")
        }
        if (.xr_has_rlang) {
          if (isTRUE(tryCatch(rlang::env_binding_are_lazy(.GlobalEnv, nm)[[1L]], error = function(e) TRUE))) {
            stop("refusing to force unevaluated promise")
          }
        } else if (!(nm %in% .xr_safe_env$evaluated)) {
          stop("refusing to force unverified lazy binding")
        }
      }
      val <- get(nm, envir = .GlobalEnv, inherits = TRUE)
      if (is.matrix(val)) val <- as.data.frame(val)
      if (!is.data.frame(val)) stop("binding is not a data.frame or matrix")
      nr <- nrow(val)
      nc <- ncol(val)
      transport <- "r-slice-page"
      lines <- sprintf("SLICE\t%d\t%d\t%s", nr, nc, transport)
      cnames <- colnames(val)
      if (is.null(cnames)) cnames <- paste0("V", seq_len(nc))
      for (j in seq_len(nc)) {
        lines <- c(lines, sprintf("COL\t%s\t%s", gsub("[\t\r\n]", " ", cnames[j]), paste(class(val[[j]]), collapse = "/")))
      }
      if (nr > 0L && offset < nr) {
        start_i <- offset + 1L
        end_i <- min(nr, offset + limit)
        sub_df <- val[seq.int(start_i, end_i), , drop = FALSE]
        col_strs <- lapply(seq_len(nc), function(j) {
          v <- as.character(sub_df[[j]])
          v[is.na(v)] <- "NA"
          gsub("[\t\r\n]", " ", v)
        })
        mat_rows <- do.call(cbind, col_strs)
        row_lines <- apply(mat_rows, 1L, function(r) paste(c("ROW", r), collapse = "\t"))
        lines <- c(lines, row_lines)
      }
      paste(lines, collapse = "\n")
    }, interrupt = function(c) {
      slice_err <<- "Cómputo SLICE interrumpido por el usuario (SIGINT)"
      NULL
    }, error = function(e) {
      slice_err <<- conditionMessage(e)
      NULL
    })
    if (is.null(slice_err)) {
      cat(sprintf("XR_OK\t%s\t%s\n", req_id, .xr_hex_encode(slice_out)))
    } else {
      cat(sprintf("XR_ERR\t%s\t%s\n", req_id, .xr_hex_encode(slice_err)))
    }
    flush(stdout())
  } else if (identical(cmd, "PROVENANCE")) {
    nss <- sort(loadedNamespaces())
    pkg_lines <- vapply(nss, function(p) {
      sprintf("PKG\t%s\t%s", p, as.character(getNamespaceVersion(p)))
    }, character(1))
    rk <- paste(RNGkind(), collapse = "/")
    rs <- if (exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)) {
      paste(as.character(get(".Random.seed", envir = .GlobalEnv, inherits = FALSE)), collapse = ",")
    } else {
      "NONE"
    }
    prov_lines <- c(
      sprintf("RVER\t%s", as.character(getRversion())),
      pkg_lines,
      sprintf("RNG_KIND\t%s", rk),
      sprintf("RNG_SEED\t%s", rs)
    )
    cat(sprintf("XR_OK\t%s\t%s\n", req_id, .xr_hex_encode(paste(prov_lines, collapse = "\n"))))
    flush(stdout())
  } else {
    cat(sprintf("XR_ERR\t%s\t%s\n", req_id, .xr_hex_encode(paste("unknown cmd:", cmd))))
    flush(stdout())
  }
}
})
"##;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerEvalReport {
    pub cell_id: String,
    pub worker_generation: u64,
    pub transpiled_r: String,
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub plots_svg: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkerBindingInfo {
    pub name: String,
    pub kind: String,
    pub forced: bool,
    pub r_typeof: String,
}

/// Lock-free handle allowing an async HTTP handler to interrupt or terminate an
/// active out-of-process `Rscript` worker without waiting on `Mutex<StudioEngine>`.
#[derive(Debug, Clone, Default)]
pub struct WorkerControlHandle {
    active_pid: Arc<AtomicU32>,
    in_eval: Arc<AtomicBool>,
}

impl WorkerControlHandle {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn active_pid(&self) -> u32 {
        self.active_pid.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn is_evaluating(&self) -> bool {
        self.in_eval.load(Ordering::SeqCst)
    }

    pub(crate) fn set_pid(&self, pid: u32) {
        self.active_pid.store(pid, Ordering::SeqCst);
    }

    pub(crate) fn set_evaluating(&self, val: bool) {
        self.in_eval.store(val, Ordering::SeqCst);
    }

    pub fn send_sigint(&self) -> anyhow::Result<bool> {
        self.send_signal("INT")
    }

    pub fn send_sigkill(&self) -> anyhow::Result<bool> {
        self.send_signal("KILL")
    }

    fn send_signal(&self, sig: &str) -> anyhow::Result<bool> {
        let pid = self.active_pid();
        if pid == 0 {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            let status = Command::new("kill")
                .env_clear()
                .args(["-s", sig, &pid.to_string()])
                .status()
                .with_context(|| format!("failed to send SIG{sig} to pid {pid}"))?;
            Ok(status.success())
        }
        #[cfg(windows)]
        {
            let _ = sig;
            let mut cmd = Command::new("taskkill");
            cmd.env_clear();
            for key in ["SystemRoot", "SYSTEMROOT", "WINDIR", "PATH"] {
                if let Some(val) = env::var_os(key) {
                    cmd.env(key, val);
                }
            }
            let status = cmd
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .status()
                .with_context(|| format!("failed to run taskkill for pid {pid}"))?;
            Ok(status.success())
        }
        #[cfg(all(not(unix), not(windows)))]
        {
            let _ = sig;
            Ok(false)
        }
    }
}

pub struct RWorkerSession {
    rscript_bin: PathBuf,
    _bootstrap_file: tempfile::NamedTempFile,
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr_lines: Arc<Mutex<Vec<String>>>,
    stderr_thread: Option<JoinHandle<()>>,
    control: WorkerControlHandle,
    next_req_id: u64,
    worker_generation: u64,
}

impl RWorkerSession {
    /// Spawns a persistent `Rscript --vanilla` worker using `Command::env_clear()`.
    pub fn spawn_from_path() -> anyhow::Result<Self> {
        Self::spawn_from_path_with_control(WorkerControlHandle::new())
    }

    pub fn spawn_from_path_with_control(control: WorkerControlHandle) -> anyhow::Result<Self> {
        let rscript = find_rscript_bin()
            .context("Rscript binary not found on PATH; cannot spawn xr-worker")?;
        Self::spawn_with_bin_and_control(&rscript, control)
    }

    pub fn spawn_with_bin(rscript_bin: &Path) -> anyhow::Result<Self> {
        Self::spawn_with_bin_and_control(rscript_bin, WorkerControlHandle::new())
    }

    pub fn spawn_with_bin_and_control(
        rscript_bin: &Path,
        control: WorkerControlHandle,
    ) -> anyhow::Result<Self> {
        let (bootstrap_file, child, stdin, stdout, stderr_lines, stderr_thread) =
            spawn_child(rscript_bin)?;
        control.set_pid(child.id());
        Ok(Self {
            rscript_bin: rscript_bin.to_path_buf(),
            _bootstrap_file: bootstrap_file,
            child,
            stdin: Some(stdin),
            stdout,
            stderr_lines,
            stderr_thread: Some(stderr_thread),
            control,
            next_req_id: 1,
            worker_generation: 1,
        })
    }

    #[must_use]
    pub fn control_handle(&self) -> WorkerControlHandle {
        self.control.clone()
    }

    #[must_use]
    pub const fn worker_generation(&self) -> u64 {
        self.worker_generation
    }

    /// Checks whether the worker child process has exited and respawns it if needed.
    pub fn ensure_alive(&mut self) -> anyhow::Result<()> {
        if self.stdin.is_none() || !matches!(self.child.try_wait(), Ok(None)) {
            self.restart()?;
        }
        Ok(())
    }

    /// Terminates and respawns the out-of-process R worker, incrementing `worker_generation`.
    pub fn restart(&mut self) -> anyhow::Result<u64> {
        self.control.set_evaluating(false);
        self.control.set_pid(0);
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "QUIT\t0\t");
            let _ = stdin.flush();
        }
        terminate_worker_child(&mut self.child);
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
        let (bootstrap_file, child, stdin, stdout, stderr_lines, stderr_thread) =
            spawn_child(&self.rscript_bin)?;
        self.control.set_pid(child.id());
        self._bootstrap_file = bootstrap_file;
        self.child = child;
        self.stdin = Some(stdin);
        self.stdout = stdout;
        self.stderr_lines = stderr_lines;
        self.stderr_thread = Some(stderr_thread);
        self.worker_generation = self.worker_generation.saturating_add(1);
        Ok(self.worker_generation)
    }

    /// Transpiles `.xr` -> `.R` and evaluates the cell inside `.GlobalEnv`.
    pub fn eval_cell(
        &mut self,
        cell_id: &str,
        xr_source: &str,
    ) -> anyhow::Result<WorkerEvalReport> {
        let transpiled_r = transpile_xr_to_r(xr_source).map_err(|errs| {
            anyhow::anyhow!(
                "parse errors in cell '{cell_id}': {}",
                errs.into_iter()
                    .map(|e| e.message)
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        })?;
        self.drain_stderr();
        let (stdout, svg) = self.roundtrip_eval("EVAL", &transpiled_r)?;
        let stderr = self.drain_stderr();
        let plots_svg = if svg.trim().is_empty() {
            Vec::new()
        } else {
            vec![svg]
        };
        Ok(WorkerEvalReport {
            cell_id: cell_id.to_string(),
            worker_generation: self.worker_generation,
            transpiled_r,
            stdout,
            stderr,
            plots_svg,
        })
    }

    fn drain_stderr(&self) -> String {
        if let Ok(mut buf) = self.stderr_lines.lock() {
            let joined = buf.join("\n");
            buf.clear();
            joined
        } else {
            String::new()
        }
    }

    /// Lists `.GlobalEnv` bindings without forcing unevaluated `delayedAssign` promises
    /// or `makeActiveBinding` thunks.
    pub fn inspect_env(&mut self) -> anyhow::Result<Vec<WorkerBindingInfo>> {
        let raw = self.roundtrip("INSPECT", "")?;
        let mut out = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('|').collect();
            if parts.len() == 4 {
                out.push(WorkerBindingInfo {
                    name: parts[0].to_string(),
                    kind: parts[1].to_string(),
                    forced: parts[2] == "TRUE",
                    r_typeof: parts[3].to_string(),
                });
            }
        }
        Ok(out)
    }

    /// Returns a paginated slice (`<= 500` rows) of a `.GlobalEnv` or attached `data.frame`/`matrix`
    /// without forcing `delayedAssign` or `makeActiveBinding` promises.
    pub fn slice_dataframe(
        &mut self,
        binding: &str,
        offset: usize,
        limit: usize,
        prefer_shm: bool,
    ) -> anyhow::Result<DataFramePage> {
        let clamped_limit = limit.clamp(1, 500);
        let payload = format!(
            "{binding}\t{offset}\t{clamped_limit}\t{}",
            usize::from(prefer_shm)
        );
        let t0 = Instant::now();
        let raw = self.roundtrip("SLICE", &payload)?;
        let query_us = t0.elapsed().as_micros();
        parse_slice_response(binding, offset, clamped_limit, &raw, query_us)
    }

    /// Captures the live R session's version, loaded packages, and `.Random.seed` provenance.
    pub fn provenance(&mut self) -> anyhow::Result<WorkerProvenance> {
        let raw = self.roundtrip("PROVENANCE", "")?;
        parse_provenance_response(&raw)
    }

    fn roundtrip(&mut self, cmd: &str, payload: &str) -> anyhow::Result<String> {
        self.roundtrip_eval(cmd, payload).map(|(out, _)| out)
    }

    fn roundtrip_eval(&mut self, cmd: &str, payload: &str) -> anyhow::Result<(String, String)> {
        struct EvalFlagGuard(WorkerControlHandle);
        impl Drop for EvalFlagGuard {
            fn drop(&mut self) {
                self.0.set_evaluating(false);
            }
        }
        self.control.set_evaluating(true);
        let _eval_guard = EvalFlagGuard(self.control.clone());
        let req_id = self.next_req_id;
        self.next_req_id += 1;
        let encoded = hex::encode(payload.as_bytes());
        let stdin = self.stdin.as_mut().context("xr-worker stdin closed")?;
        if let Err(err) = writeln!(stdin, "{cmd}\t{req_id}\t{encoded}").and_then(|()| stdin.flush())
        {
            self.stdin.take();
            return Err(err.into());
        }

        let mut trimmed = String::new();
        for _ in 0..256 {
            let mut line = String::new();
            let n = match self.stdout.read_line(&mut line) {
                Ok(n) => n,
                Err(err) => {
                    self.stdin.take();
                    return Err(err.into());
                }
            };
            if n == 0 {
                self.stdin.take();
                bail!(
                    "xr-worker (gen {}) exited unexpectedly",
                    self.worker_generation
                );
            }
            let cand = line.trim_end_matches(&['\r', '\n'][..]);
            if cand.starts_with("XR_OK\t") || cand.starts_with("XR_ERR\t") {
                trimmed = cand.to_string();
                break;
            }
        }
        if trimmed.is_empty() {
            bail!("xr-worker protocol line not received");
        }
        let parts: Vec<&str> = trimmed.split('\t').collect();
        if parts.len() < 3 {
            bail!("malformed xr-worker response: {trimmed}");
        }
        let bytes = hex::decode(parts[2]).context("invalid hex in xr-worker response")?;
        let decoded = String::from_utf8_lossy(&bytes).to_string();
        let extra = if parts.len() >= 4 && !parts[3].is_empty() {
            let extra_bytes = hex::decode(parts[3]).context("invalid hex in xr-worker plot")?;
            if extra_bytes.starts_with(b"%PDF-") {
                crate::pdf_svg::pdf_uncompressed_to_svg(&extra_bytes)?
            } else {
                String::from_utf8_lossy(&extra_bytes).to_string()
            }
        } else {
            String::new()
        };
        if parts[0] == "XR_OK" {
            Ok((decoded, extra))
        } else {
            bail!("xr-worker R error: {decoded}");
        }
    }
}

impl Drop for RWorkerSession {
    fn drop(&mut self) {
        self.control.set_evaluating(false);
        self.control.set_pid(0);
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "QUIT\t0\t");
            let _ = stdin.flush();
        }
        terminate_worker_child(&mut self.child);
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

fn terminate_worker_child(child: &mut Child) {
    #[cfg(windows)]
    {
        if matches!(child.try_wait(), Ok(None)) {
            let pid = child.id();
            let mut cmd = Command::new("taskkill");
            cmd.env_clear();
            for key in ["SystemRoot", "SYSTEMROOT", "WINDIR", "PATH"] {
                if let Some(val) = env::var_os(key) {
                    cmd.env(key, val);
                }
            }
            let _ = cmd.args(["/PID", &pid.to_string(), "/T", "/F"]).status();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

type SpawnedWorker = (
    tempfile::NamedTempFile,
    Child,
    ChildStdin,
    BufReader<ChildStdout>,
    Arc<Mutex<Vec<String>>>,
    JoinHandle<()>,
);

fn spawn_child(rscript_bin: &Path) -> anyhow::Result<SpawnedWorker> {
    let mut bootstrap_file = tempfile::Builder::new()
        .prefix("xr_worker_")
        .suffix(".R")
        .tempfile()
        .context("failed to create xr-worker bootstrap tempfile")?;
    bootstrap_file.write_all(WORKER_BOOTSTRAP_R.as_bytes())?;
    bootstrap_file.flush()?;

    let mut cmd = Command::new(rscript_bin);
    cmd.env_clear();
    for key in allowed_worker_env_keys() {
        if let Some(val) = env::var_os(key) {
            cmd.env(key, val);
        }
    }
    let mut child = cmd
        .arg("--vanilla")
        .arg(bootstrap_file.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to spawn {}", rscript_bin.display()))?;

    let stdin = child.stdin.take().context("missing child stdin")?;
    let stdout = BufReader::new(child.stdout.take().context("missing child stdout")?);
    let stderr = child.stderr.take().context("missing child stderr")?;
    let stderr_lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let stderr_sink = Arc::clone(&stderr_lines);
    let stderr_thread = std::thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for line in reader.lines().map_while(Result::ok) {
            if let Ok(mut buf) = stderr_sink.lock() {
                if buf.len() >= 128 {
                    buf.remove(0);
                }
                buf.push(line);
            }
        }
    });
    Ok((
        bootstrap_file,
        child,
        stdin,
        stdout,
        stderr_lines,
        stderr_thread,
    ))
}

#[cfg(test)]
mod tests {
    use super::RWorkerSession;

    #[test]
    fn lazy_graphics_device_skips_svg_for_non_plots_and_renders_svg_on_plot() {
        let Ok(mut sess) = RWorkerSession::spawn_from_path() else {
            return;
        };
        let non_plot = sess
            .eval_cell("c1", "x <- 1 + 1; paste0('devs=', length(dev.list()))")
            .expect("eval non_plot");
        assert!(non_plot.plots_svg.is_empty(), "non-plot must not open SVG");
        assert!(
            non_plot.stdout.contains("devs=0"),
            "expected zero open devices, got: {}",
            non_plot.stdout
        );

        let with_plot = sess.eval_cell("c2", "plot(1:4, 1:4)").expect("eval plot");
        assert!(
            with_plot
                .plots_svg
                .first()
                .is_some_and(|s| s.contains("<svg")
                    && !s.contains("pdf-fallback")
                    && (s.contains("<path") || s.contains("<polyline") || s.contains("<circle"))),
            "expected vector <svg output on plot()"
        );
    }
}
