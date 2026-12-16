//! `xr.toml` project manifest: project metadata plus typed dependencies.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Registry configuration in `xr.toml`: either `registry = "https://..."`
/// or `[registry] url = "..." / trusted_pubkey = "..."`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RegistryConfig {
    Url(String),
    Table {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trusted_pubkey: Option<String>,
    },
}

impl RegistryConfig {
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Url(u) => Some(u.as_str()),
            Self::Table { url, .. } => url.as_deref(),
        }
    }

    #[must_use]
    pub fn trusted_pubkey(&self) -> Option<&str> {
        match self {
            Self::Url(_) => None,
            Self::Table { trusted_pubkey, .. } => trusted_pubkey.as_deref(),
        }
    }
}

/// Root of an `xr.toml` project manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XrProjectManifest {
    pub project: ProjectSection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<RegistryConfig>,
    #[serde(default)]
    pub dependencies: BTreeMap<String, DependencySpec>,
}

/// The `[project]` table of `xr.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSection {
    pub name: String,
    pub version: String,
    pub r_version: String,
}

/// A single dependency entry under `[dependencies]`.
///
/// Serialized untagged, so each variant appears as an inline table such as
/// `{ version = "1.2.3" }`, `{ url = "...", rev = "..." }`, or `{ path = "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DependencySpec {
    Simple(String),
    Cran { version: String },
    Git { url: String, rev: String },
    Path { path: String },
}

impl XrProjectManifest {
    pub fn from_toml_str(input: &str) -> anyhow::Result<Self> {
        Ok(toml::from_str(input)?)
    }

    pub fn to_toml_pretty(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }
}
