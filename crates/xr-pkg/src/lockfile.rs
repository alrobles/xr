//! Canonical `xr.lock` lockfile model (cross-OS, `source_tarball_sha256` required).
//!
//! `xr.lock` is a shared, multi-OS artifact: `abi_fingerprint` intentionally has
//! no field here and lives only as a key inside the local CAS metadata.

use std::collections::BTreeSet;

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

pub const LOCK_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct XrLockfile {
    pub lock_version: u32,
    pub packages: Vec<LockedPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedPackage {
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub source_tarball_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d_xr_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer_pubkey: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ed25519_signature: Option<String>,
}

impl XrLockfile {
    pub fn from_toml_str(input: &str) -> anyhow::Result<Self> {
        Ok(toml::from_str(input)?)
    }

    /// Serialize canonically: packages sorted by `(name, version)` first.
    pub fn to_toml_pretty(&self) -> Result<String, toml::ser::Error> {
        let mut canonical = self.clone();
        canonical.canonicalize();
        toml::to_string_pretty(&canonical)
    }

    /// Deterministic ordering: sort `packages` by `(name, version)`.
    pub fn canonicalize(&mut self) {
        self.packages
            .sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.version.cmp(&b.version)));
    }

    /// Structural validation of the lockfile contents.
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.lock_version == LOCK_VERSION,
            "unsupported xr.lock lock_version {} (expected {LOCK_VERSION})",
            self.lock_version
        );
        let mut names = BTreeSet::new();
        for pkg in &self.packages {
            anyhow::ensure!(!pkg.name.is_empty(), "locked package with empty name");
            anyhow::ensure!(
                is_valid_cran_pkg_name(&pkg.name),
                "locked package `{}` is not a valid CRAN package name",
                pkg.name
            );
            anyhow::ensure!(
                !pkg.version.is_empty(),
                "locked package `{}` has empty version",
                pkg.name
            );
            anyhow::ensure!(
                is_sha256_hex(&pkg.source_tarball_sha256),
                "locked package `{}` has invalid source_tarball_sha256",
                pkg.name
            );
            if let Some(d_xr) = &pkg.d_xr_sha256 {
                anyhow::ensure!(
                    is_sha256_hex(d_xr),
                    "locked package `{}` has invalid d_xr_sha256",
                    pkg.name
                );
            }
            if let Some(tree) = &pkg.tree_sha256 {
                anyhow::ensure!(
                    is_sha256_hex(tree),
                    "locked package `{}` has invalid tree_sha256",
                    pkg.name
                );
            }
            if let Some(audit) = &pkg.audit_sha256 {
                anyhow::ensure!(
                    is_sha256_hex(audit),
                    "locked package `{}` has invalid audit_sha256",
                    pkg.name
                );
            }
            verify_locked_pkg_signature(pkg)?;
            anyhow::ensure!(
                names.insert(pkg.name.as_str()),
                "duplicate locked package `{}`",
                pkg.name
            );
        }
        Ok(())
    }
}

/// Validate CRAN package name grammar (`^[A-Za-z][A-Za-z0-9.]*[A-Za-z0-9]$`, no `..`).
#[must_use]
pub fn is_valid_cran_pkg_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'.')
        && !name.contains("..")
}

/// 64 lowercase hex characters.
fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn verify_locked_pkg_signature(pkg: &LockedPackage) -> anyhow::Result<()> {
    match (&pkg.signer_pubkey, &pkg.ed25519_signature) {
        (None, None) => Ok(()),
        (Some(_), None) | (None, Some(_)) => anyhow::bail!(
            "locked package `{}` has incomplete Ed25519 signature metadata",
            pkg.name
        ),
        (Some(pk_hex), Some(sig_hex)) => {
            let pk_bytes = decode_hex_array::<32>(pk_hex, "signer_pubkey", &pkg.name)?;
            let sig_bytes = decode_hex_array::<64>(sig_hex, "ed25519_signature", &pkg.name)?;
            let vk = VerifyingKey::from_bytes(&pk_bytes).map_err(|e| {
                anyhow::anyhow!("locked package `{}` invalid Ed25519 pubkey: {e}", pkg.name)
            })?;
            let sig = Signature::from_bytes(&sig_bytes);
            let payload = format!(
                "xran-ed25519-v1:{}:{}:{}:{}:{}",
                pkg.name,
                pkg.version,
                pkg.source_tarball_sha256,
                pkg.tree_sha256.as_deref().unwrap_or(""),
                pkg.audit_sha256.as_deref().unwrap_or("")
            );
            vk.verify_strict(payload.as_bytes(), &sig).map_err(|e| {
                anyhow::anyhow!(
                    "locked package `{}` Ed25519 signature verification failed: {e}",
                    pkg.name
                )
            })?;
            Ok(())
        }
    }
}

fn decode_hex_array<const N: usize>(
    hex_str: &str,
    field: &str,
    pkg_name: &str,
) -> anyhow::Result<[u8; N]> {
    anyhow::ensure!(
        hex_str.len() == N * 2 && hex_str.bytes().all(|b| b.is_ascii_hexdigit()),
        "locked package `{pkg_name}` has invalid {field} hex length (expected {} hex chars)",
        N * 2
    );
    let bytes = hex::decode(hex_str)?;
    let mut arr = [0u8; N];
    arr.copy_from_slice(&bytes);
    Ok(arr)
}
