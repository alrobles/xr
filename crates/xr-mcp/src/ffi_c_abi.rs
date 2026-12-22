//! Static C/C++/Rust FFI ABI verifier (`XR0505`): validates `.Call()` symbol names
//! and exact SEXP arity against `src/ R_CallMethodDef[]` and `NAMESPACE useDynLib()`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use xr_diagnostic::{
    CandidateFix, Certainty, CompilerPhase, DiagnosticFacts, DiagnosticIr, FactType,
    FixApplicability, ResolutionMode, Severity, SourceLineIndex, SymbolKind, TextEdit,
};
use xr_hir::{ExprId, HirExprKind, HirLitKind, HirProgram, HirStmt};
use xr_pkg::{DescriptionFile, NamespaceFile};
use xr_types::XrType;

#[derive(Debug, Clone)]
pub struct CCallRegistration {
    pub name: String,
    pub arity: i32,
    pub rel_file: String,
    pub line: usize,
}

#[derive(Debug, Clone, Default)]
pub struct PackageCAbi {
    pub has_src_dir: bool,
    pub has_registration_table: bool,
    pub entries: BTreeMap<String, CCallRegistration>,
}

/// Scans `<pkg_dir>/src/*.{c,cc,cpp,cxx}` for `R_CallMethodDef` registration tables.
#[must_use]
pub fn scan_package_c_abi(pkg_dir: &Path) -> PackageCAbi {
    let src_dir = pkg_dir.join("src");
    if !src_dir.is_dir() {
        return PackageCAbi::default();
    }
    let mut abi = PackageCAbi {
        has_src_dir: true,
        has_registration_table: false,
        entries: BTreeMap::new(),
    };
    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir(&src_dir) {
        for entry in rd.filter_map(Result::ok) {
            let p = entry.path();
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            if p.is_file() && matches!(ext, "c" | "cc" | "cpp" | "cxx") {
                files.push(p);
            }
        }
    }
    files.sort();
    for path in files {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let rel = path
            .strip_prefix(pkg_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let stripped = strip_c_comments_preserve_lines(&raw);
        parse_call_method_defs(&stripped, &rel, &mut abi);
    }
    abi
}

/// Seeds registered C symbols (`.registration = TRUE` / `useDynLib`) and `data/` datasets.
#[must_use]
pub fn seed_native_and_data_symbols(
    pkg_dir: &Path,
    abi: &PackageCAbi,
    ns: Option<&NamespaceFile>,
) -> Vec<(String, XrType)> {
    let mut out = Vec::new();
    if let Some(nsf) = ns {
        for udl in &nsf.use_dyn_libs {
            if udl.registration {
                for c_name in abi.entries.keys() {
                    out.push((format!("{}{}", udl.fixes_prefix, c_name), XrType::Dynamic));
                }
            }
            for sym in &udl.symbols {
                out.push((sym.clone(), XrType::Dynamic));
            }
        }
    }
    let data_dir = pkg_dir.join("data");
    if let Ok(rd) = fs::read_dir(&data_dir) {
        for entry in rd.filter_map(Result::ok) {
            let p = entry.path();
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if p.is_file()
                && matches!(ext.as_str(), "rda" | "rdata" | "tab" | "csv" | "txt")
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            {
                out.push((stem.to_string(), XrType::Dynamic));
            }
        }
    }
    out
}

struct FfiCheckCtx<'a> {
    prog: &'a HirProgram,
    rel_file: &'a str,
    source: &'a str,
    idx: &'a SourceLineIndex<'a>,
    self_pkg: Option<&'a str>,
    ns: Option<&'a NamespaceFile>,
    abi: &'a PackageCAbi,
}

/// Validates `.Call()` invocations in `prog` against `NAMESPACE useDynLib()` and `PackageCAbi`.
pub fn check_ffi_calls_in_program(
    rel_file: &str,
    source: &str,
    prog: &HirProgram,
    desc: Option<&DescriptionFile>,
    ns: Option<&NamespaceFile>,
    abi: &PackageCAbi,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    let idx = SourceLineIndex::new(source);
    let ctx = FfiCheckCtx {
        prog,
        rel_file,
        source,
        idx: &idx,
        self_pkg: desc.and_then(|d| d.package.as_deref()),
        ns,
        abi,
    };
    let mut locals = BTreeSet::new();
    for stmt in &prog.stmts {
        if let HirStmt::Expr(eid) = stmt {
            visit_expr_for_ffi(&ctx, *eid, &locals, diagnostics);
            collect_top_assign(prog, *eid, &mut locals);
        }
    }
}

fn collect_top_assign(prog: &HirProgram, eid: ExprId, locals: &mut BTreeSet<String>) {
    if let HirExprKind::Assign { target, .. } = &prog.expr(eid).kind {
        locals.insert(target.clone());
    }
}

fn visit_expr_for_ffi(
    ctx: &FfiCheckCtx<'_>,
    eid: ExprId,
    locals: &BTreeSet<String>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    let expr = ctx.prog.expr(eid);
    match &expr.kind {
        HirExprKind::Function { params, body, .. } => {
            let mut fn_locals = locals.clone();
            for p in params {
                fn_locals.insert(p.name.clone());
            }
            visit_expr_for_ffi(ctx, *body, &fn_locals, diagnostics);
        }
        HirExprKind::Block(stmts) => {
            let mut block_locals = locals.clone();
            for s in stmts {
                if let HirStmt::Expr(sub) = s {
                    visit_expr_for_ffi(ctx, *sub, &block_locals, diagnostics);
                    collect_top_assign(ctx.prog, *sub, &mut block_locals);
                }
            }
        }
        HirExprKind::Assign { value, .. }
        | HirExprKind::SuperAssign { value, .. }
        | HirExprKind::Unary { expr: value, .. }
        | HirExprKind::Return(Some(value))
        | HirExprKind::ExtractDollar { base: value, .. }
        | HirExprKind::Repeat { body: value } => {
            visit_expr_for_ffi(ctx, *value, locals, diagnostics);
        }
        HirExprKind::Binary { lhs, rhs, .. }
        | HirExprKind::Pipe { lhs, rhs, .. }
        | HirExprKind::While {
            cond: lhs,
            body: rhs,
        }
        | HirExprKind::AssignColumn {
            base: lhs,
            value: rhs,
            ..
        } => {
            visit_expr_for_ffi(ctx, *lhs, locals, diagnostics);
            visit_expr_for_ffi(ctx, *rhs, locals, diagnostics);
        }
        HirExprKind::AssignSubset {
            base, args, value, ..
        } => {
            visit_expr_for_ffi(ctx, *base, locals, diagnostics);
            for a in args {
                visit_expr_for_ffi(ctx, *a, locals, diagnostics);
            }
            visit_expr_for_ffi(ctx, *value, locals, diagnostics);
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            visit_expr_for_ffi(ctx, *cond, locals, diagnostics);
            visit_expr_for_ffi(ctx, *then_branch, locals, diagnostics);
            if let Some(eb) = else_branch {
                visit_expr_for_ffi(ctx, *eb, locals, diagnostics);
            }
        }
        HirExprKind::For { var, seq, body, .. } => {
            visit_expr_for_ffi(ctx, *seq, locals, diagnostics);
            let mut fl = locals.clone();
            fl.insert(var.clone());
            visit_expr_for_ffi(ctx, *body, &fl, diagnostics);
        }
        HirExprKind::Subset { base, args, .. } => {
            visit_expr_for_ffi(ctx, *base, locals, diagnostics);
            for a in args {
                visit_expr_for_ffi(ctx, *a, locals, diagnostics);
            }
        }
        HirExprKind::Call { callee, args, .. } => {
            let is_dot_call = match &ctx.prog.expr(*callee).kind {
                HirExprKind::Ident(n) => n == ".Call",
                HirExprKind::NamespaceRef { package, symbol } => {
                    package == "base" && symbol == ".Call"
                }
                _ => false,
            };
            if is_dot_call {
                verify_dot_call(ctx, args, expr.range, locals, diagnostics);
            }
            for a in args {
                if let Some(v) = a.value {
                    visit_expr_for_ffi(ctx, v, locals, diagnostics);
                }
            }
        }
        _ => {}
    }
}

fn verify_dot_call(
    ctx: &FfiCheckCtx<'_>,
    args: &[xr_hir::HirCallArg],
    call_range: xr_syntax::TextRange,
    locals: &BTreeSet<String>,
    diagnostics: &mut Vec<DiagnosticIr>,
) {
    // Skip explicit external `PACKAGE = "otherpkg"`
    if let Some(pkg_arg) = args.iter().find(|a| a.name.as_deref() == Some("PACKAGE"))
        && let Some(val_id) = pkg_arg.value
        && let Some(ext_pkg) = extract_str_lit(ctx.prog, ctx.source, val_id)
    {
        let matches_self = ctx.self_pkg == Some(ext_pkg.as_str())
            || ctx
                .ns
                .is_some_and(|n| n.use_dyn_libs.iter().any(|u| u.dll == ext_pkg));
        if !matches_self {
            return;
        }
    }

    let first_arg = args
        .iter()
        .find(|a| a.name.as_deref() == Some(".NAME"))
        .or_else(|| args.first());
    let Some(first_val_id) = first_arg.and_then(|a| a.value) else {
        return;
    };

    if let Some(nsf) = ctx.ns
        && nsf.use_dyn_libs.is_empty()
    {
        diagnostics.push(emit_xr0505(
            ctx,
            call_range,
            None,
            None,
            None,
            ".Call() used in package without useDynLib() in NAMESPACE".to_string(),
            Vec::new(),
        ));
    }

    if !ctx.abi.has_registration_table {
        return;
    }

    let first_expr = ctx.prog.expr(first_val_id);
    let (sym_name, is_quoted) = match &first_expr.kind {
        HirExprKind::Ident(n) if !locals.contains(n) => (n.clone(), false),
        HirExprKind::Literal(HirLitKind::Str { .. }) => {
            let Some(s) = extract_str_lit(ctx.prog, ctx.source, first_val_id) else {
                return;
            };
            (s, true)
        }
        _ => return,
    };

    let entry = resolve_c_entry(&sym_name, is_quoted, ctx.ns, ctx.abi);
    let Some(reg) = entry else {
        let mut fixes = Vec::new();
        if let Some(near) = closest_c_symbol(&sym_name, ctx.abi) {
            let replacement = if is_quoted {
                format!("\"{near}\"")
            } else {
                let prefix = ctx
                    .ns
                    .and_then(|n| n.use_dyn_libs.first())
                    .map_or("", |u| u.fixes_prefix.as_str());
                format!("{prefix}{near}")
            };
            let span = ctx.idx.span_for_range(ctx.rel_file, first_expr.range);
            fixes.push(CandidateFix {
                title: format!(
                    "Replace unregistered .Call symbol '{sym_name}' with '{replacement}'"
                ),
                applicability: FixApplicability::MachineApplicable,
                preserves_comments: true,
                edits: vec![TextEdit { span, replacement }],
            });
        }
        diagnostics.push(emit_xr0505(
            ctx,
            first_expr.range,
            Some(sym_name.clone()),
            None,
            None,
            format!("Native .Call('{sym_name}') is not registered in src/ R_CallMethodDef[]"),
            fixes,
        ));
        return;
    };

    let has_dots = args.iter().any(|a| {
        a.value
            .is_some_and(|v| matches!(&ctx.prog.expr(v).kind, HirExprKind::Ident(n) if n == "..."))
    });
    if reg.arity >= 0 && !has_dots {
        let passed = args
            .iter()
            .filter(|a| {
                let is_name_arg = first_arg.is_some_and(|fa| std::ptr::eq(*a, fa));
                !is_name_arg && a.name.as_deref() != Some("PACKAGE")
            })
            .count();
        if passed != reg.arity as usize {
            diagnostics.push(emit_xr0505(
                ctx,
                call_range,
                Some(sym_name.clone()),
                Some(reg.arity.to_string()),
                Some(passed.to_string()),
                format!(
                    ".Call('{sym_name}') passes {passed} argument(s), but R_CallMethodDef in {}:{} expects {}",
                    reg.rel_file, reg.line, reg.arity
                ),
                Vec::new(),
            ));
        }
    }
}

fn resolve_c_entry<'a>(
    sym_name: &str,
    is_quoted: bool,
    ns: Option<&NamespaceFile>,
    abi: &'a PackageCAbi,
) -> Option<&'a CCallRegistration> {
    if let Some(hit) = abi.entries.get(sym_name) {
        return Some(hit);
    }
    if !is_quoted && let Some(nsf) = ns {
        for udl in &nsf.use_dyn_libs {
            if !udl.fixes_prefix.is_empty()
                && let Some(stripped) = sym_name.strip_prefix(&udl.fixes_prefix)
                && let Some(hit) = abi.entries.get(stripped)
            {
                return Some(hit);
            }
        }
    }
    None
}

fn closest_c_symbol<'a>(sym: &str, abi: &'a PackageCAbi) -> Option<&'a str> {
    abi.entries
        .keys()
        .filter_map(|k| {
            let d = levenshtein(sym, k);
            (d <= 2).then_some((d, k.as_str()))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

fn emit_xr0505(
    ctx: &FfiCheckCtx<'_>,
    range: xr_syntax::TextRange,
    symbol: Option<String>,
    expected: Option<String>,
    found: Option<String>,
    message: String,
    fixes: Vec<CandidateFix>,
) -> DiagnosticIr {
    DiagnosticIr::with_fixes(
        "XR0505",
        Severity::Error,
        CompilerPhase::Pkg,
        1,
        message,
        ctx.idx.span_for_range(ctx.rel_file, range),
        Vec::new(),
        DiagnosticFacts {
            fact_type: FactType::PackageContractViolation,
            symbol_kind: SymbolKind::Builtin,
            resolution_mode: ResolutionMode::NamespaceExport,
            certainty: Certainty::ProvenClosedProfile,
            expected,
            found,
            column: None,
            symbol,
            detail: None,
        },
        fixes,
    )
}

fn extract_str_lit(prog: &HirProgram, source: &str, eid: ExprId) -> Option<String> {
    let expr = prog.expr(eid);
    if !matches!(expr.kind, HirExprKind::Literal(HirLitKind::Str { .. })) {
        return None;
    }
    let raw = source
        .get(usize::from(expr.range.start())..usize::from(expr.range.end()))?
        .trim();
    raw.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .map(str::to_string)
}

fn strip_c_comments_preserve_lines(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    let mut in_str: Option<u8> = None;
    while i < bytes.len() {
        if let Some(q) = in_str {
            out.push(bytes[i] as char);
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if bytes[i] == q {
                in_str = None;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            in_str = Some(bytes[i]);
            out.push(bytes[i] as char);
            i += 1;
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn parse_call_method_defs(src: &str, rel_file: &str, abi: &mut PackageCAbi) {
    let mut pos = 0usize;
    while let Some(found) = src[pos..].find("R_CallMethodDef") {
        let start = pos + found + "R_CallMethodDef".len();
        let Some(eq_off) = src[start..].find('=') else {
            break;
        };
        let after_eq = start + eq_off + 1;
        let Some(brace_off) = src[after_eq..].find('{') else {
            break;
        };
        let body_start = after_eq + brace_off + 1;
        let mut depth = 1usize;
        let mut end = body_start;
        for (off, ch) in src[body_start..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = body_start + off;
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth == 0 {
            abi.has_registration_table = true;
            parse_method_entries(&src[..body_start], &src[body_start..end], rel_file, abi);
            pos = end + 1;
        } else {
            break;
        }
    }
}

fn parse_method_entries(prefix: &str, body: &str, rel_file: &str, abi: &mut PackageCAbi) {
    let base_line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let mut cur_line = base_line;
    let mut in_entry = false;
    let mut entry_start = 0usize;
    let mut entry_line = base_line;
    for (idx, ch) in body.char_indices() {
        if ch == '\n' {
            cur_line += 1;
        } else if ch == '{' && !in_entry {
            in_entry = true;
            entry_start = idx + 1;
            entry_line = cur_line;
        } else if ch == '}' && in_entry {
            in_entry = false;
            let tuple = body[entry_start..idx].trim();
            if let Some((name, arity)) = parse_method_tuple(tuple) {
                abi.entries.insert(
                    name.clone(),
                    CCallRegistration {
                        name,
                        arity,
                        rel_file: rel_file.to_string(),
                        line: entry_line,
                    },
                );
            }
        }
    }
}

fn parse_method_tuple(tuple: &str) -> Option<(String, i32)> {
    let parts: Vec<&str> = tuple.split(',').collect();
    if parts.len() < 3 {
        return None;
    }
    let name_raw = parts[0].trim();
    let name = name_raw.strip_prefix('"')?.strip_suffix('"')?.to_string();
    let arity: i32 = parts.last()?.trim().parse().ok()?;
    Some((name, arity))
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0; b_chars.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            curr[j + 1] = (curr[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}
