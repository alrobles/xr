//! Zero-`libR` WebAssembly compiler kernel for the `xr` browser playground.

use std::cell::RefCell;

pub mod memfs_pkg;
pub mod terminal;
mod terminal_xr;

pub use terminal::evaluate_terminal_request;

use serde::{Deserialize, Serialize};
use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
    render_explain_with_facts, render_human, validate_and_apply_fix,
};
use xr_hir::lower_program;
use xr_syntax::{RParserOptions, collect_parse_errors, parse};
use xr_transpile::{
    format_xr_source, transpile_xr_to_pure_r, transpile_xr_to_r, transpile_xr_with_native,
};
use xr_types::{CheckedProgram, check_program_with_bindings, lint_syntax_tree};

#[derive(Debug, Deserialize)]
struct PlaygroundRequest {
    #[serde(default = "default_action")]
    action: String,
    #[serde(default)]
    source: String,
}

fn default_action() -> String {
    "compile".to_string()
}

#[derive(Debug, Serialize)]
pub struct PlaygroundDiagnostic {
    pub code: String,
    pub severity: String,
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub message: String,
    pub human: String,
    pub explain: Option<String>,
    pub has_fix: bool,
}

#[derive(Debug, Serialize)]
pub struct PlaygroundBinding {
    pub name: String,
    pub display_type: String,
    pub stub_syntax: String,
}

#[derive(Debug, Serialize)]
pub struct PlaygroundNativeKernel {
    pub fn_name: String,
    pub fp_mode: String,
    pub guard_tier: String,
    pub certified_0based_simd: bool,
}

#[derive(Debug, Serialize)]
pub struct PlaygroundResponse {
    pub ok: bool,
    pub source: String,
    pub fixes_applied: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub diagnostics: Vec<PlaygroundDiagnostic>,
    pub pure_r: String,
    pub cran_r: String,
    pub bindings: Vec<PlaygroundBinding>,
    pub d_xr_stubs: String,
    pub has_native: bool,
    pub elided_calls_count: usize,
    pub rust_kernels_rs: String,
    pub c_shim_c: String,
    pub native_kernels: Vec<PlaygroundNativeKernel>,
}

/// Evaluates a JSON `PlaygroundRequest` and returns a serialized `PlaygroundResponse`.
#[must_use]
pub fn evaluate_playground_request(req_json: &str) -> String {
    let Ok(req) = serde_json::from_str::<PlaygroundRequest>(req_json) else {
        return serde_json::to_string(&PlaygroundResponse {
            ok: false,
            source: String::new(),
            fixes_applied: 0,
            error_count: 1,
            warning_count: 0,
            diagnostics: vec![PlaygroundDiagnostic {
                code: "XR0001".to_string(),
                severity: "error".to_string(),
                line: 1,
                col: 1,
                end_line: 1,
                end_col: 1,
                message: "Invalid JSON playground request".to_string(),
                human: "Invalid JSON playground request".to_string(),
                explain: None,
                has_fix: false,
            }],
            pure_r: String::new(),
            cran_r: String::new(),
            bindings: Vec::new(),
            d_xr_stubs: String::new(),
            has_native: false,
            elided_calls_count: 0,
            rust_kernels_rs: String::new(),
            c_shim_c: String::new(),
            native_kernels: Vec::new(),
        })
        .unwrap_or_default();
    };

    let (final_source, fixes_applied) = match req.action.as_str() {
        "format" => (
            format_xr_source(&req.source).unwrap_or_else(|_| req.source.clone()),
            0,
        ),
        "fix" => apply_playground_fixes(&req.source),
        _ => (req.source, 0),
    };

    let resp = compile_source(&final_source, fixes_applied);
    serde_json::to_string(&resp).unwrap_or_default()
}

fn check_single_pass(source: &str) -> (Vec<DiagnosticIr>, Vec<(String, xr_types::XrType)>) {
    let parsed = parse(source, RParserOptions::default());
    let root = parsed.syntax();
    let parse_errors = collect_parse_errors(&parsed);
    let index = SourceLineIndex::new(source);
    let mut diagnostics = Vec::new();

    for err in parse_errors {
        let span = index.span_for_range("playground.xr", err.range);
        let (code, message) = split_xr_error_prefix(&err.message);
        let fixes = xr0005_parse_fixes(code, &message, &span);
        diagnostics.push(DiagnosticIr::with_fixes(
            code,
            Severity::Error,
            CompilerPhase::Parse,
            1,
            message,
            span,
            Vec::new(),
            DiagnosticFacts {
                fact_type: FactType::SyntaxGuardViolation,
                symbol_kind: SymbolKind::Unknown,
                resolution_mode: ResolutionMode::Lexical,
                certainty: Certainty::ProvenClosedProfile,
                expected: None,
                found: None,
                column: None,
                symbol: None,
                detail: Some("air_r_parser syntax error".to_string()),
            },
            fixes,
        ));
    }

    let prog = lower_program(&root);
    let CheckedProgram {
        diagnostics: type_diags,
        bindings,
    } = check_program_with_bindings("playground.xr", source, 1, &prog);
    let bound_names: Vec<String> = bindings.iter().map(|(n, _)| n.clone()).collect();
    let lint_diags = lint_syntax_tree(&root, "playground.xr", source, 1, &bound_names);

    if diagnostics.is_empty() {
        diagnostics.extend(type_diags);
        diagnostics.extend(lint_diags);
    }

    (diagnostics, bindings)
}

fn apply_playground_fixes(source: &str) -> (String, usize) {
    let mut current = source.to_string();
    let mut applied = 0usize;
    for _ in 0..64 {
        let (diags, _) = check_single_pass(&current);
        let mut applied_round = false;
        for d in &diags {
            if d.facts.certainty != Certainty::ProvenClosedProfile {
                continue;
            }
            if let Some(fix) = d
                .fixes
                .iter()
                .find(|f| f.applicability == FixApplicability::MachineApplicable)
                && let Ok(patched) = validate_and_apply_fix(&current, fix, d.facts.certainty)
                && patched != current
            {
                current = patched;
                applied += 1;
                applied_round = true;
                break;
            }
        }
        if !applied_round {
            break;
        }
    }
    if let Ok(formatted) = format_xr_source(&current) {
        current = formatted;
    }
    (current, applied)
}

fn compile_source(source: &str, fixes_applied: usize) -> PlaygroundResponse {
    let (diags, raw_bindings) = check_single_pass(source);
    let mut error_count = 0usize;
    let mut warning_count = 0usize;
    let mut diagnostics = Vec::with_capacity(diags.len());

    for d in &diags {
        let sev = match d.severity {
            Severity::Error => {
                error_count += 1;
                "error"
            }
            Severity::Warning => {
                warning_count += 1;
                "warning"
            }
            Severity::Info => "info",
            Severity::Hint => "hint",
        };
        diagnostics.push(PlaygroundDiagnostic {
            code: d.code.clone(),
            severity: sev.to_string(),
            line: d.primary_span.utf8_1based.start_line,
            col: d.primary_span.utf8_1based.start_col,
            end_line: d.primary_span.utf8_1based.end_line,
            end_col: d.primary_span.utf8_1based.end_col,
            message: d.message.clone(),
            human: render_human(d, source),
            explain: render_explain_with_facts(d),
            has_fix: !d.fixes.is_empty(),
        });
    }

    let pure_r = transpile_xr_to_pure_r(source).unwrap_or_default();
    let cran_r = transpile_xr_to_r(source).unwrap_or_default();

    let mut bindings = Vec::with_capacity(raw_bindings.len());
    let mut stub_lines = vec!["# Inferred .d.xr signatures".to_string()];
    for (name, ty) in &raw_bindings {
        let display_type = ty.detailed_schema_name();
        let stub_syntax = ty.stub_type_syntax();
        stub_lines.push(format!("{name} <: {stub_syntax}"));
        bindings.push(PlaygroundBinding {
            name: name.clone(),
            display_type,
            stub_syntax,
        });
    }
    let d_xr_stubs = stub_lines.join("\n");

    let (has_native, elided_calls_count, rust_kernels_rs, c_shim_c, native_kernels) =
        match transpile_xr_with_native(source) {
            Ok(bundle) => (
                bundle.has_native,
                bundle.elided_calls_count,
                bundle.rust_kernels_rs,
                bundle.c_shim_c,
                bundle
                    .kernels
                    .into_iter()
                    .map(|k| PlaygroundNativeKernel {
                        fn_name: k.fn_name,
                        fp_mode: k.fp_mode,
                        guard_tier: k.guard_tier,
                        certified_0based_simd: k.certified_0based_simd,
                    })
                    .collect(),
            ),
            Err(_) => (false, 0, String::new(), String::new(), Vec::new()),
        };

    PlaygroundResponse {
        ok: error_count == 0,
        source: source.to_string(),
        fixes_applied,
        error_count,
        warning_count,
        diagnostics,
        pure_r,
        cran_r,
        bindings,
        d_xr_stubs,
        has_native,
        elided_calls_count,
        rust_kernels_rs,
        c_shim_c,
        native_kernels,
    }
}

pub(crate) fn xr0005_parse_fixes(
    code: &str,
    message: &str,
    span: &xr_diagnostic::DualSpan,
) -> Vec<CandidateFix> {
    if code != "XR0005" {
        return Vec::new();
    }
    let title = if message.contains("'->'") {
        "Replace '->' with ':' in return type annotation"
    } else {
        "Replace '<:' with ':' in function signature"
    };
    vec![CandidateFix {
        title: title.to_string(),
        applicability: FixApplicability::MachineApplicable,
        preserves_comments: true,
        edits: vec![TextEdit {
            span: span.clone(),
            replacement: ":".to_string(),
        }],
    }]
}

pub(crate) fn split_xr_error_prefix(raw: &str) -> (&str, String) {
    if let Some(rest) = raw.strip_prefix('[')
        && rest.len() >= 7
        && rest.as_bytes()[6] == b']'
        && rest.starts_with("XR")
        && rest[2..6].bytes().all(|b| b.is_ascii_digit())
    {
        return (&raw[1..7], rest[7..].trim_start().to_string());
    }
    ("XR0001", raw.to_string())
}

thread_local! {
    static RESULT_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Allocates `len` bytes in WASM linear memory for host-to-guest request writing.
#[unsafe(no_mangle)]
pub extern "C" fn xr_wasm_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::NonNull::<u8>::dangling().as_ptr();
    }
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Frees a buffer previously allocated by [`xr_wasm_alloc`].
///
/// # Safety
/// `ptr` must have been returned by `xr_wasm_alloc(len)` and not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_wasm_free(ptr: *mut u8, len: usize) {
    if len > 0 && !ptr.is_null() {
        drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
    }
}

/// Evaluates a UTF-8 JSON `PlaygroundRequest` at `(ptr, len)` and returns the byte length of the JSON response.
///
/// # Safety
/// `ptr` must point to `len` valid UTF-8 bytes in WASM linear memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_wasm_run(ptr: *const u8, len: usize) -> usize {
    let req_str = if len == 0 || ptr.is_null() {
        ""
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        std::str::from_utf8(bytes).unwrap_or("")
    };
    let resp = evaluate_playground_request(req_str);
    let resp_bytes = resp.into_bytes();
    let out_len = resp_bytes.len();
    RESULT_BUF.with(|cell| {
        *cell.borrow_mut() = resp_bytes;
    });
    out_len
}

/// Returns the linear-memory pointer to the most recent [`xr_wasm_run`] or [`xr_wasm_term_run`] JSON response buffer.
#[unsafe(no_mangle)]
pub extern "C" fn xr_wasm_result_ptr() -> *const u8 {
    RESULT_BUF.with(|cell| cell.borrow().as_ptr())
}

/// Evaluates a UTF-8 JSON `TerminalRequest` at `(ptr, len)` against virtual `memfs`
/// and returns the byte length of the JSON response stored in `RESULT_BUF`.
///
/// # Safety
/// `ptr` must point to `len` valid UTF-8 bytes in WASM linear memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_wasm_term_run(ptr: *const u8, len: usize) -> usize {
    let req_str = if len == 0 || ptr.is_null() {
        ""
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        std::str::from_utf8(bytes).unwrap_or("")
    };
    let resp = evaluate_terminal_request(req_str);
    let resp_bytes = resp.into_bytes();
    let out_len = resp_bytes.len();
    RESULT_BUF.with(|cell| {
        *cell.borrow_mut() = resp_bytes;
    });
    out_len
}
