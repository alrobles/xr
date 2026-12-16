//! Integration tests for xr v0.2.0 uv-style XRAN workflow, porting, and .d.xr stub checking.

use std::fs;
use std::process::Command;

use xr_pkg::{
    CasStore, RegistryIndex, build_dual_xran_tarball, normalize_pkg_query, port_r_package,
};

fn xr_bin() -> &'static str {
    env!("CARGO_BIN_EXE_xr")
}

#[test]
fn port_package_blocks_mdd_and_rosario() {
    let tmp = tempfile::tempdir().expect("tempdir");
    for forbidden in ["mdd", "mddmaps", "rosario"] {
        let src = tmp.path().join(forbidden);
        fs::create_dir_all(src.join("R")).expect("mkdir");
        fs::write(
            src.join("DESCRIPTION"),
            format!("Package: {forbidden}\nVersion: 0.1.0\nTitle: Forbidden\nLicense: MIT\n"),
        )
        .expect("write desc");
        let out = tmp.path().join(format!("{forbidden}.xr"));
        assert!(
            port_r_package(&src, &out, None).is_err(),
            "expected {forbidden} to be rejected"
        );
    }
}

#[test]
fn port_build_tarball_file_registry_add_sync_and_check_stub() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let r_pkg = tmp.path().join("demopkg");
    fs::create_dir_all(r_pkg.join("R")).expect("mkdir R");
    fs::write(
        r_pkg.join("DESCRIPTION"),
        "Package: demopkg\nVersion: 0.1.0\nTitle: Demo Pkg\nLicense: MIT\nNeedsCompilation: no\n",
    )
    .expect("desc");
    fs::write(r_pkg.join("NAMESPACE"), "export(demo_add)\n").expect("ns");
    fs::write(
        r_pkg.join("R").join("demo.R"),
        "demo_add <- function(x, y = 1) x + y\n",
    )
    .expect("R code");

    let ported = tmp.path().join("demopkg.xr");
    let rep = port_r_package(&r_pkg, &ported, None).expect("port");
    assert_eq!(rep.target_package, "demopkg.xr");
    assert!(ported.join("R").join("demo.xr").is_file());
    // Replace auto-stub with strictly typed stub to prove typechecking flows through XRAN
    fs::write(
        ported.join("inst").join("stubs").join("demopkg.xr.d.xr"),
        "demo_add <- function(x: Numeric!na, y: Numeric = 1): Numeric { x + y }\n",
    )
    .expect("typed stub");

    let (pkg_name, version, tb_bytes) =
        build_dual_xran_tarball(&ported).expect("build dual tarball");
    assert_eq!(pkg_name, "demopkg.xr");
    assert_eq!(version, "0.1.0");

    // Populate a file:// registry directory
    let reg_dir = tmp.path().join("reg");
    fs::create_dir_all(reg_dir.join("cas")).expect("cas");
    use sha2::{Digest, Sha256};
    let sha = hex::encode(Sha256::digest(&tb_bytes));
    let cas_rel = format!("cas/{sha}.tar.gz");
    fs::write(reg_dir.join(&cas_rel), &tb_bytes).expect("write cas tarball");

    let mut idx = RegistryIndex {
        registry_version: 1,
        packages: Default::default(),
    };
    idx.packages.insert(
        "demopkg.xr".to_string(),
        vec![xr_pkg::RegistryPackageVersion {
            name: "demopkg.xr".to_string(),
            cli_alias: "demopkg-xr".to_string(),
            version: "0.1.0".to_string(),
            title: "Demo Pkg".to_string(),
            license: "MIT".to_string(),
            needs_compilation: "no".to_string(),
            depends: vec![],
            imports: vec![],
            suggests: vec![],
            linking_to: vec![],
            tarball_sha256: sha.clone(),
            tree_sha256: String::new(),
            d_xr_sha256: None,
            tarball_path: cas_rel,
            stub_path: None,
            size_bytes: tb_bytes.len() as u64,
            audit_sha256: None,
            signing_payload: None,
            signer_pubkey_hex: None,
            signature_hex: None,
        }],
    );
    fs::write(
        reg_dir.join("index.json"),
        serde_json::to_string_pretty(&idx).expect("json"),
    )
    .expect("write index");

    let consumer = tmp.path().join("consumer");
    let reg_url = format!("file://{}", reg_dir.display());
    let cas_env = tmp.path().join("xr_cas");
    let _ = CasStore::new(&cas_env);

    let init_out = Command::new(xr_bin())
        .args(["init", consumer.to_str().unwrap(), "--registry", &reg_url])
        .output()
        .expect("xr init");
    assert!(init_out.status.success(), "{:?}", init_out);

    assert_eq!(normalize_pkg_query("demopkg-xr"), "demopkg.xr");
    let add_out = Command::new(xr_bin())
        .env("XR_CAS_DIR", &cas_env)
        .args([
            "add",
            "demopkg-xr",
            "--project",
            consumer.to_str().unwrap(),
            "--registry",
            &reg_url,
        ])
        .output()
        .expect("xr add");
    assert!(
        add_out.status.success(),
        "xr add failed: {}",
        String::from_utf8_lossy(&add_out.stderr)
    );
    assert!(consumer.join("xr.lock").is_file());
    assert!(
        consumer
            .join(".xr")
            .join("library")
            .join("demopkg.xr")
            .join("R")
            .join("demo.R")
            .is_file()
    );

    // Valid call passes xr check
    let ok_script = consumer.join("ok.xr");
    fs::write(
        &ok_script,
        "library(demopkg.xr)\nres <: Numeric <- demo_add(2, 3)\n",
    )
    .expect("ok.xr");
    let chk_ok = Command::new(xr_bin())
        .args(["check", ok_script.to_str().unwrap()])
        .output()
        .expect("check ok");
    assert!(
        chk_ok.status.success(),
        "expected ok.xr to pass: {}",
        String::from_utf8_lossy(&chk_ok.stdout)
    );

    // Type mismatch against .d.xr stub fails xr check!
    let bad_script = consumer.join("bad.xr");
    fs::write(
        &bad_script,
        "library(demopkg.xr)\nres <: Numeric <- demo_add(\"oops\", 3)\n",
    )
    .expect("bad.xr");
    let chk_bad = Command::new(xr_bin())
        .args(["check", bad_script.to_str().unwrap()])
        .output()
        .expect("check bad");
    assert!(
        !chk_bad.status.success(),
        "expected bad.xr to fail typecheck"
    );
}

#[test]
fn xr_check_deny_warnings_and_unbounded_lint_fix() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let warn_file = tmp.path().join("warn.xr");
    fs::write(&warn_file, "if (TRUE) { v <- 1 }\nx <- v + 1\n").expect("write warn.xr");

    let chk_default = Command::new(xr_bin())
        .args(["check", warn_file.to_str().unwrap()])
        .output()
        .expect("check default");
    assert!(
        chk_default.status.success(),
        "expected warning-only file to exit 0 without --deny-warnings: {}",
        String::from_utf8_lossy(&chk_default.stdout)
    );

    let chk_deny = Command::new(xr_bin())
        .args(["check", "--deny-warnings", warn_file.to_str().unwrap()])
        .output()
        .expect("check deny-warnings");
    assert!(
        !chk_deny.status.success(),
        "expected warning-only file to exit 1 with --deny-warnings"
    );

    // 7 MachineApplicable XR0005 fixes (> old 4-fix cap) repaired in one invocation
    let fix_file = tmp.path().join("many_fixes.xr");
    let mut fix_src = String::new();
    for i in 0..7 {
        fix_src.push_str(&format!("v{i}: Numeric <- {i}.0\n"));
    }
    fs::write(&fix_file, &fix_src).expect("write many_fixes.xr");

    let lint_fix = Command::new(xr_bin())
        .args(["lint", "--fix", fix_file.to_str().unwrap()])
        .output()
        .expect("lint --fix");
    assert!(
        lint_fix.status.success(),
        "xr lint --fix failed: {}",
        String::from_utf8_lossy(&lint_fix.stderr)
    );
    let after = fs::read_to_string(&fix_file).expect("read fixed");
    for i in 0..7 {
        assert!(
            after.contains(&format!("v{i} <: Numeric <- {i}.0")),
            "expected v{i} to be fixed, got:\n{after}"
        );
    }
}
