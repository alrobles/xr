//! Layer 3: Pure-Rust Markdown renderer (GFM tables, alerts, KaTeX math, dual-tab `xr` <-> `Pure R` code cards).

use std::collections::BTreeSet;

use xr_syntax::{RParserOptions, RSyntaxKind, parse};
use xr_transpile::transpile_xr_to_pure_r;

use crate::highlight::{escape_html, highlight_code};
use crate::i18n::Locale;
use crate::literate::{DocBlock, EvaluatedDoc, split_frontmatter};

#[derive(Debug, Clone)]
pub struct TocItem {
    pub level: u8,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct RenderedPage {
    pub html: String,
    pub toc: Vec<TocItem>,
    pub search_text: String,
    pub has_math: bool,
}

#[derive(Default)]
pub struct MarkdownRenderOpts<'a> {
    pub link_rewriter: Option<&'a dyn Fn(&str) -> String>,
    pub dual_tabs: bool,
    pub locale: Locale,
}

impl<'a> MarkdownRenderOpts<'a> {
    pub fn with_dual_tabs() -> Self {
        Self {
            link_rewriter: None,
            dual_tabs: true,
            locale: Locale::En,
        }
    }

    pub fn with_locale(locale: Locale) -> Self {
        Self {
            link_rewriter: None,
            dual_tabs: true,
            locale,
        }
    }
}

pub fn render_markdown(md: &str, opts: &MarkdownRenderOpts<'_>) -> RenderedPage {
    let (_, body, _) = split_frontmatter(md);
    let mut ctx = RenderCtx::new(opts);
    ctx.render_prose(body);
    RenderedPage {
        html: ctx.html,
        toc: ctx.toc,
        search_text: ctx.search_text,
        has_math: ctx.has_math,
    }
}

pub fn render_evaluated_doc(doc: &EvaluatedDoc, opts: &MarkdownRenderOpts<'_>) -> RenderedPage {
    let mut ctx = RenderCtx::new(opts);
    for block in &doc.blocks {
        match block {
            DocBlock::Prose(p) => ctx.render_prose(p),
            DocBlock::Chunk(c) => {
                if !c.include {
                    continue;
                }
                if c.echo && !c.xr_code.is_empty() {
                    ctx.render_code_card(&c.lang, &c.xr_code, Some(&c.pure_r_code));
                }
                if !c.stdout.is_empty() {
                    let prefixed: String = c.stdout.lines().map(|l| format!("#> {l}\n")).collect();
                    ctx.html.push_str(&format!(
                        "<pre class=\"xr-console-out\">{}</pre>\n",
                        escape_html(&prefixed)
                    ));
                    ctx.search_text.push_str(&c.stdout);
                    ctx.search_text.push(' ');
                }
                if let Some(ref err) = c.error_msg {
                    ctx.html.push_str(&format!(
                        "<pre class=\"xr-console-err\">Error: {}</pre>\n",
                        escape_html(err)
                    ));
                }
                for svg in &c.plots_svg {
                    ctx.html.push_str(&format!(
                        "<figure class=\"xr-plot-figure\">{svg}</figure>\n"
                    ));
                }
            }
        }
    }
    RenderedPage {
        html: ctx.html,
        toc: ctx.toc,
        search_text: ctx.search_text,
        has_math: ctx.has_math,
    }
}

struct RenderCtx<'a, 'b> {
    opts: &'a MarkdownRenderOpts<'b>,
    html: String,
    toc: Vec<TocItem>,
    used_ids: BTreeSet<String>,
    search_text: String,
    has_math: bool,
    card_counter: usize,
}

impl<'a, 'b> RenderCtx<'a, 'b> {
    fn new(opts: &'a MarkdownRenderOpts<'b>) -> Self {
        Self {
            opts,
            html: String::new(),
            toc: Vec::new(),
            used_ids: BTreeSet::new(),
            search_text: String::new(),
            has_math: false,
            card_counter: 0,
        }
    }

    fn unique_slug(&mut self, raw: &str) -> String {
        let mut base = String::new();
        let mut prev_dash = false;
        for ch in raw.chars() {
            let lc = ch.to_ascii_lowercase();
            if lc.is_ascii_alphanumeric() {
                base.push(lc);
                prev_dash = false;
            } else if !prev_dash && !base.is_empty() {
                base.push('-');
                prev_dash = true;
            }
        }
        let base = base.trim_matches('-').to_string();
        let base = if base.is_empty() {
            "section".to_string()
        } else {
            base
        };
        if self.used_ids.insert(base.clone()) {
            return base;
        }
        let mut idx = 2usize;
        loop {
            let cand = format!("{base}-{idx}");
            if self.used_ids.insert(cand.clone()) {
                return cand;
            }
            idx += 1;
        }
    }

    fn render_prose(&mut self, src: &str) {
        let lines: Vec<&str> = src.lines().collect();
        let mut i = 0usize;
        while i < lines.len() {
            let line = lines[i];
            let tr = line.trim();
            if tr.is_empty() {
                i += 1;
                continue;
            }

            // Fenced code blocks (3+ backticks)
            if let Some(fence_len) = count_leading_backticks(tr)
                && fence_len >= 3
            {
                let lang = tr[fence_len..].trim().to_string();
                let mut code = String::new();
                i += 1;
                while i < lines.len() {
                    let ltr = lines[i].trim();
                    if count_leading_backticks(ltr).is_some_and(|n| n >= fence_len)
                        && ltr.chars().all(|c| c == '`')
                    {
                        i += 1;
                        break;
                    }
                    code.push_str(lines[i]);
                    code.push('\n');
                    i += 1;
                }
                self.render_code_card(&lang, code.trim_end(), None);
                continue;
            }

            // Display math $$ ... $$
            if tr.starts_with("$$") {
                self.has_math = true;
                if tr.len() > 4 && tr.ends_with("$$") {
                    self.html.push_str(&format!(
                        "<div class=\"xr-math-block\">{}</div>\n",
                        escape_html(tr)
                    ));
                    i += 1;
                    continue;
                }
                let mut math_buf = String::from(tr);
                math_buf.push('\n');
                i += 1;
                while i < lines.len() {
                    math_buf.push_str(lines[i]);
                    math_buf.push('\n');
                    if lines[i].trim().ends_with("$$") {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                self.html.push_str(&format!(
                    "<div class=\"xr-math-block\">{}</div>\n",
                    escape_html(math_buf.trim())
                ));
                continue;
            }

            // ATX Headings
            if let Some((lvl, text)) = parse_heading(tr) {
                let slug = self.unique_slug(text);
                if matches!(lvl, 2 | 3) {
                    self.toc.push(TocItem {
                        level: lvl,
                        id: slug.clone(),
                        text: strip_inline_md(text),
                    });
                }
                self.search_text.push_str(&strip_inline_md(text));
                self.search_text.push(' ');
                let inner = self.render_inline(text);
                self.html.push_str(&format!(
                    "<h{lvl} id=\"{slug}\">{inner} <a class=\"anchor\" href=\"#{slug}\" aria-label=\"Anchor\">#</a></h{lvl}>\n"
                ));
                i += 1;
                continue;
            }

            // Horizontal rule
            if matches!(tr, "---" | "***" | "___") {
                self.html.push_str("<hr>\n");
                i += 1;
                continue;
            }

            // Blockquote / GitHub Alert
            if tr.starts_with('>') {
                let mut q_lines = Vec::new();
                while i < lines.len() && lines[i].trim().starts_with('>') {
                    let q = lines[i].trim().strip_prefix('>').unwrap_or("").trim_start();
                    q_lines.push(q);
                    i += 1;
                }
                self.render_blockquote(&q_lines);
                continue;
            }

            // GFM Table
            if tr.starts_with('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1].trim()) {
                let header = split_table_row(tr);
                let aligns = parse_table_aligns(lines[i + 1].trim());
                i += 2;
                let mut rows = Vec::new();
                while i < lines.len() && lines[i].trim().starts_with('|') {
                    rows.push(split_table_row(lines[i].trim()));
                    i += 1;
                }
                self.render_table(&header, &aligns, &rows);
                continue;
            }

            // Unordered list
            if is_ul_line(tr) {
                self.html.push_str("<ul>\n");
                while i < lines.len() && is_ul_line(lines[i].trim()) {
                    let item = lines[i].trim()[2..].trim();
                    let rendered = self.render_inline(item);
                    self.search_text.push_str(&strip_inline_md(item));
                    self.search_text.push(' ');
                    self.html.push_str(&format!("<li>{rendered}</li>\n"));
                    i += 1;
                }
                self.html.push_str("</ul>\n");
                continue;
            }

            // Ordered list
            if let Some(first_item) = strip_ol_prefix(tr) {
                self.html.push_str("<ol>\n");
                let mut cur_item = first_item.to_string();
                i += 1;
                while i < lines.len() {
                    let nt = lines[i].trim();
                    if let Some(next_item) = strip_ol_prefix(nt) {
                        let rendered = self.render_inline(&cur_item);
                        self.html.push_str(&format!("<li>{rendered}</li>\n"));
                        cur_item = next_item.to_string();
                        i += 1;
                    } else if !nt.is_empty()
                        && !nt.starts_with('#')
                        && !nt.starts_with("```")
                        && !nt.starts_with('>')
                        && !is_ul_line(nt)
                    {
                        cur_item.push(' ');
                        cur_item.push_str(nt);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let rendered = self.render_inline(&cur_item);
                self.html.push_str(&format!("<li>{rendered}</li>\n</ol>\n"));
                continue;
            }

            // Paragraph
            let mut para = Vec::new();
            while i < lines.len() {
                let pt = lines[i].trim();
                if pt.is_empty()
                    || pt.starts_with('#')
                    || pt.starts_with("```")
                    || pt.starts_with("$$")
                    || pt.starts_with('>')
                    || matches!(pt, "---" | "***" | "___")
                    || is_ul_line(pt)
                    || strip_ol_prefix(pt).is_some()
                    || (pt.starts_with('|')
                        && i + 1 < lines.len()
                        && is_table_sep(lines[i + 1].trim()))
                {
                    break;
                }
                para.push(pt);
                i += 1;
            }
            let joined = para.join(" ");
            self.search_text.push_str(&strip_inline_md(&joined));
            self.search_text.push(' ');
            let rendered = self.render_inline(&joined);
            self.html.push_str(&format!("<p>{rendered}</p>\n"));
        }
    }

    fn render_code_card(&mut self, lang: &str, code: &str, explicit_pure_r: Option<&str>) {
        self.card_counter += 1;
        let cid = self.card_counter;
        let l = lang.trim().to_ascii_lowercase();
        let is_xr_like = l == "xr" || (l == "r" && has_xr_syntax_constructs(code));

        let pure_opt = if let Some(pr) = explicit_pure_r {
            (pr.trim() != code.trim()).then(|| pr.to_string())
        } else if self.opts.dual_tabs && is_xr_like {
            transpile_xr_to_pure_r(code)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != code.trim())
        } else {
            None
        };

        let copy_lbl = self.opts.locale.strings().copy_btn;
        if let Some(pure_r) = pure_opt {
            let xr_hi = highlight_code("xr", code);
            let r_hi = highlight_code("r", &pure_r);
            self.html.push_str(&format!(
                r##"<div class="xr-code-card xr-dual-card" data-card-id="{cid}">
  <div class="xr-code-header">
    <div class="xr-tabs" role="tablist">
      <button type="button" class="xr-tab active" data-tab="xr">Extended R (.xr)</button>
      <button type="button" class="xr-tab" data-tab="r">Pure R (--pure-r)</button>
    </div>
    <div class="xr-code-actions">
      <button type="button" class="xr-copy-btn" data-live-toggle>✎ Live</button>
      <a class="xr-copy-btn xr-open-pg" href="#" data-open-pg>▶ Playground</a>
      <button type="button" class="xr-copy-btn" data-copy-code aria-label="{copy_lbl}">{copy_lbl}</button>
    </div>
  </div>
  <pre class="xr-pane active" data-pane="xr"><code>{xr_hi}</code></pre>
  <pre class="xr-pane" data-pane="r"><code>{r_hi}</code></pre>
</div>
"##
            ));
        } else {
            let label = if l.is_empty() { "text" } else { l.as_str() };
            let hi = highlight_code(label, code);
            self.html.push_str(&format!(
                r#"<div class="xr-code-card" data-card-id="{cid}">
  <div class="xr-code-header">
    <span class="xr-lang-pill">{label}</span>
    <button type="button" class="xr-copy-btn" aria-label="{copy_lbl}">{copy_lbl}</button>
  </div>
  <pre class="xr-pane active"><code>{hi}</code></pre>
</div>
"#
            ));
        }
    }

    fn render_blockquote(&mut self, q_lines: &[&str]) {
        let ui = self.opts.locale.strings();
        if let Some(first) = q_lines.first() {
            for (tag, cls, title) in [
                ("[!NOTE]", "alert-note", ui.alert_note),
                ("[!TIP]", "alert-tip", ui.alert_tip),
                ("[!IMPORTANT]", "alert-important", ui.alert_important),
                ("[!WARNING]", "alert-warning", ui.alert_warning),
                ("[!CAUTION]", "alert-caution", ui.alert_caution),
            ] {
                if let Some(rest) = first.strip_prefix(tag) {
                    let mut body = Vec::new();
                    if !rest.trim().is_empty() {
                        body.push(rest.trim());
                    }
                    body.extend_from_slice(&q_lines[1..]);
                    let inner = self.render_inline(&body.join(" "));
                    self.html.push_str(&format!(
                        "<div class=\"xr-alert {cls}\"><div class=\"xr-alert-title\">{title}</div><p>{inner}</p></div>\n"
                    ));
                    return;
                }
            }
        }
        let inner = self.render_inline(&q_lines.join(" "));
        self.html
            .push_str(&format!("<blockquote><p>{inner}</p></blockquote>\n"));
    }

    fn render_table(&mut self, header: &[String], aligns: &[&str], rows: &[Vec<String>]) {
        self.html
            .push_str("<div class=\"xr-table-wrap\"><table><thead><tr>");
        for (idx, h) in header.iter().enumerate() {
            let al = aligns.get(idx).copied().unwrap_or("left");
            let cell = self.render_inline(h);
            self.html
                .push_str(&format!("<th style=\"text-align:{al}\">{cell}</th>"));
        }
        self.html.push_str("</tr></thead><tbody>\n");
        for row in rows {
            self.html.push_str("<tr>");
            for (idx, c) in row.iter().enumerate() {
                let al = aligns.get(idx).copied().unwrap_or("left");
                let cell = self.render_inline(c);
                self.html
                    .push_str(&format!("<td style=\"text-align:{al}\">{cell}</td>"));
            }
            self.html.push_str("</tr>\n");
        }
        self.html.push_str("</tbody></table></div>\n");
    }

    fn render_inline(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 16);
        let bytes = text.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'`'
                && let Some(end) = text[i + 1..].find('`')
            {
                let code = &text[i + 1..i + 1 + end];
                out.push_str(&format!("<code>{}</code>", escape_html(code)));
                i = i + 1 + end + 1;
                continue;
            }
            if bytes[i] == b'$'
                && !text[i..].starts_with("$$")
                && let Some(end) = text[i + 1..].find('$')
                && end > 0
                && !text[i + 1..i + 1 + end].contains('\n')
            {
                self.has_math = true;
                out.push_str(&format!(
                    "<span class=\"xr-math-inline\">{}</span>",
                    escape_html(&text[i..i + 1 + end + 1])
                ));
                i = i + 1 + end + 1;
                continue;
            }
            if bytes[i] == b'['
                && let Some(close_b) = text[i + 1..].find(']')
                && text[i + 1 + close_b + 1..].starts_with('(')
                && let Some(close_p) = text[i + 1 + close_b + 2..].find(')')
            {
                let label = &text[i + 1..i + 1 + close_b];
                let raw_href = &text[i + 1 + close_b + 2..i + 1 + close_b + 2 + close_p];
                let href = self
                    .opts
                    .link_rewriter
                    .map_or_else(|| raw_href.to_string(), |f| f(raw_href));
                let label_html = self.render_inline(label);
                let ext = if href.starts_with("http://") || href.starts_with("https://") {
                    " target=\"_blank\" rel=\"noopener\""
                } else {
                    ""
                };
                out.push_str(&format!(
                    "<a href=\"{}\"{ext}>{label_html}</a>",
                    escape_html(&href)
                ));
                i = i + 1 + close_b + 2 + close_p + 1;
                continue;
            }
            if text[i..].starts_with("**")
                && let Some(end) = text[i + 2..].find("**")
            {
                let inner = self.render_inline(&text[i + 2..i + 2 + end]);
                out.push_str(&format!("<strong>{inner}</strong>"));
                i = i + 2 + end + 2;
                continue;
            }
            if bytes[i] == b'*'
                && !text[i..].starts_with("**")
                && let Some(end) = text[i + 1..].find('*')
                && end > 0
            {
                let inner = self.render_inline(&text[i + 1..i + 1 + end]);
                out.push_str(&format!("<em>{inner}</em>"));
                i = i + 1 + end + 1;
                continue;
            }
            let ch = text[i..].chars().next().unwrap();
            out.push_str(&escape_html(&text[i..i + ch.len_utf8()]));
            i += ch.len_utf8();
        }
        out
    }
}

fn count_leading_backticks(s: &str) -> Option<usize> {
    let n = s.bytes().take_while(|&b| b == b'`').count();
    (n > 0).then_some(n)
}

fn parse_heading(s: &str) -> Option<(u8, &str)> {
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &s[hashes..];
    if !rest.starts_with(' ') {
        return None;
    }
    Some((hashes as u8, rest.trim()))
}

fn is_ul_line(s: &str) -> bool {
    s.starts_with("- ") || s.starts_with("* ")
}

fn strip_ol_prefix(s: &str) -> Option<&str> {
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    s[digits..].strip_prefix(". ").map(str::trim)
}

fn is_table_sep(s: &str) -> bool {
    s.starts_with('|')
        && s.contains('-')
        && s.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_table_row(s: &str) -> Vec<String> {
    let trimmed = s.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed.split('|').map(|c| c.trim().to_string()).collect()
}

fn parse_table_aligns(s: &str) -> Vec<&'static str> {
    split_table_row(s)
        .into_iter()
        .map(|cell| {
            let l = cell.starts_with(':');
            let r = cell.ends_with(':');
            match (l, r) {
                (true, true) => "center",
                (false, true) => "right",
                _ => "left",
            }
        })
        .collect()
}

fn strip_inline_md(s: &str) -> String {
    s.replace("**", "").replace('`', "")
}

fn has_xr_syntax_constructs(code: &str) -> bool {
    let parsed = parse(code, RParserOptions::default());
    let root = parsed.syntax();
    if root.descendants().any(|n| {
        matches!(
            n.kind(),
            RSyntaxKind::XR_TYPE_ANNOTATION
                | RSyntaxKind::XR_LOCAL_TYPE_BIND
                | RSyntaxKind::XR_TYPE_DECL
                | RSyntaxKind::XR_TURBOFISH_TYPE_ARGS
                | RSyntaxKind::XR_TYPE_EXPR
                | RSyntaxKind::XR_ROW_SCHEMA
        )
    }) {
        return true;
    }
    code.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with('#')
            && (t.contains("@native") || t.contains("@requires") || t.contains("@ensures"))
    })
}
