//! Clean-room 4-layer documentation, literate `.xrmd`, and `pkgdown`-style site stack for `xr`.

pub mod highlight;
pub mod i18n;
pub mod literate;
pub mod markdown;
pub mod roxygen;
pub mod site;
pub mod site_config;
pub mod site_deploy;
pub mod site_pages;
pub mod site_playground;
pub mod site_ref_i18n;
pub mod site_ref_worker;
pub mod site_terminal;
pub mod site_theme;
pub mod site_webr;

pub use i18n::Locale;

pub use literate::{
    DocBlock, EvaluatedChunk, EvaluatedDoc, FrontMatter, check_literate_str,
    donate_literate_to_rmd, evaluate_literate_doc,
};
pub use markdown::{
    MarkdownRenderOpts, RenderedPage, TocItem, render_evaluated_doc, render_markdown,
};
pub use roxygen::{
    DocTopic, NativeBadge, ParamDoc, TopicKind, extract_package_topics, extract_topics_from_source,
    generate_rd_files,
};
pub use site::{SiteBuildReport, build_site};
