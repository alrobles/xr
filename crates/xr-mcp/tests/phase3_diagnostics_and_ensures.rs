//! Phase 3 (`Gate G-C3`) tests:
//! - Agentic contract diagnostics `XR0701`, `XR0702`, `XR0703` (`xr.diagnostic.v1.json` + `xr explain` + fixes)
//! - Zero false positives on dynamic `SoftPre` callers
//! - MCP `xr_check` `guard_tier`, `fp_mode`, and `elided_call_sites` telemetry.

use serde_json::{Value, json};
use xr_diagnostic::{Severity, explain_code, render_explain_with_facts, validate_and_apply_fix};
use xr_mcp::check_source_with_timings;
use xr_mcp::server::handle_mcp_jsonrpc;

#[test]
fn xr0701_to_xr0703_schema_explain_and_fixes() {
    let schema_str = include_str!("../../../docs/schemas/xr.diagnostic.v1.json");
    let schema_json: Value = serde_json::from_str(schema_str).expect("valid schema");
    let validator = jsonschema::validator_for(&schema_json).expect("validator");

    // 1. XR0701: self-contradictory contract & concrete call-site violations, 0 FP on dynamic caller
    let src_701 = r#"
# @requires alpha > 10, alpha < 5
bad_bounds <- function(alpha: Numeric): Numeric { alpha }

# @requires alpha > 0, length(x) == length(y)
scale_diff <- function(x: Numeric!finite, y: Numeric!finite, alpha: Numeric): Numeric {
  x
}

v1 <- scale_diff(c(1, 2), c(3, 4), -1)
v2 <- scale_diff(c(1, 2), c(3, 4, 5), 2)
dyn_x <- utils::read.csv("obs.csv")
v_dyn <- scale_diff(dyn_x, dyn_x, 2)
"#;
    let (diags_701, _) = check_source_with_timings("c701.xr", src_701, 1);
    let xr701: Vec<_> = diags_701.iter().filter(|d| d.code == "XR0701").collect();
    assert_eq!(
        xr701.len(),
        3,
        "expected 3 XR0701 diagnostics: {diags_701:?}"
    );
    for d in &xr701 {
        assert_eq!(d.severity, Severity::Error);
        let val = serde_json::to_value(d).unwrap();
        assert!(validator.is_valid(&val), "invalid XR0701 schema: {val}");
        assert!(render_explain_with_facts(d).is_some());
    }

    // 2. XR0702: unaligned 2-vector @native loop -> MachineApplicable fix -> upgrades guard_tier
    let src_702 = r#"
# @native
vec_add <- function(x: Numeric!finite, y: Numeric!finite): Numeric {
  n <- length(x)
  out <- numeric(n)
  for (i in seq_along(x)) {
    out[i] <- x[i] + y[i]
  }
  out
}
"#;
    let (diags_702, _) = check_source_with_timings("c702.xr", src_702, 1);
    let d702 = diags_702
        .iter()
        .find(|d| d.code == "XR0702")
        .expect("expected XR0702");
    assert_eq!(d702.severity, Severity::Warning);
    assert!(validator.is_valid(&serde_json::to_value(d702).unwrap()));
    assert!(render_explain_with_facts(d702).is_some());

    let patched_702 = validate_and_apply_fix(src_702, &d702.fixes[0], d702.facts.certainty)
        .expect("XR0702 fix must pass validate_and_apply_fix");
    let (diags_fixed, _) = check_source_with_timings("c702.xr", &patched_702, 2);
    assert!(
        !diags_fixed.iter().any(|d| d.code == "XR0702"),
        "XR0702 should disappear after applying fix:\n{patched_702}"
    );

    // 3. XR0703: implicit Kahan-SIMD8 reduction hint disappears when fp = "fast" or "strict"
    let src_703 = r#"
# @native
sum_kahan <- function(x: Numeric!finite): Numeric {
  s <- 0.0
  for (i in seq_along(x)) {
    s <- s + x[i]
  }
  s
}
"#;
    let (diags_703, _) = check_source_with_timings("c703.xr", src_703, 1);
    let d703 = diags_703
        .iter()
        .find(|d| d.code == "XR0703")
        .expect("expected XR0703");
    assert_eq!(d703.severity, Severity::Hint);
    assert!(validator.is_valid(&serde_json::to_value(d703).unwrap()));
    assert!(render_explain_with_facts(d703).is_some());

    let src_fast = src_703.replace("# @native", "# @native(fp = \"fast\")");
    let (diags_fast, _) = check_source_with_timings("c703.xr", &src_fast, 1);
    assert!(!diags_fast.iter().any(|d| d.code == "XR0703"));

    for code in ["XR0701", "XR0702", "XR0703"] {
        assert!(explain_code(code).is_some(), "missing explain_code({code})");
    }
}

#[test]
fn mcp_xr_check_reports_guard_tier_fp_mode_and_elided_call_sites() {
    let src = r#"
# @ensures all(is.finite(result)), length(result) == length(x)
# @native
step1 <- function(x: Numeric!finite): Numeric!finite {
  n <- length(x)
  out <- numeric(n)
  for (i in seq_along(x)) {
    out[i] <- x[i] * 2.0
  }
  out
}

# @native
sum_kahan <- function(x: Numeric!finite): Numeric {
  s <- 0.0
  for (i in seq_along(x)) {
    s <- s + x[i]
  }
  s
}

run_pipe <- function(x: Numeric!finite): Numeric {
  z <- step1(x)
  sum_kahan(z)
}
"#;

    let req = json!({
        "jsonrpc": "2.0",
        "id": 31,
        "method": "tools/call",
        "params": {
            "name": "xr_check",
            "arguments": { "file": "pipe.xr", "source": src }
        }
    });
    let resp = handle_mcp_jsonrpc(&req.to_string()).expect("mcp response");
    let payload: Value =
        serde_json::from_str(resp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();

    let kernels = payload["native_kernels"].as_array().unwrap();
    assert_eq!(kernels.len(), 2);
    assert_eq!(kernels[0]["function"], "step1");
    assert_eq!(kernels[0]["guard_tier"], "fused_simd_epilogue");
    assert_eq!(kernels[0]["fp_mode"], "kahan_simd8");
    assert_eq!(kernels[0]["certified_0based_simd"], true);

    let elided = payload["elided_call_sites"].as_array().unwrap();
    assert_eq!(
        elided.len(),
        2,
        "expected step1 and sum_kahan elided: {elided:?}"
    );
    assert!(elided.iter().all(|e| e["guard_tier"] == "elided"));
    assert!(
        elided
            .iter()
            .any(|e| e["rewritten_to"] == ".xr_unchk_step1")
    );
    assert!(
        elided
            .iter()
            .any(|e| e["rewritten_to"] == ".xr_unchk_sum_kahan")
    );
}
