//! Transpiler (`.xr -> .R`), CRAN package emitter, and CST-verified formatter.

pub mod cran;
pub mod erasure;
pub mod fmt;

pub use cran::{CranBuildReport, build_cran_target};
pub use erasure::{
    collect_erasable_token_ranges, erase_spans_preserving_columns, transpile_xr_to_r,
};
pub use fmt::format_xr_source;
