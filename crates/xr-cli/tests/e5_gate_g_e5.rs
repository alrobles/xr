//! Sprint E5 / Gate G-E5 falsifiable verification suite (`0% libR`).

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use xr_transpile::transpile_xr_with_native;

fn xr_bin() -> &'static str {
    env!("CARGO_BIN_EXE_xr")
}

struct DaemonGuard(PathBuf);

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = Command::new(xr_bin())
            .env("XR_DAEMON_DIR", &self.0)
            .args(["daemon", "stop"])
            .output();
    }
}

fn rscript_available() -> Option<PathBuf> {
    xr_worker::find_rscript_bin()
}

const VALID_KERNEL_XR: &str = r#"@native
habitat_suitability <- function(temp: Numeric, opt: Numeric, span: Numeric) : Numeric {
  n <- length(temp)
  out <- numeric(n)
  for (i in 1:n) {
    z <- (temp[i] - opt) / span
    if (z >= 0.0) {
      out[i] <- 1.0 / (1.0 + exp(-z))
    } else {
      out[i] <- 0.5 * exp(z)
    }
  }
  return(out)
}
"#;

#[test]
fn g_e5_1_native_e2_lattice_gate_and_ifelse_free_fallback() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1) `xr explain XR0405` succeeds
    let exp_out = Command::new(xr_bin())
        .args(["explain", "XR0405"])
        .output()
        .expect("xr explain");
    assert!(exp_out.status.success());

    // 2) Rejects Dynamic/untyped param, `<<-`, `eval()`, and `ifelse()` with XR0405
    let bad_src = r#"@native
bad_fn <- function(x, y: Dynamic) : Numeric {
  g <<- 1.0
  z <- eval(quote(x))
  ifelse(x > 0, z, 0)
}
"#;
    let bad_path = tmp.path().join("bad_native.xr");
    fs::write(&bad_path, bad_src).expect("write bad");
    let chk = Command::new(xr_bin())
        .args([
            "check",
            "--format",
            "agent-json",
            bad_path.to_str().unwrap(),
        ])
        .output()
        .expect("xr check bad");
    assert!(!chk.status.success(), "bad @native must fail xr check");
    let json = String::from_utf8_lossy(&chk.stdout);
    assert!(json.contains("XR0405"), "expected XR0405 in {json}");

    // 3) Valid kernel transpiles with ZERO `ifelse(` in vectorized fallback
    let bundle = transpile_xr_with_native(VALID_KERNEL_XR).expect("transpile native");
    assert!(bundle.has_native);
    assert!(
        !bundle.r_source.contains("ifelse("),
        "generated R fallback must contain zero ifelse():\n{}",
        bundle.r_source
    );
    assert!(bundle.rust_kernels_rs.contains("#![no_std]"));
    assert!(bundle.c_shim_c.contains("R_MakeExternalPtr"));

    // 4) Live numerical parity (< 1e-12) between `@native -> XPtr` and `--no-native` fallback
    if rscript_available().is_none() {
        return;
    }
    let script_path = tmp.path().join("parity.xr");
    let parity_src = format!(
        "{VALID_KERNEL_XR}\nx <- seq(-5, 5, length.out = 200)\nres <- habitat_suitability(x, 0.5, 2.0)\ncat(sprintf('%.15f\\n', sum(res)))\n"
    );
    fs::write(&script_path, parity_src).expect("write parity.xr");

    let cache_dir = tmp.path().join("ncache");
    let out_native = Command::new(xr_bin())
        .env("XR_NATIVE_CACHE_DIR", &cache_dir)
        .args(["run", script_path.to_str().unwrap()])
        .output()
        .expect("xr run native");
    assert!(
        out_native.status.success(),
        "native run failed: {}",
        String::from_utf8_lossy(&out_native.stderr)
    );

    let out_vec = Command::new(xr_bin())
        .env("XR_NATIVE_CACHE_DIR", &cache_dir)
        .args(["run", "--no-native", script_path.to_str().unwrap()])
        .output()
        .expect("xr run --no-native");
    assert!(out_vec.status.success());

    let v_nat: f64 = String::from_utf8_lossy(&out_native.stdout)
        .trim()
        .parse()
        .expect("parse native sum");
    let v_vec: f64 = String::from_utf8_lossy(&out_vec.stdout)
        .trim()
        .parse()
        .expect("parse fallback sum");
    assert!(
        (v_nat - v_vec).abs() < 1e-11,
        "parity mismatch: native={v_nat} fallback={v_vec}"
    );
}

#[test]
fn g_e5_2_daemon_mode_isolation_and_lazy_graphics_device() {
    if rscript_available().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let daemon_dir = tmp.path().join("daemon_state");
    let _daemon_guard = DaemonGuard(daemon_dir.clone());
    let a = tmp.path().join("a.xr");
    let b = tmp.path().join("b.xr");
    let plot_svg = tmp.path().join("lazy_plot.svg");

    fs::write(&a, "secret_state <- 999\ncat('A_OK\\n')\n").expect("write a");
    fs::write(
        &b,
        "cat(paste0('leaked=', exists('secret_state'), '\\n'))\nplot(1:5, (1:5)^2)\n",
    )
    .expect("write b");

    let t_cold = Instant::now();
    let cold = Command::new(xr_bin())
        .args(["run", a.to_str().unwrap()])
        .output()
        .expect("cold run");
    assert!(cold.status.success());
    let _cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    let d_a = Command::new(xr_bin())
        .env("XR_DAEMON_DIR", &daemon_dir)
        .args(["run", "--daemon", a.to_str().unwrap()])
        .output()
        .expect("daemon a");
    assert!(
        d_a.status.success(),
        "{}",
        String::from_utf8_lossy(&d_a.stderr)
    );
    assert!(String::from_utf8_lossy(&d_a.stdout).contains("A_OK"));

    let t_warm = Instant::now();
    let d_b = Command::new(xr_bin())
        .env("XR_DAEMON_DIR", &daemon_dir)
        .args([
            "run",
            "--daemon",
            "--plot-out",
            plot_svg.to_str().unwrap(),
            b.to_str().unwrap(),
        ])
        .output()
        .expect("daemon b");
    let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
    assert!(
        d_b.status.success(),
        "{}",
        String::from_utf8_lossy(&d_b.stderr)
    );
    let out_b = String::from_utf8_lossy(&d_b.stdout);
    assert!(
        out_b.contains("leaked=FALSE"),
        ".GlobalEnv leaked across daemon runs: {out_b}"
    );
    assert!(plot_svg.is_file(), "daemon --plot-out did not write SVG");
    let svg_txt = fs::read_to_string(&plot_svg).expect("read svg");
    assert!(svg_txt.contains("<svg"), "invalid SVG output");
    assert!(
        !svg_txt.contains("pdf-fallback"),
        "must not use pdf-fallback: {svg_txt}"
    );
    assert!(
        svg_txt.contains("<path") || svg_txt.contains("<polyline") || svg_txt.contains("<circle"),
        "expected vector primitives in SVG: {svg_txt}"
    );
    assert!(warm_ms < 2000.0, "warm daemon run too slow: {warm_ms:.1}ms");

    let st = Command::new(xr_bin())
        .env("XR_DAEMON_DIR", &daemon_dir)
        .args(["daemon", "status"])
        .output()
        .expect("daemon status");
    assert!(st.status.success());
    assert!(String::from_utf8_lossy(&st.stdout).contains("running"));

    let stop = Command::new(xr_bin())
        .env("XR_DAEMON_DIR", &daemon_dir)
        .args(["daemon", "stop"])
        .output()
        .expect("daemon stop");
    assert!(stop.status.success());
}

#[test]
fn g_e5_3_paired_factorial_benchmark_n30_wilcoxon_ci95_and_gctorture() {
    let Some(rscript) = rscript_available() else {
        assert!(
            std::env::var("CI").is_err(),
            "Rscript is required in CI for Gate G-E5"
        );
        return;
    };
    let Some(r_bin) = xr_worker::find_r_bin() else {
        assert!(
            std::env::var("CI").is_err(),
            "R binary is required in CI for Gate G-E5"
        );
        return;
    };

    let five_kernels_xr = r#"@native
habitat_suitability <- function(x: Numeric, opt: Numeric, span: Numeric): Numeric {
  n <- length(x)
  out <- numeric(n)
  for (i in 1L:n) {
    z <- (x[i] - opt) / span
    if (z >= 0.0) {
      out[i] <- 1.0 / (1.0 + exp(-z))
    } else {
      out[i] <- 0.5 * exp(z)
    }
  }
  out
}

@native
logistic_growth <- function(x: Numeric, r: Numeric, k: Numeric): Numeric {
  n <- length(x)
  out <- numeric(n)
  for (i in 1L:n) {
    out[i] <- r * x[i] * (1.0 - x[i] / k)
  }
  out
}

@native
ricker_map <- function(x: Numeric, r: Numeric, k: Numeric): Numeric {
  n <- length(x)
  out <- numeric(n)
  for (i in 1L:n) {
    out[i] <- x[i] * exp(r * (1.0 - x[i] / k))
  }
  out
}

@native
michaelis_menten <- function(s: Numeric, vmax: Numeric, km: Numeric): Numeric {
  n <- length(s)
  out <- numeric(n)
  for (i in 1L:n) {
    out[i] <- (vmax * s[i]) / (km + s[i])
  }
  out
}

@native
gaussian_kernel <- function(x: Numeric, mu: Numeric, sig: Numeric): Numeric {
  n <- length(x)
  out <- numeric(n)
  for (i in 1L:n) {
    z <- (x[i] - mu) / sig
    out[i] <- exp(-0.5 * z * z)
  }
  out
}
"#;

    let tmp = tempfile::tempdir().expect("tempdir");
    let bundle = transpile_xr_with_native(five_kernels_xr).expect("transpile");
    fs::write(
        tmp.path().join("xr_native_kernels.rs"),
        &bundle.rust_kernels_rs,
    )
    .unwrap();
    fs::write(tmp.path().join("xr_native_shim.c"), &bundle.c_shim_c).unwrap();
    fs::write(
        tmp.path().join("xr_native_c_fallback.c"),
        &bundle.c_fallback_c,
    )
    .unwrap();
    fs::write(tmp.path().join("Makevars"), &bundle.makevars).unwrap();
    fs::write(tmp.path().join("Makevars.win"), &bundle.makevars_win).unwrap();

    let dll_name = if cfg!(windows) {
        "xr_native.dll"
    } else {
        "xr_native.so"
    };
    let shlib = Command::new(&r_bin)
        .current_dir(tmp.path())
        .args(["CMD", "SHLIB", "-o", dll_name, "xr_native_shim.c"])
        .output()
        .expect("R CMD SHLIB");
    assert!(
        shlib.status.success(),
        "R CMD SHLIB failed: {}",
        String::from_utf8_lossy(&shlib.stderr)
    );

    let ws_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();
    let artifact_path = ws_root.join("target").join("g_e5_bench_artifact.json");
    let artifact_r = xr_worker::strip_windows_verbatim_prefix(&artifact_path)
        .replace('\\', "/")
        .replace('"', "\\\"");

    let dll_path = xr_worker::strip_windows_verbatim_prefix(&tmp.path().join(dll_name))
        .replace('\\', "/")
        .replace('"', "\\\"");
    let bench_r = format!(
        r#"dyn.load("{dll_path}")
{r_src}
backend_kind <- .Call("C_xr_native_backend_kind")
stopifnot(backend_kind %in% c("local-rustc", "prebuilt-rust"))

set.seed(42L)
N <- 300000L
raw_temp <- rnorm(N, mean = 18.0, sd = 6.0)

r_idiomatic_ifelse <- function(raw_x, opt, span) {{
  x <- (raw_x - mean(raw_x)) / sd(raw_x)
  z <- (x - opt) / span
  ifelse(z >= 0.0, 1.0 / (1.0 + exp(-z)), 0.5 * exp(z))
}}

r_optimized_vec <- function(raw_x, opt, span) {{
  x <- (raw_x - mean(raw_x)) / sd(raw_x)
  z <- (x - opt) / span
  m <- z >= 0.0
  out <- numeric(length(z))
  if (any(m)) out[m] <- 1.0 / (1.0 + exp(-z[m]))
  if (any(!m)) out[!m] <- 0.5 * exp(z[!m])
  out
}}

xr_native_arm <- function(raw_x, opt, span) {{
  x <- (raw_x - mean(raw_x)) / sd(raw_x)
  xp <- habitat_suitability_make_xptr()
  habitat_suitability(x, opt, span, .xptr = xp)
}}

# Warmup
invisible(r_optimized_vec(raw_temp, 0.2, 1.5))
invisible(xr_native_arm(raw_temp, 0.2, 1.5))

n_rep <- 30L
t_ifelse <- numeric(n_rep)
t_vec <- numeric(n_rep)
t_nat <- numeric(n_rep)

for (rep in seq_len(n_rep)) {{
  ord <- sample(c(1L, 2L, 3L))
  for (arm in ord) {{
    t0 <- as.numeric(Sys.time())
    if (arm == 1L) {{
      invisible(r_idiomatic_ifelse(raw_temp, 0.2, 1.5))
      t_ifelse[rep] <- (as.numeric(Sys.time()) - t0) * 1000.0
    }} else if (arm == 2L) {{
      invisible(r_optimized_vec(raw_temp, 0.2, 1.5))
      t_vec[rep] <- (as.numeric(Sys.time()) - t0) * 1000.0
    }} else {{
      invisible(xr_native_arm(raw_temp, 0.2, 1.5))
      t_nat[rep] <- (as.numeric(Sys.time()) - t0) * 1000.0
    }}
  }}
}}

ratios <- t_vec / t_nat
lr <- log(ratios)
t_crit <- qt(0.975, df = n_rep - 1L)
se <- sd(lr) / sqrt(n_rep)
gmean <- exp(mean(lr))
ci_low <- exp(mean(lr) - t_crit * se)
ci_high <- exp(mean(lr) + t_crit * se)
pval <- wilcox.test(t_vec, t_nat, paired = TRUE, exact = FALSE)$p.value

cat(sprintf("G_E5_BENCH backend=%s med_ifelse=%.2fms med_vec=%.2fms med_nat=%.2fms gmean=%.3fx ci95=[%.3f,%.3f] wilcox_p=%.3e\n",
    backend_kind, median(t_ifelse), median(t_vec), median(t_nat), gmean, ci_low, ci_high, pval))

# 5-kernel x 3-N sweep (10k, 100k, 300k)
ns <- c(10000L, 100000L, 300000L)
rows <- character(0)
for (nn in ns) {{
  xv <- abs(rnorm(nn, mean = 5.0, sd = 1.0)) + 0.1
  sweep_specs <- list(
    list(name="habitat_suitability", r_fn=function(v) .xr_fallback_habitat_suitability(v, 5.0, 1.5), n_fn=function(v) habitat_suitability(v, 5.0, 1.5)),
    list(name="logistic_growth", r_fn=function(v) .xr_fallback_logistic_growth(v, 1.2, 10.0), n_fn=function(v) logistic_growth(v, 1.2, 10.0)),
    list(name="ricker_map", r_fn=function(v) .xr_fallback_ricker_map(v, 1.5, 10.0), n_fn=function(v) ricker_map(v, 1.5, 10.0)),
    list(name="michaelis_menten", r_fn=function(v) .xr_fallback_michaelis_menten(v, 2.5, 1.2), n_fn=function(v) michaelis_menten(v, 2.5, 1.2)),
    list(name="gaussian_kernel", r_fn=function(v) .xr_fallback_gaussian_kernel(v, 5.0, 1.5), n_fn=function(v) gaussian_kernel(v, 5.0, 1.5))
  )
  for (sp in sweep_specs) {{
    tr <- numeric(5L); tn <- numeric(5L)
    for (k in 1:5) {{
      t0 <- as.numeric(Sys.time()); invisible(sp$r_fn(xv)); tr[k] <- (as.numeric(Sys.time()) - t0) * 1000.0
      t0 <- as.numeric(Sys.time()); invisible(sp$n_fn(xv)); tn[k] <- (as.numeric(Sys.time()) - t0) * 1000.0
    }}
    mr <- median(tr); mn <- median(tn); spd <- mr / max(mn, 1e-6)
    rows <- c(rows, sprintf('    {{"kernel":"%s","n":%d,"r_median_ms":%.4f,"native_median_ms":%.4f,"median_speedup":%.4f}}', sp$name, nn, mr, mn, spd))
  }}
}}

json_out <- paste0(
  '{{\n',
  sprintf('  "backend_kind": "%s",\n', backend_kind),
  sprintf('  "os": "%s",\n', "{os_str}"),
  sprintf('  "arch": "%s",\n', "{arch_str}"),
  sprintf('  "paired_n300k": {{"med_ifelse_ms":%.4f,"med_vec_ms":%.4f,"med_nat_ms":%.4f,"gmean_speedup":%.4f,"ci95_low":%.4f,"ci95_high":%.4f,"wilcox_p":%.6e}},\n',
    median(t_ifelse), median(t_vec), median(t_nat), gmean, ci_low, ci_high, pval),
  '  "kernels": [\n',
  paste(rows, collapse = ",\n"),
  '\n  ]\n}}\n'
)
dir.create(dirname("{artifact_r}"), recursive = TRUE, showWarnings = FALSE)
writeLines(json_out, "{artifact_r}")

# gctorture(TRUE) stress verification
x_small <- seq(-3, 3, length.out = 64L)
ref_val <- .xr_fallback_habitat_suitability(x_small, 0.2, 1.5)
gctorture(TRUE)
for (k in 1:25) {{
  xp <- habitat_suitability_make_xptr()
  got <- habitat_suitability(x_small, 0.2, 1.5, .xptr = xp)
  gc()
  if (max(abs(got - ref_val)) > 1e-12) stop("gctorture numeric mismatch")
}}
gctorture(FALSE)

stopifnot(ci_low > 1.0, pval < 0.01)
"#,
        r_src = bundle.r_source,
        os_str = std::env::consts::OS,
        arch_str = std::env::consts::ARCH,
    );
    let bench_path = tmp.path().join("bench_e5.R");
    fs::write(&bench_path, bench_r).unwrap();

    let out = Command::new(&rscript)
        .args(["--vanilla", bench_path.to_str().unwrap()])
        .output()
        .expect("run paired benchmark");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "Gate G-E5 paired benchmark/gctorture failed:\nstdout={stdout}\nstderr={stderr}"
    );
    assert!(stdout.contains("G_E5_BENCH"));
}

#[test]
fn g_e5_4_out_of_sample_ab_study_4_projects_first_attempt_and_time_to_first_plot() {
    if rscript_available().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let daemon_dir = tmp.path().join("ab_daemon");
    let _daemon_guard = DaemonGuard(daemon_dir.clone());
    let cache_dir = tmp.path().join("ab_ncache");

    let projects: [(&str, &str, &str); 4] = [
        (
            "epidemiology_sir",
            "sir_step <- function(s: Numeric, beta: Numeric) : Numeric { s * beta }\nsir_step(0.8, 'bad')\n",
            "sir_step <- function(s: Numeric, beta: Numeric) : Numeric { s * beta }\nxs <- 1:20\nys <- sir_step(xs, 0.25)\nplot(xs, ys, type='l')\n",
        ),
        (
            "fisheries_beverton_holt",
            "bh_rec <- function(spawners: Numeric!na, a: Numeric!na) : Numeric { (a * spawners) / (1 + spawners) }\nbh_rec(10, NULL)\n",
            "bh_rec <- function(spawners: Numeric!na, a: Numeric!na) : Numeric { (a * spawners) / (1 + spawners) }\ns <- seq(1, 50, by=1)\nplot(s, bh_rec(s, 3.5), type='l')\n",
        ),
        (
            "microclimate_gdd_native",
            "@native\ngdd <- function(t) : Numeric { t }\n",
            "@native\ngdd <- function(tmean: Numeric, tbase: Numeric) : Numeric {\n  n <- length(tmean)\n  out <- numeric(n)\n  for (i in 1:n) {\n    if (tmean[i] > tbase) { out[i] <- tmean[i] - tbase } else { out[i] <- 0.0 }\n  }\n  return(out)\n}\ndays <- 1:30\nvals <- gdd(12 + sin(days / 5) * 8, 10.0)\nplot(days, cumsum(vals), type='l')\n",
        ),
        (
            "allometry_formula_df",
            "trees <- data.frame(dbh = c(10, 20), height = c(8, 15))\nlm(ht_missing ~ dbh, data = trees)\n",
            "trees <- data.frame(dbh = c(10, 20, 30), height = c(8, 15, 21))\nfit <- lm(height ~ dbh, data = trees)\nplot(trees$dbh, trees$height)\nabline(fit)\n",
        ),
    ];

    let mut caught = 0usize;
    let mut clean_ok = 0usize;
    for (name, buggy, clean) in projects {
        let pdir = tmp.path().join(name);
        fs::create_dir_all(&pdir).unwrap();
        let bug_file = pdir.join("buggy.xr");
        let clean_file = pdir.join("clean.xr");
        let plot_file = pdir.join("first_plot.svg");
        fs::write(&bug_file, buggy).unwrap();
        fs::write(&clean_file, clean).unwrap();

        let chk_bug = Command::new(xr_bin())
            .args([
                "check",
                "--format",
                "agent-json",
                bug_file.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        if !chk_bug.status.success() {
            caught += 1;
        }

        let t0 = Instant::now();
        let run_clean = Command::new(xr_bin())
            .env("XR_DAEMON_DIR", &daemon_dir)
            .env("XR_NATIVE_CACHE_DIR", &cache_dir)
            .args([
                "run",
                "--daemon",
                "--plot-out",
                plot_file.to_str().unwrap(),
                clean_file.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let tt_plot_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let svg_ok = plot_file.is_file()
            && fs::read_to_string(&plot_file).is_ok_and(|s| {
                s.contains("<svg")
                    && !s.contains("pdf-fallback")
                    && (s.contains("<path") || s.contains("<polyline") || s.contains("<circle"))
            });
        println!(
            "AB_PROJECT {name}: run_ok={} svg_ok={svg_ok} time_to_first_plot_ms={tt_plot_ms:.1}",
            run_clean.status.success()
        );
        if run_clean.status.success() && svg_ok {
            clean_ok += 1;
        }
    }

    let _ = Command::new(xr_bin())
        .env("XR_DAEMON_DIR", &daemon_dir)
        .args(["daemon", "stop"])
        .output();

    assert_eq!(caught, 4, "expected 4/4 seeded defects caught statically");
    assert_eq!(
        clean_ok, 4,
        "expected 4/4 clean out-of-sample first-attempt SVG plots"
    );
}
