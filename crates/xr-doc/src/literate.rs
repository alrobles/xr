//! Layer 2: Literate Markdown (`.xrmd` / `.Rmd` / `.qmd`) static checking, `.Rmd` donation, and live SVG evaluation.

use std::path::Path;

use serde::{Deserialize, Serialize};
use xr_diagnostic::DiagnosticIr;
use xr_mcp::{CheckTimings, check_source_with_timings};
use xr_transpile::{transpile_xr_to_pure_r, transpile_xr_to_r};
use xr_worker::{RWorkerSession, find_rscript_bin};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FrontMatter {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LiterateChunk {
    pub lang: String,
    pub label: String,
    pub eval: bool,
    pub echo: bool,
    pub error_expected: bool,
    pub include: bool,
    pub code: String,
    pub header_line: usize,
}

#[derive(Debug, Clone)]
pub enum RawDocPart {
    Prose(String),
    Chunk(LiterateChunk),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluatedChunk {
    pub lang: String,
    pub label: String,
    pub echo: bool,
    pub include: bool,
    pub xr_code: String,
    pub pure_r_code: String,
    pub stdout: String,
    pub stderr: String,
    pub error_msg: Option<String>,
    pub plots_svg: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DocBlock {
    Prose(String),
    Chunk(EvaluatedChunk),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluatedDoc {
    pub frontmatter: FrontMatter,
    pub blocks: Vec<DocBlock>,
}

pub fn split_frontmatter(src: &str) -> (FrontMatter, &str, usize) {
    let mut fm = FrontMatter::default();
    if !src.starts_with("---\n") && !src.starts_with("---\r\n") {
        return (fm, src, 0);
    }
    let after_open = if src.starts_with("---\r\n") { 5 } else { 4 };
    if let Some(rel_end) = src[after_open..].find("\n---") {
        let yaml = &src[after_open..after_open + rel_end];
        for line in yaml.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                match k.trim() {
                    "title" => fm.title = Some(val),
                    "subtitle" => fm.subtitle = Some(val),
                    "author" => fm.author = Some(val),
                    "date" => fm.date = Some(val),
                    "description" => fm.description = Some(val),
                    _ => {}
                }
            }
        }
        let rest_start = after_open + rel_end + 4;
        let rest = src[rest_start..]
            .strip_prefix("\r\n")
            .or_else(|| src[rest_start..].strip_prefix('\n'))
            .unwrap_or(&src[rest_start..]);
        let skipped_lines = src[..src.len() - rest.len()]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        return (fm, rest, skipped_lines);
    }
    (fm, src, 0)
}

fn parse_chunk_header(header: &str, idx: usize, header_line: usize) -> Option<LiterateChunk> {
    let tr = header.trim();
    let inner = tr.strip_prefix('{')?.strip_suffix('}')?.trim();
    let mut parts = inner.splitn(2, |c: char| c.is_whitespace() || c == ',');
    let lang = parts.next()?.trim().to_ascii_lowercase();
    if !matches!(lang.as_str(), "xr" | "r") {
        return None;
    }
    let opts_str = parts.next().unwrap_or("");
    let mut chunk = LiterateChunk {
        lang,
        label: format!("chunk-{idx}"),
        eval: true,
        echo: true,
        error_expected: false,
        include: true,
        code: String::new(),
        header_line,
    };
    for opt in opts_str.split(',') {
        let o = opt.trim();
        if o.is_empty() {
            continue;
        }
        if let Some((k, v)) = o.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'');
            let is_true = matches!(val.to_ascii_lowercase().as_str(), "true" | "t" | "1");
            match key {
                "eval" => chunk.eval = is_true,
                "echo" => chunk.echo = is_true,
                "error" => chunk.error_expected = is_true,
                "include" => chunk.include = is_true,
                "label" => chunk.label = val.to_string(),
                _ => {}
            }
        } else if !o.contains(' ') {
            chunk.label = o.to_string();
        }
    }
    Some(chunk)
}

pub fn parse_literate_parts(src: &str) -> (FrontMatter, Vec<RawDocPart>, usize) {
    let (fm, body, fm_lines) = split_frontmatter(src);
    let mut parts = Vec::new();
    let mut prose_buf = String::new();
    let mut lines = body.split_inclusive('\n').enumerate().peekable();
    let mut chunk_idx = 0usize;

    while let Some((rel_ln, line)) = lines.next() {
        let tr = line.trim_start();
        if let Some(rest) = tr.strip_prefix("```")
            && !rest.starts_with('`')
            && rest.trim_end().starts_with('{')
            && let Some(mut chunk) =
                parse_chunk_header(rest.trim_end(), chunk_idx + 1, fm_lines + rel_ln + 1)
        {
            chunk_idx += 1;
            if !prose_buf.is_empty() {
                parts.push(RawDocPart::Prose(std::mem::take(&mut prose_buf)));
            }
            for (_, cline) in lines.by_ref() {
                if cline.trim() == "```" {
                    break;
                }
                chunk.code.push_str(cline);
            }
            parts.push(RawDocPart::Chunk(chunk));
            continue;
        }
        prose_buf.push_str(line);
    }
    if !prose_buf.is_empty() {
        parts.push(RawDocPart::Prose(prose_buf));
    }
    (fm, parts, fm_lines)
}

fn mask_preserving_bytes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b == b'\n' || b == b'\r' {
            out.push(b as char);
        } else {
            out.push(' ');
        }
    }
    out
}

/// Statically typechecks and contract-checks all active `{xr}`/`{r}` chunks in a Markdown/Rmd/xrmd file,
/// preserving exact 1-based Markdown line numbers and byte offsets in `DiagnosticIr`.
pub fn check_literate_str(virtual_file: &str, md_src: &str) -> (Vec<DiagnosticIr>, CheckTimings) {
    let mut virtual_xr = String::with_capacity(md_src.len());
    let mut lines = md_src.split_inclusive('\n');
    let mut in_fm = false;
    let mut first_line = true;

    while let Some(line) = lines.next() {
        if first_line {
            first_line = false;
            if line.trim() == "---" {
                in_fm = true;
                virtual_xr.push_str(&mask_preserving_bytes(line));
                continue;
            }
        }
        if in_fm {
            virtual_xr.push_str(&mask_preserving_bytes(line));
            if line.trim() == "---" {
                in_fm = false;
            }
            continue;
        }
        let tr = line.trim_start();
        if let Some(rest) = tr.strip_prefix("```")
            && !rest.starts_with('`')
            && rest.trim_end().starts_with('{')
            && let Some(chunk) = parse_chunk_header(rest.trim_end(), 1, 1)
        {
            virtual_xr.push_str(&mask_preserving_bytes(line));
            for cline in lines.by_ref() {
                if cline.trim() == "```" {
                    virtual_xr.push_str(&mask_preserving_bytes(cline));
                    break;
                }
                if chunk.eval && !chunk.error_expected {
                    virtual_xr.push_str(cline);
                } else {
                    virtual_xr.push_str(&mask_preserving_bytes(cline));
                }
            }
            continue;
        }
        virtual_xr.push_str(&mask_preserving_bytes(line));
    }
    check_source_with_timings(virtual_file, &virtual_xr, 1)
}

/// Donates an `.xrmd` document to zero-residue `.Rmd` (`{xr}` -> `{r}` + `--pure-r` chunks).
pub fn donate_literate_to_rmd(md_src: &str) -> anyhow::Result<String> {
    let mut out = String::with_capacity(md_src.len());
    let mut lines = md_src.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let tr = line.trim_start();
        if let Some(rest) = tr.strip_prefix("```")
            && !rest.starts_with('`')
            && rest.trim_end().starts_with('{')
            && let Some(chunk_meta) = parse_chunk_header(rest.trim_end(), 1, 1)
        {
            let indent = &line[..line.len() - tr.len()];
            let new_hdr = line.replace("{xr", "{r");
            out.push_str(indent);
            out.push_str(new_hdr.trim_start());
            let mut body = String::new();
            let mut closed = false;
            for cline in lines.by_ref() {
                if cline.trim() == "```" {
                    closed = true;
                    break;
                }
                body.push_str(cline);
            }
            if chunk_meta.lang == "xr" {
                let donated = transpile_xr_to_pure_r(&body)
                    .or_else(|_| transpile_xr_to_r(&body))
                    .unwrap_or(body);
                out.push_str(&donated);
                if !donated.is_empty() && !donated.ends_with('\n') {
                    out.push('\n');
                }
            } else {
                out.push_str(&body);
            }
            if closed {
                out.push_str(indent);
                out.push_str("```\n");
            }
            continue;
        }
        out.push_str(line);
    }
    Ok(out)
}

/// Evaluates literate `{xr}`/`{r}` chunks in out-of-process `xr-worker` and captures stdout + SVG plots.
pub fn evaluate_literate_doc(
    path: &Path,
    md_src: &str,
    execute: bool,
) -> anyhow::Result<EvaluatedDoc> {
    let (frontmatter, parts, _) = parse_literate_parts(md_src);
    let any_eval = execute
        && parts
            .iter()
            .any(|p| matches!(p, RawDocPart::Chunk(c) if c.eval));

    let mut session_opt = if any_eval {
        let rscript = find_rscript_bin()
            .ok_or_else(|| anyhow::anyhow!("Rscript not found on PATH; cannot evaluate chunks"))?;
        let mut sess = RWorkerSession::spawn_with_bin(&rscript)?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let abs = parent
                .canonicalize()
                .unwrap_or_else(|_| parent.to_path_buf());
            let _ = sess.eval_cell("setwd", &format!("setwd({:?})", abs.to_string_lossy()));
        }
        Some(sess)
    } else {
        None
    };

    let mut blocks = Vec::new();
    for part in parts {
        match part {
            RawDocPart::Prose(p) => blocks.push(DocBlock::Prose(p)),
            RawDocPart::Chunk(c) => {
                let pure_r_code = transpile_xr_to_pure_r(&c.code)
                    .or_else(|_| transpile_xr_to_r(&c.code))
                    .unwrap_or_else(|_| c.code.clone())
                    .trim()
                    .to_string();
                let mut ev = EvaluatedChunk {
                    lang: c.lang.clone(),
                    label: c.label.clone(),
                    echo: c.echo,
                    include: c.include,
                    xr_code: c.code.trim().to_string(),
                    pure_r_code: pure_r_code.clone(),
                    stdout: String::new(),
                    stderr: String::new(),
                    error_msg: None,
                    plots_svg: Vec::new(),
                };
                if c.eval
                    && let Some(ref mut sess) = session_opt
                {
                    match sess.eval_cell(&c.label, &pure_r_code) {
                        Ok(rep) => {
                            ev.stdout = rep.stdout.trim_end().to_string();
                            ev.stderr = rep.stderr.trim_end().to_string();
                            ev.plots_svg = rep.plots_svg;
                        }
                        Err(err) => {
                            if c.error_expected {
                                ev.error_msg = Some(err.to_string());
                            } else {
                                return Err(err);
                            }
                        }
                    }
                }
                blocks.push(DocBlock::Chunk(ev));
            }
        }
    }
    Ok(EvaluatedDoc {
        frontmatter,
        blocks,
    })
}
