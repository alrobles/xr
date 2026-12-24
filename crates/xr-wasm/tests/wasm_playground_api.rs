use std::path::Path;
use std::process::Command;

use serde_json::Value;
use xr_wasm::evaluate_playground_request;

#[test]
fn playground_compile_fix_format_and_native_outputs_work() {
    let broken = serde_json::json!({
        "action": "compile",
        "source": "fit <- optim(c(0, 0), function(p) sum(p * p))\nclosed_fit <: List<{ par: Numeric!finite, convergence: Integer!na }> <- list(par = fit$par, convergence = 0L)\nx <- closed_fit$convergenc\n"
    })
    .to_string();
    let resp: Value = serde_json::from_str(&evaluate_playground_request(&broken)).expect("json");
    assert_eq!(resp["ok"], false);
    assert_eq!(resp["error_count"], 1);
    assert_eq!(resp["diagnostics"][0]["code"], "XR0201");
    assert_eq!(resp["diagnostics"][0]["has_fix"], true);

    let fixed_req = serde_json::json!({
        "action": "fix",
        "source": "f <- function(x: Numeric) -> Numeric {\n  x + 1.0\n}\nclosed_fit <: List<{ par: Numeric!finite, convergence: Integer!na }> <- list(par = 1.0, convergence = 0L)\nx <- closed_fit$convergenc\n"
    })
    .to_string();
    let fixed: Value =
        serde_json::from_str(&evaluate_playground_request(&fixed_req)).expect("json");
    assert_eq!(fixed["ok"], true, "unexpected fixed diags: {fixed:?}");
    assert!(fixed["fixes_applied"].as_u64().unwrap_or(0) >= 2);
    assert!(
        fixed["source"]
            .as_str()
            .unwrap_or("")
            .contains("closed_fit$convergence")
    );

    let native_req = serde_json::json!({
        "action": "compile",
        "source": "@native\nsum_sq <- function(x: Numeric!finite): Numeric {\n  acc <- 0.0\n  for (i in seq_along(x)) {\n    acc <- acc + x[i] * x[i]\n  }\n  acc\n}\n"
    })
    .to_string();
    let native_resp: Value =
        serde_json::from_str(&evaluate_playground_request(&native_req)).expect("json");
    assert_eq!(
        native_resp["ok"], true,
        "diags={:?}",
        native_resp["diagnostics"]
    );
    assert_eq!(native_resp["has_native"], true);
    assert!(
        !native_resp["rust_kernels_rs"]
            .as_str()
            .unwrap_or("")
            .is_empty()
    );
    assert!(!native_resp["c_shim_c"].as_str().unwrap_or("").is_empty());
}

#[test]
fn nodejs_executes_real_wasm32_binary_over_linear_memory_abi() {
    let wasm_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/wasm32-unknown-unknown/release/xr_wasm.wasm");
    if !wasm_path.is_file() {
        return;
    }
    if Command::new("node").arg("--version").output().is_err() {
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
  function call(req) {
    const bytes = enc.encode(JSON.stringify(req));
    const ptr = exp.xr_wasm_alloc(bytes.length);
    new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes);
    const outLen = exp.xr_wasm_run(ptr, bytes.length);
    exp.xr_wasm_free(ptr, bytes.length);
    const outPtr = exp.xr_wasm_result_ptr();
    return JSON.parse(dec.decode(new Uint8Array(exp.memory.buffer, outPtr, outLen)));
  }
  const r1 = call({
    action: 'compile',
    source: '# Cálculo ecológico\nmu <: Numeric!finite <- 2.5\ny <- mu + 1.0\n'
  });
  if (!r1.ok || r1.error_count !== 0 || !r1.pure_r.includes('mu <- 2.5')) {
    console.error('r1 failed:', r1);
    process.exit(1);
  }
  const r2 = call({
    action: 'fix',
    source: 'cfit <: List<{ par: Numeric!finite, convergence: Integer!na }> <- list(par = 1.0, convergence = 0L)\nz <- cfit$convergenc\n'
  });
  if (!r2.ok || r2.fixes_applied < 1 || !r2.source.includes('cfit$convergence')) {
    console.error('r2 failed:', r2);
    process.exit(1);
  }
  console.log('WASM_NODE_OK', r1.bindings.length, r2.fixes_applied);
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
        "node wasm test failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("WASM_NODE_OK"), "stdout: {stdout}");
}
