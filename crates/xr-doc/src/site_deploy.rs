//! GitHub Pages automation (`xr site init-pages` and `xr site deploy`), equivalent to
//! `usethis::use_pkgdown_github_pages()` and `pkgdown::deploy_to_branch()`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

use crate::site::{SiteBuildReport, build_site};

#[derive(Debug, Clone)]
pub struct InitPagesOpts<'a> {
    pub project_dir: &'a Path,
    pub repo: Option<&'a str>,
    pub no_eval: bool,
    pub enable: bool,
    pub force: bool,
}

#[derive(Debug, Clone)]
pub struct InitPagesReport {
    pub workflow_path: PathBuf,
    pub wrote_workflow: bool,
    pub repo: Option<String>,
    pub pages_enabled: bool,
    pub pages_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DeployBranchOpts<'a> {
    pub project_dir: &'a Path,
    pub branch: &'a str,
    pub remote: &'a str,
    pub no_eval: bool,
    pub no_push: bool,
    pub enable: bool,
    pub repo: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct DeployBranchReport {
    pub site_report: SiteBuildReport,
    pub branch: String,
    pub commit_created: bool,
    pub pushed: bool,
    pub pages_enabled: bool,
}

pub fn parse_github_owner_repo(remote_url: &str) -> Option<String> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("git@github.com:"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))?;
    let clean = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = clean.split('/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    if owner.is_empty() || repo.is_empty() || parts.next().is_some() {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

pub fn detect_github_repo(dir: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let url = String::from_utf8_lossy(&out.stdout);
    parse_github_owner_repo(&url)
}

pub fn pages_url_for_repo(repo: &str) -> Option<String> {
    let (owner, name) = repo.split_once('/')?;
    if name.eq_ignore_ascii_case(&format!("{owner}.github.io")) {
        Some(format!("https://{owner}.github.io/"))
    } else {
        Some(format!("https://{owner}.github.io/{name}/"))
    }
}

pub fn init_github_pages(opts: &InitPagesOpts<'_>) -> anyhow::Result<InitPagesReport> {
    let is_workspace = opts.project_dir.join("crates/xr-cli").is_dir();
    let wf_path = opts.project_dir.join(".github/workflows/pages.yml");
    let detected = detect_github_repo(opts.project_dir);
    let repo_slug = opts.repo.map(str::to_string).or(detected);

    let mut wrote_workflow = false;
    if !wf_path.exists() || opts.force {
        if let Some(parent) = wf_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = if is_workspace {
            let guard_repo = match (&opts.repo, &repo_slug) {
                (Some(explicit), _) => explicit.to_string(),
                (None, Some(s)) if !s.ends_with("-devel") => s.clone(),
                _ => "alrobles/xr".to_string(),
            };
            workspace_pages_workflow(&guard_repo)
        } else {
            package_pages_workflow(opts.no_eval)
        };
        fs::write(&wf_path, content)?;
        wrote_workflow = true;
    }

    let mut pages_enabled = false;
    let mut pages_url = repo_slug.as_deref().and_then(pages_url_for_repo);
    if opts.enable {
        let repo = repo_slug
            .as_deref()
            .context("cannot detect GitHub owner/repo from git origin; pass --repo owner/repo")?;
        enable_github_pages_api(repo, "workflow", None)?;
        pages_enabled = true;
        pages_url = pages_url_for_repo(repo);
    }

    Ok(InitPagesReport {
        workflow_path: wf_path,
        wrote_workflow,
        repo: repo_slug,
        pages_enabled,
        pages_url,
    })
}

pub fn deploy_site_to_branch(opts: &DeployBranchOpts<'_>) -> anyhow::Result<DeployBranchReport> {
    let repo_root = git_output(opts.project_dir, &["rev-parse", "--show-toplevel"])?;
    let repo_root = PathBuf::from(repo_root.trim());
    let short_sha = git_output(&repo_root, &["rev-parse", "--short", "HEAD"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "HEAD".to_string());

    let stage_tmp = tempfile::tempdir()?;
    let stage_dir = stage_tmp.path().join("site");
    let site_report = build_site(opts.project_dir, &stage_dir, !opts.no_eval)?;

    let wt_tmp = tempfile::tempdir()?;
    let wt_dir = wt_tmp.path().join("wt");
    struct WorktreeGuard {
        repo_root: PathBuf,
        wt_dir: PathBuf,
    }
    impl Drop for WorktreeGuard {
        fn drop(&mut self) {
            let _ = Command::new("git")
                .arg("-C")
                .arg(&self.repo_root)
                .args(["worktree", "remove", "--force"])
                .arg(&self.wt_dir)
                .output();
        }
    }
    let _guard = WorktreeGuard {
        repo_root: repo_root.clone(),
        wt_dir: wt_dir.clone(),
    };

    let ref_name = format!("refs/heads/{}", opts.branch);
    let has_local = git_status_ok(&repo_root, &["show-ref", "--verify", "--quiet", &ref_name]);
    if !has_local && !opts.no_push {
        let has_remote = git_status_ok(
            &repo_root,
            &[
                "ls-remote",
                "--exit-code",
                "--heads",
                opts.remote,
                opts.branch,
            ],
        );
        if has_remote {
            let fetch_spec = format!("{}:{}", opts.branch, opts.branch);
            run_git(&repo_root, &["fetch", opts.remote, &fetch_spec])?;
        }
    }

    let has_local = git_status_ok(&repo_root, &["show-ref", "--verify", "--quiet", &ref_name]);
    if has_local {
        let wt_str = wt_dir.to_string_lossy().into_owned();
        run_git(&repo_root, &["worktree", "add", &wt_str, opts.branch])?;
        clear_worktree_except_git(&wt_dir)?;
    } else {
        let wt_str = wt_dir.to_string_lossy().into_owned();
        run_git(&repo_root, &["worktree", "add", "--detach", &wt_str])?;
        run_git(&wt_dir, &["checkout", "--orphan", opts.branch])?;
        run_git(&wt_dir, &["rm", "-rf", "--ignore-unmatch", "."])?;
        clear_worktree_except_git(&wt_dir)?;
    }

    copy_dir_all(&stage_dir, &wt_dir)?;
    run_git(&wt_dir, &["add", "-A"])?;

    let status = git_output(&wt_dir, &["status", "--porcelain"])?;
    let mut commit_created = false;
    if !status.trim().is_empty() {
        let user_name = git_output(&repo_root, &["config", "user.name"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "xr site".to_string());
        let user_email = git_output(&repo_root, &["config", "user.email"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "xr-site@localhost".to_string());
        let msg = format!("Deploy xr site ({short_sha})");
        run_git(
            &wt_dir,
            &[
                "-c",
                &format!("user.name={user_name}"),
                "-c",
                &format!("user.email={user_email}"),
                "commit",
                "-m",
                &msg,
            ],
        )?;
        commit_created = true;
    }

    let mut pushed = false;
    if !opts.no_push {
        let push_spec = format!("{}:{}", opts.branch, opts.branch);
        run_git(&repo_root, &["push", opts.remote, &push_spec])?;
        pushed = true;
    }

    let mut pages_enabled = false;
    if opts.enable {
        let repo = opts
            .repo
            .map(str::to_string)
            .or_else(|| detect_github_repo(&repo_root))
            .context("cannot detect GitHub owner/repo; pass --repo owner/repo")?;
        enable_github_pages_api(&repo, "legacy", Some(opts.branch))?;
        pages_enabled = true;
    }

    Ok(DeployBranchReport {
        site_report,
        branch: opts.branch.to_string(),
        commit_created,
        pushed,
        pages_enabled,
    })
}

fn enable_github_pages_api(
    repo: &str,
    build_type: &str,
    branch: Option<&str>,
) -> anyhow::Result<()> {
    let endpoint = format!("repos/{repo}/pages");
    for method in ["POST", "PUT"] {
        let mut cmd = Command::new("gh");
        cmd.args(["api", "-X", method, &endpoint, "-f"])
            .arg(format!("build_type={build_type}"));
        if let Some(br) = branch {
            cmd.args([
                "-f",
                &format!("source[branch]={br}"),
                "-f",
                "source[path]=/",
            ]);
        }
        let out = cmd.output().context("failed to run `gh api`")?;
        if out.status.success() {
            return Ok(());
        }
        if method == "PUT" {
            let stderr = String::from_utf8_lossy(&out.stderr);
            bail!("`gh api -X PUT {endpoint}` failed: {stderr}");
        }
    }
    Ok(())
}

fn git_status_ok(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
}

fn git_output(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .with_context(|| format!("failed to run git {:?}", args))?;
    if !out.status.success() {
        bail!(
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let _ = git_output(dir, args)?;
    Ok(())
}

fn clear_worktree_except_git(wt_dir: &Path) -> anyhow::Result<()> {
    for entry in fs::read_dir(wt_dir)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn copy_dir_all(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

fn workspace_pages_workflow(guard_repo: &str) -> String {
    format!(
        r#"name: Deploy xr Website (GitHub Pages)

on:
  push:
    branches:
      - main
  workflow_dispatch:

permissions:
  contents: read
  pages: write
  id-token: write

concurrency:
  group: pages
  cancel-in-progress: true

jobs:
  build-site:
    if: ${{{{ github.repository == '{guard_repo}' }}}}
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
      - uses: r-lib/actions/setup-r@v2
        with:
          use-public-rspm: true
      - name: Build xr toolchain (--locked)
        run: cargo build --release --locked -p xr-cli -p xr-worker
      - name: Check vignettes and build trilingual pkgdown-style site
        run: |
          export PATH="$PWD/target/release:$PATH"
          for f in vignettes/*.xrmd vignettes/i18n/es/*.xrmd vignettes/i18n/pt/*.xrmd; do
            xr check --deny-warnings "$f"
          done
          xr site build . --out _site
      - uses: actions/upload-pages-artifact@v3
        with:
          path: _site

  deploy:
    if: ${{{{ github.repository == '{guard_repo}' }}}}
    needs: build-site
    runs-on: ubuntu-latest
    environment:
      name: github-pages
      url: ${{{{ steps.deployment.outputs.page_url }}}}
    steps:
      - id: deployment
        uses: actions/deploy-pages@v4
"#
    )
}

fn package_pages_workflow(no_eval: bool) -> String {
    let r_setup = if no_eval {
        ""
    } else {
        "      - uses: r-lib/actions/setup-r@v2\n        with:\n          use-public-rspm: true\n"
    };
    let build_flag = if no_eval { " --no-eval" } else { "" };
    format!(
        r#"name: Deploy xr Package Site (GitHub Pages)

on:
  push:
    branches:
      - main
  workflow_dispatch:

permissions:
  contents: read
  pages: write
  id-token: write

concurrency:
  group: pages
  cancel-in-progress: true

jobs:
  build-site:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
{r_setup}      - name: Install prebuilt xr toolchain
        env:
          GH_TOKEN: ${{{{ github.token }}}}
        run: |
          mkdir -p /tmp/xr_dl "$HOME/.local/bin"
          gh release download -R alrobles/xr --pattern '*x86_64-unknown-linux-gnu.tar.gz' -D /tmp/xr_dl
          tar -xzf /tmp/xr_dl/*.tar.gz -C /tmp/xr_dl
          install -m 0755 /tmp/xr_dl/xr-v*/bin/xr "$HOME/.local/bin/xr"
          install -m 0755 /tmp/xr_dl/xr-v*/bin/xr-worker "$HOME/.local/bin/xr-worker"
          echo "$HOME/.local/bin" >> "$GITHUB_PATH"
      - name: Check vignettes and build xr site
        run: |
          if compgen -G "vignettes/*.xrmd" > /dev/null; then
            for f in vignettes/*.xrmd; do xr check --deny-warnings "$f"; done
          fi
          xr site build . --out _site{build_flag}
      - uses: actions/upload-pages-artifact@v3
        with:
          path: _site

  deploy:
    needs: build-site
    runs-on: ubuntu-latest
    environment:
      name: github-pages
      url: ${{{{ steps.deployment.outputs.page_url }}}}
    steps:
      - id: deployment
        uses: actions/deploy-pages@v4
"#
    )
}
