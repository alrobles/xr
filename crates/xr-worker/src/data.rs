//! Paginated `DataFrame` slice types & `WorkerProvenance` parsers (`ADR-003`: 0% `libR`).

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DataFrameColumnMeta {
    pub name: String,
    pub r_class: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DataFramePage {
    pub binding: String,
    pub total_rows: usize,
    pub total_cols: usize,
    pub offset: usize,
    pub limit: usize,
    pub transport: String,
    pub columns: Vec<DataFrameColumnMeta>,
    pub rows: Vec<Vec<String>>,
    pub query_us: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkerProvenance {
    pub r_version: String,
    pub loaded_packages: Vec<(String, String)>,
    pub package_session_sha256: String,
    pub rng_kind: String,
    pub rng_seed_present: bool,
    pub rng_seed_sha256: Option<String>,
    pub rng_seed_head: Vec<i32>,
}

pub(crate) fn parse_slice_response(
    binding: &str,
    offset: usize,
    limit: usize,
    raw: &str,
    query_us: u128,
) -> anyhow::Result<DataFramePage> {
    let mut lines = raw.lines();
    let header = lines.next().context("missing SLICE header")?;
    let hparts: Vec<&str> = header.split('\t').collect();
    if hparts.len() < 4 || hparts[0] != "SLICE" {
        bail!("unexpected SLICE header: {header}");
    }
    let total_rows: usize = hparts[1].parse().context("invalid total_rows")?;
    let total_cols: usize = hparts[2].parse().context("invalid total_cols")?;
    let transport = hparts[3].to_string();

    let mut columns = Vec::with_capacity(total_cols);
    let mut rows = Vec::new();
    for line in lines {
        if let Some(rest) = line.strip_prefix("COL\t") {
            let mut cp = rest.splitn(2, '\t');
            let cname = cp.next().unwrap_or("").to_string();
            let cclass = cp.next().unwrap_or("unknown").to_string();
            columns.push(DataFrameColumnMeta {
                name: cname,
                r_class: cclass,
            });
        } else if let Some(rest) = line.strip_prefix("ROW\t") {
            rows.push(rest.split('\t').map(str::to_string).collect());
        }
    }

    Ok(DataFramePage {
        binding: binding.to_string(),
        total_rows,
        total_cols,
        offset,
        limit,
        transport,
        columns,
        rows,
        query_us,
    })
}

pub(crate) fn parse_provenance_response(raw: &str) -> anyhow::Result<WorkerProvenance> {
    let mut r_version = String::new();
    let mut loaded_packages = Vec::new();
    let mut rng_kind = String::new();
    let mut rng_seed_present = false;
    let mut rng_seed_sha256 = None;
    let mut rng_seed_head = Vec::new();

    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("RVER\t") {
            r_version = v.trim().to_string();
        } else if let Some(pkg_line) = line.strip_prefix("PKG\t") {
            if let Some((name, ver)) = pkg_line.split_once('\t') {
                loaded_packages.push((name.to_string(), ver.to_string()));
            }
        } else if let Some(rk) = line.strip_prefix("RNG_KIND\t") {
            rng_kind = rk.trim().to_string();
        } else if let Some(rs) = line.strip_prefix("RNG_SEED\t") {
            let trimmed = rs.trim();
            if !trimmed.is_empty() && trimmed != "NONE" {
                rng_seed_present = true;
                rng_seed_sha256 = Some(hex::encode(Sha256::digest(trimmed.as_bytes())));
                rng_seed_head = trimmed
                    .split(',')
                    .take(8)
                    .filter_map(|s| s.parse::<i32>().ok())
                    .collect();
            }
        }
    }

    loaded_packages.sort();
    let mut pkg_hasher = Sha256::new();
    pkg_hasher.update(r_version.as_bytes());
    for (p, v) in &loaded_packages {
        pkg_hasher.update(p.as_bytes());
        pkg_hasher.update(b"=");
        pkg_hasher.update(v.as_bytes());
        pkg_hasher.update(b"\n");
    }
    let package_session_sha256 = hex::encode(pkg_hasher.finalize());

    Ok(WorkerProvenance {
        r_version,
        loaded_packages,
        package_session_sha256,
        rng_kind,
        rng_seed_present,
        rng_seed_sha256,
        rng_seed_head,
    })
}
