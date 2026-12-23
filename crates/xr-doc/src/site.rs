//! Layer 4: Static `pkgdown`-style website generator (`xr site build`) with `EN`/`ES`/`PT` + `llms.txt`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xr_pkg::DescriptionFile;

use crate::i18n::{Locale, resolve_localized_path};
use crate::literate::{EvaluatedDoc, evaluate_literate_doc};
use crate::markdown::{MarkdownRenderOpts, RenderedPage, render_evaluated_doc, render_markdown};
use crate::roxygen::{DocTopic, extract_package_topics};
use crate::site_config::SiteConfig;
use crate::site_pages::{build_llms_txt, render_topic_page, rewrite_workspace_href};
use crate::site_ref_i18n::build_xr_reference_pages;
use crate::site_theme::{NavLink, PageShell, SITE_CSS, SITE_JS, wrap_html_page};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteBuildReport {
    pub mode: String,
    pub output_dir: String,
    pub pages_written: usize,
    pub topics_count: usize,
    pub articles_count: usize,
}

#[derive(Serialize)]
struct SearchEntry {
    title: String,
    section: String,
    href: String,
    text: String,
}

struct SiteAcc<'a> {
    locale: Locale,
    config: &'a SiteConfig,
    search: Vec<SearchEntry>,
    llms: Vec<(String, String, String)>,
    pages_written: usize,
}

impl<'a> SiteAcc<'a> {
    fn new(locale: Locale, config: &'a SiteConfig) -> Self {
        Self {
            locale,
            config,
            search: Vec::new(),
            llms: Vec::new(),
            pages_written: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_page(
        &mut self,
        out_dir: &Path,
        rel_href: &str,
        site_title: &str,
        page_title: &str,
        section: &str,
        nav: &[NavLink],
        rendered: &RenderedPage,
        sidebar_extra: &str,
    ) -> anyhow::Result<()> {
        let locale_depth = rel_href.matches('/').count();
        let locale_root_rel = "../".repeat(locale_depth);
        let site_depth = locale_depth + usize::from(self.locale != Locale::En);
        let site_root_rel = "../".repeat(site_depth);
        let html = wrap_html_page(&PageShell {
            locale: self.locale,
            site_title,
            page_title,
            page_rel_href: rel_href,
            locale_root_rel: &locale_root_rel,
            site_root_rel: &site_root_rel,
            nav,
            body_html: &rendered.html,
            toc: &rendered.toc,
            sidebar_extra_html: sidebar_extra,
            has_math: rendered.has_math,
            config: Some(self.config),
        });
        let dst = out_dir.join(format!("{}{}", self.locale.dir_prefix(), rel_href));
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(&dst, html)?;
        self.pages_written += 1;
        let snippet: String = rendered.search_text.chars().take(1600).collect();
        self.search.push(SearchEntry {
            title: page_title.to_string(),
            section: section.to_string(),
            href: rel_href.to_string(),
            text: snippet.clone(),
        });
        self.llms
            .push((page_title.to_string(), rel_href.to_string(), snippet));
        Ok(())
    }
}

fn nav_for(locale: Locale, is_workspace: bool, active_key: &str) -> Vec<NavLink> {
    let ui = locale.strings();
    let mut links = vec![NavLink {
        label: ui.nav_home.into(),
        href: "index.html".into(),
        active: active_key == "home",
    }];
    if is_workspace {
        links.push(NavLink {
            label: ui.nav_manual.into(),
            href: "manual/index.html".into(),
            active: active_key == "manual",
        });
    }
    links.extend([
        NavLink {
            label: ui.nav_reference.into(),
            href: "reference/index.html".into(),
            active: active_key == "reference",
        },
        NavLink {
            label: ui.nav_articles.into(),
            href: "articles/index.html".into(),
            active: active_key == "articles",
        },
        NavLink {
            label: ui.nav_news.into(),
            href: "news/index.html".into(),
            active: active_key == "news",
        },
    ]);
    links
}

fn collect_workspace_articles(
    root: &Path,
) -> anyhow::Result<(Vec<PathBuf>, Vec<PathBuf>, BTreeSet<String>)> {
    let mut vignettes = Vec::new();
    let vig_dir = root.join("vignettes");
    if vig_dir.is_dir() {
        for e in fs::read_dir(&vig_dir)?.filter_map(Result::ok) {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("xrmd") {
                vignettes.push(p);
            }
        }
        vignettes.sort();
    }

    let mut md_docs = Vec::new();
    for sub in ["docs", "docs/benchmarks"] {
        let ddir = root.join(sub);
        if !ddir.is_dir() {
            continue;
        }
        let mut dir_mds: Vec<PathBuf> = fs::read_dir(&ddir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|s| s.to_str()) == Some("md")
                    && p.file_name().and_then(|s| s.to_str()) != Some("MANUAL.md")
            })
            .collect();
        dir_mds.sort();
        md_docs.extend(dir_mds);
    }
    let notice = root.join("NOTICE.md");
    if notice.is_file() {
        md_docs.push(notice);
    }

    let mut stems = BTreeSet::new();
    for p in vignettes.iter().chain(md_docs.iter()) {
        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
            stems.insert(stem.to_string());
        }
    }
    Ok((vignettes, md_docs, stems))
}

fn eval_cached(
    cache: &mut BTreeMap<PathBuf, EvaluatedDoc>,
    path: &Path,
    eval_chunks: bool,
) -> anyhow::Result<EvaluatedDoc> {
    let key = path.to_path_buf();
    if let Some(doc) = cache.get(&key) {
        return Ok(doc.clone());
    }
    let raw = fs::read_to_string(path)?;
    let doc = evaluate_literate_doc(path, &raw, eval_chunks)?;
    cache.insert(key, doc.clone());
    Ok(doc)
}

pub fn build_site(
    project_dir: &Path,
    out_dir: &Path,
    eval_chunks: bool,
) -> anyhow::Result<SiteBuildReport> {
    fs::create_dir_all(out_dir.join("assets"))?;
    fs::write(out_dir.join("assets/xrsite.css"), SITE_CSS)?;
    fs::write(out_dir.join("assets/xrsite.js"), SITE_JS)?;
    fs::write(out_dir.join(".nojekyll"), "")?;

    let is_workspace = project_dir.join("crates/xr-cli").is_dir();
    if is_workspace {
        for script in ["install.sh", "install.ps1"] {
            let src = project_dir.join("scripts").join(script);
            if src.is_file() {
                let _ = fs::copy(&src, out_dir.join(script));
            }
        }
    }
    let desc_author = if !is_workspace {
        fs::read_to_string(project_dir.join("DESCRIPTION"))
            .ok()
            .and_then(|raw| {
                raw.lines()
                    .find(|l| l.starts_with("Author:"))
                    .map(|l| l.trim_start_matches("Author:").trim().to_string())
            })
    } else {
        None
    };
    let site_config = SiteConfig::load_from_dir(project_dir, desc_author.as_deref(), is_workspace);

    let mut eval_cache: BTreeMap<PathBuf, EvaluatedDoc> = BTreeMap::new();
    let pkg_topics = if is_workspace {
        None
    } else {
        Some(extract_package_topics(project_dir)?)
    };

    let mut total_pages = 0usize;
    let mut topics_count = 0usize;
    let mut articles_count = 0usize;
    let mut en_title = String::new();
    let mut en_summary = String::new();
    let mut en_llms: Vec<(String, String, String)> = Vec::new();

    for locale in Locale::ALL {
        let mut acc = SiteAcc::new(locale, &site_config);
        let (title, summary, t_cnt, a_cnt) = if is_workspace {
            build_workspace_site(project_dir, out_dir, eval_chunks, &mut eval_cache, &mut acc)?
        } else {
            build_package_site(
                project_dir,
                out_dir,
                eval_chunks,
                pkg_topics.as_deref().unwrap_or(&[]),
                &mut eval_cache,
                &mut acc,
            )?
        };
        let search_dst = out_dir.join(format!("{}assets/search.json", locale.dir_prefix()));
        if let Some(p) = search_dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::write(&search_dst, serde_json::to_string_pretty(&acc.search)?)?;
        total_pages += acc.pages_written;
        if locale == Locale::En {
            topics_count = t_cnt;
            articles_count = a_cnt;
            en_title = title;
            en_summary = summary;
            en_llms = acc.llms;
        }
    }

    let (llms_short, llms_full) = build_llms_txt(&en_title, &en_summary, &en_llms);
    fs::write(out_dir.join("llms.txt"), llms_short)?;
    fs::write(out_dir.join("llms-full.txt"), llms_full)?;

    Ok(SiteBuildReport {
        mode: if is_workspace { "workspace" } else { "package" }.to_string(),
        output_dir: out_dir.display().to_string(),
        pages_written: total_pages,
        topics_count,
        articles_count,
    })
}

fn build_workspace_site(
    root: &Path,
    out_dir: &Path,
    eval_chunks: bool,
    eval_cache: &mut BTreeMap<PathBuf, EvaluatedDoc>,
    acc: &mut SiteAcc,
) -> anyhow::Result<(String, String, usize, usize)> {
    let locale = acc.locale;
    let ui = locale.strings();
    let site_title = acc
        .config
        .title
        .clone()
        .unwrap_or_else(|| "xr (Extended R)".to_string());
    let summary = ui.site_summary;
    let (vignettes, md_docs, article_stems) = collect_workspace_articles(root)?;

    let home_rewriter = |raw: &str| rewrite_workspace_href(root, root, 0, &article_stems, raw);
    let opts_home = MarkdownRenderOpts {
        link_rewriter: Some(&home_rewriter),
        dual_tabs: true,
        locale,
    };

    let (readme_path, _) = resolve_localized_path(root, "README.md", locale);
    let readme = fs::read_to_string(&readme_path).unwrap_or_else(|_| format!("# {site_title}\n"));
    let mut home_page = render_markdown(&readme, &opts_home);
    let kpis = format!(
        r#"<div class="xr-kpi-grid">
  <div class="xr-kpi"><div class="xr-kpi-val">{}</div><div class="xr-kpi-lbl">{}</div></div>
  <div class="xr-kpi"><div class="xr-kpi-val">133x–146x</div><div class="xr-kpi-lbl">{}</div></div>
  <div class="xr-kpi"><div class="xr-kpi-val">2.82x–6.31x</div><div class="xr-kpi-lbl">{}</div></div>
  <div class="xr-kpi"><div class="xr-kpi-val">0% libR</div><div class="xr-kpi-lbl">{}</div></div>
</div>
"#,
        ui.kpi_turns_val, ui.kpi_turns_lbl, ui.kpi_simd_lbl, ui.kpi_mle_lbl, ui.kpi_cleanroom_lbl
    );
    home_page.html = format!("{kpis}{}", home_page.html);
    let home_side = format!(
        r#"<div class="xr-side-box">
  <div class="xr-side-title">Toolchain xr v{}</div>
  <div><strong>{}:</strong> Angel Luis Robles Fernandez</div>
  <div><strong>{}:</strong> MIT (<code>ADR-003</code>)</div>
  <div><strong>{}:</strong> CRAN, Pure R, <code>.Rd</code>, <code>xr site</code></div>
  <div><a href="manual/index.html">{}</a></div>
  <div><a href="articles/getting-started.html">{}</a></div>
</div>"#,
        env!("CARGO_PKG_VERSION"),
        ui.side_author,
        ui.side_license,
        ui.side_targets,
        ui.side_manual,
        ui.side_getting_started
    );
    acc.write_page(
        out_dir,
        "index.html",
        &site_title,
        ui.nav_home,
        ui.nav_home,
        &nav_for(locale, true, "home"),
        &home_page,
        &home_side,
    )?;

    let (manual_path, _) = resolve_localized_path(root, "docs/MANUAL.md", locale);
    let manual_src = fs::read_to_string(&manual_path).unwrap_or_default();
    let chapters = split_manual_chapters(&manual_src);
    let mut manual_idx_md = format!("# {}\n\n", ui.manual_title);
    for (idx, (ch_title, _)) in chapters.iter().enumerate() {
        let n = idx + 1;
        manual_idx_md.push_str(&format!("{n}. [{ch_title}](chapter-{n}.html)\n"));
    }
    manual_idx_md.push_str(&format!("\n- [{}](complete.html)\n", ui.manual_single_page));
    let manual_idx_page = render_markdown(&manual_idx_md, &MarkdownRenderOpts::with_locale(locale));
    acc.write_page(
        out_dir,
        "manual/index.html",
        &site_title,
        ui.nav_manual,
        ui.nav_manual,
        &nav_for(locale, true, "manual"),
        &manual_idx_page,
        "",
    )?;

    let docs_dir = root.join("docs");
    let manual_rewriter =
        |raw: &str| rewrite_workspace_href(root, &docs_dir, 1, &article_stems, raw);
    let opts_manual = MarkdownRenderOpts {
        link_rewriter: Some(&manual_rewriter),
        dual_tabs: true,
        locale,
    };
    let full_manual_page = render_markdown(&manual_src, &opts_manual);
    acc.write_page(
        out_dir,
        "manual/complete.html",
        &site_title,
        ui.manual_complete_title,
        ui.nav_manual,
        &nav_for(locale, true, "manual"),
        &full_manual_page,
        "",
    )?;
    for (idx, (ch_title, ch_md)) in chapters.iter().enumerate() {
        let n = idx + 1;
        let mut page = render_markdown(ch_md, &opts_manual);
        let prev = if n > 1 {
            format!(
                "<a href=\"chapter-{}.html\">← {} {}</a>",
                n - 1,
                ui.chapter_word,
                n - 1
            )
        } else {
            format!("<a href=\"index.html\">{}</a>", ui.manual_index_back)
        };
        let next = if n < chapters.len() {
            format!(
                "<a href=\"chapter-{}.html\">{} {} →</a>",
                n + 1,
                ui.chapter_word,
                n + 1
            )
        } else {
            String::new()
        };
        page.html.push_str(&format!(
            "<div class=\"xr-pager\"><div>{prev}</div><div>{next}</div></div>"
        ));
        acc.write_page(
            out_dir,
            &format!("manual/chapter-{n}.html"),
            &site_title,
            ch_title,
            ui.nav_manual,
            &nav_for(locale, true, "manual"),
            &page,
            "",
        )?;
    }

    let ref_pages = build_xr_reference_pages(locale);
    let mut ref_idx_md = format!("# {}\n\n", ui.ref_title);
    for (slug, title, body_md) in &ref_pages {
        ref_idx_md.push_str(&format!("- [{title}]({slug}.html)\n"));
        let p = render_markdown(body_md, &MarkdownRenderOpts::with_locale(locale));
        acc.write_page(
            out_dir,
            &format!("reference/{slug}.html"),
            &site_title,
            title,
            ui.nav_reference,
            &nav_for(locale, true, "reference"),
            &p,
            "",
        )?;
    }
    let ref_idx_p = render_markdown(&ref_idx_md, &MarkdownRenderOpts::with_locale(locale));
    acc.write_page(
        out_dir,
        "reference/index.html",
        &site_title,
        ui.nav_reference,
        ui.nav_reference,
        &nav_for(locale, true, "reference"),
        &ref_idx_p,
        "",
    )?;

    let mut articles_list: Vec<(String, String)> = Vec::new();
    for vf in vignettes {
        let stem = vf.file_stem().and_then(|s| s.to_str()).unwrap_or("article");
        let canon_rel = vf.strip_prefix(root).unwrap_or(&vf).to_string_lossy();
        let (loc_vf, _) = resolve_localized_path(root, &canon_rel, locale);
        let ev = eval_cached(eval_cache, &loc_vf, eval_chunks)?;
        let title = ev
            .frontmatter
            .title
            .clone()
            .unwrap_or_else(|| stem.to_string());
        let page = render_evaluated_doc(&ev, &MarkdownRenderOpts::with_locale(locale));
        acc.write_page(
            out_dir,
            &format!("articles/{stem}.html"),
            &site_title,
            &title,
            ui.nav_articles,
            &nav_for(locale, true, "articles"),
            &page,
            "",
        )?;
        articles_list.push((title, format!("{stem}.html")));
    }
    for mp in md_docs {
        let stem = mp.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
        let canon_rel = mp.strip_prefix(root).unwrap_or(&mp).to_string_lossy();
        let (loc_mp, _) = resolve_localized_path(root, &canon_rel, locale);
        let raw = fs::read_to_string(&loc_mp)?;
        let title = first_h1(&raw).unwrap_or_else(|| stem.to_string());
        let src_dir = mp.parent().unwrap_or(root);
        let art_rewriter =
            |raw_href: &str| rewrite_workspace_href(root, src_dir, 1, &article_stems, raw_href);
        let opts_art = MarkdownRenderOpts {
            link_rewriter: Some(&art_rewriter),
            dual_tabs: true,
            locale,
        };
        let page = render_markdown(&raw, &opts_art);
        acc.write_page(
            out_dir,
            &format!("articles/{stem}.html"),
            &site_title,
            &title,
            ui.nav_articles,
            &nav_for(locale, true, "articles"),
            &page,
            "",
        )?;
        articles_list.push((title, format!("{stem}.html")));
    }
    let mut art_idx_md = format!("# {}\n\n", ui.articles_title);
    for (title, href) in &articles_list {
        art_idx_md.push_str(&format!("- [{title}]({href})\n"));
    }
    let art_idx_p = render_markdown(&art_idx_md, &MarkdownRenderOpts::with_locale(locale));
    acc.write_page(
        out_dir,
        "articles/index.html",
        &site_title,
        ui.nav_articles,
        ui.nav_articles,
        &nav_for(locale, true, "articles"),
        &art_idx_p,
        "",
    )?;

    let mut news_md = format!("# {}\n\n", ui.news_title);
    for d in [
        "docs/benchmarks/RELEASE_DOSSIER_V0_6_0.md",
        "docs/benchmarks/RELEASE_DOSSIER_V0_5_0.md",
        "docs/benchmarks/RELEASE_DOSSIER_V0_4_1.md",
        "docs/benchmarks/RELEASE_DOSSIER_V0_4_0.md",
        "docs/benchmarks/RELEASE_DOSSIER_V0_3_0.md",
    ] {
        let (loc_d, _) = resolve_localized_path(root, d, locale);
        if let Ok(txt) = fs::read_to_string(loc_d) {
            news_md.push_str(&txt);
            news_md.push_str("\n\n---\n\n");
        }
    }
    let news_src_dir = root.join("docs/benchmarks");
    let news_rewriter =
        |raw_href: &str| rewrite_workspace_href(root, &news_src_dir, 1, &article_stems, raw_href);
    let opts_news = MarkdownRenderOpts {
        link_rewriter: Some(&news_rewriter),
        dual_tabs: true,
        locale,
    };
    let news_p = render_markdown(&news_md, &opts_news);
    acc.write_page(
        out_dir,
        "news/index.html",
        &site_title,
        ui.nav_news,
        ui.nav_news,
        &nav_for(locale, true, "news"),
        &news_p,
        "",
    )?;

    Ok((
        site_title,
        summary.to_string(),
        ref_pages.len(),
        articles_list.len(),
    ))
}

fn build_package_site(
    pkg_dir: &Path,
    out_dir: &Path,
    eval_chunks: bool,
    topics: &[DocTopic],
    eval_cache: &mut BTreeMap<PathBuf, EvaluatedDoc>,
    acc: &mut SiteAcc,
) -> anyhow::Result<(String, String, usize, usize)> {
    let locale = acc.locale;
    let ui = locale.strings();
    let desc = fs::read_to_string(pkg_dir.join("DESCRIPTION"))
        .ok()
        .and_then(|raw| DescriptionFile::parse(&raw).ok());
    let pkg_name = desc
        .as_ref()
        .and_then(|d| d.package.clone())
        .or_else(|| {
            pkg_dir
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "xrpkg".to_string());
    let version = desc
        .as_ref()
        .and_then(|d| d.version.as_deref())
        .unwrap_or("0.1.0");
    let native_count = topics.iter().filter(|t| t.native_badge.is_some()).count();

    let (readme_path, _) = resolve_localized_path(pkg_dir, "README.md", locale);
    let readme = fs::read_to_string(readme_path)
        .unwrap_or_else(|_| format!("# {pkg_name}\n\n{}\n", ui.pkg_default_readme_desc));
    let home_p = render_markdown(&readme, &MarkdownRenderOpts::with_locale(locale));
    let home_side = format!(
        "<div class=\"xr-side-box\"><div class=\"xr-side-title\">{} {pkg_name}</div><div><strong>{}:</strong> {version}</div><div><strong>{}:</strong> {}</div><div><strong>{}:</strong> {native_count}</div><div><a href=\"reference/index.html\">{}</a></div></div>",
        ui.pkg_box_prefix,
        ui.pkg_version,
        ui.pkg_topics,
        topics.len(),
        ui.pkg_native,
        ui.pkg_api_ref
    );
    acc.write_page(
        out_dir,
        "index.html",
        &pkg_name,
        ui.nav_home,
        ui.nav_home,
        &nav_for(locale, false, "home"),
        &home_p,
        &home_side,
    )?;

    let mut ref_idx_md = format!(
        "# {} `{pkg_name}`\n\n{}",
        ui.nav_reference, ui.pkg_ref_table_hdr
    );
    for t in topics {
        let mode = if let Some(ref b) = t.native_badge {
            format!("`@native` ({})", b.fp_mode)
        } else {
            "Pure R".to_string()
        };
        ref_idx_md.push_str(&format!(
            "| [`{}`]({}.html) | {} | {} |\n",
            t.name,
            t.name,
            t.title.replace('|', "\\|"),
            mode
        ));
        let tp = render_topic_page(t, locale);
        acc.write_page(
            out_dir,
            &format!("reference/{}.html", t.name),
            &pkg_name,
            &t.name,
            ui.nav_reference,
            &nav_for(locale, false, "reference"),
            &tp,
            "",
        )?;
    }
    let ref_idx_p = render_markdown(&ref_idx_md, &MarkdownRenderOpts::with_locale(locale));
    acc.write_page(
        out_dir,
        "reference/index.html",
        &pkg_name,
        ui.nav_reference,
        ui.nav_reference,
        &nav_for(locale, false, "reference"),
        &ref_idx_p,
        "",
    )?;

    let mut articles_count = 0usize;
    let mut art_idx_md = format!("# {}\n\n", ui.nav_articles);
    let vig_dir = pkg_dir.join("vignettes");
    if vig_dir.is_dir() {
        let mut vfiles: Vec<_> = fs::read_dir(&vig_dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                matches!(
                    p.extension().and_then(|s| s.to_str()),
                    Some("xrmd" | "Rmd" | "rmd" | "qmd" | "md")
                )
            })
            .collect();
        vfiles.sort();
        for vf in vfiles {
            let stem = vf
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("vignette");
            let canon_rel = vf.strip_prefix(pkg_dir).unwrap_or(&vf).to_string_lossy();
            let (loc_vf, _) = resolve_localized_path(pkg_dir, &canon_rel, locale);
            let ev = eval_cached(eval_cache, &loc_vf, eval_chunks)?;
            let title = ev
                .frontmatter
                .title
                .clone()
                .unwrap_or_else(|| stem.to_string());
            let page = render_evaluated_doc(&ev, &MarkdownRenderOpts::with_locale(locale));
            acc.write_page(
                out_dir,
                &format!("articles/{stem}.html"),
                &pkg_name,
                &title,
                ui.nav_articles,
                &nav_for(locale, false, "articles"),
                &page,
                "",
            )?;
            art_idx_md.push_str(&format!("- [{title}]({stem}.html)\n"));
            articles_count += 1;
        }
    }
    let art_idx_p = render_markdown(&art_idx_md, &MarkdownRenderOpts::with_locale(locale));
    acc.write_page(
        out_dir,
        "articles/index.html",
        &pkg_name,
        ui.nav_articles,
        ui.nav_articles,
        &nav_for(locale, false, "articles"),
        &art_idx_p,
        "",
    )?;

    let (news_path, _) = resolve_localized_path(pkg_dir, "NEWS.md", locale);
    let news_md = fs::read_to_string(news_path)
        .unwrap_or_else(|_| format!("# {} `{pkg_name}`\n\n`{version}`\n", ui.nav_news));
    let news_p = render_markdown(&news_md, &MarkdownRenderOpts::with_locale(locale));
    acc.write_page(
        out_dir,
        "news/index.html",
        &pkg_name,
        ui.nav_news,
        ui.nav_news,
        &nav_for(locale, false, "news"),
        &news_p,
        "",
    )?;

    Ok((
        pkg_name.clone(),
        format!("{pkg_name} v{version} ({} topics).", topics.len()),
        topics.len(),
        articles_count,
    ))
}

fn split_manual_chapters(src: &str) -> Vec<(String, String)> {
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

fn first_h1(md: &str) -> Option<String> {
    md.lines()
        .find_map(|l| l.trim().strip_prefix("# ").map(|s| s.trim().to_string()))
}
