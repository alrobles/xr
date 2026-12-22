//! Phase 3 (`Gate G-C3`) tests:
//! - `# @ensures` interprocedural Edge (i) elision (`.xr_unchk_<fn>`) with `AssignSubset` flow-kill
//! - Zero `.xr_unchk_` residue in `transpile_xr_to_pure_r`
//! - Atomic `.xr-provenance.json` (`fp_mode`, `guard_tier`, `inputs_sha256`, `lowered`).

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use xr_transpile::{
    PROVENANCE_SCHEMA_VERSION, build_provenance_for_source, transpile_xr_to_pure_r,
    transpile_xr_with_native, write_provenance_atomic,
};

fn find_r_bin() -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join("R");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_rscript_bin() -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join("Rscript");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[test]
fn ensures_edge_i_elision_respects_flow_kill_and_runs_in_r() {
    let src = r#"
# @ensures all(is.finite(result)), length(result) == length(x)
# @native
step1 <- function(x: Numeric!finite): Numeric!finite {
  n <- length(x)
  out <- numeric(n)
  for (i in seq_along(x)) {
    out[i] <- x[i] * 2.0
  }
  out
}

# @requires length(a) == length(b)
# @native
step2 <- function(a: Numeric!finite, b: Numeric!finite): Numeric {
  n <- length(a)
  out <- numeric(n)
  for (i in seq_along(a)) {
    out[i] <- a[i] + b[i]
  }
  out
}

run_pipeline <- function(x: Numeric!finite): Numeric {
  z <- step1(x)
  step2(x, z)
}

mutated_pipeline <- function(x: Numeric!finite): Numeric {
  z <- step1(x)
  z[1L] <- NA_real_
  step2(x, z)
}
"#;

    let bundle = transpile_xr_with_native(src).expect("transpile pipeline");
    assert_eq!(
        bundle.elided_calls_count, 3,
        "expected step1 x2 + step2 x1 elided"
    );
    assert!(
        bundle.r_source.contains(".xr_unchk_step1(x)"),
        "{}",
        bundle.r_source
    );
    assert!(
        bundle.r_source.contains(".xr_unchk_step2(x, z)"),
        "{}",
        bundle.r_source
    );
    // In mutated_pipeline, z[1L] <- NA_real_ flow-kills z so step2(x, z) MUST stay checked!
    assert!(
        bundle.r_source.contains("\n  step2(x, z)\n"),
        "{}",
        bundle.r_source
    );

    let pure_r = transpile_xr_to_pure_r(src).expect("pure-r");
    assert!(!pure_r.contains(".xr_unchk_"), "{pure_r}");

    let (Some(r_bin), Some(rscript_bin)) = (find_r_bin(), find_rscript_bin()) else {
        return;
    };
    let tmp = tempfile::tempdir().expect("tempdir");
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
        .expect("SHLIB");
    assert!(
        shlib.status.success(),
        "SHLIB failed:\n{}",
        String::from_utf8_lossy(&shlib.stderr)
    );

    let r_test = format!(
        r#"dyn.load("{dll}")
{r_src}
stopifnot(identical(run_pipeline(c(1.0, 2.0, 3.0)), c(3.0, 6.0, 9.0)))
err <- tryCatch(mutated_pipeline(c(1.0, 2.0, 3.0)), error = function(e) conditionMessage(e))
stopifnot(grepl("Contract violation", err))
cat("PHASE3_ENSURES_PASS\n")
"#,
        dll = dll_name,
        r_src = bundle.r_source
    );
    fs::write(tmp.path().join("p3.R"), r_test).unwrap();
    let out = Command::new(&rscript_bin)
        .current_dir(tmp.path())
        .args(["--vanilla", "p3.R"])
        .output()
        .expect("run p3.R");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stdout.contains("PHASE3_ENSURES_PASS"),
        "p3.R failed:\nstdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn provenance_records_fp_mode_guard_tier_and_inputs_sha256_atomically() {
    let src = r#"
# @native
k_default <- function(x: Numeric!finite): Numeric {
  s <- 0.0
  for (i in seq_along(x)) { s <- s + x[i] }
  s
}

# @native(fp = "fast")
k_fast <- function(x: Numeric!finite): Numeric {
  s <- 0.0
  for (i in seq_along(x)) { s <- s + x[i] }
  s
}

# @native(fp = "strict")
k_strict <- function(x: Numeric!finite): Numeric {
  s <- 0.0
  for (i in seq_along(x)) { s <- s + x[i] }
  s
}
"#;
    let prov = build_provenance_for_source("bench.xr", src).expect("build provenance");
    assert_eq!(prov.schema_version, PROVENANCE_SCHEMA_VERSION);
    assert_eq!(prov.inputs_sha256.len(), 64);
    assert!(prov.files[0].lowered);
    assert_eq!(prov.kernels.len(), 3);
    assert_eq!(prov.kernels[0].fp_mode, "kahan_simd8");
    assert_eq!(prov.kernels[1].fp_mode, "fast");
    assert_eq!(prov.kernels[2].fp_mode, "strict");

    let tmp = tempfile::tempdir().expect("tempdir");
    let ppath = tmp.path().join(".xr-provenance.json");
    write_provenance_atomic(&ppath, &prov).expect("atomic write");
    assert!(ppath.is_file());
    assert!(!tmp.path().join(".xr-provenance.json.tmp").exists());
    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&ppath).unwrap()).unwrap();
    assert_eq!(parsed["kernels"][0]["fp_mode"], "kahan_simd8");
    assert_eq!(parsed["kernels"][1]["fp_mode"], "fast");
    assert_eq!(parsed["kernels"][2]["fp_mode"], "strict");
}
