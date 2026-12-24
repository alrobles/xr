//! `xr` subcommand handlers for the WebAssembly mini-terminal (`0% libR`, virtual `memfs`).

use std::collections::BTreeMap;

use xr_diagnostic::{Severity, explain_code, render_explain_with_facts, render_human};
use xr_transpile::{
    build_cran_in_memory, format_xr_source, transpile_xr_to_pure_r, transpile_xr_to_r,
};

use crate::memfs_pkg::{
    build_pure_r_in_memory, check_memfs_target, generate_memfs_rd, infer_memfs_expr,
    render_memfs_package_stubs,
};
use crate::terminal::{
    MemfsFileEntry, RuntimeDelegation, TerminalResponse, base_response, normalize_vpath,
};

const XR_WASM_VERSION: &str = concat!(
    "xr ",
    env!("CARGO_PKG_VERSION"),
    " (wasm32-unknown-unknown, 0% libR, virtual memfs)"
);

pub(crate) fn cmd_xr(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        let mut r = base_response(files);
        r.stdout = XR_HELP_TEXT.to_string();
        return r;
    }
    if args[0] == "--version" || args[0] == "-V" || args[0] == "version" {
        let mut r = base_response(files);
        r.stdout = XR_WASM_VERSION.to_string();
        return r;
    }
    match args[0] {
        "check" => cmd_xr_check(files, &args[1..]),
        "explain" => cmd_xr_explain(files, &args[1..]),
        "fmt" => cmd_xr_fmt(files, &args[1..]),
        "transpile" => cmd_xr_transpile(files, &args[1..]),
        "build" => cmd_xr_build(files, &args[1..]),
        "doc" => cmd_xr_doc(files, &args[1..]),
        "stub" => cmd_xr_stub(files, &args[1..]),
        "type" => cmd_xr_type(files, &args[1..].join(" ")),
        "run" | "eval" | "repl" => cmd_xr_run(files, args[0], &args[1..]),
        other => {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 2;
            r.stderr = format!("unknown xr subcommand '{other}'. Run 'xr --help'.");
            r
        }
    }
}

fn cmd_xr_check(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let mut fix = false;
    let mut explain = false;
    let mut agent_json = false;
    let mut target: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--fix" => fix = true,
            "--explain" => explain = true,
            "--format" if i + 1 < args.len() => {
                agent_json = args[i + 1] == "agent-json";
                i += 1;
            }
            a if !a.starts_with('-') => target = Some(normalize_vpath(a)),
            _ => {}
        }
        i += 1;
    }

    let outcome = check_memfs_target(files, target.as_deref(), fix);
    let mut r = base_response(files);
    let err_cnt = outcome
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();

    if agent_json {
        r.stdout = serde_json::to_string_pretty(&outcome.diagnostics).unwrap_or_default();
        r.ok = err_cnt == 0;
        r.exit_code = i32::from(err_cnt > 0);
        return r;
    }

    let mut out = String::new();
    if outcome.fixes_applied > 0 {
        out.push_str(&format!(
            "Applied {} machine-applicable fix(es) in: {}\n",
            outcome.fixes_applied,
            outcome.modified_files.join(", ")
        ));
    }
    for d in &outcome.diagnostics {
        let src = files
            .get(&d.primary_span.file)
            .map(String::as_str)
            .unwrap_or("");
        out.push_str(&render_human(d, src));
        out.push('\n');
        if explain && let Some(ex) = render_explain_with_facts(d) {
            out.push_str(&ex);
            out.push('\n');
        }
    }
    if err_cnt == 0 {
        let warn_cnt = outcome
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count();
        out.push_str(&format!(
            "OK: checked {} file(s), 0 errors, {warn_cnt} warning(s) ({} exported/package binding(s)).",
            outcome.files_checked,
            outcome.bindings.len()
        ));
    }
    r.ok = err_cnt == 0;
    r.exit_code = i32::from(err_cnt > 0);
    if err_cnt > 0 {
        r.stderr = out;
    } else {
        r.stdout = out;
    }
    r
}

fn cmd_xr_explain(files: &BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let mut r = base_response(files);
    let Some(code) = args.first().copied() else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: xr explain <XRxxxx> (e.g. xr explain XR0201)".to_string();
        return r;
    };
    let upper = code.to_ascii_uppercase();
    if let Some(tpl) = explain_code(&upper) {
        r.stdout = format!(
            "{} — {}\n\n{}\n\nRemediation: {}",
            tpl.code, tpl.title, tpl.summary, tpl.remediation
        );
    } else {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("Unknown diagnostic code '{upper}'.");
    }
    r
}

fn cmd_xr_fmt(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let check_only = args.contains(&"--check");
    let target = args.iter().find(|a| !a.starts_with('-')).copied();
    let targets: Vec<String> = match target {
        Some(t) if t != "." => vec![normalize_vpath(t)],
        _ => files
            .keys()
            .filter(|p| p.starts_with("R/") && (p.ends_with(".xr") || p.ends_with(".R")))
            .cloned()
            .collect(),
    };
    let mut changed = Vec::new();
    for p in &targets {
        if let Some(src) = files.get(p).cloned()
            && let Ok(fmt) = format_xr_source(&src)
            && fmt != src
        {
            changed.push(p.clone());
            if !check_only {
                files.insert(p.clone(), fmt);
            }
        }
    }
    let mut r = base_response(files);
    if check_only && !changed.is_empty() {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("Needs formatting: {}", changed.join(", "));
    } else if changed.is_empty() {
        r.stdout = format!("Formatted {} file(s): already clean.", targets.len());
    } else {
        r.stdout = format!(
            "Formatted {} file(s): {}",
            changed.len(),
            changed.join(", ")
        );
    }
    r
}

fn cmd_xr_transpile(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let mut cran = false;
    let mut out_path: Option<String> = None;
    let mut target: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--pure-r" => cran = false,
            "--cran" => cran = true,
            "--out" if i + 1 < args.len() => {
                out_path = Some(normalize_vpath(args[i + 1]));
                i += 1;
            }
            a if !a.starts_with('-') => target = Some(normalize_vpath(a)),
            _ => {}
        }
        i += 1;
    }
    let Some(src_path) = target else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: xr transpile [--pure-r|--cran] <file> [--out <dst>]".to_string();
        return r;
    };
    let Some(src) = files.get(&src_path).cloned() else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("xr transpile: {src_path}: No such file");
        return r;
    };
    let res: Result<String, String> = if cran {
        transpile_xr_to_r(&src).map_err(|errs| format!("{} parse error(s)", errs.len()))
    } else {
        transpile_xr_to_pure_r(&src).map_err(|e| e.to_string())
    };
    match res {
        Ok(code) => {
            if let Some(dst) = out_path {
                files.insert(dst.clone(), code);
                let mut r = base_response(files);
                r.stdout = format!("Transpiled {src_path} -> {dst}");
                r
            } else {
                let mut r = base_response(files);
                r.stdout = code;
                r
            }
        }
        Err(e) => {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 1;
            r.stderr = format!("transpile error: {e}");
            r
        }
    }
}

fn cmd_xr_build(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let pure_r = args.contains(&"--pure-r");
    let mut out_prefix = if pure_r { "dist_r" } else { "dist" }.to_string();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out_prefix = normalize_vpath(args[i + 1]);
            i += 1;
        }
        i += 1;
    }

    if pure_r {
        match build_pure_r_in_memory(files, &out_prefix) {
            Ok((built, n)) => {
                let count = built.len();
                for (k, v) in built {
                    files.insert(k, v);
                }
                let mut r = base_response(files);
                r.stdout = format!(
                    "Built Pure-R package in '{out_prefix}/' ({n} transpiled, {count} total file(s))."
                );
                r
            }
            Err(e) => {
                let mut r = base_response(files);
                r.ok = false;
                r.exit_code = 1;
                r.stderr = e;
                r
            }
        }
    } else {
        match build_cran_in_memory(files, &out_prefix) {
            Ok(built) => {
                let (pkg_name, stubs) = render_memfs_package_stubs(files);
                let total = built.files.len() + 1;
                for (k, v) in built.files {
                    files.insert(k, v);
                }
                let stub_path = format!("{out_prefix}/inst/stubs/{pkg_name}.d.xr");
                files.insert(stub_path.clone(), stubs);
                let mut r = base_response(files);
                r.stdout = format!(
                    "Built CRAN package in '{out_prefix}/': {} transpiled, {} @native kernel(s), {total} file(s) (+ {stub_path}).",
                    built.transpiled_files, built.native_kernels_count
                );
                r
            }
            Err(e) => {
                let mut r = base_response(files);
                r.ok = false;
                r.exit_code = 1;
                r.stderr = format!("xr build --cran failed: {e}");
                r
            }
        }
    }
}

fn cmd_xr_doc(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    if args.first().copied() != Some("rd") {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: xr doc rd [.] [--out man]".to_string();
        return r;
    }
    let mut out_prefix = "man".to_string();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out_prefix = normalize_vpath(args[i + 1]);
            i += 1;
        }
        i += 1;
    }
    let generated = generate_memfs_rd(files, &out_prefix);
    let names: Vec<String> = generated.iter().map(|(k, _)| k.clone()).collect();
    for (k, v) in generated {
        files.insert(k, v);
    }
    let mut r = base_response(files);
    r.stdout = format!(
        "Generated {} .Rd topic(s): {}",
        names.len(),
        names.join(", ")
    );
    r
}

fn cmd_xr_stub(files: &mut BTreeMap<String, String>, args: &[&str]) -> TerminalResponse {
    let (pkg, text) = render_memfs_package_stubs(files);
    let mut out_path = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out_path = Some(normalize_vpath(args[i + 1]));
            i += 1;
        }
        i += 1;
    }
    if let Some(dst) = out_path {
        files.insert(dst.clone(), text);
        let mut r = base_response(files);
        r.stdout = format!("Wrote {pkg} stubs to {dst}");
        r
    } else {
        let mut r = base_response(files);
        r.stdout = text;
        r
    }
}

pub(crate) fn cmd_xr_type(files: &BTreeMap<String, String>, expr_src: &str) -> TerminalResponse {
    let mut r = base_response(files);
    if expr_src.trim().is_empty() {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = "usage: xr type <expr>  (or :t <expr>)".to_string();
        return r;
    }
    let rep = infer_memfs_expr(files, expr_src);
    let err_cnt = rep
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let mut out = format!(
        "Type   : {}\nStub   : {}\nPure R : {}",
        rep.display_type, rep.stub_syntax, rep.pure_r
    );
    if !rep.diagnostics.is_empty() {
        out.push('\n');
        for d in &rep.diagnostics {
            out.push_str(&render_human(d, &rep.checked_source));
        }
    }
    r.ok = err_cnt == 0;
    r.exit_code = i32::from(err_cnt > 0);
    if err_cnt > 0 {
        r.stderr = out;
    } else {
        r.stdout = out;
    }
    r
}

fn collect_package_pure_r(files: &BTreeMap<String, String>) -> Vec<MemfsFileEntry> {
    build_pure_r_in_memory(files, "")
        .map(|(m, _)| {
            m.into_iter()
                .map(|(path, content)| MemfsFileEntry { path, content })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn cmd_xr_pkg_sync(files: &mut BTreeMap<String, String>) -> TerminalResponse {
    let check = check_memfs_target(files, None, false);
    let err_cnt = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let mut r = base_response(files);
    if err_cnt > 0 {
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("Package check failed with {err_cnt} error(s); fix R/ files first.");
        return r;
    }
    r.delegate_runtime = Some(RuntimeDelegation {
        target: "webr-worker".to_string(),
        mode: "pkg_sync".to_string(),
        entry: ".".to_string(),
        package_pure_r: collect_package_pure_r(files),
        entry_pure_r: String::new(),
        inferred_type: None,
    });
    r
}

pub(crate) fn cmd_xr_run(
    files: &mut BTreeMap<String, String>,
    mode: &str,
    args: &[&str],
) -> TerminalResponse {
    let check = check_memfs_target(files, None, false);
    let err_cnt = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    if err_cnt > 0 {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        let msg: Vec<String> = check
            .diagnostics
            .iter()
            .map(|d| {
                let src = files
                    .get(&d.primary_span.file)
                    .map(String::as_str)
                    .unwrap_or("");
                render_human(d, src)
            })
            .collect();
        r.stderr = msg.join("\n");
        return r;
    }

    let package_pure_r = collect_package_pure_r(files);
    if mode == "repl" {
        let mut r = base_response(files);
        r.delegate_runtime = Some(RuntimeDelegation {
            target: "webr-worker".to_string(),
            mode: "repl_init".to_string(),
            entry: "<repl>".to_string(),
            package_pure_r,
            entry_pure_r: String::new(),
            inferred_type: None,
        });
        r.stdout = "✓ Package verified (0% libR). Entering interactive xr(R)> REPL (isolated WebR Worker; :q to exit)..."
            .to_string();
        return r;
    }

    if mode == "eval" {
        let raw_expr = args.join(" ");
        if raw_expr.trim().is_empty() {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 1;
            r.stderr = "usage: xr eval <expr>  (or :r <expr>)".to_string();
            return r;
        }
        let rep = infer_memfs_expr(files, &raw_expr);
        let expr_errs = rep
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        if expr_errs > 0 {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 1;
            r.stderr = rep
                .diagnostics
                .iter()
                .map(|d| render_human(d, &rep.checked_source))
                .collect::<Vec<_>>()
                .join("\n");
            return r;
        }
        let mut r = base_response(files);
        r.delegate_runtime = Some(RuntimeDelegation {
            target: "webr-worker".to_string(),
            mode: "eval".to_string(),
            entry: "<eval>".to_string(),
            package_pure_r,
            entry_pure_r: rep.pure_r,
            inferred_type: Some(rep.display_type.clone()),
        });
        r.stdout = format!(
            "✓ Static check OK ({}, 0% libR) -> executing in isolated WebR Worker...",
            rep.display_type
        );
        return r;
    }

    let entry = args
        .first()
        .map(|s| normalize_vpath(s))
        .unwrap_or_else(|| "R/model.xr".to_string());
    let Some(src) = files.get(&entry) else {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = format!("xr {mode}: '{entry}' not found in virtual memfs");
        return r;
    };
    let entry_pure_r = match transpile_xr_to_pure_r(src) {
        Ok(pure) => pure,
        Err(e) => {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 1;
            r.stderr = format!("transpile error in '{entry}': {e}");
            return r;
        }
    };

    let mut r = base_response(files);
    r.delegate_runtime = Some(RuntimeDelegation {
        target: "webr-worker".to_string(),
        mode: "run".to_string(),
        entry: entry.clone(),
        package_pure_r,
        entry_pure_r,
        inferred_type: None,
    });
    r.stdout = format!(
        "✓ Static check & Pure-R lowering OK for '{entry}' (0% libR) -> executing in isolated WebR Worker..."
    );
    r
}

pub(crate) fn cmd_xr_repl_line(
    files: &mut BTreeMap<String, String>,
    line: &str,
) -> TerminalResponse {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return base_response(files);
    }
    let rep = infer_memfs_expr(files, trimmed);
    let expr_errs = rep
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    if expr_errs > 0 {
        let mut r = base_response(files);
        r.ok = false;
        r.exit_code = 1;
        r.stderr = rep
            .diagnostics
            .iter()
            .map(|d| render_human(d, &rep.checked_source))
            .collect::<Vec<_>>()
            .join("\n");
        return r;
    }
    let entry_pure_r = match transpile_xr_to_pure_r(trimmed) {
        Ok(pure) => pure,
        Err(e) => {
            let mut r = base_response(files);
            r.ok = false;
            r.exit_code = 1;
            r.stderr = format!("parse error: {e}");
            return r;
        }
    };
    let mut r = base_response(files);
    r.delegate_runtime = Some(RuntimeDelegation {
        target: "webr-worker".to_string(),
        mode: "repl_line".to_string(),
        entry: "<repl>".to_string(),
        package_pure_r: collect_package_pure_r(files),
        entry_pure_r,
        inferred_type: Some(rep.display_type),
    });
    r
}

const XR_HELP_TEXT: &str = concat!(
    "xr ",
    env!("CARGO_PKG_VERSION"),
    " (WebAssembly · 0% libR · MIT)\n",
    "Usage: xr <COMMAND>\n\n",
    "Commands:\n",
    "  check       Typecheck virtual package or file (`--fix`, `--explain`, `--format agent-json`)\n",
    "  build       Emit CRAN (`--cran`) or Pure-R (`--pure-r`) package into memfs\n",
    "  doc rd      Generate CRAN `man/*.Rd` manuals from Roxygen + `.xr` contracts\n",
    "  transpile   Transpile `.xr` -> Pure R (`--pure-r`) or CRAN R (`--cran`)\n",
    "  type        Infer static type and Pure-R expression (`:t <expr>`)\n",
    "  explain     Explain diagnostic code (e.g., `xr explain XR0201`)\n",
    "  fmt         Format `.xr` files in memfs (`--check`)\n",
    "  stub        Emit `.d.xr` stub interface for the virtual package\n",
    "  run         Verify & execute `.xr` file in isolated WebR Worker\n",
    "  eval        Static check & execute expression in isolated WebR Worker (`:r <expr>`)\n",
    "  repl        Interactive `xr(R)>` REPL backed by isolated WebR Worker (`:q` to exit)"
);
