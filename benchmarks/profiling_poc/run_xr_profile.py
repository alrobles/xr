#!/usr/bin/env python3
"""Comprehensive empirical profiling suite (P1-P4) for the xr ecosystem."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
from profile_helpers import (  # noqa: E402
    profile_failed_packages,
    profile_working_packages,
    run_hyperfine_median,
    sanitize_text,
)

W1_HEADLESS_R = r"""
.libPaths(c("__XR_LIB__", .libPaths()))
suppressPackageStartupMessages(library(ucminfrust.xr))
compiler::enableJIT(3)
set.seed(42L)
n_sites <- 15000L; p <- 6L
X_raw <- matrix(rnorm(n_sites * p), nrow = n_sites, ncol = p)
cols <- list(rep(1.0, n_sites))
for (j in seq_len(p)) cols[[length(cols) + 1L]] <- X_raw[, j]
for (j in seq_len(p)) cols[[length(cols) + 1L]] <- X_raw[, j]^2
for (j in seq_len(p - 1L)) for (k in (j + 1L):p) cols[[length(cols) + 1L]] <- X_raw[, j] * X_raw[, k]
X_feat <- do.call(cbind, cols)
d <- ncol(X_feat)
beta_true <- seq(-0.3, 0.3, length.out = d)
eta_true <- as.vector(X_feat %*% beta_true)
y <- rbinom(n_sites, 1L, 1.0 / (1.0 + exp(-eta_true)))
l2 <- 1e-3
fn <- function(par) {
  eta <- as.vector(X_feat %*% par)
  sp <- ifelse(eta >= 0, eta + log1p(exp(-eta)), log1p(exp(eta)))
  mean(sp - y * eta) + 0.5 * l2 * sum(par * par)
}
gr <- function(par) {
  eta <- as.vector(X_feat %*% par)
  prob <- ifelse(eta >= 0, 1.0 / (1.0 + exp(-eta)), { ep <- exp(eta); ep / (1.0 + ep) })
  as.vector(crossprod(X_feat, prob - y)) / n_sites + l2 * par
}
res <- ucminfrust.xr::ucminf(rep(0.0, d), fn, gr, control = list(grtol = 1e-7, xtol = 1e-12, stepmax = 1.0, maxeval = 500L))
cat(sprintf("W1_OK %.10f %d\n", res$value, res$info[["neval"]]))
"""

W3A_BENCH_RS = r"""
use std::time::Instant;
use ucminfrust::core::{Control, required_work_len_v2, ucminf_optimize};
use ucminfrust::objectives::ecodemo_sdm_nll_fg;

#[inline]
fn build_row_major_xfeat(env_col_major: &[f64], n_sites: usize, p: usize) -> Vec<f64> {
    let d = 1 + 2 * p + p * (p - 1) / 2;
    let mut feat = vec![0.0_f64; n_sites * d];
    for i in 0..n_sites {
        let row = &mut feat[i * d..(i + 1) * d];
        row[0] = 1.0;
        for j in 0..p {
            let e = env_col_major[j * n_sites + i];
            row[1 + j] = e;
            row[1 + p + j] = e * e;
        }
        let mut idx = 1 + 2 * p;
        for j in 0..p {
            let ej = env_col_major[j * n_sites + i];
            for k in (j + 1)..p {
                row[idx] = ej * env_col_major[k * n_sites + i];
                idx += 1;
            }
        }
    }
    feat
}

fn sdm_v1_hoisted(x: &[f64], g: &mut [f64], env: &[f64], n_sites: usize, p: usize, y: &[f64], l2: f64) -> f64 {
    let d = x.len();
    g[..d].fill(0.0);
    let b0 = x[0];
    let lin = &x[1..1 + p];
    let quad = &x[1 + p..1 + 2 * p];
    let inter = &x[1 + 2 * p..d];
    let mut nll = 0.0_f64;
    let mut e_site = [0.0_f64; 6];

    for i in 0..n_sites {
        for j in 0..p {
            e_site[j] = unsafe { *env.get_unchecked(j * n_sites + i) };
        }
        let mut eta = b0;
        for j in 0..p {
            let e = e_site[j];
            eta += lin[j] * e + quad[j] * (e * e);
        }
        let mut idx = 0usize;
        for j in 0..p {
            let ej = e_site[j];
            for k in (j + 1)..p {
                eta += inter[idx] * ej * e_site[k];
                idx += 1;
            }
        }
        let (sp, prob) = if eta >= 0.0 {
            let em = (-eta).exp();
            (eta + em.ln_1p(), 1.0 / (1.0 + em))
        } else {
            let ep = eta.exp();
            (ep.ln_1p(), ep / (1.0 + ep))
        };
        let yi = y[i];
        nll += sp - yi * eta;
        let d_eta = prob - yi;
        g[0] += d_eta;
        for j in 0..p {
            let e = e_site[j];
            g[1 + j] += d_eta * e;
            g[1 + p + j] += d_eta * (e * e);
        }
        let mut idx_g = 1 + 2 * p;
        for j in 0..p {
            let ej = e_site[j];
            for k in (j + 1)..p {
                g[idx_g] += d_eta * ej * e_site[k];
                idx_g += 1;
            }
        }
    }
    let inv_n = 1.0 / (n_sites as f64);
    nll *= inv_n;
    for j in 0..d {
        nll += 0.5 * l2 * x[j] * x[j];
        g[j] = g[j] * inv_n + l2 * x[j];
    }
    nll
}

fn sdm_v2_rowmajor(x: &[f64], g: &mut [f64], feat: &[f64], n_sites: usize, d: usize, y: &[f64], l2: f64) -> f64 {
    g[..d].fill(0.0);
    let mut nll = 0.0_f64;
    for i in 0..n_sites {
        let row = &feat[i * d..(i + 1) * d];
        let mut eta = 0.0_f64;
        for j in 0..d {
            eta += row[j] * x[j];
        }
        let (sp, prob) = if eta >= 0.0 {
            let em = (-eta).exp();
            (eta + em.ln_1p(), 1.0 / (1.0 + em))
        } else {
            let ep = eta.exp();
            (ep.ln_1p(), ep / (1.0 + ep))
        };
        let yi = y[i];
        nll += sp - yi * eta;
        let d_eta = prob - yi;
        for j in 0..d {
            g[j] += d_eta * row[j];
        }
    }
    let inv_n = 1.0 / (n_sites as f64);
    nll *= inv_n;
    for j in 0..d {
        nll += 0.5 * l2 * x[j] * x[j];
        g[j] = g[j] * inv_n + l2 * x[j];
    }
    nll
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = vals.len();
    if n % 2 == 1 { vals[n / 2] } else { 0.5 * (vals[n / 2 - 1] + vals[n / 2]) }
}

fn main() {
    let n_sites = 25000usize;
    let p = 6usize;
    let d = 28usize;
    let l2 = 1e-3_f64;
    let mut seed: u64 = 42;
    let mut next_u = || -> f64 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let u = ((seed >> 11) as f64) / ((1u64 << 53) as f64);
        (u - 0.5) * 2.0
    };
    let env: Vec<f64> = (0..n_sites * p).map(|_| next_u()).collect();
    let y: Vec<f64> = (0..n_sites).map(|_| if next_u() > 0.1 { 1.0 } else { 0.0 }).collect();
    let feat = build_row_major_xfeat(&env, n_sites, p);
    let starts: Vec<Vec<f64>> = (1..=25).map(|k| vec![0.02 * ((k as f64) - 13.0); d]).collect();

    let ctrl = Control { maxeval: 500, grtol: 1e-7, xtol: 1e-12, stepmax: 1.0, has_invh: false };
    let wlen = required_work_len_v2(d).unwrap();
    let mut work = vec![0.0_f64; wlen];
    let mut max_diff_v1 = 0.0_f64;
    let mut max_diff_v2 = 0.0_f64;
    for s in &starts {
        work.fill(0.0);
        work[..d].copy_from_slice(s);
        let r0 = ucminf_optimize(d, &mut work, &ctrl, &mut |x, g| {
            ecodemo_sdm_nll_fg(x, g, &env, n_sites, p, &y, l2)
        });
        work.fill(0.0);
        work[..d].copy_from_slice(s);
        let r1 = ucminf_optimize(d, &mut work, &ctrl, &mut |x, g| {
            sdm_v1_hoisted(x, g, &env, n_sites, p, &y, l2)
        });
        work.fill(0.0);
        work[..d].copy_from_slice(s);
        let r2 = ucminf_optimize(d, &mut work, &ctrl, &mut |x, g| {
            sdm_v2_rowmajor(x, g, &feat, n_sites, d, &y, l2)
        });
        max_diff_v1 = max_diff_v1.max((r0.f - r1.f).abs());
        max_diff_v2 = max_diff_v2.max((r0.f - r2.f).abs());
    }

    let mut t_v0 = Vec::with_capacity(11);
    let mut t_v1 = Vec::with_capacity(11);
    let mut t_v2 = Vec::with_capacity(11);
    for r in 0..13 {
        let a = Instant::now();
        for s in &starts {
            work.fill(0.0);
            work[..d].copy_from_slice(s);
            let _ = ucminf_optimize(d, &mut work, &ctrl, &mut |x, g| {
                ecodemo_sdm_nll_fg(x, g, &env, n_sites, p, &y, l2)
            });
        }
        let d0 = a.elapsed().as_secs_f64() * 1000.0;

        let b = Instant::now();
        for s in &starts {
            work.fill(0.0);
            work[..d].copy_from_slice(s);
            let _ = ucminf_optimize(d, &mut work, &ctrl, &mut |x, g| {
                sdm_v1_hoisted(x, g, &env, n_sites, p, &y, l2)
            });
        }
        let d1 = b.elapsed().as_secs_f64() * 1000.0;

        let c = Instant::now();
        for s in &starts {
            work.fill(0.0);
            work[..d].copy_from_slice(s);
            let _ = ucminf_optimize(d, &mut work, &ctrl, &mut |x, g| {
                sdm_v2_rowmajor(x, g, &feat, n_sites, d, &y, l2)
            });
        }
        let d2 = c.elapsed().as_secs_f64() * 1000.0;
        if r >= 2 {
            t_v0.push(d0);
            t_v1.push(d1);
            t_v2.push(d2);
        }
    }
    let m0 = median(&mut t_v0);
    let m1 = median(&mut t_v1);
    let m2 = median(&mut t_v2);
    println!(
        "{{\"v0_colmajor_extern_libm_ms\": {:.3}, \"v1_hoisted_std_math_ms\": {:.3}, \"v2_rowmajor_xfeat28_ms\": {:.3}, \"v1_speedup_x\": {:.3}, \"v2_speedup_x\": {:.3}, \"max_diff_v1\": {:.3e}, \"max_diff_v2\": {:.3e}}}",
        m0, m1, m2, m0 / m1, m0 / m2, max_diff_v1, max_diff_v2
    );
}
"""


def _extract_worker_bootstrap_r(session_rs: Path) -> str:
    """Extract `WORKER_BOOTSTRAP_R` raw string from `crates/xr-worker/src/session.rs`."""
    text = session_rs.read_text(encoding="utf-8")
    marker = 'const WORKER_BOOTSTRAP_R: &str = r##"'
    start = text.index(marker) + len(marker)
    end = text.index('"##;', start)
    return text[start:end]


def _run_worker_bootstrap_protocol(
    session_rs: Path, xr_lib: Path
) -> dict[str, float]:
    """Drive the exact `xr-worker` `EVAL` protocol (with Cairo `svg()` per eval)."""
    bootstrap_r = _extract_worker_bootstrap_r(session_rs)
    with tempfile.NamedTemporaryFile(
        mode="w", suffix=".R", encoding="utf-8", delete=False
    ) as tf:
        tf.write(bootstrap_r)
        boot_path = Path(tf.name)

    try:
        t_spawn0 = time.perf_counter()
        proc = subprocess.Popen(
            ["Rscript", "--vanilla", str(boot_path)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        assert proc.stdin is not None and proc.stdout is not None

        def send_eval(req_id: int, code: str) -> str:
            hex_code = code.encode("utf-8").hex()
            proc.stdin.write(f"EVAL\t{req_id}\t{hex_code}\n")
            proc.stdin.flush()
            while True:
                line = proc.stdout.readline()
                if not line:
                    raise RuntimeError("xr-worker bootstrap exited unexpectedly")
                stripped = line.rstrip("\r\n")
                if stripped.startswith("XR_OK\t") or stripped.startswith("XR_ERR\t"):
                    return stripped

        _ = send_eval(1, "invisible(1L)")
        spawn_ms = (time.perf_counter() - t_spawn0) * 1000.0

        setup_code = W1_HEADLESS_R.replace("__XR_LIB__", str(xr_lib))
        # Setup data & functions once inside .GlobalEnv without re-running solve
        setup_only = "\n".join(setup_code.splitlines()[:-2])
        resp_setup = send_eval(2, setup_only)
        if not resp_setup.startswith("XR_OK\t"):
            raise RuntimeError(f"worker setup failed: {resp_setup}")

        solve_code = (
            "res <- ucminfrust.xr::ucminf(rep(0.0, d), fn, gr, "
            "control = list(grtol = 1e-7, xtol = 1e-12, stepmax = 1.0, maxeval = 500L))\n"
            'cat(res$value, "\\n")'
        )
        for i in range(3):
            _ = send_eval(10 + i, solve_code)

        times_ms: list[float] = []
        for i in range(15):
            t0 = time.perf_counter()
            resp = send_eval(20 + i, solve_code)
            times_ms.append((time.perf_counter() - t0) * 1000.0)
            if not resp.startswith("XR_OK\t"):
                raise RuntimeError(f"worker eval failed: {resp}")

        proc.stdin.write("QUIT\t0\t\n")
        proc.stdin.flush()
        proc.stdin.close()
        proc.wait(timeout=5)
        return {
            "spawn_ms": round(spawn_ms, 3),
            "worker_session_eval_median_ms": round(statistics.median(times_ms), 3),
        }
    finally:
        boot_path.unlink(missing_ok=True)


def _run_headless_r_pipe(xr_lib: Path) -> float:
    """Measure warm persistent headless Rscript stdin pipe evaluating W1 without svg()."""
    setup_lines = W1_HEADLESS_R.replace("__XR_LIB__", str(xr_lib)).splitlines()[:-2]
    with tempfile.NamedTemporaryFile(
        mode="w", suffix=".R", encoding="utf-8", delete=False
    ) as tf:
        tf.write("\n".join(setup_lines) + "\n")
        setup_path = Path(tf.name)

    proc = subprocess.Popen(
        [
            "Rscript",
            "--vanilla",
            "--slave",
            "-e",
            "con <- file('stdin', 'r'); while(length(l <- readLines(con, 1L, warn=FALSE)) > 0L) { eval(parse(text=l)); cat('__DONE__\\n'); flush(stdout()) }",
        ],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        assert proc.stdin is not None and proc.stdout is not None
        proc.stdin.write(f'source("{setup_path.as_posix()}")\n')
        proc.stdin.flush()
        while True:
            line = proc.stdout.readline()
            if not line:
                err = proc.stderr.read() if proc.stderr else ""
                raise RuntimeError(f"headless R pipe died on setup: {err}")
            if line.strip() == "__DONE__":
                break

        solve_stmt = "res <- ucminfrust.xr::ucminf(rep(0.0, d), fn, gr, control = list(grtol = 1e-7, xtol = 1e-12, stepmax = 1.0, maxeval = 500L))"
        for _ in range(3):
            proc.stdin.write(solve_stmt + "\n")
            proc.stdin.flush()
            while proc.stdout.readline().strip() != "__DONE__":
                pass

        times_ms: list[float] = []
        for _ in range(15):
            t0 = time.perf_counter()
            proc.stdin.write(solve_stmt + "\n")
            proc.stdin.flush()
            while proc.stdout.readline().strip() != "__DONE__":
                pass
            times_ms.append((time.perf_counter() - t0) * 1000.0)

        proc.stdin.close()
        proc.wait(timeout=5)
        return round(statistics.median(times_ms), 3)
    finally:
        setup_path.unlink(missing_ok=True)


def profile_p2_e2e_and_worker(
    xr_bin: Path, github_root: Path, r_bench_lib: Path, xr_r_lib: Path
) -> dict[str, Any]:
    """Decompose xr run vs Rscript vs WorkerSession vs headless persistent pipe."""
    scratch = Path(tempfile.mkdtemp(prefix="xr_prof_p2_"))
    try:
        w1_xr = scratch / "w1_only.xr"
        w1_xr.write_text(
            W1_HEADLESS_R.replace("__XR_LIB__", str(xr_r_lib)),
            encoding="utf-8",
        )
        w1_r = scratch / "w1_only.R"
        w1_r.write_text(
            W1_HEADLESS_R.replace("__XR_LIB__", str(xr_r_lib)),
            encoding="utf-8",
        )

        # Sub-phase hyperfine timings
        subphases = {
            "xr_check_single_script": run_hyperfine_median(
                f"{xr_bin} check {w1_xr}", ignore_failure=True
            ),
            "xr_run_w1_ucminfrust_xr": run_hyperfine_median(f"{xr_bin} run {w1_xr}"),
            "rscript_bare_startup": run_hyperfine_median("Rscript --vanilla -e 'invisible(NULL)'"),
            "rscript_load_ucminfrust": run_hyperfine_median(
                f"Rscript --vanilla -e '.libPaths(c(\"{r_bench_lib}\", .libPaths())); library(ucminfrust)'"
            ),
            "rscript_load_ucminfcpp": run_hyperfine_median(
                f"Rscript --vanilla -e '.libPaths(c(\"{r_bench_lib}\", .libPaths())); suppressPackageStartupMessages(library(ucminfcpp))'"
            ),
            "rscript_load_ucminfrust_xr": run_hyperfine_median(
                f"Rscript --vanilla -e '.libPaths(c(\"{xr_r_lib}\", .libPaths())); library(ucminfrust.xr)'"
            ),
            "rscript_load_ucminfcpp_xr": run_hyperfine_median(
                f"Rscript --vanilla -e '.libPaths(c(\"{xr_r_lib}\", .libPaths())); suppressPackageStartupMessages(library(ucminfcpp.xr))'"
            ),
            "rscript_w1_ucminfrust_xr": run_hyperfine_median(f"Rscript --vanilla {w1_r}"),
        }

        session_rs = github_root / "xr-devel" / "crates" / "xr-worker" / "src" / "session.rs"
        worker_metrics = _run_worker_bootstrap_protocol(session_rs, xr_r_lib)
        headless_pipe_ms = _run_headless_r_pipe(xr_r_lib)

        return {
            "subphases_ms": subphases,
            "worker_session": worker_metrics,
            "headless_persistent_r_pipe_w1_ms": headless_pipe_ms,
        }
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def profile_p3_kernels(
    github_root: Path, r_bench_lib: Path, xr_r_lib: Path
) -> dict[str, Any]:
    """Run R hotspot / W2b FFI profiler and W3a Rust kernel microbenchmark."""
    scratch = Path(tempfile.mkdtemp(prefix="xr_prof_p3_"))
    try:
        r_out = scratch / "r_hotspots.json"
        r_script = Path(__file__).resolve().parent / "profile_r_hotspots.R"
        subprocess.run(
            ["Rscript", "--vanilla", str(r_script), str(r_out), str(r_bench_lib), str(xr_r_lib)],
            check=True,
            capture_output=True,
            text=True,
        )
        r_data = json.loads(r_out.read_text(encoding="utf-8"))

        # Build & run W3a kernel benchmark with target-cpu=native
        w3a_dir = scratch / "w3a_kernel_bench"
        (w3a_dir / "src").mkdir(parents=True)
        ucm_rust_path = github_root / "ucminfrust-devel" / "src" / "rust"
        (w3a_dir / "Cargo.toml").write_text(
            f'[package]\nname = "w3a_kernel_bench"\nversion = "0.1.0"\nedition = "2021"\n\n'
            f'[dependencies]\nucminfrust = {{ path = "{ucm_rust_path}" }}\n',
            encoding="utf-8",
        )
        (w3a_dir / "src" / "main.rs").write_text(W3A_BENCH_RS, encoding="utf-8")
        env = os.environ.copy()
        env["RUSTFLAGS"] = "-C target-cpu=native"
        subprocess.run(
            ["cargo", "build", "--release"], cwd=w3a_dir, env=env, check=True, capture_output=True
        )
        w3a_proc = subprocess.run(
            [str(w3a_dir / "target" / "release" / "w3a_kernel_bench")],
            capture_output=True,
            text=True,
            check=True,
        )
        w3a_data = json.loads(w3a_proc.stdout.strip())
        return {
            "w1_r_hotspots": r_data["w1_hotspots_50_solves"],
            "w2b_pure_ffi": r_data["w2b_pure_ffi"],
            "w3a_rust_kernel_variants": w3a_data,
        }
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def build_p4_agent_friction(p1_failed: dict[str, Any], p1_work: dict[str, Any]) -> dict[str, Any]:
    """Encode quantitative agent development friction observed in the PoC."""
    return {
        "working_packages_total_warnings": p1_work["severity_totals"].get("warning", 0),
        "failed_packages_rate": f"{p1_failed['package_count']}/28 (28.6%)",
        "friction_items": [
            {
                "id": "F1_if_else_scope_drop",
                "component": "crates/xr-types/src/check.rs",
                "observed_impact": "20 false-positive XR0301 warnings in 109-line R/ucminf.xr (con <- ... assigned in both branches).",
                "severity": "High",
            },
            {
                "id": "F2_blind_dot_call_ffi",
                "component": "crates/xr-types/src/check.rs + xr-mcp",
                "observed_impact": "5 false-positive XR0301 warnings on valid C symbols AND missed 3-vs-4 rho arity mismatch causing a runtime segfault.",
                "severity": "Critical",
            },
            {
                "id": "F3_script_vs_pkg_exit_code",
                "component": "crates/xr-cli/src/main.rs vs pkg_cmd.rs",
                "observed_impact": "xr check <script.xr> exits 1 on style warning XR0409 (;) while package check and xr run exit 0 unless Severity::Error.",
                "severity": "Medium",
            },
            {
                "id": "F4_port_rejection_28pct",
                "component": "crates/xr-transpile/src/porter.rs + xr-types",
                "observed_impact": f"8/28 R packages rejected post-port: {p1_failed['error_code_totals']}.",
                "severity": "High",
            },
            {
                "id": "F5_colon_vs_lt_colon_prior",
                "component": "crates/xr-syntax (type ascription <:)",
                "observed_impact": "LLM agents repeatedly emit `:` or `->` before correcting to `<:`, adding extra check-fix turns.",
                "severity": "Medium",
            },
            {
                "id": "F6_type_erasure_zero_speedup",
                "component": "crates/xr-transpile",
                "observed_impact": "Gradual types require agent annotation effort yet transpile erases all types to plain R (1.00x runtime compute).",
                "severity": "High",
            },
        ],
    }


def write_forum_summary(results: dict[str, Any], out_md: Path) -> None:
    """Write a concise sanitized Markdown summary for the 9-seat DiDAL forum."""
    p1w = results["p1_working_packages"]
    p1f = results["p1_failed_packages"]
    p2 = results["p2_latency_decomposition"]
    p3 = results["p3_kernels_and_ffi"]
    sub = p2["subphases_ms"]
    ws = p2["worker_session"]
    w1h = p3["w1_r_hotspots"]
    w3a = p3["w3a_rust_kernel_variants"]

    lines = [
        "# Empirical Profiling Summary (`P1`-`P4`) for 9-Seat DiDAL Forum",
        "",
        "## P1: Static Compiler & 30-Package Census",
        f"- Working `.xr` packages: **{p1w['package_count']}** (`{p1w['total_xr_files']}` files, `{p1w['total_loc']}` LOC)",
        f"- Total check time across all 22 packages: **{p1w['sum_median_total_ms']} ms** (`{p1w['aggregate_throughput_loc_per_sec']}` LOC/s)",
        f"- Phase split: Parse `{p1w['phase_share_pct']['parse']}%`, HIR `{p1w['phase_share_pct']['hir']}%`, Typecheck `{p1w['phase_share_pct']['typecheck']}%`",
        f"- Diagnostics on 22 working packages: `{p1w['severity_totals']}`, top codes: `{p1w['diagnostic_histogram']}`",
        f"- 8 unported R packages error codes: `{p1f['error_code_totals']}`",
        "",
        "## P2: `xr run` vs `Rscript` vs Persistent Worker (`W1`)",
        f"- `xr check` single script: **{sub['xr_check_single_script']['median_ms']} ms**",
        f"- Bare `Rscript --vanilla`: **{sub['rscript_bare_startup']['median_ms']} ms**",
        f"- `Rscript` + `library(ucminfrust)`: **{sub['rscript_load_ucminfrust']['median_ms']} ms** vs `library(ucminfcpp)`: **{sub['rscript_load_ucminfcpp']['median_ms']} ms**",
        f"- `xr run` cold (`W1`): **{sub['xr_run_w1_ucminfrust_xr']['median_ms']} ms** vs `Rscript` cold: **{sub['rscript_w1_ucminfrust_xr']['median_ms']} ms**",
        f"- `WorkerSession::eval_xr()` warm (opens Cairo `svg()` per eval): **{ws['worker_session_eval_median_ms']} ms** (spawn `{ws['spawn_ms']} ms`)",
        f"- Headless persistent R pipe warm (no `svg()`): **{p2['headless_persistent_r_pipe_w1_ms']} ms**",
        "",
        "## P3: Hotspots, Pure FFI (`W2b`) & `W3a` Kernel",
        f"- `W1` 1,750 calls: `dgemv`=`{w1h['dgemv_ms']:.2f}ms`, `ifelse(fn+gr)`=`{w1h['ifelse_fn_ms'] + w1h['ifelse_gr_ms']:.2f}ms`, `branchless(fn+gr)`=`{w1h['branchless_fn_ms'] + w1h['branchless_gr_ms']:.2f}ms`, `crossprod`=`{w1h['crossprod_ms']:.2f}ms`",
        f"- `W1` full solve: baseline `{w1h['w1_solve_baseline_median_ms']:.2f}ms` vs branchless `{w1h['w1_solve_branchless_median_ms']:.2f}ms` (**{w1h['branchless_speedup_x']:.2f}x**)",
        f"- `W2b` pure FFI (`{p3['w2b_pure_ffi']['crossings_rust']}` crossings): {p3['w2b_pure_ffi']['stacks']}",
        f"- `W3a` Rust kernel: V0=`{w3a['v0_colmajor_extern_libm_ms']}ms`, V1=`{w3a['v1_hoisted_std_math_ms']}ms` (**{w3a['v1_speedup_x']}x**), V2=`{w3a['v2_rowmajor_xfeat28_ms']}ms` (**{w3a['v2_speedup_x']}x**, max_diff `{w3a['max_diff_v2']}`)",
    ]
    out_md.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Run P1-P4 profiling for xr packages.")
    default_gh = Path(__file__).resolve().parents[3]
    parser.add_argument("--github-root", type=Path, default=default_gh)
    parser.add_argument("--xr-bin", type=Path, default=Path.home() / ".local" / "bin" / "xr")
    parser.add_argument("--r-bench-lib", type=Path, default=Path("/tmp/r-bench-lib"))
    parser.add_argument("--xr-r-lib", type=Path, default=Path("/tmp/xr-4way-consumer/.xr/r-lib"))
    args = parser.parse_args()

    out_dir = Path(__file__).resolve().parent
    p1_work = profile_working_packages(args.xr_bin, args.github_root)
    p1_failed = profile_failed_packages(args.xr_bin, args.github_root)
    p2 = profile_p2_e2e_and_worker(args.xr_bin, args.github_root, args.r_bench_lib, args.xr_r_lib)
    p3 = profile_p3_kernels(args.github_root, args.r_bench_lib, args.xr_r_lib)
    p4 = build_p4_agent_friction(p1_failed, p1_work)

    results = {
        "p1_working_packages": p1_work,
        "p1_failed_packages": p1_failed,
        "p2_latency_decomposition": p2,
        "p3_kernels_and_ffi": p3,
        "p4_agent_friction": p4,
    }
    raw_json = sanitize_text(json.dumps(results, indent=2))
    (out_dir / "profile_results.json").write_text(raw_json + "\n", encoding="utf-8")
    write_forum_summary(results, out_dir / "PROFILE_SUMMARY_FOR_FORUM.md")
    print("Profiling P1-P4 complete.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
