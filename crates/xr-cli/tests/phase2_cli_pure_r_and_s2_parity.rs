//! Phase 2 (`Gate G-C2`) CLI & XRAN `S2_AUTO_GATED` tests:
//! - `xr transpile --pure-r` CLI on single file and package directory
//! - `.d.xr` SHA-256 parity between `R/*.xr` and `D2-B` `R/*.R` packages in `XRAN S2_AUTO_GATED`.

use std::fs;
use std::process::Command;

use xr_pkg::{
    build_dual_xran_tarball, generate_package_d_xr_stub, verify_s2_d_xr_parity,
    verify_s2_tarball_d_xr_parity, write_package_d_xr_stub,
};

#[test]
fn cli_transpile_pure_r_file_and_package() {
    let bin = env!("CARGO_BIN_EXE_xr");
    let tmp = tempfile::tempdir().expect("tempdir");

    let xr_file = tmp.path().join("kernel.xr");
    fs::write(
        &xr_file,
        r#"type Fin = Numeric!finite
# @requires span > 0
# @native
fn_demo <- function(x: Fin, span: Numeric = 1): Fin {
  x / span
}
"#,
    )
    .unwrap();

    let out = Command::new(bin)
        .args(["transpile", "--pure-r", xr_file.to_str().unwrap()])
        .output()
        .expect("run xr transpile --pure-r");
    assert!(
        out.status.success(),
        "xr transpile --pure-r failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("stopifnot(span > 0, all(is.finite(x)))"),
        "{stdout}"
    );
    assert!(!stdout.contains("@native"), "{stdout}");
    assert!(!stdout.contains("type Fin"), "{stdout}");

    // Package donation via CLI `--out`
    let pkg = tmp.path().join("demopkg");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::create_dir_all(pkg.join("inst/stubs")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: demopkg\nTitle: Demo\nVersion: 0.1.0\nLicense: MIT\n",
    )
    .unwrap();
    fs::write(pkg.join("NAMESPACE"), "export(fn_demo)\n").unwrap();
    fs::write(
        pkg.join("xr.toml"),
        "[project]\nname = \"demopkg\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("inst/stubs/demopkg.d.xr"),
        "fn_demo <- function(x: Numeric): Numeric { 0 }\n",
    )
    .unwrap();
    fs::copy(&xr_file, pkg.join("R/kernel.xr")).unwrap();

    let pure_pkg = tmp.path().join("demopkg-pure-r");
    let pkg_out = Command::new(bin)
        .args([
            "transpile",
            "--pure-r",
            pkg.to_str().unwrap(),
            "--out",
            pure_pkg.to_str().unwrap(),
        ])
        .output()
        .expect("run package pure-r");
    assert!(
        pkg_out.status.success(),
        "pkg pure-r failed:\n{}",
        String::from_utf8_lossy(&pkg_out.stderr)
    );
    assert!(pure_pkg.join("R/kernel.R").is_file());
    assert!(!pure_pkg.join("R/kernel.xr").exists());
    assert!(!pure_pkg.join("xr.toml").exists());
    assert!(!pure_pkg.join("inst/stubs").exists());
}

#[test]
fn xran_s2_d_xr_sha256_parity_between_xr_and_d2b_r_packages() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg_xr = tmp.path().join("ecopkg.xr");
    let pkg_d2b = tmp.path().join("ecopkg.d2b");

    for (root, is_xr) in [(&pkg_xr, true), (&pkg_d2b, false)] {
        fs::create_dir_all(root.join("R")).unwrap();
        fs::write(
            root.join("DESCRIPTION"),
            "Package: ecopkg\nTitle: S2 Parity\nVersion: 0.1.0\nLicense: MIT\n",
        )
        .unwrap();
        fs::write(root.join("NAMESPACE"), "export(suitability)\n").unwrap();
        if is_xr {
            fs::write(
                root.join("R/suitability.xr"),
                r#"# @requires span > 0
# @native
suitability <- function(temp: Numeric!finite, opt: Numeric = 0, span: Numeric = 1): Numeric!finite {
  n <- length(temp)
  out <- numeric(n)
  for (i in seq_along(temp)) {
    out[i] <- 1.0 / (1.0 + exp(-((temp[i] - opt) / span)))
  }
  out
}
"#,
            )
            .unwrap();
        } else {
            fs::write(
                root.join("R/suitability.R"),
                r#"# @requires all(is.finite(temp)), is.numeric(opt), is.numeric(span), span > 0
# @ensures all(is.finite(result))
# @native
suitability <- function(temp, opt = 0, span = 1) {
  n <- length(temp)
  out <- numeric(n)
  for (i in seq_along(temp)) {
    out[i] <- 1.0 / (1.0 + exp(-((temp[i] - opt) / span)))
  }
  out
}
"#,
            )
            .unwrap();
        }
    }

    let rep_xr = write_package_d_xr_stub(&pkg_xr).expect("stub xr");
    let rep_d2b = write_package_d_xr_stub(&pkg_d2b).expect("stub d2b");
    assert_eq!(
        rep_xr.stub_content, rep_d2b.stub_content,
        "R/*.xr and D2-B R/*.R stubs diverged"
    );
    assert_eq!(rep_xr.d_xr_sha256, rep_d2b.d_xr_sha256);

    let (_, _, tb_xr) = build_dual_xran_tarball(&pkg_xr).expect("tarball xr");
    let (_, _, tb_d2b) = build_dual_xran_tarball(&pkg_d2b).expect("tarball d2b");
    let s2_xr = verify_s2_tarball_d_xr_parity(&tb_xr).expect("s2 parity xr");
    let s2_d2b = verify_s2_tarball_d_xr_parity(&tb_d2b).expect("s2 parity d2b");
    assert_eq!(s2_xr.d_xr_sha256, rep_xr.d_xr_sha256);
    assert_eq!(s2_d2b.d_xr_sha256, rep_d2b.d_xr_sha256);

    // Tampered .d.xr must be rejected by S2_AUTO_GATED
    fs::write(
        pkg_xr.join("inst/stubs/ecopkg.d.xr"),
        "suitability <- function(temp: Dynamic): Dynamic { NULL }\n",
    )
    .unwrap();
    let err = verify_s2_d_xr_parity(&pkg_xr).unwrap_err();
    assert!(
        err.to_string().contains("SHA-256 mismatch"),
        "unexpected error: {err}"
    );
    let _ = generate_package_d_xr_stub(&pkg_d2b).unwrap();
}
