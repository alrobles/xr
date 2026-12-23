//! Load typed `.d.xr` stubs from `.xr/library/<pkg>/inst/stubs/<pkg>.d.xr`.

use std::fs;
use std::path::{Path, PathBuf};

use xr_types::XrType;

/// Discover the nearest ancestor directory containing `xr.toml`, `DESCRIPTION`, or `.xr/library`.
#[must_use]
pub fn find_project_root_for_file(file: &Path) -> Option<PathBuf> {
    let abs = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let mut cur = if abs.is_dir() {
        Some(abs.as_path())
    } else {
        abs.parent()
    };
    while let Some(dir) = cur {
        if dir.join("xr.toml").is_file()
            || dir.join("DESCRIPTION").is_file()
            || dir.join(".xr").join("library").is_dir()
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// Parse `.d.xr` stubs inside `.xr/library/<pkg>/inst/stubs/` into typed bindings.
#[must_use]
pub fn load_materialized_library_stubs(library_dir: &Path) -> Vec<(String, Vec<(String, XrType)>)> {
    xr_pkg::load_materialized_library_stubs(library_dir)
}
