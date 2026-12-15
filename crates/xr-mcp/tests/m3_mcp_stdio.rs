//! M3 integration test for stdio JSON-RPC 2.0 MCP server (`xr-mcp`).

use serde_json::{Value, json};
use xr_mcp::server::handle_mcp_jsonrpc;

#[test]
fn mcp_initialize_list_and_check_fix_explain_roundtrip() {
    let init = handle_mcp_jsonrpc(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
    )
    .expect("initialize response");
    assert_eq!(init["result"]["serverInfo"]["name"], "xr-mcp");

    // Notification returns None
    assert!(
        handle_mcp_jsonrpc(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none()
    );

    let list = handle_mcp_jsonrpc(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
        .expect("tools/list");
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "xr_check"));
    assert!(tools.iter().any(|t| t["name"] == "xr_apply_fixes"));

    // xr_check catches XR0201 typo
    let check_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "xr_check",
            "arguments": { "file": "demo.xr", "source": "x <- mtcars$mpgg\n" }
        }
    });
    let check_resp = handle_mcp_jsonrpc(&check_req.to_string()).unwrap();
    let payload: Value =
        serde_json::from_str(check_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload["diagnostics"][0]["code"], "XR0201");

    // xr_apply_fixes repairs mpgg -> mpg
    let fix_req = json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "xr_apply_fixes",
            "arguments": { "file": "demo.xr", "source": "x <- mtcars$mpgg\n" }
        }
    });
    let fix_resp = handle_mcp_jsonrpc(&fix_req.to_string()).unwrap();
    let fixed: Value =
        serde_json::from_str(fix_resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(fixed["applied_fixes"], 1);
    assert_eq!(fixed["source"], "x <- mtcars$mpg\n");

    // xr_explain
    let exp_req = json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": { "name": "xr_explain", "arguments": { "code": "XR0201" } }
    });
    let exp_resp = handle_mcp_jsonrpc(&exp_req.to_string()).unwrap();
    assert!(
        exp_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("XR0201")
    );
}
