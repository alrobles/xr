//! Content-Length-framed Language Server Protocol (LSP) stdio loop (`xr lsp`).

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use serde_json::{Value, json};
use xr_diagnostic::{DiagnosticIr, Severity};

use crate::check_source_in_project;

/// Runs the `Content-Length`-framed LSP server over `stdin`/`stdout`.
pub fn run_stdio_lsp_server() -> anyhow::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    run_lsp_loop(stdin.lock(), stdout.lock())
}

/// Runs the `Content-Length`-framed LSP loop over arbitrary `BufRead` / `Write` streams.
pub fn run_lsp_loop<R: BufRead, W: Write>(mut reader: R, mut writer: W) -> anyhow::Result<()> {
    let mut docs: HashMap<String, (u64, String)> = HashMap::new();
    let mut shutdown_requested = false;

    while let Some(msg_bytes) = read_lsp_frame(&mut reader)? {
        let req: Value = match serde_json::from_slice(&msg_bytes) {
            Ok(v) => v,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") }
                });
                write_lsp_frame(&mut writer, &resp)?;
                continue;
            }
        };

        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let id = req.get("id").cloned();

        match method {
            "initialize" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": {
                        "capabilities": {
                            "textDocumentSync": {
                                "openClose": true,
                                "change": 1,
                                "save": { "includeText": true }
                            }
                        },
                        "serverInfo": {
                            "name": "xr-lsp",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }
                });
                write_lsp_frame(&mut writer, &resp)?;
            }
            "initialized" => {}
            "textDocument/didOpen" => {
                if let Some(td) = req.pointer("/params/textDocument")
                    && let (Some(uri), Some(text)) = (
                        td.get("uri").and_then(Value::as_str),
                        td.get("text").and_then(Value::as_str),
                    )
                {
                    let ver = td.get("version").and_then(Value::as_u64).unwrap_or(1);
                    docs.insert(uri.to_string(), (ver, text.to_string()));
                    publish_diagnostics(&mut writer, uri, ver, text)?;
                }
            }
            "textDocument/didChange" => {
                if let Some(uri) = req
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    && let Some(changes) = req
                        .pointer("/params/contentChanges")
                        .and_then(Value::as_array)
                    && let Some(last) = changes.last()
                    && let Some(text) = last.get("text").and_then(Value::as_str)
                {
                    let ver = req
                        .pointer("/params/textDocument/version")
                        .and_then(Value::as_u64)
                        .unwrap_or(1);
                    docs.insert(uri.to_string(), (ver, text.to_string()));
                    publish_diagnostics(&mut writer, uri, ver, text)?;
                }
            }
            "textDocument/didSave" => {
                if let Some(uri) = req
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                {
                    let text_opt = req
                        .pointer("/params/text")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| docs.get(uri).map(|(_, t)| t.clone()));
                    if let Some(text) = text_opt {
                        let ver = docs.get(uri).map_or(1, |(v, _)| *v);
                        docs.insert(uri.to_string(), (ver, text.clone()));
                        publish_diagnostics(&mut writer, uri, ver, &text)?;
                    }
                }
            }
            "shutdown" => {
                shutdown_requested = true;
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": Value::Null
                });
                write_lsp_frame(&mut writer, &resp)?;
            }
            "exit" => {
                let _ = shutdown_requested;
                break;
            }
            _ => {
                if let Some(req_id) = id {
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32601, "message": format!("Method not found: {method}") }
                    });
                    write_lsp_frame(&mut writer, &resp)?;
                }
            }
        }
    }
    Ok(())
}

fn read_lsp_frame<R: BufRead>(reader: &mut R) -> anyhow::Result<Option<Vec<u8>>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("Content-Length")
        {
            content_length = Some(v.trim().parse::<usize>()?);
        }
    }
    let len = content_length.ok_or_else(|| anyhow::anyhow!("missing Content-Length header"))?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(buf))
}

fn write_lsp_frame<W: Write>(writer: &mut W, payload: &Value) -> anyhow::Result<()> {
    let body = serde_json::to_vec(payload)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

fn publish_diagnostics<W: Write>(
    writer: &mut W,
    uri: &str,
    version: u64,
    text: &str,
) -> anyhow::Result<()> {
    let path = uri_to_path(uri);
    let (diags, _) = check_source_in_project(&path, text, version);
    let lsp_diags: Vec<Value> = diags.iter().map(to_lsp_diagnostic).collect();
    let notif = json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "version": version,
            "diagnostics": lsp_diags,
        }
    });
    write_lsp_frame(writer, &notif)
}

fn uri_to_path(uri: &str) -> PathBuf {
    if let Some(p) = uri.strip_prefix("file://") {
        PathBuf::from(p)
    } else {
        PathBuf::from(uri)
    }
}

fn to_lsp_diagnostic(d: &DiagnosticIr) -> Value {
    let sev = match d.severity {
        Severity::Error => 1,
        Severity::Warning => 2,
        Severity::Info => 3,
        Severity::Hint => 4,
    };
    let s = &d.primary_span.utf16_0based;
    json!({
        "range": {
            "start": { "line": s.start_line, "character": s.start_col },
            "end": { "line": s.end_line, "character": s.end_col }
        },
        "severity": sev,
        "code": d.code,
        "source": "xr",
        "message": d.message,
    })
}
