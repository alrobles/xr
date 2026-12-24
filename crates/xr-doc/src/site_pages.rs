//! Layer 4 helpers: `pkgdown` reference topic pages, workspace link rewriting, and `llms.txt`.

use std::collections::BTreeSet;
use std::path::Path;

use crate::highlight::escape_html;
use crate::i18n::Locale;
use crate::markdown::{MarkdownRenderOpts, RenderedPage, render_markdown};
use crate::roxygen::DocTopic;

pub fn render_topic_page(t: &DocTopic, locale: Locale) -> RenderedPage {
    let ui = locale.strings();
    let mut md = format!("# `{}`\n\n{}\n\n", t.name, t.description);
    if !t.details.is_empty() {
        md.push_str(&format!("{}\n\n", t.details));
    }
    md.push_str(&format!("## {}\n\n```xr\n", ui.topic_sig_heading));
    md.push_str(&t.xr_source_snippet);
    md.push_str("\n```\n\n");

    if !t.params.is_empty() {
        md.push_str(&format!(
            "## {}\n\n{}",
            ui.topic_args_heading, ui.topic_args_table_hdr
        ));
        for p in &t.params {
            let ty = p.xr_type.as_deref().unwrap_or("Any");
            let def = p.default_value.as_deref().unwrap_or("—");
            let desc = if p.description.is_empty() {
                "—"
            } else {
                &p.description
            };
            md.push_str(&format!(
                "| `{}` | `{}` | `{}` | {} |\n",
                p.name, ty, def, desc
            ));
        }
        md.push('\n');
    }

    if !t.requires.is_empty() || !t.ensures.is_empty() {
        md.push_str(&format!("## {}\n\n", ui.topic_contracts_heading));
        for req in &t.requires {
            md.push_str(&format!("- **{}:** `{req}`\n", ui.topic_precondition));
        }
        for ens in &t.ensures {
            md.push_str(&format!("- **{}:** `{ens}`\n", ui.topic_postcondition));
        }
        md.push('\n');
    }

    if t.return_type.is_some() || !t.return_desc.is_empty() {
        let rt = t.return_type.as_deref().unwrap_or("Any");
        let rd = if t.return_desc.is_empty() {
            ui.topic_returned_default
        } else {
            &t.return_desc
        };
        md.push_str(&format!(
            "## {}\n\n- **{}:** `{rt}`\n- {rd}\n\n",
            ui.topic_value_heading, ui.topic_type_label
        ));
    }

    if let Some(ref ex) = t.examples_xr {
        md.push_str(&format!("## {}\n\n```xr\n", ui.topic_examples_heading));
        md.push_str(ex);
        md.push_str("\n```\n");
    }

    let mut page = render_markdown(&md, &MarkdownRenderOpts::with_locale(locale));
    let mut badges = String::from("<div class=\"xr-badges\">");
    if t.exported {
        badges.push_str("<span class=\"xr-badge\">@export</span>");
    }
    if let Some(ref b) = t.native_badge {
        badges.push_str(&format!(
            "<span class=\"xr-badge badge-native\">@native · {}</span>",
            escape_html(&b.guard_tier)
        ));
        badges.push_str(&format!(
            "<span class=\"xr-badge badge-kahan\">{}</span>",
            escape_html(&b.fp_mode)
        ));
    }
    if !t.requires.is_empty() {
        badges.push_str(&format!(
            "<span class=\"xr-badge badge-contract\">{} {}</span>",
            t.requires.len(),
            ui.topic_contracts_badge
        ));
    }
    badges.push_str("</div>\n");
    if let Some(pos) = page.html.find("</h1>\n") {
        page.html.insert_str(pos + 6, &badges);
    } else {
        page.html.insert_str(0, &badges);
    }
    page
}

pub fn rewrite_workspace_href(
    root: &Path,
    src_dir: &Path,
    page_depth: usize,
    article_stems: &BTreeSet<String>,
    raw: &str,
) -> String {
    if raw.starts_with("http://")
        || raw.starts_with("https://")
        || raw.starts_with("mailto:")
        || raw.starts_with('#')
    {
        return raw.to_string();
    }

    let (path_part, frag) = match raw.find('#') {
        Some(idx) => (&raw[..idx], &raw[idx..]),
        None => (raw, ""),
    };
    if path_part.is_empty() || path_part.ends_with(".html") {
        return raw.to_string();
    }

    let root_rel = "../".repeat(page_depth);
    let rel_path = Path::new(path_part);
    let file_name = rel_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if file_name == "MANUAL.md" {
        return format!("{root_rel}manual/index.html{frag}");
    }
    if path_part.ends_with(".md")
        && file_name != "SKILL.md"
        && !path_part.contains(".agents/")
        && let Some(stem) = rel_path.file_stem().and_then(|s| s.to_str())
        && article_stems.contains(stem)
    {
        return format!("{root_rel}articles/{stem}.html{frag}");
    }

    if let Ok(root_canon) = root.canonicalize() {
        let candidate = src_dir
            .join(path_part)
            .canonicalize()
            .or_else(|_| root.join(path_part.trim_start_matches("./")).canonicalize());
        if let Ok(cand_canon) = candidate
            && let Ok(rel) = cand_canon.strip_prefix(&root_canon)
        {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            return format!("https://github.com/alrobles/xr/blob/main/{rel_str}{frag}");
        }
    }

    raw.to_string()
}

pub fn build_llms_txt(
    site_title: &str,
    summary: &str,
    entries: &[(String, String, String)],
) -> (String, String) {
    let mut short = format!("# {site_title}\n\n> {summary}\n\n## Pages\n\n");
    let mut full = format!("# {site_title}\n\n> {summary}\n\n");
    for (title, href, text) in entries {
        short.push_str(&format!("- [{title}]({href})\n"));
        full.push_str(&format!("---\n## {title} (`{href}`)\n\n{text}\n\n"));
    }
    (short, full)
}

pub(crate) fn split_manual_chapters(src: &str) -> Vec<(String, String)> {
    let mut chapters = Vec::new();
    let mut cur_title: Option<String> = None;
    let mut cur_body = String::new();
    for line in src.split_inclusive('\n') {
        let rest_opt = line
            .strip_prefix("## Chapter ")
            .map(|r| ("Chapter", r))
            .or_else(|| line.strip_prefix("## Capítulo ").map(|r| ("Capítulo", r)));
        if let Some((prefix, rest)) = rest_opt {
            if let Some(t) = cur_title.take() {
                chapters.push((t, std::mem::take(&mut cur_body)));
            }
            let title = format!("{prefix} {}", rest.trim());
            cur_title = Some(title.clone());
            cur_body.push_str(&format!("# {title}\n\n"));
        } else if cur_title.is_some() {
            cur_body.push_str(line);
        }
    }
    if let Some(t) = cur_title {
        chapters.push((t, cur_body));
    }
    chapters
}

pub(crate) fn first_h1(md: &str) -> Option<String> {
    md.lines()
        .find_map(|l| l.trim().strip_prefix("# ").map(|s| s.trim().to_string()))
}
