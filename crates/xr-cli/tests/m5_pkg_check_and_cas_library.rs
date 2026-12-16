//! M5 tests: multi-file `xr check <pkg_dir>` (`DESCRIPTION`, `NAMESPACE`, `XR0501`-`XR0504`)
//! and offline `CasStore` (`0444`) -> `.xr/library/` materialization.

use std::fs;
use std::process::Command;

use xr_pkg::{CasStore, LockedPackage, XrLockfile};

fn xr_bin() -> &'static str {
    env!("CARGO_BIN_EXE_xr")
}

#[test]
fn m5_multifile_pkg_check_and_offline_cas_library_materialization() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cas_dir = tmp.path().join("cas");
    let cas = CasStore::new(&cas_dir);

    // 1. Build a tiny dependency package tarball and ingest into 0444 CasStore
    let dep_src = tmp.path().join("tinydep-src");
    fs::create_dir_all(dep_src.join("tinydep/R")).unwrap();
    fs::write(
        dep_src.join("tinydep/DESCRIPTION"),
        "Package: tinydep\nVersion: 0.2.0\nTitle: Tiny Dep\nDescription: Dep.\nLicense: MIT\n",
    )
    .unwrap();
    fs::write(dep_src.join("tinydep/NAMESPACE"), "export(dep_double)\n").unwrap();
    fs::write(
        dep_src.join("tinydep/R/dep.R"),
        "dep_double <- function(x) x * 2\n",
    )
    .unwrap();

    let tgz_path = tmp.path().join("tinydep_0.2.0.tar.gz");
    let tar_out = Command::new("tar")
        .current_dir(&dep_src)
        .args(["-czf"])
        .arg(&tgz_path)
        .arg("tinydep")
        .output()
        .expect("tar");
    assert!(tar_out.status.success(), "{tar_out:?}");

    let entry = cas
        .ingest_tarball_file("tinydep", "0.2.0", &tgz_path, "noarch")
        .expect("cas ingest");

    // 2. Create multi-file xr package referencing tinydep + cross-file helper
    let pkg_dir = tmp.path().join("mypkg");
    fs::create_dir_all(pkg_dir.join("R")).unwrap();
    fs::write(
        pkg_dir.join("DESCRIPTION"),
        concat!(
            "Package: mypkg\n",
            "Type: Package\n",
            "Title: Multi-file M5 Test Package\n",
            "Version: 0.1.0\n",
            "Description: Verifies multi-file xr check and CAS materialization.\n",
            "License: MIT\n",
            "Imports: tinydep, stats\n",
        ),
    )
    .unwrap();
    fs::write(
        pkg_dir.join("NAMESPACE"),
        "export(compute_score)\nimportFrom(tinydep, dep_double)\n",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("xr.toml"),
        "[project]\nname = \"mypkg\"\nversion = \"0.1.0\"\nr_version = \"4.3.3\"\n",
    )
    .unwrap();
    let lock = XrLockfile {
        lock_version: 1,
        packages: vec![
            LockedPackage {
                name: "stats".to_string(),
                version: "4.3.3".to_string(),
                source: Some("base".to_string()),
                source_tarball_sha256: "0".repeat(64),
                d_xr_sha256: None,
                tree_sha256: None,
                audit_sha256: None,
                signer_pubkey: None,
                ed25519_signature: None,
            },
            LockedPackage {
                name: "tinydep".to_string(),
                version: "0.2.0".to_string(),
                source: Some("cran".to_string()),
                source_tarball_sha256: entry.tarball_sha256.clone(),
                d_xr_sha256: None,
                tree_sha256: None,
                audit_sha256: None,
                signer_pubkey: None,
                ed25519_signature: None,
            },
        ],
    };
    fs::write(pkg_dir.join("xr.lock"), lock.to_toml_pretty().unwrap()).unwrap();
    fs::write(
        pkg_dir.join("R/utils.xr"),
        "helper_scale <- function(x: Numeric!na): Numeric!na {\n  x + 1\n}\n",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("R/main.xr"),
        "compute_score <- function(v: Numeric!na): Numeric {\n  a <: Numeric!na <- helper_scale(v)\n  tinydep::dep_double(a)\n}\n",
    )
    .unwrap();

    // 3. Materialize offline .xr/library/ via CLI
    let mat = Command::new(xr_bin())
        .args(["materialize", "--project"])
        .arg(&pkg_dir)
        .args(["--cas"])
        .arg(&cas_dir)
        .output()
        .expect("xr materialize");
    assert!(mat.status.success(), "{mat:?}");
    assert!(pkg_dir.join(".xr/library/tinydep/NAMESPACE").is_file());
    assert!(
        pkg_dir
            .join(".xr/library/.xr-library-manifest.json")
            .is_file()
    );

    // 4. `xr check <pkg_dir>` passes cleanly across R/utils.xr + R/main.xr
    let ok = Command::new(xr_bin())
        .args(["check", "--format", "agent-json"])
        .arg(&pkg_dir)
        .output()
        .expect("xr check pkg_dir");
    assert!(ok.status.success(), "expected clean pkg check: {ok:?}");
    let ok_diags: serde_json::Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(ok_diags.as_array().unwrap().len(), 0);

    // 5. Missing NAMESPACE export (XR0502) and undeclared package (XR0503) + missing tinydep export (XR0301)
    fs::write(
        pkg_dir.join("NAMESPACE"),
        "export(compute_score)\nexport(ghost_fn)\n",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("R/main.xr"),
        "compute_score <- function(v: Numeric!na): Numeric {\n  undeclaredpkg::foo(v)\n  tinydep::missing_fn(v)\n}\n",
    )
    .unwrap();
    let bad = Command::new(xr_bin())
        .args(["check", "--format", "agent-json"])
        .arg(&pkg_dir)
        .output()
        .expect("xr check bad pkg_dir");
    assert_eq!(bad.status.code(), Some(1));
    let bad_diags: Vec<serde_json::Value> = serde_json::from_slice(&bad.stdout).unwrap();
    let codes: Vec<&str> = bad_diags
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"XR0502"), "expected XR0502 in {codes:?}");
    assert!(codes.contains(&"XR0503"), "expected XR0503 in {codes:?}");
    assert!(codes.contains(&"XR0301"), "expected XR0301 in {codes:?}");

    let exp = Command::new(xr_bin())
        .args(["explain", "XR0502"])
        .output()
        .unwrap();
    assert!(exp.status.success());
    assert!(String::from_utf8_lossy(&exp.stdout).contains("XR0502"));

    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[test]
fn m5_security_rejects_lockfile_traversal_and_supports_multiline_namespace() {
    let lock = XrLockfile {
        lock_version: 1,
        packages: vec![LockedPackage {
            name: "../escape".to_string(),
            version: "1.0.0".to_string(),
            source: None,
            source_tarball_sha256: "a".repeat(64),
            d_xr_sha256: None,
            tree_sha256: None,
            audit_sha256: None,
            signer_pubkey: None,
            ed25519_signature: None,
        }],
    };
    let err = lock
        .validate()
        .expect_err("must reject path traversal pkg.name");
    assert!(err.to_string().contains("valid CRAN package name"));

    let ns = xr_pkg::NamespaceFile::parse(
        "# comment\nexport(\n  alpha_fn,\n  beta_fn\n)\nexportPattern(\"^[^\\\\.]\")\nS3method(print, alpha)\n",
    )
    .expect("multiline NAMESPACE");
    let exported = ns.exported_names();
    assert!(exported.contains("alpha_fn"));
    assert!(exported.contains("beta_fn"));
    assert!(!exported.contains("print.alpha"));
    assert_eq!(ns.s3_methods.len(), 1);
    assert_eq!(ns.export_patterns.len(), 1);
}
