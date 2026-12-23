//! CLI handlers for `xr doc` (`rd` / `render`), `xr site build`, and `xr lint`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::Subcommand;
use xr_diagnostic::{Severity, render_human};
use xr_doc::literate::{donate_literate_to_rmd, evaluate_literate_doc};
use xr_doc::markdown::{MarkdownRenderOpts, render_evaluated_doc};
use xr_doc::roxygen::generate_rd_files;
use xr_doc::site::build_site;
use xr_doc::site_deploy::{
    DeployBranchOpts, InitPagesOpts, deploy_site_to_branch, init_github_pages,
};
use xr_doc::site_theme::{NavLink, PageShell, SITE_CSS, SITE_JS, wrap_html_page};
use xr_mcp::{apply_all_machine_fixes, check_source_in_project};
use xr_transpile::format_xr_source;

use crate::OutputFormat;

#[derive(Debug, Subcommand)]
pub enum DocSubcommand {
    /// Generate CRAN `man/*.Rd` documentation from `#'` Roxygen + types + `# @requires`
    Rd {
        #[arg(default_value = ".")]
        pkg_dir: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Render a literate `.xrmd` / `.Rmd` / `.qmd` document to standalone HTML (or `.Rmd` with `--out *.Rmd`)
    Render {
        file: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        no_eval: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum SiteSubcommand {
    /// Build a static pkgdown-style documentation website + `llms.txt`
    Build {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value = "site")]
        out: PathBuf,
        #[arg(long)]
        no_eval: bool,
    },
    /// Initialize `.github/workflows/pages.yml` and optionally enable GitHub Pages (`workflow` mode)
    InitPages {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        no_eval: bool,
        #[arg(long)]
        enable: bool,
        #[arg(long)]
        force: bool,
    },
    /// Build and deploy the static site to an orphan branch (e.g. `gh-pages`) via a temporary worktree
    Deploy {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value = "gh-pages")]
        branch: String,
        #[arg(long, default_value = "origin")]
        remote: String,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        no_eval: bool,
        #[arg(long)]
        no_push: bool,
        #[arg(long)]
        enable: bool,
    },
}

pub fn cmd_doc(action: DocSubcommand) -> anyhow::Result<ExitCode> {
    match action {
        DocSubcommand::Rd { pkg_dir, out } => {
            let out_dir = out.unwrap_or_else(|| pkg_dir.join("man"));
            let files = generate_rd_files(&pkg_dir, &out_dir)?;
            println!(
                "xr doc rd OK: wrote {} .Rd file(s) to {}",
                files.len(),
                out_dir.display()
            );
            Ok(ExitCode::SUCCESS)
        }
        DocSubcommand::Render { file, out, no_eval } => {
            let raw = fs::read_to_string(&file)
                .with_context(|| format!("failed to read {}", file.display()))?;
            if let Some(ref out_p) = out
                && out_p
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("rmd"))
            {
                let rmd = donate_literate_to_rmd(&raw)?;
                fs::write(out_p, rmd)?;
                println!("xr doc render OK: donated .Rmd to {}", out_p.display());
                return Ok(ExitCode::SUCCESS);
            }
            let ev = evaluate_literate_doc(&file, &raw, !no_eval)?;
            let page = render_evaluated_doc(&ev, &MarkdownRenderOpts::with_dual_tabs());
            let title = ev.frontmatter.title.clone().unwrap_or_else(|| {
                file.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("doc")
                    .to_string()
            });
            let body = format!(
                "<style>{SITE_CSS}</style>\n{}\n<script>{SITE_JS}</script>",
                page.html
            );
            let html = wrap_html_page(&PageShell {
                locale: xr_doc::Locale::En,
                site_title: "xr doc",
                page_title: &title,
                page_rel_href: "index.html",
                locale_root_rel: "",
                site_root_rel: "",
                nav: &[NavLink {
                    label: title.clone(),
                    href: "#".into(),
                    active: true,
                }],
                body_html: &body,
                toc: &page.toc,
                sidebar_extra_html: "",
                has_math: page.has_math,
                config: None,
            });
            let dst = out.unwrap_or_else(|| file.with_extension("html"));
            fs::write(&dst, html)?;
            println!("xr doc render OK: {}", dst.display());
            Ok(ExitCode::SUCCESS)
        }
    }
}

pub fn cmd_site(action: SiteSubcommand) -> anyhow::Result<ExitCode> {
    match action {
        SiteSubcommand::Build { dir, out, no_eval } => {
            let rep = build_site(&dir, &out, !no_eval)?;
            println!(
                "xr site build OK [{}]: {} page(s) ({} topics, {} articles) -> {}",
                rep.mode, rep.pages_written, rep.topics_count, rep.articles_count, rep.output_dir
            );
            Ok(ExitCode::SUCCESS)
        }
        SiteSubcommand::InitPages {
            dir,
            repo,
            no_eval,
            enable,
            force,
        } => {
            let rep = init_github_pages(&InitPagesOpts {
                project_dir: &dir,
                repo: repo.as_deref(),
                no_eval,
                enable,
                force,
            })?;
            println!(
                "xr site init-pages OK: workflow={} ({}) pages_enabled={}{}",
                rep.workflow_path.display(),
                if rep.wrote_workflow {
                    "written"
                } else {
                    "kept"
                },
                rep.pages_enabled,
                rep.pages_url
                    .as_deref()
                    .map(|u| format!(" url={u}"))
                    .unwrap_or_default()
            );
            Ok(ExitCode::SUCCESS)
        }
        SiteSubcommand::Deploy {
            dir,
            branch,
            remote,
            repo,
            no_eval,
            no_push,
            enable,
        } => {
            let rep = deploy_site_to_branch(&DeployBranchOpts {
                project_dir: &dir,
                branch: &branch,
                remote: &remote,
                no_eval,
                no_push,
                enable,
                repo: repo.as_deref(),
            })?;
            println!(
                "xr site deploy OK: branch={} pages={} commit_created={} pushed={} pages_enabled={}",
                rep.branch,
                rep.site_report.pages_written,
                rep.commit_created,
                rep.pushed,
                rep.pages_enabled
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}

pub fn is_literate_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "xrmd" | "rmd" | "qmd"))
}

pub fn run_lint_command(
    file: &PathBuf,
    fix: bool,
    format: OutputFormat,
) -> anyhow::Result<ExitCode> {
    let mut source =
        fs::read_to_string(file).with_context(|| format!("failed to read {}", file.display()))?;
    if fix {
        let (patched, _) = apply_all_machine_fixes(file, &source);
        source = format_xr_source(&patched)?;
        fs::write(file, &source)?;
    }

    let (diags, _) = check_source_in_project(file, &source, 1);
    let formatted = format_xr_source(&source)?;
    let needs_fmt = formatted != source;
    match format {
        OutputFormat::Human => {
            for d in &diags {
                println!("{}", render_human(d, &source));
            }
            if needs_fmt {
                eprintln!(
                    "{}: formatting/alignment differs from `xr fmt`",
                    file.display()
                );
            }
        }
        OutputFormat::AgentJson => {
            println!("{}", serde_json::to_string_pretty(&diags)?);
        }
    }
    let has_issues = diags
        .iter()
        .any(|d| matches!(d.severity, Severity::Error | Severity::Warning))
        || needs_fmt;
    if has_issues {
        Ok(ExitCode::from(1))
    } else {
        if matches!(format, OutputFormat::Human) {
            println!("xr lint OK: {} (0 issues, aligned)", file.display());
        }
        Ok(ExitCode::SUCCESS)
    }
}
