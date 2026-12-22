//! Deterministic `guard_tier`, `fp_mode`, and `# @ensures` elision telemetry for `xr-mcp`.

use serde::{Deserialize, Serialize};
use xr_hir::{
    ExprId, GuardSchedule, HirExprKind, HirProgram, HirStmt, certify_elided_call_sites,
    certify_native_kernel, classify_kernel_guard_tier, fp_mode_label, lower_program,
};
use xr_syntax::{RParserOptions, parse};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledGuardTelemetry {
    pub schedule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeKernelTelemetry {
    pub function: String,
    pub file: String,
    pub guard_tier: String,
    pub fp_mode: String,
    pub certified_0based_simd: bool,
    pub scheduled_guards: Vec<ScheduledGuardTelemetry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElidedCallTelemetry {
    pub file: String,
    pub caller: Option<String>,
    pub callee: String,
    pub rewritten_to: String,
    pub guard_tier: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractCheckTelemetry {
    pub native_kernels: Vec<NativeKernelTelemetry>,
    pub elided_call_sites: Vec<ElidedCallTelemetry>,
}

#[must_use]
pub fn collect_contract_telemetry(file: &str, source: &str) -> ContractCheckTelemetry {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        return ContractCheckTelemetry::default();
    }
    let prog = lower_program(&parsed.syntax());
    collect_contract_telemetry_from_prog(file, source, &prog)
}

#[must_use]
pub fn collect_contract_telemetry_from_prog(
    file: &str,
    source: &str,
    prog: &HirProgram,
) -> ContractCheckTelemetry {
    let mut native_kernels = Vec::new();
    for &(fn_id, _) in &prog.native_fns {
        let fn_name = find_assigned_name(prog, fn_id).unwrap_or_else(|| "<anon>".to_string());
        let cert = certify_native_kernel(prog, fn_id);
        let (guard_tier, certified_0based_simd) = classify_kernel_guard_tier(&cert);
        let scheduled_guards = cert
            .scheduled_guards
            .iter()
            .map(|sg| ScheduledGuardTelemetry {
                schedule: match sg.schedule {
                    GuardSchedule::Elided => "elided",
                    GuardSchedule::FusedSimdEpilogue => "fused_simd_epilogue",
                    GuardSchedule::ClampedGather => "clamped_gather",
                    GuardSchedule::HoistedPreScan => "hoisted_pre_scan",
                }
                .to_string(),
            })
            .collect();
        native_kernels.push(NativeKernelTelemetry {
            function: fn_name,
            file: file.to_string(),
            guard_tier: guard_tier.to_string(),
            fp_mode: fp_mode_label(cert.fp_mode).to_string(),
            certified_0based_simd,
            scheduled_guards,
        });
    }

    let elided_call_sites = certify_elided_call_sites(prog, source)
        .into_iter()
        .map(|site| ElidedCallTelemetry {
            file: file.to_string(),
            caller: site.caller_fn,
            callee: site.callee_name,
            rewritten_to: site.rewritten_callee,
            guard_tier: "elided".to_string(),
        })
        .collect();

    ContractCheckTelemetry {
        native_kernels,
        elided_call_sites,
    }
}

fn find_assigned_name(prog: &HirProgram, fn_id: ExprId) -> Option<String> {
    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt
            && let HirExprKind::Assign { target, value, .. } = &prog.expr(*eid).kind
            && *value == fn_id
        {
            return Some(target.clone());
        }
    }
    None
}
