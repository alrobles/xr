use std::fs;

use xr_doc::{MarkdownRenderOpts, build_site, render_markdown};

#[test]
fn package_site_builds_trilingual_playground_when_wasm_present() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let pkg = tmp.path().join("pkg");
    fs::create_dir_all(pkg.join("R")).expect("mkdir R");
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: pgdemo\nType: Package\nTitle: PG Demo\nVersion: 0.1.0\nAuthor: Demo Author\nMaintainer: Demo Author <demo@example.org>\nDescription: Demo.\nLicense: MIT\nEncoding: UTF-8\n",
    )
    .expect("write DESCRIPTION");
    fs::write(
        pkg.join("R/fn.R"),
        "#' Add\n#' @export\nadd_one <- function(x) x + 1\n",
    )
    .expect("write R");
    let fake_wasm = tmp.path().join("fake.wasm");
    fs::write(&fake_wasm, b"\0asm\x01\0\0\0").expect("write wasm");
    unsafe {
        std::env::set_var("XR_WASM_PATH", &fake_wasm);
    }

    let out = tmp.path().join("site");
    let rep = build_site(&pkg, &out, false).expect("build_site");
    unsafe {
        std::env::remove_var("XR_WASM_PATH");
    }
    assert!(rep.pages_written > 0);
    assert!(out.join("assets/xr_wasm.wasm").is_file());
    assert!(out.join("assets/xrsite-playground.js").is_file());
    assert!(out.join("playground/index.html").is_file());
    assert!(out.join("es/playground/index.html").is_file());
    assert!(out.join("pt/playground/index.html").is_file());

    let es_pg = fs::read_to_string(out.join("es/playground/index.html")).expect("read es pg");
    assert!(es_pg.contains("Playground Web de Extended R"));
    assert!(es_pg.contains("xr-pg-presets"));
}

#[test]
fn dual_code_cards_include_live_and_playground_buttons() {
    let md = "```xr\nx <: Numeric!finite <- 1.0\n```\n";
    let rendered = render_markdown(md, &MarkdownRenderOpts::with_dual_tabs());
    assert!(rendered.html.contains("data-live-toggle"));
    assert!(rendered.html.contains("data-open-pg"));
    assert!(rendered.html.contains("data-copy-code"));
}

#[test]
fn homepage_hero_places_live_playground_before_readme_heading() {
    let ui = xr_doc::Locale::En.strings();
    let hero = xr_doc::site_playground::render_home_hero_playground(xr_doc::Locale::En, true, ui);
    assert!(hero.contains("xr-hero-pg"));
    assert!(hero.contains("id=\"xr-playground-app\""));
    assert!(hero.contains("data-preset-idx=\"4\""));
}
