//! Sprint 2 E2E CLI tests: gradual typechecking (`XR0201`, `XR0102`), `--timings`,
//! `xr explain XR0102`, and `xr lock-verify`.

use std::fs;
use std::process::Command;

fn xr_bin() -> &'static str {
    env!("CARGO_BIN_EXE_xr")
}

#[test]
fn cli_sprint2_typecheck_timings_explain_and_lock_verify() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. xr check --format agent-json --timings catches XR0201 with CandidateFix + XR0102
    let src_file = tmp.path().join("analysis.xr");
    fs::write(
        &src_file,
        "bad_col <- mtcars$mpgg\nbad_pipe <- mtcars |> lm(mpg ~ wt, data = _, subset = _)\n",
    )
    .unwrap();

    let out = Command::new(xr_bin())
        .args(["check", "--format", "agent-json", "--timings"])
        .arg(&src_file)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("timings_us parse=") && stderr.contains("typecheck="),
        "expected timings on stderr, got: {stderr}"
    );

    let diags: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let arr = diags.as_array().expect("diagnostics array");
    let codes: Vec<&str> = arr.iter().filter_map(|d| d["code"].as_str()).collect();
    assert!(codes.contains(&"XR0201"), "missing XR0201 in {codes:?}");
    assert!(codes.contains(&"XR0102"), "missing XR0102 in {codes:?}");

    let xr0201 = arr.iter().find(|d| d["code"] == "XR0201").unwrap();
    assert!(
        !xr0201["fixes"].as_array().unwrap().is_empty(),
        "expected CandidateFix on XR0201"
    );

    // 2. xr explain XR0102
    let exp = Command::new(xr_bin())
        .args(["explain", "XR0102"])
        .output()
        .unwrap();
    assert!(exp.status.success());
    assert!(String::from_utf8_lossy(&exp.stdout).contains("XR0102"));

    // 3. xr lock-verify
    let lock_path = tmp.path().join("xr.lock");
    let valid_sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    fs::write(
        &lock_path,
        format!(
            "lock_version = 1\n\n[[packages]]\nname = \"stats\"\nversion = \"4.3.3\"\nsource_tarball_sha256 = \"{valid_sha}\"\n"
        ),
    )
    .unwrap();
    let lock_ok = Command::new(xr_bin())
        .arg("lock-verify")
        .arg(&lock_path)
        .output()
        .unwrap();
    assert!(lock_ok.status.success(), "lock-verify failed: {lock_ok:?}");
}
