//! Layer 4 theme, CSS, JS (dual `xr` <-> `Pure R` tabs, copy, dark mode, search modal), and HTML shell.

use crate::highlight::escape_html;
use crate::i18n::Locale;
use crate::markdown::TocItem;
use crate::site_config::SiteConfig;

#[derive(Debug, Clone)]
pub struct NavLink {
    pub label: String,
    pub href: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct PageShell<'a> {
    pub locale: Locale,
    pub site_title: &'a str,
    pub page_title: &'a str,
    pub page_rel_href: &'a str,
    pub locale_root_rel: &'a str,
    pub site_root_rel: &'a str,
    pub nav: &'a [NavLink],
    pub body_html: &'a str,
    pub toc: &'a [TocItem],
    pub sidebar_extra_html: &'a str,
    pub has_math: bool,
    pub config: Option<&'a SiteConfig>,
}

pub fn wrap_html_page(p: &PageShell<'_>) -> String {
    let lr = p.locale_root_rel;
    let sr = p.site_root_rel;
    let ui = p.locale.strings();
    let lang_code = p.locale.code();
    let nav_items: String = p
        .nav
        .iter()
        .map(|n| {
            let cls = if n.active { " class=\"active\"" } else { "" };
            format!(
                "<a href=\"{lr}{}\"{cls}>{}</a>",
                escape_html(&n.href),
                escape_html(&n.label)
            )
        })
        .collect::<Vec<_>>()
        .join("\n        ");

    let locale_links: String = Locale::ALL
        .iter()
        .map(|loc| {
            let cls = if *loc == p.locale {
                "xr-loc-btn active"
            } else {
                "xr-loc-btn"
            };
            format!(
                "<a href=\"{sr}{}{}\" class=\"{cls}\" data-set-locale=\"{}\">{}</a>",
                loc.dir_prefix(),
                escape_html(p.page_rel_href),
                loc.code(),
                loc.label()
            )
        })
        .collect::<Vec<_>>()
        .join("\n          ");

    let toc_html = if p.toc.is_empty() {
        String::new()
    } else {
        let items: String = p
            .toc
            .iter()
            .map(|t| {
                let cls = if t.level == 3 { "toc-sub" } else { "toc-top" };
                format!(
                    "<a class=\"{cls}\" href=\"#{}\">{}</a>",
                    escape_html(&t.id),
                    escape_html(&t.text)
                )
            })
            .collect::<Vec<_>>()
            .join("\n        ");
        format!(
            "<div class=\"xr-toc-box\">\n      <div class=\"xr-side-title\">{}</div>\n      <nav class=\"xr-toc\">{items}</nav>\n    </div>",
            escape_html(ui.toc_title)
        )
    };

    let math_head = if p.has_math {
        r#"  <link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.css">
  <script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.js"></script>
  <script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/contrib/auto-render.min.js" onload="renderMathInElement(document.body,{delimiters:[{left:'$$',right:'$$',display:true},{left:'$',right:'$',display:false}]});"></script>"#
    } else {
        ""
    };

    let custom_accent_css = p
        .config
        .and_then(|c| {
            let mut rules = Vec::new();
            if let Some(ref a) = c.accent {
                rules.push(format!(":root {{ --accent: {}; }}", escape_html(a)));
            }
            if let Some(ref ad) = c.accent_dark {
                rules.push(format!("html.dark {{ --accent: {}; }}", escape_html(ad)));
            }
            (!rules.is_empty()).then(|| format!("  <style>{}</style>", rules.join(" ")))
        })
        .unwrap_or_default();
    let head_extra = p.config.and_then(|c| c.head_extra.as_deref()).unwrap_or("");
    let github_nav_btn = p
        .config
        .and_then(|c| c.github_url.as_deref())
        .map(|u| {
            format!(
                "<a class=\"xr-btn-ghost\" href=\"{}\" target=\"_blank\" rel=\"noopener\">GitHub</a>",
                escape_html(u)
            )
        })
        .unwrap_or_default();
    let default_mode_attr = p
        .config
        .and_then(|c| c.default_code_mode.as_deref())
        .map(|m| format!(" data-default-mode=\"{}\"", escape_html(m)))
        .unwrap_or_default();
    let footer_author_part = if let Some(custom_footer) = p.config.and_then(|c| c.footer.as_deref())
    {
        escape_html(custom_footer)
    } else if let Some(author) = p.config.and_then(|c| c.author.as_deref()) {
        format!(
            "{authored_by} <strong>{}</strong> · {built_with} <code>xr site</code> (<code>0% libR</code>, MIT)",
            escape_html(author),
            authored_by = escape_html(ui.footer_authored_by),
            built_with = escape_html(ui.footer_built_with),
        )
    } else {
        format!(
            "{built_with} <code>xr site</code> (<code>0% libR</code>, MIT)",
            built_with = escape_html(ui.footer_built_with),
        )
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="{lang_code}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{page_title} — {site_title}</title>
  <link rel="stylesheet" href="{sr}assets/xrsite.css">
{custom_accent_css}
{math_head}
{head_extra}
</head>
<body data-locale="{lang_code}" data-locale-root="{lr}" data-site-root="{sr}" data-copy="{copy_btn}" data-copied="{copied_btn}" data-mode-xr="{mode_xr}" data-mode-r="{mode_pure_r}"{default_mode_attr}>
  <header class="xr-navbar">
    <div class="xr-nav-inner">
      <a class="xr-brand" href="{lr}index.html">{site_title}</a>
      <nav class="xr-nav-links">
        {nav_items}
      </nav>
      <div class="xr-nav-actions">
        <div class="xr-locale-switch" role="group" aria-label="Language">
          {locale_links}
        </div>
        {github_nav_btn}
        <button type="button" id="xr-global-lang" class="xr-btn-ghost" title="{mode_title}">{mode_xr}</button>
        <button type="button" id="xr-search-open" class="xr-btn-ghost" title="{search_btn} (/)">{search_btn} <kbd>/</kbd></button>
        <button type="button" id="xr-theme-toggle" class="xr-btn-ghost" aria-label="{theme_aria}">◐</button>
      </div>
    </div>
  </header>
  <div class="xr-layout">
    <main class="xr-main">
      {body_html}
    </main>
    <aside class="xr-sidebar">
      {sidebar_extra}
      {toc_html}
    </aside>
  </div>
  <footer class="xr-footer">
    <div>{footer_author_part} · <a href="{sr}llms.txt">llms.txt</a></div>
  </footer>
  <div id="xr-search-modal" class="xr-modal hidden" aria-hidden="true">
    <div class="xr-modal-card">
      <input id="xr-search-input" type="search" placeholder="{search_placeholder}" autocomplete="off">
      <div id="xr-search-results"></div>
    </div>
  </div>
  <script defer src="{sr}assets/xrsite.js"></script>
  <script defer src="{sr}assets/xrsite-playground.js"></script>
</body>
</html>
"#,
        page_title = escape_html(p.page_title),
        site_title = escape_html(p.site_title),
        body_html = p.body_html,
        sidebar_extra = p.sidebar_extra_html,
        copy_btn = escape_html(ui.copy_btn),
        copied_btn = escape_html(ui.copied_btn),
        mode_xr = escape_html(ui.mode_xr),
        mode_pure_r = escape_html(ui.mode_pure_r),
        mode_title = escape_html(ui.mode_title),
        search_btn = escape_html(ui.search_btn),
        theme_aria = escape_html(ui.theme_aria),
        search_placeholder = escape_html(ui.search_placeholder),
    )
}

pub const SITE_CSS: &str = r#":root {
  --bg: #ffffff;
  --fg: #18202c;
  --muted: #5a6577;
  --surface: #f7f9fc;
  --border: #e1e7ef;
  --accent: #0f62fe;
  --accent-soft: #edf4ff;
  --code-bg: #f6f8fa;
  --kw: #cf222e;
  --ty: #0550ae;
  --str: #0a3069;
  --num: #116329;
  --dir: #8250df;
  --com: #6e7781;
}
html.dark {
  --bg: #0d1117;
  --fg: #e6edf3;
  --muted: #8b949e;
  --surface: #161b22;
  --border: #30363d;
  --accent: #58a6ff;
  --accent-soft: #13233a;
  --code-bg: #161b22;
  --kw: #ff7b72;
  --ty: #79c0ff;
  --str: #a5d6ff;
  --num: #7ee787;
  --dir: #d2a8ff;
  --com: #8b949e;
}
* { box-sizing: border-box; }
body { margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; background: var(--bg); color: var(--fg); line-height: 1.65; }
a { color: var(--accent); text-decoration: none; }
a:hover { text-decoration: underline; }
.xr-navbar { position: sticky; top: 0; z-index: 40; background: var(--bg); border-bottom: 1px solid var(--border); backdrop-filter: blur(8px); }
.xr-nav-inner { max-width: 1280px; margin: 0 auto; padding: 0.7rem 1.25rem; display: flex; align-items: center; gap: 1.25rem; flex-wrap: wrap; }
.xr-brand { font-weight: 700; font-size: 1.1rem; color: var(--fg); letter-spacing: -0.02em; }
.xr-nav-links { display: flex; gap: 0.9rem; flex-wrap: wrap; flex: 1; }
.xr-nav-links a { color: var(--muted); font-weight: 500; font-size: 0.95rem; padding: 0.2rem 0.4rem; border-radius: 6px; }
.xr-nav-links a.active, .xr-nav-links a:hover { color: var(--fg); background: var(--surface); text-decoration: none; }
.xr-nav-actions { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
.xr-locale-switch { display: inline-flex; border: 1px solid var(--border); border-radius: 6px; overflow: hidden; background: var(--surface); }
.xr-loc-btn { padding: 0.28rem 0.5rem; font-size: 0.78rem; font-weight: 700; color: var(--muted); text-decoration: none; border-right: 1px solid var(--border); }
.xr-loc-btn:last-child { border-right: none; }
.xr-loc-btn:hover { color: var(--fg); text-decoration: none; background: var(--bg); }
.xr-loc-btn.active { background: var(--accent); color: #ffffff; }
.xr-btn-ghost { background: var(--surface); color: var(--fg); border: 1px solid var(--border); border-radius: 6px; padding: 0.3rem 0.65rem; font-size: 0.85rem; cursor: pointer; }
.xr-layout { max-width: 1280px; margin: 0 auto; padding: 2rem 1.25rem; display: grid; grid-template-columns: minmax(0, 1fr) 270px; gap: 2.25rem; }
@media (max-width: 960px) { .xr-layout { grid-template-columns: 1fr; } .xr-sidebar { order: -1; } }
.xr-main h1 { font-size: 2rem; margin-top: 0; line-height: 1.2; }
.xr-main h2 { margin-top: 2.1rem; padding-bottom: 0.35rem; border-bottom: 1px solid var(--border); }
.xr-main h3 { margin-top: 1.4rem; }
.anchor { opacity: 0.25; font-size: 0.85em; margin-left: 0.25rem; }
.xr-main h2:hover .anchor, .xr-main h3:hover .anchor { opacity: 0.9; }
.xr-sidebar { position: sticky; top: 4.5rem; align-self: start; display: flex; flex-direction: column; gap: 1rem; }
.xr-side-box, .xr-toc-box { background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: 0.95rem 1rem; font-size: 0.88rem; }
.xr-side-title { font-weight: 700; text-transform: uppercase; font-size: 0.74rem; letter-spacing: 0.05em; color: var(--muted); margin-bottom: 0.5rem; }
.xr-toc { display: flex; flex-direction: column; gap: 0.3rem; }
.xr-toc a { color: var(--muted); font-size: 0.86rem; }
.xr-toc a.toc-sub { padding-left: 0.85rem; font-size: 0.82rem; }
.xr-badges { display: flex; flex-wrap: wrap; gap: 0.4rem; margin: 0.5rem 0 1rem; }
.xr-badge { display: inline-block; padding: 0.16rem 0.55rem; border-radius: 999px; font-size: 0.78rem; font-weight: 600; border: 1px solid var(--border); background: var(--surface); }
.badge-native { background: #e6f4ea; color: #137333; border-color: #b7dfc2; }
.badge-kahan { background: var(--accent-soft); color: var(--accent); border-color: #bdd4ff; }
.badge-contract { background: #fef7e0; color: #b06000; border-color: #f6dd9c; }
html.dark .badge-native { background: #132c1d; color: #7ee787; border-color: #265436; }
html.dark .badge-contract { background: #2c220a; color: #f2cc60; border-color: #544114; }
.xr-kpi-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr)); gap: 0.9rem; margin: 1.2rem 0 1.8rem; }
.xr-kpi { background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: 0.95rem 1.05rem; }
.xr-kpi-val { font-size: 1.55rem; font-weight: 800; color: var(--accent); }
.xr-kpi-lbl { font-size: 0.84rem; color: var(--muted); }
.xr-code-card { border: 1px solid var(--border); border-radius: 10px; overflow: hidden; margin: 1rem 0; background: var(--code-bg); }
.xr-code-header { display: flex; justify-content: space-between; align-items: center; padding: 0.4rem 0.75rem; background: var(--surface); border-bottom: 1px solid var(--border); }
.xr-tabs { display: flex; gap: 0.35rem; }
.xr-tab { background: transparent; border: 1px solid transparent; color: var(--muted); padding: 0.22rem 0.6rem; border-radius: 6px; font-size: 0.8rem; font-weight: 600; cursor: pointer; }
.xr-tab.active { background: var(--bg); color: var(--fg); border-color: var(--border); }
.xr-lang-pill { font-size: 0.76rem; font-weight: 600; color: var(--muted); text-transform: uppercase; }
.xr-copy-btn { background: transparent; border: 1px solid var(--border); color: var(--muted); border-radius: 5px; padding: 0.16rem 0.5rem; font-size: 0.76rem; cursor: pointer; }
.xr-pane { display: none; margin: 0; padding: 0.85rem 1rem; overflow-x: auto; font-size: 0.88rem; font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
.xr-pane.active { display: block; }
.xr-console-out, .xr-console-err { margin: -0.5rem 0 1rem; padding: 0.7rem 1rem; border-radius: 8px; border: 1px solid var(--border); background: var(--surface); font-family: ui-monospace, monospace; font-size: 0.84rem; overflow-x: auto; }
.xr-console-err { border-color: #f5b5b5; color: #b42318; }
.xr-plot-figure { margin: 1rem 0 1.4rem; padding: 0.75rem; border: 1px solid var(--border); border-radius: 10px; background: #ffffff; text-align: center; }
.xr-plot-figure svg { max-width: 100%; height: auto; }
code { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.88em; background: var(--code-bg); padding: 0.12em 0.35em; border-radius: 4px; }
pre code { background: transparent; padding: 0; font-size: inherit; }
.tok-kw { color: var(--kw); font-weight: 600; }
.tok-ty { color: var(--ty); font-weight: 600; }
.tok-str { color: var(--str); }
.tok-num { color: var(--num); }
.tok-dir { color: var(--dir); font-weight: 600; }
.tok-doc { color: var(--ty); }
.tok-com { color: var(--com); font-style: italic; }
.tok-op { color: var(--kw); font-weight: 600; }
.xr-table-wrap { overflow-x: auto; margin: 1rem 0; }
table { width: 100%; border-collapse: collapse; font-size: 0.9rem; }
th, td { border: 1px solid var(--border); padding: 0.5rem 0.7rem; }
th { background: var(--surface); }
.xr-alert { border-left: 4px solid var(--accent); background: var(--surface); padding: 0.75rem 1rem; border-radius: 6px; margin: 1rem 0; }
.xr-alert-title { font-weight: 700; margin-bottom: 0.25rem; }
.alert-warning { border-left-color: #d97706; }
.alert-caution { border-left-color: #dc2626; }
.alert-tip { border-left-color: #16a34a; }
.xr-pager { display: flex; justify-content: space-between; margin-top: 2.5rem; padding-top: 1rem; border-top: 1px solid var(--border); }
.xr-footer { border-top: 1px solid var(--border); padding: 1.5rem 1.25rem; text-align: center; color: var(--muted); font-size: 0.86rem; }
.xr-modal { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.5); display: flex; align-items: flex-start; justify-content: center; padding-top: 10vh; z-index: 80; }
.xr-modal.hidden { display: none; }
.xr-modal-card { width: min(640px, 92vw); background: var(--bg); border: 1px solid var(--border); border-radius: 12px; padding: 1rem; box-shadow: 0 20px 50px rgba(0, 0, 0, 0.25); }
#xr-search-input { width: 100%; padding: 0.65rem 0.8rem; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); color: var(--fg); font-size: 0.96rem; }
#xr-search-results { max-height: 55vh; overflow-y: auto; margin-top: 0.75rem; display: flex; flex-direction: column; gap: 0.45rem; }
.xr-search-hit { display: block; padding: 0.55rem 0.7rem; border-radius: 8px; border: 1px solid var(--border); }
.xr-search-hit:hover { background: var(--surface); text-decoration: none; }
.xr-code-actions { display: flex; gap: 0.35rem; align-items: center; }
.xr-copy-btn.active { background: var(--accent); color: #ffffff; border-color: var(--accent); }
.xr-live-editor { width: 100%; border: 0; border-top: 1px solid var(--border); padding: 0.85rem 1rem; background: var(--bg); color: var(--fg); font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.88rem; resize: vertical; outline: none; }
.xr-live-diag { padding: 0.45rem 0.75rem; border-top: 1px solid var(--border); background: var(--surface); font-size: 0.82rem; }
.xr-diag-line { font-family: ui-monospace, monospace; margin: 0.15rem 0; }
.xr-sev-error { color: #b42318; }
.xr-sev-warning { color: #b45309; }
html.dark .xr-sev-error { color: #fda29b; }
html.dark .xr-sev-warning { color: #fbbf24; }
.xr-pg-shell { display: flex; flex-direction: column; gap: 1rem; margin: 1rem 0 2rem; }
.xr-pg-toolbar { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; padding: 0.6rem 0.8rem; border: 1px solid var(--border); border-radius: 10px; background: var(--surface); }
.xr-pg-lbl { font-size: 0.85rem; font-weight: 600; color: var(--muted); }
.xr-pg-select { background: var(--bg); color: var(--fg); border: 1px solid var(--border); border-radius: 6px; padding: 0.3rem 0.55rem; font-size: 0.85rem; }
.xr-pg-grid { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 1rem; }
@media (max-width: 900px) { .xr-pg-grid { grid-template-columns: 1fr; } }
.xr-pg-col { border: 1px solid var(--border); border-radius: 10px; overflow: hidden; background: var(--code-bg); display: flex; flex-direction: column; }
#xr-pg-editor { width: 100%; flex: 1; min-height: 360px; border: 0; padding: 0.85rem 1rem; background: var(--code-bg); color: var(--fg); font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 0.88rem; line-height: 1.5; resize: vertical; outline: none; }
.xr-pg-tab { background: transparent; border: 1px solid transparent; color: var(--muted); padding: 0.22rem 0.6rem; border-radius: 6px; font-size: 0.8rem; font-weight: 600; cursor: pointer; }
.xr-pg-tab.active { background: var(--bg); color: var(--fg); border-color: var(--border); }
.xr-pg-out { margin: 0; padding: 0.85rem 1rem; min-height: 360px; overflow-x: auto; font-size: 0.86rem; font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
.xr-pg-diags { display: flex; flex-direction: column; gap: 0.6rem; }
.xr-diag-card { border: 1px solid var(--border); border-left: 4px solid var(--accent); border-radius: 8px; padding: 0.65rem 0.85rem; background: var(--surface); }
.xr-diag-card.xr-sev-error { border-left-color: #dc2626; }
.xr-diag-card.xr-sev-warning { border-left-color: #d97706; }
.xr-diag-human, .xr-explain pre { margin: 0.45rem 0 0; padding: 0.55rem 0.7rem; background: var(--code-bg); border-radius: 6px; font-size: 0.8rem; overflow-x: auto; color: var(--fg); }
.xr-explain { margin-top: 0.4rem; font-size: 0.82rem; cursor: pointer; }
.xr-nav-links a[href$="playground/index.html"] { border: 1px solid var(--accent); color: var(--accent); background: var(--accent-soft); }
.xr-hero-pg { border: 1px solid var(--accent); border-radius: 14px; padding: 1.15rem 1.25rem 0.6rem; margin-bottom: 1.4rem; background: linear-gradient(180deg, var(--accent-soft) 0%, var(--bg) 28%); box-shadow: 0 8px 28px rgba(15, 98, 254, 0.08); }
.xr-hero-pg-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 1rem; flex-wrap: wrap; margin-bottom: 0.8rem; }
.xr-hero-badges { display: flex; gap: 0.45rem; flex-wrap: wrap; margin-bottom: 0.4rem; }
.xr-hero-pg-title { margin: 0.15rem 0 0.25rem !important; padding: 0 !important; border: 0 !important; font-size: 1.45rem; }
.xr-hero-pg-sub { margin: 0; color: var(--muted); font-size: 0.94rem; max-width: 78ch; }
.xr-btn-cta { display: inline-block; background: var(--accent); color: #ffffff !important; font-weight: 700; font-size: 0.86rem; padding: 0.45rem 0.85rem; border-radius: 8px; white-space: nowrap; }
.xr-btn-cta:hover { opacity: 0.92; text-decoration: none; }
.xr-pg-pills { display: flex; gap: 0.4rem; flex-wrap: wrap; }
.xr-pg-pill { background: var(--bg); color: var(--muted); border: 1px solid var(--border); border-radius: 999px; padding: 0.22rem 0.65rem; font-size: 0.78rem; font-weight: 600; cursor: pointer; }
.xr-pg-pill.active, .xr-pg-pill:hover { background: var(--accent); color: #ffffff; border-color: var(--accent); }
.xr-pg-compact #xr-pg-editor, .xr-pg-compact .xr-pg-out { min-height: 240px; }
"#;

pub const SITE_JS: &str = r#"(function () {
  const ds = document.body.dataset;
  const localeRoot = ds.localeRoot || '';
  const copyLbl = ds.copy || 'Copy';
  const copiedLbl = ds.copied || 'Copied';
  const modeXrLbl = ds.modeXr || 'Mode: .xr';
  const modeRLbl = ds.modeR || 'Mode: Pure R';
  const themeBtn = document.getElementById('xr-theme-toggle');
  if (localStorage.getItem('xr_theme') === 'dark') document.documentElement.classList.add('dark');
  if (themeBtn) {
    themeBtn.addEventListener('click', () => {
      document.documentElement.classList.toggle('dark');
      localStorage.setItem('xr_theme', document.documentElement.classList.contains('dark') ? 'dark' : 'light');
    });
  }
  document.querySelectorAll('.xr-loc-btn').forEach(btn => {
    btn.addEventListener('click', () => {
      localStorage.setItem('xr_locale', btn.dataset.setLocale || 'en');
      if (window.location.hash && !btn.getAttribute('href').includes('#')) {
        btn.setAttribute('href', btn.getAttribute('href') + window.location.hash);
      }
    });
  });
  function setCardMode(card, mode) {
    card.querySelectorAll('.xr-tab').forEach(b => b.classList.toggle('active', b.getAttribute('data-tab') === mode));
    card.querySelectorAll('.xr-pane').forEach(p => p.classList.toggle('active', p.getAttribute('data-pane') === mode));
  }
  document.querySelectorAll('.xr-dual-card').forEach(card => {
    card.querySelectorAll('.xr-tab').forEach(btn => {
      btn.addEventListener('click', () => setCardMode(card, btn.getAttribute('data-tab')));
    });
  });
  let globalMode = 'xr';
  const gBtn = document.getElementById('xr-global-lang');
  if (gBtn) {
    gBtn.addEventListener('click', () => {
      globalMode = globalMode === 'xr' ? 'r' : 'xr';
      gBtn.textContent = globalMode === 'xr' ? modeXrLbl : modeRLbl;
      document.querySelectorAll('.xr-dual-card').forEach(card => setCardMode(card, globalMode));
    });
  }
  document.querySelectorAll('[data-copy-code], .xr-copy-btn:not([data-live-toggle]):not([data-open-pg])').forEach(btn => {
    btn.addEventListener('click', () => {
      const card = btn.closest('.xr-code-card');
      const active = card.querySelector('.xr-pane.active');
      if (active && navigator.clipboard) {
        navigator.clipboard.writeText(active.innerText);
        btn.textContent = copiedLbl;
        setTimeout(() => { btn.textContent = copyLbl; }, 1200);
      }
    });
  });
  const modal = document.getElementById('xr-search-modal');
  const openBtn = document.getElementById('xr-search-open');
  const input = document.getElementById('xr-search-input');
  const resBox = document.getElementById('xr-search-results');
  let indexData = null;
  async function openSearch() {
    modal.classList.remove('hidden');
    input.focus();
    if (!indexData) {
      try {
        const resp = await fetch(localeRoot + 'assets/search.json');
        indexData = await resp.json();
      } catch (_) { indexData = []; }
    }
  }
  if (openBtn) openBtn.addEventListener('click', openSearch);
  if (modal) {
    modal.addEventListener('click', e => { if (e.target === modal) modal.classList.add('hidden'); });
  }
  document.addEventListener('keydown', e => {
    if (e.key === '/' && document.activeElement.tagName !== 'INPUT') { e.preventDefault(); openSearch(); }
    if (e.key === 'Escape' && modal) modal.classList.add('hidden');
  });
  if (input) {
    input.addEventListener('input', () => {
      const q = input.value.trim().toLowerCase();
      resBox.innerHTML = '';
      if (!q || !indexData) return;
      indexData.filter(d => (d.title + ' ' + d.text).toLowerCase().includes(q)).slice(0, 12).forEach(d => {
        const a = document.createElement('a');
        a.className = 'xr-search-hit';
        a.href = localeRoot + d.href;
        a.innerHTML = '<strong>' + d.title + '</strong><div style="font-size:0.82rem;color:var(--muted)">' + d.section + '</div>';
        resBox.appendChild(a);
      });
    });
  }
})();
"#;
