//! Layer 1: Roxygen2 + `.xr` type/contract metadata extraction and CRAN `.Rd` generator.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xr_hir::{
    HirExprKind, HirProgram, HirStmt, certify_native_kernel, classify_kernel_guard_tier,
    fp_mode_label, lower_program,
};
use xr_pkg::{NamespaceFile, resolve_r_source_files};
use xr_syntax::{RParserOptions, parse};
use xr_transpile::transpile_xr_to_pure_r;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopicKind {
    Function,
    TypeAlias,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamDoc {
    pub name: String,
    pub xr_type: Option<String>,
    pub default_value: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeBadge {
    pub fp_mode: String,
    pub guard_tier: String,
    pub certified_0based_simd: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocTopic {
    pub name: String,
    pub kind: TopicKind,
    pub title: String,
    pub description: String,
    pub details: String,
    pub xr_signature: String,
    pub pure_r_signature: String,
    pub xr_source_snippet: String,
    pub pure_r_snippet: String,
    pub params: Vec<ParamDoc>,
    pub return_type: Option<String>,
    pub return_desc: String,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub native_badge: Option<NativeBadge>,
    pub examples_xr: Option<String>,
    pub examples_pure_r: Option<String>,
    pub family: Option<String>,
    pub exported: bool,
    pub no_rd: bool,
    pub source_file: String,
    pub line: usize,
}

#[derive(Default)]
struct RoxygenBlock {
    title: String,
    description: String,
    details: String,
    params: BTreeMap<String, String>,
    return_desc: String,
    examples: Option<String>,
    family: Option<String>,
    exported: bool,
    no_rd: bool,
}

fn line_of_offset(src: &str, offset: usize) -> usize {
    src[..offset.min(src.len())]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1
}

fn parse_roxygen_above(src: &str, stmt_start: usize) -> (RoxygenBlock, usize) {
    let prefix = &src[..stmt_start.min(src.len())];
    let lines: Vec<&str> = prefix.lines().collect();
    let mut doc_lines = Vec::new();
    let mut block_start_line = lines.len();

    for (idx, line) in lines.iter().enumerate().rev() {
        let tr = line.trim();
        if tr.is_empty() {
            if doc_lines.is_empty() {
                continue;
            }
            break;
        }
        if tr.starts_with("#'") {
            let content = tr
                .strip_prefix("#'")
                .unwrap_or("")
                .strip_prefix(' ')
                .unwrap_or(tr.strip_prefix("#'").unwrap_or(""));
            doc_lines.push(content);
            block_start_line = idx;
        } else if let Some(stripped) = tr.strip_prefix('#') {
            let after = stripped.trim_start();
            if after.starts_with("@native")
                || after.starts_with("@requires")
                || after.starts_with("@ensures")
                || after.starts_with("@fp")
            {
                block_start_line = idx;
                continue;
            }
            if doc_lines.is_empty() {
                continue;
            }
            break;
        } else {
            break;
        }
    }
    doc_lines.reverse();

    let mut block = RoxygenBlock::default();
    let mut cur_tag: Option<String> = None;
    let mut cur_param: Option<String> = None;
    let mut untagged_paras: Vec<String> = Vec::new();
    let mut cur_para = String::new();

    let flush_para = |tag: &Option<String>,
                      param: &Option<String>,
                      buf: &mut String,
                      b: &mut RoxygenBlock,
                      untagged: &mut Vec<String>| {
        let text = buf.trim().to_string();
        buf.clear();
        if text.is_empty() {
            return;
        }
        match tag.as_deref() {
            Some("title") => b.title = text,
            Some("description") => b.description = text,
            Some("details") => {
                if !b.details.is_empty() {
                    b.details.push_str("\n\n");
                }
                b.details.push_str(&text);
            }
            Some("return") | Some("returns") => b.return_desc = text,
            Some("param") => {
                if let Some(p) = param {
                    b.params.insert(p.clone(), text);
                }
            }
            Some("examples") => b.examples = Some(text),
            Some("family") => b.family = Some(text),
            _ => untagged.push(text),
        }
    };

    for raw in doc_lines {
        let tr = raw.trim();
        if tr.starts_with("@examples") {
            flush_para(
                &cur_tag,
                &cur_param,
                &mut cur_para,
                &mut block,
                &mut untagged_paras,
            );
            cur_tag = Some("examples".to_string());
            cur_param = None;
            let rest = tr.strip_prefix("@examples").unwrap_or("").trim();
            if !rest.is_empty() {
                cur_para.push_str(rest);
                cur_para.push('\n');
            }
            continue;
        }
        if cur_tag.as_deref() == Some("examples") && !tr.starts_with('@') {
            cur_para.push_str(raw);
            cur_para.push('\n');
            continue;
        }
        if tr.is_empty() {
            flush_para(
                &cur_tag,
                &cur_param,
                &mut cur_para,
                &mut block,
                &mut untagged_paras,
            );
            continue;
        }
        if let Some(rest) = tr.strip_prefix('@') {
            flush_para(
                &cur_tag,
                &cur_param,
                &mut cur_para,
                &mut block,
                &mut untagged_paras,
            );
            let mut parts = rest.splitn(2, char::is_whitespace);
            let tag = parts.next().unwrap_or("");
            let body = parts.next().unwrap_or("").trim();
            match tag {
                "export" => {
                    block.exported = true;
                    cur_tag = None;
                }
                "noRd" => {
                    block.no_rd = true;
                    cur_tag = None;
                }
                "param" => {
                    let mut pparts = body.splitn(2, char::is_whitespace);
                    let pname = pparts.next().unwrap_or("").trim().to_string();
                    let pdesc = pparts.next().unwrap_or("").trim();
                    cur_tag = Some("param".to_string());
                    cur_param = Some(pname);
                    cur_para.push_str(pdesc);
                }
                other => {
                    cur_tag = Some(other.to_string());
                    cur_param = None;
                    cur_para.push_str(body);
                }
            }
        } else {
            if !cur_para.is_empty() {
                cur_para.push(' ');
            }
            cur_para.push_str(tr);
        }
    }
    flush_para(
        &cur_tag,
        &cur_param,
        &mut cur_para,
        &mut block,
        &mut untagged_paras,
    );

    if block.title.is_empty() && !untagged_paras.is_empty() {
        block.title = untagged_paras.remove(0);
    }
    if block.description.is_empty() && !untagged_paras.is_empty() {
        block.description = untagged_paras.remove(0);
    }
    if !untagged_paras.is_empty() {
        if !block.details.is_empty() {
            block.details.push_str("\n\n");
        }
        block.details.push_str(&untagged_paras.join("\n\n"));
    }
    let start_offset = lines[..block_start_line]
        .iter()
        .map(|l| l.len() + 1)
        .sum::<usize>();
    (block, start_offset)
}

fn extract_rd_section(rd: &str, section: &str) -> String {
    let needle = format!("\\{section}{{");
    let Some(idx) = rd.find(&needle) else {
        return String::new();
    };
    let rest = &rd[idx + needle.len()..];
    let mut depth = 1usize;
    let mut end = 0usize;
    for (i, ch) in rest.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    rest[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

fn merge_existing_rd(man_dir: Option<&Path>, name: &str, block: &mut RoxygenBlock) {
    let Some(dir) = man_dir else {
        return;
    };
    let rd_path = dir.join(format!("{name}.Rd"));
    let Ok(rd) = fs::read_to_string(rd_path) else {
        return;
    };
    if block.title.is_empty() {
        block.title = extract_rd_section(&rd, "title");
    }
    if block.description.is_empty() {
        block.description = extract_rd_section(&rd, "description");
    }
    if block.return_desc.is_empty() {
        block.return_desc = extract_rd_section(&rd, "value");
    }
}

fn slice_range(src: &str, r: xr_syntax::TextRange) -> String {
    src.get(usize::from(r.start())..usize::from(r.end()))
        .unwrap_or("")
        .trim()
        .to_string()
}

/// Extracts `DocTopic`s (Roxygen + gradual types + `# @requires`/`# @ensures` + `@native`) from `.xr`/`.R` source.
pub fn extract_topics_from_source(
    rel_file: &str,
    source: &str,
    exported_set: Option<&BTreeSet<String>>,
    existing_man_dir: Option<&Path>,
) -> Vec<DocTopic> {
    let parsed = parse(source, RParserOptions::default());
    if parsed.has_errors() {
        return Vec::new();
    }
    let prog: HirProgram = lower_program(&parsed.syntax());
    let native_ids: BTreeSet<u32> = prog.native_fns.iter().map(|(id, _)| id.0).collect();
    let mut topics = Vec::new();

    for stmt in &prog.stmts {
        let HirStmt::Expr(eid) = *stmt else {
            continue;
        };
        let HirExprKind::Assign { target, value, .. } = &prog.expr(eid).kind else {
            continue;
        };
        if target.starts_with('.') {
            continue;
        }
        let HirExprKind::Function {
            params, ret_type, ..
        } = &prog.expr(*value).kind
        else {
            continue;
        };

        let stmt_start = usize::from(prog.expr(eid).range.start());
        let stmt_end = usize::from(prog.expr(eid).range.end());
        let (mut rblock, doc_start) = parse_roxygen_above(source, stmt_start);
        merge_existing_rd(existing_man_dir, target, &mut rblock);
        let exported = rblock.exported || exported_set.is_some_and(|s| s.contains(target));

        let fc = prog.contracts_of(*value).cloned().unwrap_or_default();
        let native_badge = native_ids.contains(&value.0).then(|| {
            let cert = certify_native_kernel(&prog, *value);
            let (guard_tier, certified_0based_simd) = classify_kernel_guard_tier(&cert);
            NativeBadge {
                fp_mode: fp_mode_label(cert.fp_mode).to_string(),
                guard_tier: guard_tier.to_string(),
                certified_0based_simd,
            }
        });

        let mut xr_params = Vec::new();
        let mut r_params = Vec::new();
        let mut param_docs = Vec::new();
        for p in params {
            let xr_ty = p.ty.as_ref().map(|t| format!("{t:?}"));
            let ty_str = if let Some(ref ty) = p.ty {
                let r = match ty {
                    xr_hir::HirTypeExpr::Named { range, .. }
                    | xr_hir::HirTypeExpr::Finite { range, .. }
                    | xr_hir::HirTypeExpr::NoNa { range, .. }
                    | xr_hir::HirTypeExpr::Nullable { range, .. }
                    | xr_hir::HirTypeExpr::DataFrame { range, .. }
                    | xr_hir::HirTypeExpr::Record { range, .. }
                    | xr_hir::HirTypeExpr::Formula { range, .. }
                    | xr_hir::HirTypeExpr::Scoped { range, .. }
                    | xr_hir::HirTypeExpr::Null(range) => slice_range(source, *range),
                };
                Some(r)
            } else {
                None
            };
            let _ = xr_ty;
            let def_val = p.default.map(|d| slice_range(source, prog.expr(d).range));
            let mut xr_p = p.name.clone();
            if let Some(ref t) = ty_str {
                xr_p.push_str(&format!(": {t}"));
            }
            let mut r_p = p.name.clone();
            if let Some(ref dv) = def_val {
                xr_p.push_str(&format!(" = {dv}"));
                r_p.push_str(&format!(" = {dv}"));
            }
            xr_params.push(xr_p);
            r_params.push(r_p);
            let desc = rblock.params.get(&p.name).cloned().unwrap_or_default();
            param_docs.push(ParamDoc {
                name: p.name.clone(),
                xr_type: ty_str,
                default_value: def_val,
                description: desc,
            });
        }

        let ret_str = ret_type.as_ref().map(|rt| {
            let range = match rt {
                xr_hir::HirTypeExpr::Named { range, .. }
                | xr_hir::HirTypeExpr::Finite { range, .. }
                | xr_hir::HirTypeExpr::NoNa { range, .. }
                | xr_hir::HirTypeExpr::Nullable { range, .. }
                | xr_hir::HirTypeExpr::DataFrame { range, .. }
                | xr_hir::HirTypeExpr::Record { range, .. }
                | xr_hir::HirTypeExpr::Formula { range, .. }
                | xr_hir::HirTypeExpr::Scoped { range, .. }
                | xr_hir::HirTypeExpr::Null(range) => *range,
            };
            slice_range(source, range)
        });
        let xr_signature = if let Some(ref rt) = ret_str {
            format!("{target}({}) : {rt}", xr_params.join(", "))
        } else {
            format!("{target}({})", xr_params.join(", "))
        };
        let pure_r_signature = format!("{target}({})", r_params.join(", "));

        let snippet_start = doc_start.min(stmt_start);
        let xr_source_snippet = source[snippet_start..stmt_end].trim().to_string();
        let pure_r_snippet = transpile_xr_to_pure_r(&xr_source_snippet)
            .unwrap_or_else(|_| xr_source_snippet.clone())
            .trim()
            .to_string();
        let examples_pure_r = rblock.examples.as_ref().map(|ex| {
            transpile_xr_to_pure_r(ex)
                .unwrap_or_else(|_| ex.clone())
                .trim()
                .to_string()
        });

        let title = if rblock.title.is_empty() {
            format!("Function `{target}`")
        } else {
            rblock.title
        };
        let description = if rblock.description.is_empty() {
            title.clone()
        } else {
            rblock.description
        };
        let ensures: Vec<String> = fc.ensures.iter().map(|a| format!("{a:?}")).collect();

        topics.push(DocTopic {
            name: target.clone(),
            kind: TopicKind::Function,
            title,
            description,
            details: rblock.details,
            xr_signature,
            pure_r_signature,
            xr_source_snippet,
            pure_r_snippet,
            params: param_docs,
            return_type: ret_str,
            return_desc: rblock.return_desc,
            requires: fc.raw_requires_clauses,
            ensures,
            native_badge,
            examples_xr: rblock.examples,
            examples_pure_r,
            family: rblock.family,
            exported,
            no_rd: rblock.no_rd,
            source_file: rel_file.to_string(),
            line: line_of_offset(source, stmt_start),
        });
    }
    topics
}

/// Extracts all documented topics from an `xr`/R package directory.
pub fn extract_package_topics(pkg_dir: &Path) -> anyhow::Result<Vec<DocTopic>> {
    let (files, _) = resolve_r_source_files(pkg_dir, None)?;
    let ns_path = pkg_dir.join("NAMESPACE");
    let exported_set: Option<BTreeSet<String>> = if ns_path.is_file() {
        fs::read_to_string(&ns_path)
            .ok()
            .and_then(|raw| NamespaceFile::parse(&raw).ok())
            .map(|ns| ns.exports.into_iter().map(|e| e.name).collect())
    } else {
        None
    };
    let man_dir = pkg_dir.join("man");
    let man_opt = man_dir.is_dir().then_some(man_dir.as_path());
    let mut topics = Vec::new();
    for rf in files {
        let rel = rf
            .strip_prefix(pkg_dir)
            .unwrap_or(&rf)
            .to_string_lossy()
            .replace('\\', "/");
        let raw = fs::read_to_string(&rf)?;
        topics.extend(extract_topics_from_source(
            &rel,
            &raw,
            exported_set.as_ref(),
            man_opt,
        ));
    }
    topics.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(topics)
}

fn escape_rd(s: &str) -> String {
    s.replace('%', "\\%")
}

/// Generates CRAN-compliant `man/*.Rd` files from `.xr` / `.R` sources.
pub fn generate_rd_files(pkg_dir: &Path, out_man_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let topics = extract_package_topics(pkg_dir)?;
    fs::create_dir_all(out_man_dir)?;
    let mut written = Vec::new();
    for t in topics {
        if t.no_rd {
            continue;
        }
        let mut rd = String::new();
        rd.push_str("% Generated by xr doc rd — do not edit by hand\n");
        rd.push_str(&format!("\\name{{{}}}\n", t.name));
        rd.push_str(&format!("\\alias{{{}}}\n", t.name));
        rd.push_str(&format!("\\title{{{}}}\n", escape_rd(&t.title)));
        rd.push_str(&format!(
            "\\usage{{\n{}\n}}\n",
            escape_rd(&t.pure_r_signature)
        ));
        if !t.params.is_empty() {
            rd.push_str("\\arguments{\n");
            for p in &t.params {
                let ty_tag = p
                    .xr_type
                    .as_ref()
                    .map(|ty| format!("[\\code{{{ty}}}] "))
                    .unwrap_or_default();
                let desc = if p.description.is_empty() {
                    format!("Argument \\code{{{}}}.", p.name)
                } else {
                    escape_rd(&p.description)
                };
                rd.push_str(&format!("\\item{{{}}}{{{ty_tag}{desc}}}\n", p.name));
            }
            rd.push_str("}\n");
        }
        if !t.return_desc.is_empty() || t.return_type.is_some() {
            let ret_ty = t
                .return_type
                .as_ref()
                .map(|r| format!("[\\code{{{r}}}] "))
                .unwrap_or_default();
            let rdesc = if t.return_desc.is_empty() {
                "Computed result.".to_string()
            } else {
                escape_rd(&t.return_desc)
            };
            rd.push_str(&format!("\\value{{\n{ret_ty}{rdesc}\n}}\n"));
        }
        rd.push_str(&format!(
            "\\description{{\n{}\n}}\n",
            escape_rd(&t.description)
        ));
        if !t.details.is_empty() || !t.requires.is_empty() || t.native_badge.is_some() {
            rd.push_str("\\details{\n");
            if !t.details.is_empty() {
                rd.push_str(&escape_rd(&t.details));
                rd.push('\n');
            }
            if !t.requires.is_empty() {
                rd.push_str("\nPreconditions (\\code{# @requires}):\n\\itemize{\n");
                for req in &t.requires {
                    rd.push_str(&format!("\\item \\code{{{}}}\n", escape_rd(req)));
                }
                rd.push_str("}\n");
            }
            if let Some(ref b) = t.native_badge {
                rd.push_str(&format!(
                    "\nCompiled with \\code{{# @native}}: fp_mode=\\code{{{}}}, guard_tier=\\code{{{}}}.\n",
                    b.fp_mode, b.guard_tier
                ));
            }
            rd.push_str("}\n");
        }
        if let Some(ref ex) = t.examples_pure_r {
            rd.push_str(&format!("\\examples{{\n{}\n}}\n", escape_rd(ex)));
        }
        let out_path = out_man_dir.join(format!("{}.Rd", t.name));
        fs::write(&out_path, rd)?;
        written.push(out_path);
    }
    Ok(written)
}
