//! Cross-platform `Rscript` discovery, Windows UCRT env whitelist, and path helpers.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Essential environment variables preserved across `Command::env_clear()` when
/// spawning `Rscript` on Unix and Windows (WinSock/UCRT require `SystemRoot`, `TEMP`, etc.).
#[must_use]
pub fn allowed_worker_env_keys() -> &'static [&'static str] {
    &[
        "PATH",
        "HOME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "R_LIBS_USER",
        "SystemRoot",
        "SYSTEMROOT",
        "WINDIR",
        "SYSTEMDRIVE",
        "COMSPEC",
        "PATHEXT",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "NUMBER_OF_PROCESSORS",
        "R_USER",
    ]
}

/// Normalize a path for R `.libPaths(...)`: strips Windows `\\?\` verbatim prefix
/// and converts backslashes to forward slashes.
#[must_use]
pub fn strip_windows_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_string))
        .unwrap_or_else(|| raw.to_string());
    trimmed.replace('\\', "/")
}

/// Discover `Rscript` (`Rscript.exe` on Windows) across `XR_RSCRIPT`, `PATH`,
/// Windows CRAN install roots, and the Windows Registry.
#[must_use]
pub fn find_rscript_bin() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("XR_RSCRIPT") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        let names: &[&str] = if cfg!(windows) {
            &["Rscript.exe", "Rscript.cmd", "Rscript"]
        } else {
            &["Rscript"]
        };
        for dir in env::split_paths(&path_var) {
            for name in names {
                if cfg!(windows) {
                    let x64_candidate = dir.join("x64").join(name);
                    if x64_candidate.is_file() {
                        return Some(x64_candidate);
                    }
                }
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    if cfg!(windows) {
        if let Some(reg_hit) = find_rscript_from_windows_registry() {
            return Some(reg_hit);
        }
        let roots = windows_r_search_roots();
        if let Some(found) = find_newest_rscript_in_roots(&roots) {
            return Some(found);
        }
    } else {
        for candidate in [
            "/Library/Frameworks/R.framework/Resources/bin/Rscript",
            "/opt/homebrew/bin/Rscript",
            "/usr/local/bin/Rscript",
            "/usr/bin/Rscript",
        ] {
            let p = Path::new(candidate);
            if p.is_file() {
                return Some(p.to_path_buf());
            }
        }
    }

    None
}

/// Discover the `R` executable (`R.exe` on Windows) across `XR_R_BIN`, `PATH`,
/// sibling resolution from [`find_rscript_bin`], and standard macOS/POSIX paths.
#[must_use]
pub fn find_r_bin() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("XR_R_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        let names: &[&str] = if cfg!(windows) {
            &["R.exe", "R.cmd", "R"]
        } else {
            &["R"]
        };
        for dir in env::split_paths(&path_var) {
            for name in names {
                if cfg!(windows) {
                    let x64_candidate = dir.join("x64").join(name);
                    if x64_candidate.is_file() {
                        return Some(x64_candidate);
                    }
                }
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    if let Some(rscript) = find_rscript_bin()
        && let Some(found) = derive_sibling_r_bin(&rscript)
    {
        return Some(found);
    }

    if cfg!(not(windows)) {
        for candidate in [
            "/Library/Frameworks/R.framework/Resources/bin/R",
            "/opt/homebrew/bin/R",
            "/usr/local/bin/R",
            "/usr/bin/R",
        ] {
            let p = Path::new(candidate);
            if p.is_file() {
                return Some(p.to_path_buf());
            }
        }
    }

    None
}

/// Given an `Rscript` executable path, look for the sibling `R` / `R.exe` in the same directory.
#[must_use]
pub fn derive_sibling_r_bin(rscript_path: &Path) -> Option<PathBuf> {
    let parent = rscript_path.parent()?;
    let names: &[&str] = if cfg!(windows) {
        &["R.exe", "R.cmd", "R"]
    } else {
        &["R", "R.exe"]
    };
    for name in names {
        let sibling = parent.join(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    None
}

fn windows_r_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for key in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(val) = env::var_os(key) {
            roots.push(PathBuf::from(val).join("R"));
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs").join("R"));
    }
    if let Some(profile) = env::var_os("USERPROFILE") {
        roots.push(PathBuf::from(profile).join("scoop").join("apps").join("r"));
    }
    roots
}

/// Scan a list of `R` parent directories (`R-4.4.2`, `current`, etc.) and return
/// the newest `Rscript.exe` sorted semantically by version.
#[must_use]
pub fn find_newest_rscript_in_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    let mut candidates: Vec<((u32, u32, u32), PathBuf)> = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let ver = parse_r_dir_version(&dir_name).unwrap_or((0, 0, 0));
            for rel in [
                Path::new("bin").join("x64").join("Rscript.exe"),
                Path::new("bin").join("Rscript.exe"),
            ] {
                let exe = path.join(rel);
                if exe.is_file() {
                    candidates.push((ver, exe));
                    break;
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    candidates.into_iter().next().map(|(_, p)| p)
}

fn parse_r_dir_version(name: &str) -> Option<(u32, u32, u32)> {
    let ver_str = name.strip_prefix("R-")?;
    let mut parts = ver_str.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

#[cfg(windows)]
fn find_rscript_from_windows_registry() -> Option<PathBuf> {
    for hive in [r"HKCU\Software\R-core\R", r"HKLM\Software\R-core\R"] {
        let Ok(out) = std::process::Command::new("reg")
            .args(["query", hive, "/v", "InstallPath"])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if line.contains("InstallPath")
                && let Some(idx) = line.find("REG_SZ")
            {
                let install_root = PathBuf::from(line[idx + 6..].trim());
                for rel in [
                    Path::new("bin").join("x64").join("Rscript.exe"),
                    Path::new("bin").join("Rscript.exe"),
                ] {
                    let exe = install_root.join(rel);
                    if exe.is_file() {
                        return Some(exe);
                    }
                }
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn find_rscript_from_windows_registry() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_semver_r_dir_including_spanish_utf8_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp
            .path()
            .join("María José")
            .join("AppData")
            .join("Local")
            .join("Programs")
            .join("R");
        for ver in ["R-4.3.2", "R-4.4.1", "R-4.4.2"] {
            let bin = root.join(ver).join("bin").join("x64");
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join("Rscript.exe"), b"stub").unwrap();
        }
        let found = find_newest_rscript_in_roots(&[root]).unwrap();
        assert!(found.to_string_lossy().contains("R-4.4.2"));
        assert!(found.to_string_lossy().contains("María José"));
    }

    #[test]
    fn strips_windows_verbatim_prefix_cleanly() {
        let p = Path::new(r"\\?\C:\Users\María José\Proyecto\.xr\r-lib");
        assert_eq!(
            strip_windows_verbatim_prefix(p),
            "C:/Users/María José/Proyecto/.xr/r-lib"
        );
    }

    #[test]
    fn derives_sibling_r_bin_inside_spanish_utf8_path() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp
            .path()
            .join("María José")
            .join("R-4.4.2")
            .join("bin")
            .join("x64");
        fs::create_dir_all(&bin).unwrap();
        let rscript = bin.join("Rscript.exe");
        let r_exe = bin.join("R.exe");
        fs::write(&rscript, b"stub").unwrap();
        fs::write(&r_exe, b"stub").unwrap();
        let derived = derive_sibling_r_bin(&rscript).unwrap();
        assert_eq!(derived, r_exe);
    }
}
