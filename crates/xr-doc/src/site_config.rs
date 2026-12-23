//! Optional `_xrsite.yml` theme & footer configuration for `xr site build` (`v0.7.0`).

use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct SiteConfig {
    pub title: Option<String>,
    pub accent: Option<String>,
    pub accent_dark: Option<String>,
    pub author: Option<String>,
    pub footer: Option<String>,
    pub github_url: Option<String>,
    pub head_extra: Option<String>,
    pub default_code_mode: Option<String>,
}

impl SiteConfig {
    #[must_use]
    pub fn load_from_dir(dir: &Path, desc_author: Option<&str>, is_xr_workspace: bool) -> Self {
        let mut cfg = Self::default();
        for fname in ["_xrsite.yml", "_xrsite.yaml"] {
            let p = dir.join(fname);
            if let Ok(raw) = fs::read_to_string(&p) {
                cfg.parse_yaml_lite(&raw);
                break;
            }
        }
        if cfg.author.is_none() {
            if is_xr_workspace {
                cfg.author = Some("Angel Luis Robles Fernandez".to_string());
            } else if let Some(a) = desc_author.map(str::trim).filter(|s| !s.is_empty()) {
                cfg.author = Some(a.to_string());
            }
        }
        cfg
    }

    fn parse_yaml_lite(&mut self, raw: &str) {
        for raw_line in raw.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v_raw)) = line.split_once(':') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = strip_yaml_quotes(v_raw.trim());
            if val.is_empty() {
                continue;
            }
            match key.as_str() {
                "title" => self.title = Some(val),
                "accent" | "primary" => {
                    if is_safe_css_color(&val) {
                        self.accent = Some(val);
                    }
                }
                "accent_dark" | "primary_dark" => {
                    if is_safe_css_color(&val) {
                        self.accent_dark = Some(val);
                    }
                }
                "author" => self.author = Some(val),
                "footer" => self.footer = Some(val),
                "github" | "github_url" | "repo_url" => {
                    if val.starts_with("https://") || val.starts_with("http://") {
                        self.github_url = Some(val);
                    }
                }
                "head_extra" => self.head_extra = Some(val),
                "default_code_mode" | "code_mode" => {
                    let m = val.to_ascii_lowercase();
                    if m == "xr" || m == "r" {
                        self.default_code_mode = Some(m);
                    }
                }
                _ => {}
            }
        }
    }
}

fn strip_yaml_quotes(s: &str) -> String {
    let s = s.trim();
    if let Some(inner) = s.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        return inner.to_string();
    }
    if let Some(inner) = s.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        return inner.to_string();
    }
    s.to_string()
}

fn is_safe_css_color(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty()
        && s.len() <= 32
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '#' | '(' | ')' | ',' | '.' | '%' | ' ' | '-')
        })
}
