//! Stdio JSON-RPC 2.0 Model Context Protocol (MCP) server for `xr` (`xr mcp`).

use std::io::{self, BufRead, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;

use serde_json::{Value, json};
use xr_diagnostic::explain_code;
use xr_pkg::XrLockfile;
use xr_transpile::{build_cran_target, format_xr_source};

use crate::{apply_all_machine_fixes, check_source_in_project};

/// Runs the line-delimited JSON-RPC 2.0 MCP server over `stdin`/`stdout`.
pub fn run_stdio_mcp_server() -> anyhow::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let raw = line?;
        if raw.trim().is_empty() {
            continue;
        }
        if let Some(resp) = handle_mcp_jsonrpc(&raw) {
            writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
            stdout.flush()?;
        }
    }
    Ok(())
}

/// Processes a single JSON-RPC 2.0 MCP request line, returning `None` for notifications.
#[must_use]
pub fn handle_mcp_jsonrpc(raw: &str) -> Option<Value> {
    let req: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(err) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("Parse error: {err}") }
            }));
        }
    };

    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }

    let req_id = id.unwrap_or(Value::Null);
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| dispatch_method(method, &params)));
    match outcome {
        Ok(Ok(result)) => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": result
        })),
        Ok(Err((code, message))) => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": { "code": code, "message": message }
        })),
        Err(_) => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": { "code": -32603, "message": "internal compiler panic caught by xr-mcp guard" }
        })),
    }
}

fn dispatch_method(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "xr-mcp", "version": env!("CARGO_PKG_VERSION") }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing tool 'name'".to_string()))?;
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            call_tool(name, &args)
        }
        _ => Err((-32601, format!("Method not found: {method}"))),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "xr_check",
            "description": "Statically parse, lower, and typecheck .xr/.R source without launching R.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": { "type": "string" },
                    "source": { "type": "string" }
                },
                "required": ["source"]
            }
        },
        {
            "name": "xr_explain",
            "description": "Return deterministic offline explanation for an XR diagnostic code.",
            "inputSchema": {
                "type": "object",
                "properties": { "code": { "type": "string" } },
                "required": ["code"]
            }
        },
        {
            "name": "xr_format",
            "description": "Format .xr/.R source using the lossless CST formatter.",
            "inputSchema": {
                "type": "object",
                "properties": { "source": { "type": "string" } },
                "required": ["source"]
            }
        },
        {
            "name": "xr_apply_fixes",
            "description": "Apply machine-applicable trivia-safe fixes to .xr source.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": { "type": "string" },
                    "source": { "type": "string" }
                },
                "required": ["source"]
            }
        },
        {
            "name": "xr_transpile_cran",
            "description": "Transpile an .xr file or package directory into CRAN-compatible .R.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "out": { "type": "string" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "xr_lock_verify",
            "description": "Validate canonical xr.lock TOML SHA-256 invariants.",
            "inputSchema": {
                "type": "object",
                "properties": { "lockfile_toml": { "type": "string" } },
                "required": ["lockfile_toml"]
            }
        },
        {
            "name": "xr_check_package",
            "description": "Multi-file check of an R/xr package directory (DESCRIPTION, NAMESPACE, R/, .xr/library/).",
            "inputSchema": {
                "type": "object",
                "properties": { "pkg_dir": { "type": "string" } },
                "required": ["pkg_dir"]
            }
        },
        {
            "name": "xr_materialize_library",
            "description": "Materialize offline .xr/library/ from xr.lock and verified 0444 CasStore.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pkg_dir": { "type": "string" },
                    "cas_dir": { "type": "string" }
                },
                "required": ["pkg_dir", "cas_dir"]
            }
        },
        {
            "name": "xr_verify_and_autofix",
            "description": "Apply machine-applicable fixes, format CST, check types/contracts, and return SIMD/elision telemetry + inline explain guidance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "file": { "type": "string" },
                    "source": { "type": "string" },
                    "write": { "type": "boolean" },
                    "deny_warnings": { "type": "boolean" },
                    "test_contracts": { "type": "boolean" }
                }
            }
        },
        {
            "name": "xr_donate_pure_r",
            "description": "Donate an .xr file, source string, or package directory into zero-residue standard R (--pure-r).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "source": { "type": "string" },
                    "out": { "type": "string" }
                }
            }
        },
        {
            "name": "xr_verify_s2_stubs",
            "description": "Write (optional) and verify canonical inst/stubs/<pkg>.d.xr XRAN S2_AUTO_GATED SHA-256 parity.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pkg_dir": { "type": "string" },
                    "write": { "type": "boolean" }
                },
                "required": ["pkg_dir"]
            }
        },
        {
            "name": "xr_run_verified",
            "description": "Statically verify an .xr script (--deny-warnings) and execute it in the warm xr-worker daemon.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "deny_warnings": { "type": "boolean" },
                    "daemon": { "type": "boolean" },
                    "args": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["path"]
            }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> Result<Value, (i64, String)> {
    match name {
        "xr_check" => {
            let file = args
                .get("file")
                .and_then(Value::as_str)
                .unwrap_or("buffer.xr");
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'source'".to_string()))?;
            let (diags, timings) = check_source_in_project(Path::new(file), source, 1);
            let telemetry = crate::telemetry::collect_contract_telemetry(file, source);
            let text = serde_json::to_string_pretty(&json!({
                "diagnostics": diags,
                "timings": timings,
                "native_kernels": telemetry.native_kernels,
                "elided_call_sites": telemetry.elided_call_sites,
            }))
            .map_err(|e| (-32603, e.to_string()))?;
            Ok(mcp_text_result(text, false))
        }
        "xr_explain" => {
            let code = args
                .get("code")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'code'".to_string()))?;
            match explain_code(code) {
                Some(tpl) => Ok(mcp_text_result(
                    format!(
                        "{} — {}\n\n{}\n\nRemediation: {}",
                        tpl.code, tpl.title, tpl.summary, tpl.remediation
                    ),
                    false,
                )),
                None => Ok(mcp_text_result(
                    format!("Unknown diagnostic code: {code}"),
                    true,
                )),
            }
        }
        "xr_format" => {
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'source'".to_string()))?;
            match format_xr_source(source) {
                Ok(formatted) => Ok(mcp_text_result(formatted, false)),
                Err(err) => Ok(mcp_text_result(err.to_string(), true)),
            }
        }
        "xr_apply_fixes" => {
            let file = args
                .get("file")
                .and_then(Value::as_str)
                .unwrap_or("buffer.xr");
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'source'".to_string()))?;
            let (current, applied) = apply_all_machine_fixes(Path::new(file), source);
            let text = serde_json::to_string_pretty(&json!({
                "applied_fixes": applied,
                "source": current,
            }))
            .map_err(|e| (-32603, e.to_string()))?;
            Ok(mcp_text_result(text, false))
        }
        "xr_transpile_cran" => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'path'".to_string()))?;
            let out = args.get("out").and_then(Value::as_str).map(Path::new);
            match build_cran_target(Path::new(path), out) {
                Ok(rep) => Ok(mcp_text_result(
                    json!({
                        "output_root": rep.output_root,
                        "transpiled_files": rep.transpiled_files,
                        "copied_files": rep.copied_files,
                    })
                    .to_string(),
                    false,
                )),
                Err(err) => Ok(mcp_text_result(err.to_string(), true)),
            }
        }
        "xr_lock_verify" => {
            let raw = args
                .get("lockfile_toml")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'lockfile_toml'".to_string()))?;
            match XrLockfile::from_toml_str(raw).and_then(|l| l.validate().map(|()| l)) {
                Ok(lock) => Ok(mcp_text_result(
                    json!({
                        "valid": true,
                        "lock_version": lock.lock_version,
                        "packages": lock.packages.len(),
                    })
                    .to_string(),
                    false,
                )),
                Err(err) => Ok(mcp_text_result(err.to_string(), true)),
            }
        }
        "xr_check_package" => {
            let pkg_dir = args
                .get("pkg_dir")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'pkg_dir'".to_string()))?;
            match crate::pkg_check::check_package_dir(Path::new(pkg_dir)) {
                Ok(rep) => Ok(mcp_text_result(
                    serde_json::to_string_pretty(&rep).map_err(|e| (-32603, e.to_string()))?,
                    false,
                )),
                Err(err) => Ok(mcp_text_result(err.to_string(), true)),
            }
        }
        "xr_materialize_library" => {
            let pkg_dir = args
                .get("pkg_dir")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'pkg_dir'".to_string()))?;
            let cas_dir = args
                .get("cas_dir")
                .and_then(Value::as_str)
                .ok_or((-32602, "missing 'cas_dir'".to_string()))?;
            let cas = xr_pkg::CasStore::new(cas_dir);
            match xr_pkg::materialize_offline_library(Path::new(pkg_dir), &cas, None) {
                Ok(rep) => Ok(mcp_text_result(
                    serde_json::to_string_pretty(&rep).map_err(|e| (-32603, e.to_string()))?,
                    false,
                )),
                Err(err) => Ok(mcp_text_result(err.to_string(), true)),
            }
        }
        "xr_verify_and_autofix" => crate::compound_tools::mcp_verify_and_autofix(args),
        "xr_donate_pure_r" => crate::compound_tools::mcp_donate_pure_r(args),
        "xr_verify_s2_stubs" => crate::compound_tools::mcp_verify_s2_stubs(args),
        "xr_run_verified" => crate::compound_tools::mcp_run_verified(args),
        _ => Err((-32602, format!("Unknown tool: {name}"))),
    }
}

pub(crate) fn mcp_text_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn malformed_jsonrpc_returns_parse_error_without_panic() {
        let resp = handle_mcp_jsonrpc("{not valid json").unwrap();
        assert_eq!(resp["error"]["code"], -32700);
    }

    #[test]
    fn xr_check_resolves_project_library_stubs() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("demo");
        let stub_dir = proj
            .join(".xr")
            .join("library")
            .join("fakepkg")
            .join("inst")
            .join("stubs");
        fs::create_dir_all(&stub_dir).unwrap();
        fs::create_dir_all(proj.join("R")).unwrap();
        fs::write(proj.join("xr.toml"), "[package]\nname = \"demo\"\n").unwrap();
        fs::write(
            stub_dir.join("fakepkg.d.xr"),
            "double_val <- function(x: Numeric): Numeric { x * 2 }\n",
        )
        .unwrap();
        let script_path = proj.join("R").join("main.xr");
        fs::write(&script_path, "y <- fakepkg::double_val(3)\n").unwrap();

        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "xr_check",
                "arguments": {
                    "file": script_path.to_string_lossy(),
                    "source": "y <- fakepkg::double_val(3)\n"
                }
            }
        });
        let resp = handle_mcp_jsonrpc(&req.to_string()).unwrap();
        assert!(resp.get("error").is_none());
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert!(parsed["diagnostics"].as_array().unwrap().is_empty());
    }

    #[test]
    fn compound_v040_tools_listed_and_callable() {
        let list_req = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/list",
            "params": {}
        });
        let list_resp = handle_mcp_jsonrpc(&list_req.to_string()).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 12);

        let verify_req = json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "xr_verify_and_autofix",
                "arguments": {
                    "file": "demo.xr",
                    "source": "f <- function(x: Numeric!finite): Numeric { x + 1.0 }\n"
                }
            }
        });
        let verify_resp = handle_mcp_jsonrpc(&verify_req.to_string()).unwrap();
        let verify_txt = verify_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let verify_json: Value = serde_json::from_str(verify_txt).unwrap();
        assert_eq!(verify_json["clean"], true);

        let donate_req = json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "xr_donate_pure_r",
                "arguments": {
                    "source": "f <- function(x: Numeric!finite): Numeric { x + 1.0 }\n"
                }
            }
        });
        let donate_resp = handle_mcp_jsonrpc(&donate_req.to_string()).unwrap();
        let donate_txt = donate_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let donate_json: Value = serde_json::from_str(donate_txt).unwrap();
        assert_eq!(donate_json["status"], "ok");
        assert!(
            donate_json["r_source"]
                .as_str()
                .unwrap()
                .contains("stopifnot(all(is.finite(x)))")
        );

        let tmp = tempfile::tempdir().unwrap();
        let pkg = tmp.path().join("s2demo");
        fs::create_dir_all(pkg.join("R")).unwrap();
        fs::write(
            pkg.join("DESCRIPTION"),
            "Package: s2demo\nTitle: Demo\nVersion: 0.1.0\nLicense: MIT\n",
        )
        .unwrap();
        fs::write(pkg.join("NAMESPACE"), "export(add_one)\n").unwrap();
        fs::write(
            pkg.join("R/add.xr"),
            "add_one <- function(x: Numeric!finite): Numeric { x + 1.0 }\n",
        )
        .unwrap();

        let s2_req = json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "xr_verify_s2_stubs",
                "arguments": { "pkg_dir": pkg.to_string_lossy(), "write": true }
            }
        });
        let s2_resp = handle_mcp_jsonrpc(&s2_req.to_string()).unwrap();
        let s2_txt = s2_resp["result"]["content"][0]["text"].as_str().unwrap();
        let s2_json: Value = serde_json::from_str(s2_txt).unwrap();
        assert_eq!(s2_json["valid"], true);
    }
}
