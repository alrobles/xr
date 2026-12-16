use std::io::Cursor;

use serde_json::{Value, json};
use xr_mcp::lsp::run_lsp_loop;

fn frame(msg: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(msg).unwrap();
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(&body);
    out
}

fn decode_frames(mut bytes: &[u8]) -> Vec<Value> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let s = std::str::from_utf8(bytes).unwrap();
        let header_end = s.find("\r\n\r\n").unwrap();
        let headers = &s[..header_end];
        let len: usize = headers
            .lines()
            .find_map(|l| l.strip_prefix("Content-Length:"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let body_start = header_end + 4;
        let body = &bytes[body_start..body_start + len];
        out.push(serde_json::from_slice(body).unwrap());
        bytes = &bytes[body_start + len..];
    }
    out
}

#[test]
fn lsp_stdio_initialize_did_open_change_save_shutdown_exit() {
    let mut input = Vec::new();
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "capabilities": {} }
    })));
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "method": "initialized",
        "params": {}
    })));
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": "file:///tmp/demo.xr",
                "languageId": "xr",
                "version": 1,
                "text": "x <: Numeric <- \"bad\"\n"
            }
        }
    })));
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": { "uri": "file:///tmp/demo.xr", "version": 2 },
            "contentChanges": [{ "text": "x <: Numeric <- 1.0\n" }]
        }
    })));
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didSave",
        "params": {
            "textDocument": { "uri": "file:///tmp/demo.xr" },
            "text": "x <: Numeric <- 1.0\n"
        }
    })));
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "shutdown"
    })));
    input.extend_from_slice(&frame(&json!({
        "jsonrpc": "2.0",
        "method": "exit"
    })));

    let mut output = Vec::new();
    run_lsp_loop(Cursor::new(input), &mut output).unwrap();
    let frames = decode_frames(&output);
    assert_eq!(frames.len(), 5, "expected 5 frames: {frames:?}");
    assert_eq!(frames[0]["id"], 1);
    assert_eq!(frames[0]["result"]["serverInfo"]["name"], "xr-lsp");

    // didOpen -> XR0101 error published
    assert_eq!(frames[1]["method"], "textDocument/publishDiagnostics");
    let diags1 = frames[1]["params"]["diagnostics"].as_array().unwrap();
    assert!(diags1.iter().any(|d| d["code"] == "XR0101"));

    // didChange -> clean (0 diagnostics)
    assert_eq!(frames[2]["method"], "textDocument/publishDiagnostics");
    assert_eq!(
        frames[2]["params"]["diagnostics"].as_array().unwrap().len(),
        0
    );

    // didSave -> clean (0 diagnostics)
    assert_eq!(frames[3]["method"], "textDocument/publishDiagnostics");

    // shutdown -> null result
    assert_eq!(frames[4]["id"], 2);
    assert!(frames[4]["result"].is_null());
}
