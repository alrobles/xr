//! Clean-room CRAN `DESCRIPTION` (DCF) and `NAMESPACE` parsers + `R/` file collation (`M5`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const BASE_R_PACKAGES: &[&str] = &[
    "base",
    "compiler",
    "datasets",
    "graphics",
    "grDevices",
    "grid",
    "methods",
    "parallel",
    "splines",
    "stats",
    "stats4",
    "tcltk",
    "tools",
    "utils",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamespaceEntry {
    pub name: String,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamespaceImportFrom {
    pub package: String,
    pub symbols: Vec<String>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamespaceS3Method {
    pub generic: String,
    pub class: String,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DescriptionFile {
    pub package: Option<String>,
    pub title: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub depends: Vec<String>,
    pub imports: Vec<String>,
    pub suggests: Vec<String>,
    pub enhances: Vec<String>,
    pub linking_to: Vec<String>,
    pub collate: Vec<String>,
    pub fields: BTreeMap<String, String>,
}

impl DescriptionFile {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        let mut current_key: Option<String> = None;

        for line in raw.lines() {
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with(' ') || line.starts_with('\t') {
                if let Some(ref key) = current_key
                    && let Some(val) = fields.get_mut(key)
                {
                    if !val.is_empty() {
                        val.push(' ');
                    }
                    val.push_str(line.trim());
                }
                continue;
            }
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_string();
                let val = v.trim().to_string();
                fields.insert(key.clone(), val);
                current_key = Some(key);
            }
        }

        let get_opt = |k: &str| -> Option<String> {
            fields
                .get(k)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let depends = parse_pkg_list(fields.get("Depends").map(String::as_str).unwrap_or(""));
        let imports = parse_pkg_list(fields.get("Imports").map(String::as_str).unwrap_or(""));
        let suggests = parse_pkg_list(fields.get("Suggests").map(String::as_str).unwrap_or(""));
        let enhances = parse_pkg_list(fields.get("Enhances").map(String::as_str).unwrap_or(""));
        let linking_to = parse_pkg_list(fields.get("LinkingTo").map(String::as_str).unwrap_or(""));
        let collate = parse_collate_list(fields.get("Collate").map(String::as_str).unwrap_or(""));

        Ok(Self {
            package: get_opt("Package"),
            title: get_opt("Title"),
            version: get_opt("Version"),
            description: get_opt("Description"),
            license: get_opt("License"),
            depends,
            imports,
            suggests,
            enhances,
            linking_to,
            collate,
            fields,
        })
    }

    #[must_use]
    pub fn missing_required_fields(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.package.is_none() {
            missing.push("Package");
        }
        if self.title.is_none() {
            missing.push("Title");
        }
        if self.version.is_none() {
            missing.push("Version");
        }
        if self.description.is_none() {
            missing.push("Description");
        }
        if self.license.is_none() {
            missing.push("License");
        }
        missing
    }

    #[must_use]
    pub fn has_runtime_dep(&self, pkg: &str) -> bool {
        self.imports.iter().any(|p| p == pkg) || self.depends.iter().any(|p| p == pkg)
    }

    #[must_use]
    pub fn has_any_dep(&self, pkg: &str) -> bool {
        self.has_runtime_dep(pkg)
            || self.suggests.iter().any(|p| p == pkg)
            || self.enhances.iter().any(|p| p == pkg)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamespaceUseDynLib {
    pub dll: String,
    pub registration: bool,
    pub fixes_prefix: String,
    pub symbols: Vec<String>,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamespaceFile {
    pub exports: Vec<NamespaceEntry>,
    pub export_patterns: Vec<NamespaceEntry>,
    pub imports: Vec<NamespaceEntry>,
    pub import_froms: Vec<NamespaceImportFrom>,
    pub s3_methods: Vec<NamespaceS3Method>,
    pub use_dyn_libs: Vec<NamespaceUseDynLib>,
}

impl NamespaceFile {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        let mut ns = Self::default();
        for (line_no, stmt) in split_namespace_statements(raw) {
            let s = stmt.trim();
            if s.is_empty() {
                continue;
            }
            if let Some(inner) = strip_call(s, "export") {
                for sym in split_ns_args(inner) {
                    ns.exports.push(NamespaceEntry {
                        name: sym,
                        line: line_no,
                    });
                }
            } else if let Some(inner) = strip_call(s, "exportPattern") {
                for pat in split_ns_args(inner) {
                    ns.export_patterns.push(NamespaceEntry {
                        name: pat,
                        line: line_no,
                    });
                }
            } else if let Some(inner) = strip_call(s, "import") {
                for pkg in split_ns_args(inner) {
                    ns.imports.push(NamespaceEntry {
                        name: pkg,
                        line: line_no,
                    });
                }
            } else if let Some(inner) = strip_call(s, "importFrom") {
                let args = split_ns_args(inner);
                if let Some((pkg, syms)) = args.split_first() {
                    ns.import_froms.push(NamespaceImportFrom {
                        package: pkg.clone(),
                        symbols: syms.to_vec(),
                        line: line_no,
                    });
                }
            } else if let Some(inner) = strip_call(s, "S3method") {
                let args = split_ns_args(inner);
                if args.len() >= 2 {
                    ns.s3_methods.push(NamespaceS3Method {
                        generic: args[0].clone(),
                        class: args[1].clone(),
                        line: line_no,
                    });
                }
            } else if let Some(inner) = strip_call(s, "useDynLib") {
                if let Some(parsed_udl) = parse_use_dyn_lib(inner, line_no) {
                    ns.use_dyn_libs.push(parsed_udl);
                }
            }
        }
        Ok(ns)
    }

    #[must_use]
    pub fn exported_names(&self) -> BTreeSet<String> {
        self.exports.iter().map(|e| e.name.clone()).collect()
    }
}

fn split_namespace_statements(raw: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut start_line = 1usize;
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (idx, raw_line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        for ch in raw_line.chars() {
            if let Some(q) = quote {
                current.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    quote = None;
                }
                continue;
            }
            if ch == '#' {
                break;
            }
            if current.trim().is_empty() && !ch.is_whitespace() {
                start_line = line_no;
            }
            match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    current.push(ch);
                }
                '(' => {
                    depth += 1;
                    current.push(ch);
                }
                ')' => {
                    depth = depth.saturating_sub(1);
                    current.push(ch);
                    if depth == 0 && !current.trim().is_empty() {
                        out.push((start_line, std::mem::take(&mut current)));
                    }
                }
                ';' if depth == 0 => {
                    if !current.trim().is_empty() {
                        out.push((start_line, std::mem::take(&mut current)));
                    }
                }
                _ => current.push(ch),
            }
        }
        if depth > 0 {
            current.push(' ');
        } else if !current.trim().is_empty() {
            out.push((start_line, std::mem::take(&mut current)));
        }
    }
    if !current.trim().is_empty() {
        out.push((start_line, current));
    }
    out
}

pub fn resolve_r_source_files(
    pkg_dir: &Path,
    desc: Option<&DescriptionFile>,
) -> anyhow::Result<(Vec<PathBuf>, Vec<String>)> {
    let r_dir = pkg_dir.join("R");
    if !r_dir.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }

    if let Some(d) = desc
        && !d.collate.is_empty()
    {
        let mut resolved = Vec::new();
        let mut missing = Vec::new();
        for item in &d.collate {
            let p_orig = r_dir.join(item);
            let p_xr = p_orig.with_extension("xr");
            if p_xr.is_file() {
                resolved.push(p_xr);
            } else if p_orig.is_file() {
                resolved.push(p_orig);
            } else {
                missing.push(item.clone());
            }
        }
        return Ok((resolved, missing));
    }

    let mut by_stem: BTreeMap<String, PathBuf> = BTreeMap::new();
    for entry in fs::read_dir(&r_dir)? {
        let path = entry?.path();
        if !path.is_file() {
            continue;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if ext != "xr" && ext != "R" && ext != "r" {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        match by_stem.get(&stem) {
            Some(existing) if existing.extension().and_then(|s| s.to_str()) == Some("xr") => {}
            _ => {
                by_stem.insert(stem, path);
            }
        }
    }
    Ok((by_stem.into_values().collect(), Vec::new()))
}

fn parse_pkg_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .filter_map(|part| {
            let name = part.split('(').next().unwrap_or("").trim();
            if name.is_empty() || name == "R" {
                None
            } else {
                Some(name.to_string())
            }
        })
        .collect()
}

fn parse_collate_list(raw: &str) -> Vec<String> {
    raw.split_whitespace()
        .map(|s| {
            s.trim_matches(|c| c == '\'' || c == '"' || c == ',')
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn strip_call<'a>(stmt: &'a str, fn_name: &str) -> Option<&'a str> {
    let rest = stmt.strip_prefix(fn_name)?.trim_start();
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    Some(inner)
}

fn split_ns_args(inner: &str) -> Vec<String> {
    inner
        .split(',')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_use_dyn_lib(inner: &str, line: usize) -> Option<NamespaceUseDynLib> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for ch in inner.chars() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            '(' => {
                depth += 1;
                current.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    let mut dll = String::new();
    let mut registration = false;
    let mut fixes_prefix = String::new();
    let mut symbols = Vec::new();

    for raw in parts {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key == ".registration" {
                registration = matches!(val, "TRUE" | "T" | "true");
            } else if key == ".fixes" {
                let cleaned = val
                    .strip_prefix("c(")
                    .and_then(|s| s.strip_suffix(')'))
                    .and_then(|s| s.split(',').next())
                    .unwrap_or(val)
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'');
                fixes_prefix = cleaned.to_string();
            }
        } else {
            let val = trimmed.trim_matches(|c| c == '"' || c == '\'').to_string();
            if dll.is_empty() {
                dll = val;
            } else {
                symbols.push(val);
            }
        }
    }
    if dll.is_empty() {
        None
    } else {
        Some(NamespaceUseDynLib {
            dll,
            registration,
            fixes_prefix,
            symbols,
            line,
        })
    }
}
