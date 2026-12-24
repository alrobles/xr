use std::path::Path;
use std::process::Command;

use serde_json::Value;
use xr_wasm::evaluate_terminal_request;

fn exec_cmd(command: &str) -> Value {
    let req = serde_json::json!({ "op": "exec", "command": command }).to_string();
    serde_json::from_str(&evaluate_terminal_request(&req)).expect("json")
}

#[test]
fn virtual_memfs_terminal_supports_check_fix_cran_rd_type_explain_and_delegation() {
    let reset = serde_json::json!({ "op": "reset" }).to_string();
    let r_reset: Value = serde_json::from_str(&evaluate_terminal_request(&reset)).expect("json");
    assert_eq!(r_reset["ok"], true);
    let files: Vec<String> = r_reset["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(files.contains(&"DESCRIPTION".to_string()));
    assert!(files.contains(&"NAMESPACE".to_string()));
    assert!(files.contains(&"R/model.xr".to_string()));
    assert!(files.contains(&"R/kernels.xr".to_string()));

    let tree = exec_cmd("tree");
    assert_eq!(tree["ok"], true);
    assert!(tree["stdout"].as_str().unwrap().contains("R/model.xr"));

    // 1. Default ecoxr package passes cross-file xr check .
    let chk = exec_cmd("xr check .");
    assert_eq!(chk["ok"], true, "stderr={}", chk["stderr"]);
    assert!(chk["stdout"].as_str().unwrap().contains("0 errors"));

    // 2. Inject a field typo into R/model.xr and verify xr check . catches XR0201 and xr check --fix repairs it
    let bad_src = concat!(
        "ricker_step <- function(n: Numeric!finite, r: Numeric!finite, k: Numeric!finite): Numeric {\n",
        "  n * exp(r * (1.0 - n / k))\n",
        "}\n",
        "fit_niche_par <- function(start: Numeric!finite): List<{ par: Numeric!finite, value: Numeric!finite, convergence: Integer!na }> {\n",
        "  res <- optim(start, function(p) sum((p - 2.0)^2))\n",
        "  closed <- list(par = res$par, value = res$value, convergence = res$convergence)\n",
        "  bad <- closed$convergenc\n",
        "  closed\n",
        "}\n",
    );
    let write_req = serde_json::json!({
        "op": "write",
        "path": "R/model.xr",
        "content": bad_src,
    })
    .to_string();
    let _: Value = serde_json::from_str(&evaluate_terminal_request(&write_req)).expect("json");

    let chk_bad = exec_cmd("xr check .");
    assert_eq!(chk_bad["ok"], false);
    assert!(chk_bad["stderr"].as_str().unwrap().contains("XR0201"));

    // xr run must fail fast on static errors and must NOT emit delegate_runtime
    let run_bad = exec_cmd("xr run R/model.xr");
    assert_eq!(run_bad["ok"], false);
    assert!(run_bad["delegate_runtime"].is_null());

    // xr check --fix repairs closed$convergenc -> closed$convergence
    let fixed = exec_cmd("xr check --fix");
    assert_eq!(fixed["ok"], true, "stderr={}", fixed["stderr"]);
    let fixed_stdout = fixed["stdout"].as_str().unwrap();
    assert!(fixed_stdout.contains("Applied "), "stdout={fixed_stdout}");
    let repaired = exec_cmd("cat R/model.xr");
    assert!(
        repaired["stdout"]
            .as_str()
            .unwrap()
            .contains("closed$convergence"),
        "repaired={}",
        repaired["stdout"]
    );

    // Reset to clean ecoxr before build/doc checks
    let _: Value = serde_json::from_str(&evaluate_terminal_request(&reset)).expect("json");

    // 3. xr build --cran . --out dist materializes R/*.R, Rust+C @native, Makevars, and .d.xr stubs
    let cran = exec_cmd("xr build --cran . --out dist");
    assert_eq!(cran["ok"], true, "stderr={}", cran["stderr"]);
    let dist_files: Vec<String> = cran["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    for expected in [
        "dist/DESCRIPTION",
        "dist/NAMESPACE",
        "dist/R/model.R",
        "dist/R/kernels.R",
        "dist/src/rust/xr_native_kernels.rs",
        "dist/src/xr_native_shim.c",
        "dist/src/Makevars",
        "dist/inst/stubs/ecoxr.d.xr",
    ] {
        assert!(
            dist_files.contains(&expected.to_string()),
            "missing {expected} in {dist_files:?}"
        );
    }
    let ns_dist = exec_cmd("cat dist/NAMESPACE");
    assert!(
        ns_dist["stdout"]
            .as_str()
            .unwrap()
            .contains("useDynLib(ecoxr, .registration = TRUE)")
    );

    // 4. xr doc rd . materializes man/*.Rd
    let rd = exec_cmd("xr doc rd .");
    assert_eq!(rd["ok"], true, "stderr={}", rd["stderr"]);
    let rd_files: Vec<String> = rd["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(rd_files.contains(&"man/ricker_step.Rd".to_string()));
    assert!(rd_files.contains(&"man/fit_niche_par.Rd".to_string()));
    assert!(rd_files.contains(&"man/weighted_energy.Rd".to_string()));

    // 5. xr type & xr explain
    let ty = exec_cmd("xr type fit_niche_par(c(0.0, 0.0))$par");
    assert_eq!(ty["ok"], true, "stderr={}", ty["stderr"]);
    assert!(ty["stdout"].as_str().unwrap().contains("Numeric!finite"));

    let ex = exec_cmd("xr explain XR0201");
    assert_eq!(ex["ok"], true);
    assert!(ex["stdout"].as_str().unwrap().contains("XR0201"));

    // 6. xr run prepares Revision 2 WebR Worker delegation payload
    let run_ok = exec_cmd("xr run R/model.xr");
    assert_eq!(run_ok["ok"], true, "stderr={}", run_ok["stderr"]);
    assert_eq!(run_ok["delegate_runtime"]["target"], "webr-worker");
    assert_eq!(run_ok["delegate_runtime"]["mode"], "run");
    assert!(
        !run_ok["delegate_runtime"]["entry_pure_r"]
            .as_str()
            .unwrap()
            .is_empty()
    );

    // 7. xr eval & :r static check + delegation + REPL lowering
    let eval_ok = exec_cmd("xr eval \"fit_niche_par(c(0.0, 0.0))$par\"");
    assert_eq!(eval_ok["ok"], true, "stderr={}", eval_ok["stderr"]);
    assert_eq!(eval_ok["delegate_runtime"]["target"], "webr-worker");
    assert_eq!(eval_ok["delegate_runtime"]["mode"], "eval");
    assert_eq!(
        eval_ok["delegate_runtime"]["inferred_type"],
        "Numeric!finite"
    );

    let eval_bad = exec_cmd("xr eval \"fit_niche_par(c(0.0, 0.0))$convergenc\"");
    assert_eq!(eval_bad["ok"], false);
    assert!(eval_bad["stderr"].as_str().unwrap().contains("XR0201"));
    assert!(eval_bad["delegate_runtime"].is_null());

    let shortcut_ok = exec_cmd(":r ricker_step(c(10.0, 20.0), 0.3, 100.0)");
    assert_eq!(shortcut_ok["ok"], true, "stderr={}", shortcut_ok["stderr"]);
    assert_eq!(shortcut_ok["delegate_runtime"]["mode"], "eval");

    let repl_req = serde_json::json!({
        "op": "repl",
        "command": "mu <: Numeric!finite <- 2.5"
    })
    .to_string();
    let repl_resp: Value =
        serde_json::from_str(&evaluate_terminal_request(&repl_req)).expect("json");
    assert_eq!(repl_resp["ok"], true, "stderr={}", repl_resp["stderr"]);
    assert_eq!(repl_resp["delegate_runtime"]["mode"], "repl_line");
    assert!(
        repl_resp["delegate_runtime"]["entry_pure_r"]
            .as_str()
            .unwrap()
            .contains("mu <- 2.5")
    );
}

#[test]
fn nodejs_executes_real_wasm32_terminal_session_over_memfs() {
    let wasm_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/wasm32-unknown-unknown/release/xr_wasm.wasm");
    if !wasm_path.is_file() || Command::new("node").arg("--version").output().is_err() {
        return;
    }

    let js = r#"
const fs = require('fs');
const wasmBytes = fs.readFileSync(process.argv[1]);
(async () => {
  const { instance } = await WebAssembly.instantiate(wasmBytes, {});
  const exp = instance.exports;
  const enc = new TextEncoder();
  const dec = new TextDecoder();
  function termCall(req) {
    const bytes = enc.encode(JSON.stringify(req));
    const ptr = exp.xr_wasm_alloc(bytes.length);
    new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes);
    const outLen = exp.xr_wasm_term_run(ptr, bytes.length);
    exp.xr_wasm_free(ptr, bytes.length);
    const outPtr = exp.xr_wasm_result_ptr();
    return JSON.parse(dec.decode(new Uint8Array(exp.memory.buffer, outPtr, outLen)));
  }
  const c1 = termCall({ op: 'exec', command: 'xr check .' });
  const c2 = termCall({ op: 'exec', command: 'xr build --cran . --out dist' });
  const c3 = termCall({ op: 'exec', command: 'xr doc rd .' });
  const c4 = termCall({ op: 'exec', command: 'xr type ricker_step(c(10.0, 20.0), 0.3, 100.0)' });
  if (!c1.ok || !c2.ok || !c3.ok || !c4.ok) {
    console.error('term failed:', { c1, c2, c3, c4 });
    process.exit(1);
  }
  if (!c2.files.includes('dist/R/model.R') || !c3.files.includes('man/ricker_step.Rd')) {
    console.error('missing virtual artifacts:', c3.files);
    process.exit(1);
  }
  if (!c4.stdout.includes('Numeric')) {
    console.error('unexpected xr type output:', c4.stdout);
    process.exit(1);
  }
  console.log('WASM_TERM_NODE_OK', c3.files.length);
})();
"#;
    let out = Command::new("node")
        .arg("-e")
        .arg(js)
        .arg(&wasm_path)
        .output()
        .expect("run node");
    assert!(
        out.status.success(),
        "node wasm terminal test failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("WASM_TERM_NODE_OK"), "stdout: {stdout}");
}
