//! Phase 0 tests: `@native` C-shim ABI soundness (`numeric(0)`, `D3-B`, `NA_INTEGER`,
//! `gctorture`, `.xr_m`, Rust `pmax`/`abs`) and `D2-B` CRAN `R/*.R` package build.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use xr_transpile::{build_cran_target, transpile_xr_with_native};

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
fn native_codegen_fixes_and_r_semantic_torture_suite() {
    let src = r#"# @native
scale_clip <- function(x: Numeric, y: Numeric, alpha: Numeric = 1.5) : Numeric {
  n <- length(x)
  out <- numeric(n)
  for (i in 1:n) {
    out[i] <- if (x[i] > 0.0) pmax(abs(x[i]), y[i]) * alpha else y[i] * 2.0
  }
  return(out)
}
"#;
    let bundle = transpile_xr_with_native(src).expect("transpile native");
    assert!(bundle.has_native);
    assert!(!bundle.r_source.contains("__xr_m"), "{}", bundle.r_source);
    assert!(bundle.r_source.contains(".xr_m"), "{}", bundle.r_source);
    assert!(
        !bundle.rust_kernels_rs.contains('?'),
        "Rust kernel must not emit C ternary:\n{}",
        bundle.rust_kernels_rs
    );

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
        .expect("R CMD SHLIB");
    assert!(
        shlib.status.success(),
        "SHLIB failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&shlib.stdout),
        String::from_utf8_lossy(&shlib.stderr)
    );

    let r_test = format!(
        r#"dyn.load("{dll}")
{r_src}

# 1. numeric(0) empty vector must return numeric(0), not -1 error
stopifnot(identical(scale_clip(numeric(0), numeric(0)), numeric(0)))

# 2. INTSXP -> REALSXP parity (and NA_integer_ -> NA_real_, never -2147483648.0)
xi <- c(1L, 2L, -3L, 4L)
yi <- c(2L, 5L, -1L, 1L)
stopifnot(identical(scale_clip(xi, yi), .xr_fallback_scale_clip(xi, yi)))
stopifnot(identical(scale_clip(c(1L, NA_integer_), c(2L, 3L)), c(3.0, 6.0)))

# 3. S3 objects bounce cleanly to pure R fallback
`*.evil_s3` <- function(a, b) structure(unclass(a) * 100 + b, class = "evil_s3")
s3 <- structure(c(1.0, 2.0), class = "evil_s3")
stopifnot(identical(scale_clip(s3, c(3.0, 4.0)), .xr_fallback_scale_clip(s3, c(3.0, 4.0))))

# 4. Unclassed matrix preserves dim + dimnames on SIMD fast-path
m1 <- matrix(as.double(1:6), 2, 3, dimnames = list(c("r1", "r2"), c("c1", "c2", "c3")))
m2 <- matrix(as.double(7:12), 2, 3)
res_m <- scale_clip(m1, m2)
stopifnot(identical(dim(res_m), dim(m1)))
stopifnot(identical(dimnames(res_m), dimnames(m1)))
stopifnot(identical(as.numeric(res_m), .xr_fallback_scale_clip(m1, m2)))

# 5. Non-conformable matrices throw R's exact error
err_nc <- tryCatch(scale_clip(matrix(1:6, 2, 3), matrix(1:6, 3, 2)), error = function(e) conditionMessage(e))
stopifnot(grepl("non-conformable", err_nc))

# 6. Named vectors preserve LHS names
vn1 <- c(a = 1.5, b = -2.0)
vn2 <- c(c = 3.0, d = 4.0)
res_v <- scale_clip(vn1, vn2)
stopifnot(identical(names(res_v), names(vn1)))
stopifnot(identical(as.numeric(res_v), .xr_fallback_scale_clip(vn1, vn2)))

# 7. gctorture(TRUE) over attributed matrix & named vector
gctorture(TRUE)
for (k in 1:15) {{
  r_m <- scale_clip(m1, m2)
  r_v <- scale_clip(vn1, vn2)
  gc()
  stopifnot(identical(dim(r_m), dim(m1)), identical(dimnames(r_m), dimnames(m1)))
  stopifnot(identical(names(r_v), names(vn1)))
  stopifnot(identical(as.numeric(r_m), .xr_fallback_scale_clip(m1, m2)))
  stopifnot(identical(as.numeric(r_v), .xr_fallback_scale_clip(vn1, vn2)))
}}
gctorture(FALSE)
cat("PHASE0_TORTURE_PASS\n")
"#,
        dll = dll_name,
        r_src = bundle.r_source
    );
    let r_path = tmp.path().join("torture.R");
    fs::write(&r_path, r_test).unwrap();

    let out = Command::new(&rscript_bin)
        .current_dir(tmp.path())
        .args(["--vanilla", "torture.R"])
        .output()
        .expect("run torture.R");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stdout.contains("PHASE0_TORTURE_PASS"),
        "torture.R failed:\nstdout={stdout}\nstderr={stderr}"
    );
}

#[test]
fn d2b_cran_build_supports_annotated_r_and_zero_diff_plain_r() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("ecopkg");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::create_dir_all(pkg.join("tests")).unwrap();

    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: ecopkg\nType: Package\nTitle: Phase 0 CRAN Test\nVersion: 0.1.0\nAuthors@R: person(\"Angel\", \"Robles\", email = \"angel@example.org\", role = c(\"aut\", \"cre\"))\nDescription: Verifies D2-B native R/*.R CRAN build.\nLicense: MIT + file LICENSE\nEncoding: UTF-8\n",
    )
    .unwrap();
    fs::write(
        pkg.join("LICENSE"),
        "YEAR: 2026\nCOPYRIGHT HOLDER: Angel Robles\n",
    )
    .unwrap();
    fs::write(
        pkg.join("NAMESPACE"),
        "export(suitability)\nexport(plain_fn)\n",
    )
    .unwrap();

    let annotated_r = r#"#' Habitat suitability
#' @param temp Numeric vector.
#' @param opt Center.
#' @param span Scale.
#' @export
# @native
suitability <- function(temp: Numeric, opt: Numeric = 0, span: Numeric = 1) : Numeric {
  n <- length(temp)
  out <- numeric(n)
  for (i in 1:n) {
    out[i] <- 1.0 / (1.0 + exp(-((temp[i] - opt) / span)))
  }
  return(out)
}
"#;
    let plain_r = "# Just a normal R file\nplain_fn <- function(x) {\n  note <- \"# @native inside a string must not trigger lowering\"\n  x + 1\n}\n";
    let test_helper = "# @native comment in tests/ must be copied verbatim\n";

    fs::write(pkg.join("R/suitability.R"), annotated_r).unwrap();
    fs::write(pkg.join("R/plain.R"), plain_r).unwrap();
    fs::write(pkg.join("tests/test_helper.R"), test_helper).unwrap();

    let cran_dir = tmp.path().join("ecopkg-cran");
    let report = build_cran_target(&pkg, Some(&cran_dir)).expect("build cran");
    assert_eq!(report.transpiled_files, 1);

    // 0-byte diff on plain.R and tests/test_helper.R
    assert_eq!(
        fs::read_to_string(cran_dir.join("R/plain.R")).unwrap(),
        plain_r
    );
    assert_eq!(
        fs::read_to_string(cran_dir.join("tests/test_helper.R")).unwrap(),
        test_helper
    );

    let out_r = fs::read_to_string(cran_dir.join("R/suitability.R")).unwrap();
    assert!(!out_r.contains("#line"), "{out_r}");
    assert!(!out_r.contains(".xptr"), "{out_r}");
    assert!(!out_r.contains("__xr_m"), "{out_r}");
    assert!(out_r.contains("opt = 0"), "{out_r}");
    assert!(out_r.contains("span = 1"), "{out_r}");
    assert!(
        fs::read_to_string(cran_dir.join("src/xr_native_shim.c"))
            .unwrap()
            .contains("R_init_ecopkg")
    );
    assert!(
        fs::read_to_string(cran_dir.join("NAMESPACE"))
            .unwrap()
            .contains("useDynLib(ecopkg, .registration = TRUE)")
    );

    let Some(r_bin) = find_r_bin() else {
        return;
    };
    let build_dir = tmp.path().join("r-build");
    fs::create_dir_all(&build_dir).unwrap();
    let r_build = Command::new(&r_bin)
        .current_dir(&build_dir)
        .args(["CMD", "build", "--no-build-vignettes"])
        .arg(&cran_dir)
        .output()
        .unwrap();
    assert!(
        r_build.status.success(),
        "R CMD build failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_build.stdout),
        String::from_utf8_lossy(&r_build.stderr)
    );
    let tarball = fs::read_dir(&build_dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|s| s.to_str()) == Some("gz"))
        .expect("tarball");

    let r_check = Command::new(&r_bin)
        .current_dir(&build_dir)
        .env("_R_CHECK_CRAN_INCOMING_", "FALSE")
        .env("_R_CHECK_CRAN_INCOMING_REMOTE_", "FALSE")
        .env("_R_CHECK_FORCE_SUGGESTS_", "FALSE")
        .args(["CMD", "check", "--as-cran", "--no-manual"])
        .arg(&tarball)
        .output()
        .unwrap();
    assert!(
        r_check.status.success(),
        "R CMD check --as-cran failed:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_check.stdout),
        String::from_utf8_lossy(&r_check.stderr)
    );
}
