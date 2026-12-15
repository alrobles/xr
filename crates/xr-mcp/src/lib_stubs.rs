//! Load typed `.d.xr` stubs from `.xr/library/<pkg>/inst/stubs/<pkg>.d.xr`.

use std::fs;
use std::path::{Path, PathBuf};

use xr_hir::lower_program;
use xr_syntax::{RParserOptions, parse};
use xr_types::{PackageSeedEnv, XrType, check_program_with_package_env};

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
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(library_dir) else {
        return out;
    };
    for entry in entries.filter_map(Result::ok) {
        let pkg_dir = entry.path();
        if !pkg_dir.is_dir() {
            continue;
        }
        let Some(pkg_name) = pkg_dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if pkg_name.starts_with('.') {
            continue;
        }
        let stub_path = pkg_dir
            .join("inst")
            .join("stubs")
            .join(format!("{pkg_name}.d.xr"));
        if !stub_path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&stub_path) else {
            continue;
        };
        let parsed = parse(&raw, RParserOptions::default());
        let prog = lower_program(&parsed.syntax());
        let checked = check_program_with_package_env(
            &stub_path.to_string_lossy(),
            &raw,
            1,
            &prog,
            &PackageSeedEnv::default(),
        );
        if !checked.bindings.is_empty() {
            out.push((pkg_name.to_string(), checked.bindings));
        }
    }
    out
}
