//! Zero-residue bidirectional R donation (`xr transpile --pure-r`).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::Context;
use xr_hir::{
    ContractAtom, ExprId, HirExprKind, HirProgram, HirStmt, HirTypeExpr, lower_program,
    parse_text_contract_clauses,
};
use xr_syntax::{Direction, RParserOptions, RSyntaxKind, SyntaxKind, SyntaxNode, parse};

use crate::cran::{CranBuildReport, has_line_anchored_xr_directive};
use crate::erasure::collect_erasable_token_ranges;
use crate::fmt::format_xr_source;

#[derive(Debug, Clone)]
struct ByteEdit {
    start: usize,
    end: usize,
    replacement: String,
}

/// Transpiles `.xr` or annotated `.R` into idiomatic zero-residue standard R:
/// - Erases type declarations (`type ...`), `: Type` annotations, `<: Type` ascriptions, and `::<...>` turbofish
/// - Synthesizes deduplicated `stopifnot(...)` from `# @requires` and `!finite`/`!na` parameter refinements
/// - Strips `# @native`/`# @requires`/`# @ensures` directives while preserving `#'` Roxygen & user comments
/// - Rewrites `.xr_unchk_<fn>(...)` internal fast-path calls back to `<fn>(...)`.
pub fn transpile_xr_to_pure_r(source: &str) -> anyhow::Result<String> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        let errs = xr_syntax::collect_parse_errors(&parsed)
            .into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>()
            .join("; ");
        anyhow::bail!("parse errors: {errs}");
    }

    let prog = lower_program(&parsed.syntax());
    let mut type_aliases: BTreeMap<String, HirTypeExpr> = BTreeMap::new();
    for stmt in &prog.stmts {
        if let HirStmt::TypeDecl { name, ty, .. } = stmt {
            type_aliases.insert(name.clone(), ty.clone());
        }
    }

    let mut edits = Vec::new();
    for (idx, expr) in prog.exprs.iter().enumerate() {
        let fn_id = ExprId(idx as u32);
        let HirExprKind::Function { body, .. } = &expr.kind else {
            continue;
        };
        let new_clauses =
            collect_fn_synthesized_stopifnot_clauses(&prog, source, fn_id, &type_aliases);
        if new_clauses.is_empty() {
            continue;
        }
        push_stopifnot_edit(source, &prog, *body, &new_clauses, false, &mut edits);
    }

    let mut stage1 = source.to_string();
    edits.sort_by_key(|e| Reverse(e.start));
    for e in edits {
        stage1.replace_range(e.start..e.end, &e.replacement);
    }

    let reparsed = parse(&stage1, RParserOptions::default());
    if reparsed.has_errors() {
        let errs = xr_syntax::collect_parse_errors(&reparsed)
            .into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>()
            .join("; ");
        anyhow::bail!("pure-r stage1 parse errors: {errs}");
    }

    let mut cst_edits = Vec::new();
    collect_pure_r_cst_edits(&reparsed.syntax(), &stage1, &mut cst_edits);
    cst_edits.sort_by_key(|e| (Reverse(e.start), Reverse(e.end)));
    let mut stage2 = stage1;
    for e in cst_edits {
        if e.start <= e.end && e.end <= stage2.len() {
            stage2.replace_range(e.start..e.end, &e.replacement);
        }
    }

    let stage3 = strip_directive_comment_lines(&stage2);
    let formatted =
        format_xr_source(&stage3).map_err(|e| anyhow::anyhow!("format errors: {e:?}"))?;

    let verify = parse(&formatted, RParserOptions::default());
    if verify.has_errors() {
        anyhow::bail!("pure-r output failed R parse check");
    }
    if !collect_erasable_token_ranges(&verify.syntax()).is_empty() {
        anyhow::bail!("pure-r output retained erasable .xr syntax");
    }
    if has_line_anchored_xr_directive(&formatted) {
        anyhow::bail!("pure-r output retained xr directive comments");
    }
    Ok(formatted)
}

/// Donates a single `.xr`/`.R` file or an entire package directory to pure standard R.
pub fn donate_pure_r_target(input: &Path, out: Option<&Path>) -> anyhow::Result<CranBuildReport> {
    if input.is_file() {
        let src = fs::read_to_string(input)
            .with_context(|| format!("failed to read {}", input.display()))?;
        let pure = transpile_xr_to_pure_r(&src)
            .with_context(|| format!("pure-r transpile errors in {}", input.display()))?;
        let target = match out {
            Some(p) => p.to_path_buf(),
            None => input.with_extension("R"),
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, pure)?;
        return Ok(CranBuildReport {
            output_root: target,
            transpiled_files: 1,
            copied_files: 0,
        });
    }
    if !input.is_dir() {
        anyhow::bail!("input path does not exist: {}", input.display());
    }
    let output_root = match out {
        Some(p) => p.to_path_buf(),
        None => {
            let name = input.file_name().and_then(|s| s.to_str()).unwrap_or("pkg");
            input.with_file_name(format!("{name}-pure-r"))
        }
    };
    if output_root.exists() {
        fs::remove_dir_all(&output_root)?;
    }
    fs::create_dir_all(&output_root)?;
    let mut report = CranBuildReport {
        output_root: output_root.clone(),
        transpiled_files: 0,
        copied_files: 0,
    };
    donate_dir_recursive(input, &output_root, false, &mut report)?;
    Ok(report)
}

fn donate_dir_recursive(
    src: &Path,
    dst: &Path,
    in_r_dir: bool,
    report: &mut CranBuildReport,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(
            name_str.as_ref(),
            ".git"
                | ".gitignore"
                | "target"
                | "xr.toml"
                | "xr.lock"
                | ".xr"
                | ".xr-harness"
                | ".xr-provenance.json"
                | ".xr-provenance.json.tmp"
                | ".didal_runs"
                | "refs"
                | "dist-cran"
                | "dist-tarball"
                | "dist-cran-check"
        ) || name_str.ends_with(".xrproj")
            || name_str.starts_with("xr_native_")
        {
            continue;
        }
        let target = dst.join(&name);
        if path.is_dir() {
            let rel_inst = path.ends_with("inst/stubs") || path.ends_with("inst/xr");
            let is_xr_rust = name_str == "rust" && path.join("xr_native_kernels.rs").is_file();
            if rel_inst || is_xr_rust {
                continue;
            }
            fs::create_dir_all(&target)?;
            donate_dir_recursive(&path, &target, !in_r_dir && name_str == "R", report)?;
            continue;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext == "xr" && !name_str.ends_with(".d.xr") {
            let raw = fs::read_to_string(&path)?;
            let pure = transpile_xr_to_pure_r(&raw)?;
            fs::write(target.with_extension("R"), pure)?;
            report.transpiled_files += 1;
        } else if in_r_dir
            && matches!(ext, "R" | "r")
            && let Ok(raw) = fs::read_to_string(&path)
            && needs_pure_r_rewrite(&raw)
        {
            let pure = transpile_xr_to_pure_r(&raw)?;
            fs::write(&target, pure)?;
            report.transpiled_files += 1;
        } else {
            fs::copy(&path, &target)?;
            report.copied_files += 1;
        }
    }
    Ok(())
}

fn needs_pure_r_rewrite(src: &str) -> bool {
    if has_line_anchored_xr_directive(src) || src.contains(".xr_unchk_") {
        return true;
    }
    let parsed = parse(src, RParserOptions::default());
    !parsed.has_errors() && !collect_erasable_token_ranges(&parsed.syntax()).is_empty()
}

fn collect_existing_stopifnot_clauses(
    prog: &HirProgram,
    source: &str,
    body: ExprId,
    count: usize,
) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let HirExprKind::Block(stmts) = &prog.expr(body).kind else {
        return set;
    };
    for stmt in stmts.iter().take(count) {
        let HirStmt::Expr(eid) = stmt else {
            continue;
        };
        let HirExprKind::Call { args, .. } = &prog.expr(*eid).kind else {
            continue;
        };
        for arg in args {
            if let Some(v) = arg.value {
                let r = prog.expr(v).range;
                if let Some(raw) = source.get(usize::from(r.start())..usize::from(r.end())) {
                    set.insert(normalize_ws(raw));
                }
            }
        }
    }
    set
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn collect_type_aliases(prog: &HirProgram) -> BTreeMap<String, HirTypeExpr> {
    let mut type_aliases = BTreeMap::new();
    for stmt in &prog.stmts {
        if let HirStmt::TypeDecl { name, ty, .. } = stmt {
            type_aliases.insert(name.clone(), ty.clone());
        }
    }
    type_aliases
}

pub(crate) fn collect_fn_synthesized_stopifnot_clauses(
    prog: &HirProgram,
    source: &str,
    fn_id: ExprId,
    type_aliases: &BTreeMap<String, HirTypeExpr>,
) -> Vec<String> {
    let HirExprKind::Function { params, body, .. } = &prog.expr(fn_id).kind else {
        return Vec::new();
    };
    let fc = prog.contracts_of(fn_id).cloned().unwrap_or_default();
    let existing_norm =
        collect_existing_stopifnot_clauses(prog, source, *body, fc.leading_stopifnot_count);
    let mut covered_atoms: Vec<ContractAtom> = fc.soft_requires.clone();
    let mut new_clauses = Vec::new();

    for raw_cl in &fc.raw_requires_clauses {
        let mut cl_atoms = Vec::new();
        parse_text_contract_clauses(raw_cl, &mut cl_atoms);
        let already_by_atom =
            !cl_atoms.is_empty() && cl_atoms.iter().all(|a| covered_atoms.contains(a));
        let norm = normalize_ws(raw_cl);
        if already_by_atom || existing_norm.contains(&norm) {
            continue;
        }
        covered_atoms.extend(cl_atoms);
        new_clauses.push(raw_cl.clone());
    }

    for p in params {
        if let Some(ref ty) = p.ty {
            let resolved = resolve_alias(ty, type_aliases, 0);
            let mut push_clause = |cl: String| {
                if !existing_norm.contains(&normalize_ws(&cl))
                    && !new_clauses
                        .iter()
                        .any(|c| normalize_ws(c) == normalize_ws(&cl))
                {
                    new_clauses.push(cl);
                }
            };
            match &resolved {
                HirTypeExpr::Named { name, args, .. } if name == "Matrix" => {
                    push_clause(format!("is.matrix({})", p.name));
                    let _ = args;
                }
                HirTypeExpr::Named { name, .. } if name == "Function" => {
                    push_clause(format!("is.function({})", p.name));
                }
                HirTypeExpr::DataFrame { fields, .. } => {
                    push_clause(format!("is.data.frame({})", p.name));
                    if !fields.is_empty() {
                        let cols: Vec<String> =
                            fields.iter().map(|(f, _, _)| format!("\"{f}\"")).collect();
                        push_clause(format!(
                            "all(c({}) %in% names({}))",
                            cols.join(", "),
                            p.name
                        ));
                    }
                }
                HirTypeExpr::Record {
                    s3_class, fields, ..
                } => {
                    if let Some(cls) = s3_class {
                        push_clause(format!("inherits({}, \"{cls}\")", p.name));
                    } else {
                        push_clause(format!("is.list({})", p.name));
                    }
                    if !fields.is_empty() {
                        let cols: Vec<String> =
                            fields.iter().map(|(f, _, _)| format!("\"{f}\"")).collect();
                        push_clause(format!(
                            "all(c({}) %in% names({}))",
                            cols.join(", "),
                            p.name
                        ));
                    }
                }
                _ => {}
            }
            if is_integer_type(&resolved) {
                push_clause(format!("is.integer({})", p.name));
            } else if is_logical_type(&resolved) {
                push_clause(format!("is.logical({})", p.name));
            }
            if has_finite_refinement(&resolved) {
                let atom = ContractAtom::AllFinite(p.name.clone());
                let clause = format!("all(is.finite({}))", p.name);
                if !covered_atoms.contains(&atom) && !existing_norm.contains(&normalize_ws(&clause))
                {
                    covered_atoms.push(atom);
                    new_clauses.push(clause);
                }
            } else if has_nona_refinement(&resolved) {
                let atom_na = ContractAtom::NoNa(p.name.clone());
                let atom_fin = ContractAtom::AllFinite(p.name.clone());
                let clause = format!("!anyNA({})", p.name);
                if !covered_atoms.contains(&atom_na)
                    && !covered_atoms.contains(&atom_fin)
                    && !existing_norm.contains(&normalize_ws(&clause))
                {
                    covered_atoms.push(atom_na);
                    new_clauses.push(clause);
                }
            }
        }
    }
    new_clauses
}

fn push_stopifnot_edit(
    source: &str,
    prog: &HirProgram,
    body: ExprId,
    new_clauses: &[String],
    single_line: bool,
    edits: &mut Vec<ByteEdit>,
) {
    let stop_stmt = format!("stopifnot({})", new_clauses.join(", "));
    let body_expr = prog.expr(body);
    let b_start = usize::from(body_expr.range.start());
    let b_end = usize::from(body_expr.range.end());
    if matches!(body_expr.kind, HirExprKind::Block(_))
        && source.get(b_start..b_start + 1) == Some("{")
    {
        let replacement = if single_line {
            format!(" {stop_stmt}; ")
        } else {
            format!("\n  {stop_stmt}\n  ")
        };
        edits.push(ByteEdit {
            start: b_start + 1,
            end: b_start + 1,
            replacement,
        });
    } else if let Some(body_txt) = source.get(b_start..b_end) {
        let replacement = if single_line {
            format!("{{ {stop_stmt}; {body_txt} }}")
        } else {
            format!("{{\n  {stop_stmt}\n  {body_txt}\n}}")
        };
        edits.push(ByteEdit {
            start: b_start,
            end: b_end,
            replacement,
        });
    }
}

/// Injects deduplicated `stopifnot(...)` preconditions into non-`@native` functions for
/// `xr build --cran` and `xr run` while preserving `# @requires` comments for `.d.xr` parity.
pub(crate) fn inject_contract_stopifnot_non_native(
    source: &str,
    single_line: bool,
) -> anyhow::Result<String> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        return Ok(source.to_string());
    }
    let prog = lower_program(&parsed.syntax());
    let native_ids: BTreeSet<u32> = prog.native_fns.iter().map(|(id, _)| id.0).collect();
    let type_aliases = collect_type_aliases(&prog);
    let mut edits = Vec::new();
    for (idx, expr) in prog.exprs.iter().enumerate() {
        let fn_id = ExprId(idx as u32);
        if native_ids.contains(&fn_id.0) {
            continue;
        }
        let HirExprKind::Function { body, .. } = &expr.kind else {
            continue;
        };
        let clauses = collect_fn_synthesized_stopifnot_clauses(&prog, source, fn_id, &type_aliases);
        if clauses.is_empty() {
            continue;
        }
        push_stopifnot_edit(source, &prog, *body, &clauses, single_line, &mut edits);
    }
    if edits.is_empty() {
        return Ok(source.to_string());
    }
    let mut out = source.to_string();
    edits.sort_by_key(|e| Reverse(e.start));
    for e in edits {
        out.replace_range(e.start..e.end, &e.replacement);
    }
    Ok(out)
}

fn resolve_alias(
    ty: &HirTypeExpr,
    aliases: &BTreeMap<String, HirTypeExpr>,
    depth: usize,
) -> HirTypeExpr {
    if depth > 8 {
        return ty.clone();
    }
    if let HirTypeExpr::Named { name, .. } = ty
        && let Some(target) = aliases.get(name)
    {
        return resolve_alias(target, aliases, depth + 1);
    }
    ty.clone()
}

fn is_integer_type(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::Named { name, .. } => name == "Integer",
        HirTypeExpr::Finite { inner, .. } | HirTypeExpr::NoNa { inner, .. } => {
            is_integer_type(inner)
        }
        _ => false,
    }
}

fn is_logical_type(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::Named { name, .. } => name == "Logical",
        HirTypeExpr::Finite { inner, .. } | HirTypeExpr::NoNa { inner, .. } => {
            is_logical_type(inner)
        }
        _ => false,
    }
}

fn has_finite_refinement(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::Finite { .. } => true,
        HirTypeExpr::NoNa { inner, .. } => has_finite_refinement(inner),
        HirTypeExpr::Named { name, args, .. } if name == "Matrix" => {
            args.iter().any(has_finite_refinement)
        }
        _ => false,
    }
}

fn has_nona_refinement(ty: &HirTypeExpr) -> bool {
    match ty {
        HirTypeExpr::NoNa { .. } => true,
        HirTypeExpr::Named { name, args, .. } if name == "Matrix" => {
            args.iter().any(has_nona_refinement)
        }
        _ => false,
    }
}

fn collect_pure_r_cst_edits(
    node: &SyntaxNode<xr_syntax::RLanguage>,
    src: &str,
    out: &mut Vec<ByteEdit>,
) {
    match node.kind() {
        RSyntaxKind::XR_TYPE_DECL => {
            let r = node.text_trimmed_range();
            let mut end = usize::from(r.end());
            if src.as_bytes().get(end) == Some(&b'\r') {
                end += 1;
            }
            if src.as_bytes().get(end) == Some(&b'\n') {
                end += 1;
            }
            out.push(ByteEdit {
                start: usize::from(r.start()),
                end,
                replacement: String::new(),
            });
            return;
        }
        RSyntaxKind::XR_TYPE_ANNOTATION | RSyntaxKind::XR_TURBOFISH_TYPE_ARGS => {
            for elem in node.descendants_with_tokens(Direction::Next) {
                if let Some(tok) = elem.into_token()
                    && !tok.kind().is_trivia()
                {
                    let tr = tok.text_trimmed_range();
                    out.push(ByteEdit {
                        start: usize::from(tr.start()),
                        end: usize::from(tr.end()),
                        replacement: " ".repeat(usize::from(tr.len())),
                    });
                }
            }
            return;
        }
        _ => {}
    }

    for elem in node.children_with_tokens() {
        match elem {
            xr_syntax::RSyntaxElement::Node(child) => collect_pure_r_cst_edits(&child, src, out),
            xr_syntax::RSyntaxElement::Token(tok) => {
                if !tok.kind().is_trivia() {
                    let txt = tok.text_trimmed();
                    if let Some(base) = txt.strip_prefix(".xr_unchk_")
                        && !base.is_empty()
                    {
                        let tr = tok.text_trimmed_range();
                        out.push(ByteEdit {
                            start: usize::from(tr.start()),
                            end: usize::from(tr.end()),
                            replacement: base.to_string(),
                        });
                    }
                }
            }
        }
    }
}

fn strip_directive_comment_lines(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.split_inclusive('\n') {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if trimmed.starts_with('#') && !trimmed.starts_with("#'") {
            let after_hash = trimmed[1..].trim_start_matches([' ', '\t']);
            let is_dir = ["@native", "@requires", "@ensures"].iter().any(|tag| {
                after_hash.strip_prefix(tag).is_some_and(|rest| {
                    rest.chars()
                        .next()
                        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
                })
            });
            if is_dir {
                continue;
            }
        }
        out.push_str(line);
    }
    out
}
