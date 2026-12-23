//! Compound v0.4.0 agentic tools (`xr_verify_and_autofix`, `xr_donate_pure_r`, `xr_verify_s2_stubs`, `xr_run_verified`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use xr_diagnostic::{DiagnosticIr, Severity, explain_code};
use xr_pkg::{resolve_r_source_files, verify_s2_d_xr_parity, write_package_d_xr_stub};
use xr_transpile::{donate_pure_r_target, format_xr_source, transpile_xr_to_pure_r};

use crate::contract_fuzzer::{ContractFuzzReport, fuzz_source_contracts};
use crate::pkg_check::{check_package_dir, resolve_package_dir};
use crate::telemetry::{ElidedCallTelemetry, NativeKernelTelemetry, collect_contract_telemetry};
use crate::{CheckTimings, apply_all_machine_fixes, check_source_in_project};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticExplanation {
    pub title: String,
    pub summary: String,
    pub remediation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyAutofixReport {
    pub clean: bool,
    pub applied_fixes: usize,
    pub formatted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub diagnostics: Vec<DiagnosticIr>,
    pub explanations: BTreeMap<String, DiagnosticExplanation>,
    pub native_kernels: Vec<NativeKernelTelemetry>,
    pub elided_call_sites: Vec<ElidedCallTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract_fuzz: Option<ContractFuzzReport>,
    pub timings: CheckTimings,
}

fn collect_explanations(diags: &[DiagnosticIr]) -> BTreeMap<String, DiagnosticExplanation> {
    let mut map = BTreeMap::new();
    for d in diags {
        if !map.contains_key(&d.code)
            && let Some(tpl) = explain_code(&d.code)
        {
            map.insert(
                d.code.clone(),
                DiagnosticExplanation {
                    title: tpl.title.to_string(),
                    summary: tpl.summary.to_string(),
                    remediation: tpl.remediation.to_string(),
                },
            );
        }
    }
    map
}

fn is_clean(diags: &[DiagnosticIr], deny_warnings: bool) -> bool {
    !diags.iter().any(|d| {
        d.severity == Severity::Error || (deny_warnings && d.severity == Severity::Warning)
    })
}

/// Applies machine fixes + CST formatting (when `fix`), then checks and attaches `explain` info.
pub fn verify_and_autofix_source(
    file: &Path,
    initial_source: &str,
    write_disk: bool,
    fix: bool,
    deny_warnings: bool,
) -> anyhow::Result<VerifyAutofixReport> {
    verify_and_autofix_source_with_opts(file, initial_source, write_disk, fix, deny_warnings, false)
}

/// Applies machine fixes + CST formatting, checks, and optionally runs `--test-contracts` fuzzing.
pub fn verify_and_autofix_source_with_opts(
    file: &Path,
    initial_source: &str,
    write_disk: bool,
    fix: bool,
    deny_warnings: bool,
    test_contracts: bool,
) -> anyhow::Result<VerifyAutofixReport> {
    let mut current = initial_source.to_string();
    let mut applied_fixes = 0usize;
    let mut formatted = false;

    if fix {
        let (patched, n_fixes) = apply_all_machine_fixes(file, &current);
        applied_fixes = n_fixes;
        current = patched;
        if let Ok(fmt) = format_xr_source(&current)
            && fmt != current
        {
            current = fmt;
            formatted = true;
        }
        if write_disk && (applied_fixes > 0 || formatted) && current != initial_source {
            fs::write(file, &current)?;
        }
    }

    let (diagnostics, timings) = check_source_in_project(file, &current, 1);
    let telemetry = collect_contract_telemetry(&file.to_string_lossy(), &current);
    let explanations = collect_explanations(&diagnostics);
    let mut clean = is_clean(&diagnostics, deny_warnings);
    let contract_fuzz = if test_contracts && clean {
        let fuzz = fuzz_source_contracts(file, &current)?;
        if !fuzz.silent_holes.is_empty() {
            clean = false;
        }
        Some(fuzz)
    } else {
        None
    };

    Ok(VerifyAutofixReport {
        clean,
        applied_fixes,
        formatted,
        source: Some(current),
        diagnostics,
        explanations,
        native_kernels: telemetry.native_kernels,
        elided_call_sites: telemetry.elided_call_sites,
        contract_fuzz,
        timings,
    })
}

/// Runs compound verify + autofix on either a single file or a package directory.
pub fn verify_and_autofix_path(
    path: &Path,
    fix: bool,
    deny_warnings: bool,
) -> anyhow::Result<VerifyAutofixReport> {
    verify_and_autofix_path_with_opts(path, fix, deny_warnings, false)
}

/// Runs compound verify + autofix (and optional `--test-contracts` fuzzing) on a file or package.
pub fn verify_and_autofix_path_with_opts(
    path: &Path,
    fix: bool,
    deny_warnings: bool,
    test_contracts: bool,
) -> anyhow::Result<VerifyAutofixReport> {
    if let Some(pkg_dir) = resolve_package_dir(path) {
        let mut applied_fixes = 0usize;
        let mut formatted = false;
        if fix && let Ok((files, _)) = resolve_r_source_files(&pkg_dir, None) {
            for rf in files {
                if let Ok(raw) = fs::read_to_string(&rf) {
                    let (patched, n_fix) = apply_all_machine_fixes(&rf, &raw);
                    applied_fixes += n_fix;
                    let next = format_xr_source(&patched).unwrap_or(patched);
                    if next != raw {
                        if n_fix == 0 {
                            formatted = true;
                        }
                        fs::write(&rf, next)?;
                    }
                }
            }
        }
        let rep = check_package_dir(&pkg_dir)?;
        let explanations = collect_explanations(&rep.diagnostics);
        let mut clean = is_clean(&rep.diagnostics, deny_warnings);
        let mut contract_fuzz = None;
        if test_contracts
            && clean
            && let Ok((files, _)) = resolve_r_source_files(&pkg_dir, None)
        {
            let mut merged = ContractFuzzReport {
                functions_tested: 0,
                probes_total: 0,
                probes_passed: 0,
                silent_holes: Vec::new(),
            };
            for rf in files {
                if let Ok(raw) = fs::read_to_string(&rf)
                    && let Ok(frep) = fuzz_source_contracts(&rf, &raw)
                {
                    merged.functions_tested += frep.functions_tested;
                    merged.probes_total += frep.probes_total;
                    merged.probes_passed += frep.probes_passed;
                    merged.silent_holes.extend(frep.silent_holes);
                }
            }
            if !merged.silent_holes.is_empty() {
                clean = false;
            }
            contract_fuzz = Some(merged);
        }
        return Ok(VerifyAutofixReport {
            clean,
            applied_fixes,
            formatted,
            source: None,
            diagnostics: rep.diagnostics,
            explanations,
            native_kernels: rep.native_kernels,
            elided_call_sites: rep.elided_call_sites,
            contract_fuzz,
            timings: rep.timings,
        });
    }

    let raw = fs::read_to_string(path)?;
    verify_and_autofix_source_with_opts(path, &raw, fix, fix, deny_warnings, test_contracts)
}

pub(crate) fn mcp_verify_and_autofix(args: &Value) -> Result<Value, (i64, String)> {
    let path_arg = args.get("path").and_then(Value::as_str);
    let file_arg = args.get("file").and_then(Value::as_str);
    let source_arg = args.get("source").and_then(Value::as_str);
    let write_disk = args
        .get("write")
        .and_then(Value::as_bool)
        .unwrap_or(path_arg.is_some());
    let deny_warnings = args
        .get("deny_warnings")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let test_contracts = args
        .get("test_contracts")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let target = path_arg.or(file_arg).unwrap_or("buffer.xr");
    let target_path = Path::new(target);

    let rep = if let Some(src) = source_arg {
        verify_and_autofix_source_with_opts(
            target_path,
            src,
            write_disk && path_arg.is_some(),
            true,
            deny_warnings,
            test_contracts,
        )
    } else {
        if path_arg.is_none() && file_arg.is_none() {
            return Err((-32602, "missing 'path' or 'source'".to_string()));
        }
        verify_and_autofix_path_with_opts(target_path, true, deny_warnings, test_contracts)
    };

    match rep {
        Ok(r) => {
            let txt = serde_json::to_string_pretty(&r).map_err(|e| (-32603, e.to_string()))?;
            Ok(crate::server::mcp_text_result(txt, false))
        }
        Err(err) => Ok(crate::server::mcp_text_result(err.to_string(), true)),
    }
}

pub(crate) fn mcp_donate_pure_r(args: &Value) -> Result<Value, (i64, String)> {
    let path_arg = args.get("path").and_then(Value::as_str);
    let source_arg = args.get("source").and_then(Value::as_str);
    let out_arg = args.get("out").and_then(Value::as_str).map(Path::new);

    if let Some(src) = source_arg {
        return match transpile_xr_to_pure_r(src) {
            Ok(r_source) => Ok(crate::server::mcp_text_result(
                json!({
                    "status": "ok",
                    "r_source": r_source,
                    "transpiled_files": 1,
                    "copied_files": 0,
                })
                .to_string(),
                false,
            )),
            Err(err) => Ok(crate::server::mcp_text_result(err.to_string(), true)),
        };
    }

    let path = path_arg.ok_or((-32602, "missing 'path' or 'source'".to_string()))?;
    match donate_pure_r_target(Path::new(path), out_arg) {
        Ok(rep) => Ok(crate::server::mcp_text_result(
            json!({
                "status": "ok",
                "output_root": rep.output_root,
                "transpiled_files": rep.transpiled_files,
                "copied_files": rep.copied_files,
            })
            .to_string(),
            false,
        )),
        Err(err) => Ok(crate::server::mcp_text_result(err.to_string(), true)),
    }
}

pub(crate) fn mcp_verify_s2_stubs(args: &Value) -> Result<Value, (i64, String)> {
    let pkg_dir = args
        .get("pkg_dir")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'pkg_dir'".to_string()))?;
    let write = args.get("write").and_then(Value::as_bool).unwrap_or(false);
    let pkg_path = Path::new(pkg_dir);

    if write && let Err(err) = write_package_d_xr_stub(pkg_path) {
        return Ok(crate::server::mcp_text_result(err.to_string(), true));
    }
    match verify_s2_d_xr_parity(pkg_path) {
        Ok(rep) => Ok(crate::server::mcp_text_result(
            json!({
                "valid": true,
                "package_name": rep.package_name,
                "d_xr_sha256": rep.d_xr_sha256,
                "exported_count": rep.exported_count,
            })
            .to_string(),
            false,
        )),
        Err(err) => Ok(crate::server::mcp_text_result(err.to_string(), true)),
    }
}

fn resolve_xr_cli_bin() -> PathBuf {
    if let Ok(cur) = std::env::current_exe()
        && cur.file_stem().and_then(|s| s.to_str()) == Some("xr")
    {
        return cur;
    }
    PathBuf::from("xr")
}

pub(crate) fn mcp_run_verified(args: &Value) -> Result<Value, (i64, String)> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or((-32602, "missing 'path'".to_string()))?;
    let deny_warnings = args
        .get("deny_warnings")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let daemon = args.get("daemon").and_then(Value::as_bool).unwrap_or(true);
    let extra_args: Vec<String> = args
        .get("args")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let script_path = Path::new(path);
    let raw = match fs::read_to_string(script_path) {
        Ok(s) => s,
        Err(err) => return Ok(crate::server::mcp_text_result(err.to_string(), true)),
    };
    let (diags, _) = check_source_in_project(script_path, &raw, 1);
    if !is_clean(&diags, deny_warnings) {
        let explanations = collect_explanations(&diags);
        let txt = serde_json::to_string_pretty(&json!({
            "check_clean": false,
            "diagnostics": diags,
            "explanations": explanations,
        }))
        .map_err(|e| (-32603, e.to_string()))?;
        return Ok(crate::server::mcp_text_result(txt, true));
    }

    let telemetry = collect_contract_telemetry(path, &raw);
    let t0 = Instant::now();
    let mut cmd = Command::new(resolve_xr_cli_bin());
    cmd.arg("run");
    if deny_warnings {
        cmd.arg("--deny-warnings");
    }
    if daemon {
        cmd.arg("--daemon");
    }
    cmd.arg(script_path);
    if !extra_args.is_empty() {
        cmd.arg("--");
        cmd.args(&extra_args);
    }

    match cmd.output() {
        Ok(out) => {
            let elapsed_ms = t0.elapsed().as_millis();
            let txt = serde_json::to_string_pretty(&json!({
                "check_clean": true,
                "exit_code": out.status.code().unwrap_or(-1),
                "stdout": String::from_utf8_lossy(&out.stdout),
                "stderr": String::from_utf8_lossy(&out.stderr),
                "native_kernels": telemetry.native_kernels,
                "elapsed_ms": elapsed_ms,
            }))
            .map_err(|e| (-32603, e.to_string()))?;
            Ok(crate::server::mcp_text_result(txt, !out.status.success()))
        }
        Err(err) => Ok(crate::server::mcp_text_result(
            format!("failed to invoke xr run: {err}"),
            true,
        )),
    }
}
