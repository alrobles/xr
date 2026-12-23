//! Integration tests for `xr-doc` (4 layers: roxygen->Rd, literate .xrmd check/donate/SVG, markdown dual-tabs, and pkgdown site).

use std::fs;
use std::process::Command;

use xr_diagnostic::Severity;
use xr_doc::literate::{check_literate_str, donate_literate_to_rmd};
use xr_doc::roxygen::generate_rd_files;
use xr_doc::site::build_site;
use xr_doc::site_deploy::{
    DeployBranchOpts, InitPagesOpts, deploy_site_to_branch, init_github_pages,
};

#[test]
fn literate_check_preserves_exact_line_and_donates_to_pure_rmd() {
    let bad_xrmd = r#"---
title: "Demo"
---

Intro prose line 5.

```{xr, label="c1"}
# @requires sigma > 0.0
scale_pos <- function(x: Numeric!finite, sigma: Numeric!finite): Numeric {
  x / sigma
}
```

```{xr, label="c2"}
y <- scale_pos(c(1.0, NA_real_), 2.0)
```
"#;
    let (diags, _) = check_literate_str("demo.xrmd", bad_xrmd);
    let err = diags
        .iter()
        .find(|d| d.severity == Severity::Error)
        .expect("expected XR error for NA_real_ in !finite param");
    assert_eq!(
        err.primary_span.utf8_1based.start_line, 15,
        "expected line 15 in demo.xrmd, got {:?}",
        err.primary_span
    );

    let donated = donate_literate_to_rmd(bad_xrmd).expect("donate to Rmd");
    assert!(donated.contains("```{r, label=\"c1\"}"));
    assert!(donated.contains("stopifnot(sigma > 0.0, all(is.finite(x)), all(is.finite(sigma)))"));
    assert!(!donated.contains(": Numeric!finite"));
}

#[test]
fn roxygen_rd_passes_check_rd_and_builds_package_site_with_svg() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("ecodemo");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::create_dir_all(pkg.join("vignettes")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: ecodemo\nType: Package\nTitle: Eco Demo\nVersion: 0.6.0\nAuthor: Angel Luis Robles Fernandez\nMaintainer: Angel Luis Robles Fernandez <angel@example.org>\nDescription: Demo package.\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .unwrap();
    fs::write(pkg.join("NAMESPACE"), "export(eco_shift)\n").unwrap();
    fs::write(pkg.join("README.md"), "# ecodemo\n\nDemo README.\n").unwrap();
    fs::write(
        pkg.join("R/eco.xr"),
        r#"
#' Shift ecological suitability
#'
#' Computes scaled values with native SIMD.
#'
#' @param x Numeric finite vector.
#' @param scale Positive scalar multiplier.
#' @return Scaled numeric vector.
#' @examples
#' eco_shift(c(1.0, 2.0), 3.0)
#' @export
# @native
# @requires scale > 0.0
eco_shift <- function(x: Numeric!finite, scale: Numeric!finite = 1.0): Numeric {
  out <- numeric(length(x))
  for (i in seq_along(x)) {
    out[i] <- x[i] * scale
  }
  out
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("vignettes/intro.xrmd"),
        r#"---
title: "Intro to ecodemo"
---

```{xr}
x <- 1:10
plot(x, x^2, type = "l")
cat("VIG_OK\n")
```
"#,
    )
    .unwrap();

    let rd_files = generate_rd_files(&pkg, &pkg.join("man")).expect("generate Rd");
    assert_eq!(rd_files.len(), 1);
    let rscript =
        xr_worker::find_rscript_bin().unwrap_or_else(|| std::path::PathBuf::from("Rscript"));
    let rd_path = rd_files[0].to_string_lossy().replace('\\', "/");
    let rd_chk = Command::new(&rscript)
        .args(["--vanilla", "-e", &format!("tools::checkRd({rd_path:?})")])
        .output()
        .expect("checkRd");
    assert!(
        rd_chk.status.success(),
        "checkRd failed: {}",
        String::from_utf8_lossy(&rd_chk.stderr)
    );

    let site_dir = tmp.path().join("site");
    let rep = build_site(&pkg, &site_dir, true).expect("build_site");
    assert_eq!(rep.mode, "package");
    assert_eq!(rep.topics_count, 1);
    assert_eq!(rep.articles_count, 1);

    let index_en = fs::read_to_string(site_dir.join("index.html")).unwrap();
    assert!(index_en.contains("<html lang=\"en\">"));
    assert!(index_en.contains("xr-locale-switch"));

    let ref_html = fs::read_to_string(site_dir.join("reference/eco_shift.html")).unwrap();
    assert!(ref_html.contains("Pure R (--pure-r)"));
    assert!(ref_html.contains("@native"));
    assert!(ref_html.contains("Arguments"));

    let ref_es = fs::read_to_string(site_dir.join("es/reference/eco_shift.html")).unwrap();
    assert!(ref_es.contains("<html lang=\"es\">"));
    assert!(ref_es.contains("Argumentos"));

    let ref_pt = fs::read_to_string(site_dir.join("pt/reference/eco_shift.html")).unwrap();
    assert!(ref_pt.contains("<html lang=\"pt\">"));
    assert!(ref_pt.contains("Assinatura e Código"));

    let vig_html = fs::read_to_string(site_dir.join("articles/intro.html")).unwrap();
    assert!(
        vig_html.contains("<svg"),
        "expected embedded vector SVG plot"
    );
    assert!(vig_html.contains("VIG_OK"));
    assert!(site_dir.join("assets/search.json").is_file());
    assert!(site_dir.join("es/assets/search.json").is_file());
    assert!(site_dir.join("pt/assets/search.json").is_file());
    assert!(site_dir.join("llms.txt").is_file());
}

#[test]
fn site_init_pages_and_deploy_orphan_gh_pages_worktree() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("pkgdemo");
    let remote = tmp.path().join("remote.git");
    fs::create_dir_all(pkg.join("R")).unwrap();
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: pkgdemo\nType: Package\nTitle: Pkg Demo\nVersion: 0.6.0\nAuthor: Angel Luis Robles Fernandez\nMaintainer: Angel Luis Robles Fernandez <angel@example.org>\nDescription: Demo.\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .unwrap();
    fs::write(pkg.join("NAMESPACE"), "export(demo_fn)\n").unwrap();
    fs::write(
        pkg.join("R/demo.xr"),
        "demo_fn <- function(x: Numeric): Numeric { x + 1.0 }\n",
    )
    .unwrap();

    let run = |dir: &std::path::Path, args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let bare = Command::new("git")
        .args(["init", "--bare"])
        .arg(&remote)
        .output()
        .expect("git init --bare");
    assert!(bare.status.success());

    let remote_arg = remote.to_string_lossy().replace('\\', "/");
    run(&pkg, &["init", "-b", "main"]);
    run(&pkg, &["config", "user.name", "XR Test"]);
    run(&pkg, &["config", "user.email", "xr@example.org"]);
    run(&pkg, &["remote", "add", "origin", &remote_arg]);
    run(&pkg, &["add", "-A"]);
    run(&pkg, &["commit", "-m", "init"]);

    let init_rep = init_github_pages(&InitPagesOpts {
        project_dir: &pkg,
        repo: Some("alrobles/pkgdemo"),
        no_eval: true,
        enable: false,
        force: false,
    })
    .expect("init_github_pages");
    assert!(init_rep.wrote_workflow);
    let wf = fs::read_to_string(&init_rep.workflow_path).unwrap();
    assert!(wf.contains("xr site build . --out _site --no-eval"));
    assert!(wf.contains("actions/deploy-pages@v4"));

    let dep_rep = deploy_site_to_branch(&DeployBranchOpts {
        project_dir: &pkg,
        branch: "gh-pages",
        remote: "origin",
        no_eval: true,
        no_push: false,
        enable: false,
        repo: None,
    })
    .expect("deploy_site_to_branch");
    assert!(dep_rep.commit_created);
    assert!(dep_rep.pushed);
    assert_eq!(run(&pkg, &["branch", "--show-current"]).trim(), "main");

    let tree = Command::new("git")
        .arg("--git-dir")
        .arg(&remote)
        .args(["ls-tree", "-r", "gh-pages", "--name-only"])
        .output()
        .expect("ls-tree");
    assert!(tree.status.success());
    let files = String::from_utf8_lossy(&tree.stdout);
    assert!(files.contains(".nojekyll"));
    assert!(files.contains("index.html"));
    assert!(files.contains("es/index.html"));
    assert!(files.contains("pt/index.html"));
    assert!(files.contains("llms.txt"));
}
