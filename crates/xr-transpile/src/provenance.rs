//! `.xr-provenance.json` manifest builder & atomic writer (`ADR-005` `D1-C` `fp_mode` + `D2-B` `lowered`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cran::has_line_anchored_xr_directive;
use crate::native_lower::transpile_xr_with_native_named;

pub const PROVENANCE_SCHEMA_VERSION: &str = "xr.provenance.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelProvenanceRecord {
    pub function: String,
    pub file: String,
    pub fp_mode: String,
    pub guard_tier: String,
    pub certified_0based_simd: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileProvenanceRecord {
    pub file: String,
    pub sha256: String,
    pub lowered: bool,
    pub elided_call_sites: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XrProvenanceManifest {
    pub schema_version: String,
    pub inputs_sha256: String,
    pub files: Vec<FileProvenanceRecord>,
    pub kernels: Vec<KernelProvenanceRecord>,
}

/// Builds a provenance manifest for a single `.xr`/`.R` source buffer.
pub fn build_provenance_for_source(
    file_label: &str,
    source: &str,
) -> anyhow::Result<XrProvenanceManifest> {
    let file_sha = hex::encode(Sha256::digest(source.as_bytes()));
    let bundle = transpile_xr_with_native_named(source, file_label)?;
    let lowered = bundle.has_native
        || bundle.elided_calls_count > 0
        || file_label.ends_with(".xr")
        || has_line_anchored_xr_directive(source);
    let kernels = bundle
        .kernels
        .into_iter()
        .map(|k| KernelProvenanceRecord {
            function: k.fn_name,
            file: file_label.to_string(),
            fp_mode: k.fp_mode,
            guard_tier: k.guard_tier,
            certified_0based_simd: k.certified_0based_simd,
        })
        .collect();
    let files = vec![FileProvenanceRecord {
        file: file_label.to_string(),
        sha256: file_sha.clone(),
        lowered,
        elided_call_sites: bundle.elided_calls_count,
    }];
    Ok(XrProvenanceManifest {
        schema_version: PROVENANCE_SCHEMA_VERSION.to_string(),
        inputs_sha256: file_sha,
        files,
        kernels,
    })
}

/// Builds a provenance manifest across all `R/*.{xr,R,r}` files in a package directory.
pub fn build_provenance_for_package(pkg_dir: &Path) -> anyhow::Result<XrProvenanceManifest> {
    let r_dir = pkg_dir.join("R");
    let mut paths: Vec<PathBuf> = if r_dir.is_dir() {
        fs::read_dir(&r_dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && matches!(
                        p.extension().and_then(|s| s.to_str()),
                        Some("xr" | "R" | "r")
                    )
            })
            .collect()
    } else {
        Vec::new()
    };
    paths.sort();

    let mut hasher = Sha256::new();
    let mut files = Vec::new();
    let mut kernels = Vec::new();

    for p in paths {
        let rel = p
            .strip_prefix(pkg_dir)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        let raw = fs::read_to_string(&p)?;
        let fsha = hex::encode(Sha256::digest(raw.as_bytes()));
        hasher.update(rel.as_bytes());
        hasher.update(b":");
        hasher.update(fsha.as_bytes());
        hasher.update(b"\n");

        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        let is_xr = ext == "xr" && !rel.ends_with(".d.xr");
        let should_lower = is_xr || has_line_anchored_xr_directive(&raw);
        if should_lower {
            let bundle = transpile_xr_with_native_named(&raw, &rel)?;
            files.push(FileProvenanceRecord {
                file: rel.clone(),
                sha256: fsha,
                lowered: bundle.has_native || bundle.elided_calls_count > 0 || is_xr,
                elided_call_sites: bundle.elided_calls_count,
            });
            for k in bundle.kernels {
                kernels.push(KernelProvenanceRecord {
                    function: k.fn_name,
                    file: rel.clone(),
                    fp_mode: k.fp_mode,
                    guard_tier: k.guard_tier,
                    certified_0based_simd: k.certified_0based_simd,
                });
            }
        } else {
            files.push(FileProvenanceRecord {
                file: rel,
                sha256: fsha,
                lowered: false,
                elided_call_sites: 0,
            });
        }
    }

    Ok(XrProvenanceManifest {
        schema_version: PROVENANCE_SCHEMA_VERSION.to_string(),
        inputs_sha256: hex::encode(hasher.finalize()),
        files,
        kernels,
    })
}

/// Atomically writes `.xr-provenance.json` via a sibling `.tmp` file + `fs::rename`.
pub fn write_provenance_atomic(
    target_path: &Path,
    manifest: &XrProvenanceManifest,
) -> anyhow::Result<()> {
    if let Some(parent) = target_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp",
        target_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(".xr-provenance.json")
    );
    let tmp_path = target_path.with_file_name(tmp_name);
    let json = serde_json::to_string_pretty(manifest)?;
    fs::write(&tmp_path, format!("{json}\n"))?;
    fs::rename(&tmp_path, target_path)?;
    Ok(())
}
