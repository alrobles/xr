use std::fs;

use xr_doc::{MarkdownRenderOpts, build_site, render_markdown};

#[test]
fn third_party_package_uses_neutral_description_author_and_custom_xrsite_accent() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("pkg");
    fs::create_dir_all(pkg.join("R")).expect("mkdir R");
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: thirdparty\nType: Package\nTitle: Third Party Pkg\nVersion: 0.2.0\nAuthor: Jane Doe\nMaintainer: Jane Doe <jane@example.org>\nDescription: Neutral test package.\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .expect("write DESCRIPTION");
    fs::write(
        pkg.join("_xrsite.yml"),
        "accent: \"#b45309\"\naccent_dark: \"#fbbf24\"\ngithub_url: \"https://github.com/example/thirdparty\"\n",
    )
    .expect("write _xrsite.yml");
    fs::write(
        pkg.join("R/hello.R"),
        "#' Greet\n#' @export\nhello <- function(x) x + 1\n",
    )
    .expect("write R");

    let out = tmp.path().join("site");
    let report = build_site(&pkg, &out, false).expect("build_site");
    assert!(report.pages_written > 0);

    let index_html = fs::read_to_string(out.join("index.html")).expect("read index.html");
    assert!(
        index_html.contains("Jane Doe"),
        "expected third-party author in footer"
    );
    assert!(
        !index_html.contains("Angel Luis Robles Fernandez"),
        "third-party site must not hardcode personal footer"
    );
    assert!(index_html.contains("--accent: #b45309;"));
    assert!(index_html.contains("https://github.com/example/thirdparty"));
}

#[test]
fn cst_based_xr_detection_renders_dual_tabs_for_s3_list_and_type_aliases() {
    let md = "```r\ntype Fit = S3<\"lm\", { coefficients: Numeric, ..R }>\nfit_step <- function(x: List<{ par: Numeric!finite }>): Numeric!finite {\n  x$par\n}\n```\n";
    let rendered = render_markdown(md, &MarkdownRenderOpts::with_dual_tabs());
    assert!(
        rendered.html.contains("xr-dual-card"),
        "expected dual-tab code card for S3/List/type alias"
    );
    assert!(rendered.html.contains("Pure R (--pure-r)"));
}
