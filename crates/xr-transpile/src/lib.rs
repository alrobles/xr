//! Transpiler (`.xr -> .R`), CRAN package emitter, and CST-verified formatter.

pub mod cran;
pub mod erasure;
pub mod fmt;
mod native_cpuid;
mod native_emit;
mod native_expr;
pub mod native_lower;
mod native_reduce;
mod native_stmt;
mod native_tuple;
pub mod provenance;
pub mod pure_r;

pub use cran::{CranBuildReport, InMemoryCranOutput, build_cran_in_memory, build_cran_target};
pub use erasure::{
    collect_erasable_token_ranges, erase_spans_preserving_columns, transpile_xr_to_r,
};
pub use fmt::format_xr_source;
pub use native_lower::{
    NativeBundleOutput, transpile_xr_for_cran, transpile_xr_with_native,
    transpile_xr_with_native_named,
};
pub use provenance::{
    FileProvenanceRecord, KernelProvenanceRecord, PROVENANCE_SCHEMA_VERSION, XrProvenanceManifest,
    build_provenance_for_package, build_provenance_for_source, write_provenance_atomic,
};
pub use pure_r::{donate_pure_r_target, transpile_xr_to_pure_r};
