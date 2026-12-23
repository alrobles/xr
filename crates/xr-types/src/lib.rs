//! Gradual type system domain and checker for `xr`.

pub mod builtins;
pub mod checker;
mod checker_flow;
mod contract_diagnostics;
pub mod contracts;
pub mod cran_stubs;
pub mod lattice;
pub mod linter;
mod linter_contracts;
pub mod native_check;
mod native_layout;
pub mod pkg_env;
mod record_types;
pub mod types;

pub use checker::{CheckedProgram, check_program, check_program_with_bindings};
pub use linter::lint_syntax_tree;
pub use pkg_env::{
    PackageCheckedFile, PackageSeedEnv, check_program_with_package_env, collect_global_variables,
};
pub use types::{
    AssignMismatch, FnParamSig, FnSig, NaRefinement, Nullability, RowPresence, RowSchema, XrType,
    check_assignable,
};
