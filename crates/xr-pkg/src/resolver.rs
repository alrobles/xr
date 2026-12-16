//! `CranVersion` + `PubGrub` SAT dependency solver and topological `LinkingTo` installer order.

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use anyhow::{Context, bail};
use pubgrub::error::PubGrubError;
use pubgrub::range::Range;
use pubgrub::report::{DefaultStringReporter, Reporter};
use pubgrub::solver::{Dependencies, DependencyProvider, resolve};
use pubgrub::type_aliases::Map;
use pubgrub::version::Version;

use crate::lockfile::{LockedPackage, XrLockfile};
use crate::manifest::{DependencySpec, XrProjectManifest};
use crate::r_metadata::BASE_R_PACKAGES;
use crate::registry::{
    RegistryIndex, RegistryPackageVersion, ensure_pkg_allowed, normalize_pkg_query,
};

const ROOT_PKG: &str = "__xr_root__";

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct CranVersion {
    segs: Vec<u64>,
    epsilon: bool,
}

impl CranVersion {
    pub fn parse(raw: &str) -> anyhow::Result<Self> {
        let trimmed = raw.trim();
        anyhow::ensure!(!trimmed.is_empty(), "empty CRAN version string");
        let mut segs = Vec::new();
        for part in trimmed.split(['.', '-']) {
            anyhow::ensure!(!part.is_empty(), "malformed CRAN version `{trimmed}`");
            let num: u64 = part
                .parse()
                .with_context(|| format!("invalid numeric segment `{part}` in `{trimmed}`"))?;
            segs.push(num);
        }
        while segs.len() > 1 && segs.last() == Some(&0) {
            segs.pop();
        }
        Ok(Self {
            segs,
            epsilon: false,
        })
    }
}

impl fmt::Display for CranVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, seg) in self.segs.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            write!(f, "{seg}")?;
        }
        if self.epsilon {
            f.write_str("+eps")?;
        }
        Ok(())
    }
}

impl Version for CranVersion {
    fn lowest() -> Self {
        Self {
            segs: vec![0],
            epsilon: false,
        }
    }

    fn bump(&self) -> Self {
        if !self.epsilon {
            Self {
                segs: self.segs.clone(),
                epsilon: true,
            }
        } else {
            let mut next = self.segs.clone();
            next.push(1);
            Self {
                segs: next,
                epsilon: false,
            }
        }
    }
}

pub fn parse_version_range(raw: &str) -> anyhow::Result<Range<CranVersion>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "latest" {
        return Ok(Range::any());
    }
    let mut acc = Range::any();
    for part in trimmed.split(',') {
        let clause = part.trim();
        if clause.is_empty() {
            continue;
        }
        let r = if let Some(v) = clause.strip_prefix(">=") {
            Range::higher_than(CranVersion::parse(v)?)
        } else if let Some(v) = clause.strip_prefix("<=") {
            Range::strictly_lower_than(CranVersion::parse(v)?.bump())
        } else if let Some(v) = clause.strip_prefix("==") {
            Range::exact(CranVersion::parse(v)?)
        } else if let Some(v) = clause.strip_prefix("!=") {
            Range::exact(CranVersion::parse(v)?).negate()
        } else if let Some(v) = clause.strip_prefix('>') {
            Range::higher_than(CranVersion::parse(v)?.bump())
        } else if let Some(v) = clause.strip_prefix('<') {
            Range::strictly_lower_than(CranVersion::parse(v)?)
        } else if let Some(v) = clause.strip_prefix('=') {
            Range::exact(CranVersion::parse(v)?)
        } else {
            Range::exact(CranVersion::parse(clause)?)
        };
        acc = acc.intersection(&r);
    }
    Ok(acc)
}

pub fn parse_cran_dep_entry(raw: &str) -> anyhow::Result<(String, Range<CranVersion>)> {
    let trimmed = raw.trim();
    anyhow::ensure!(!trimmed.is_empty(), "empty dependency entry");
    let Some((name_part, rest)) = trimmed.split_once('(') else {
        return Ok((normalize_pkg_query(trimmed), Range::any()));
    };
    let name = normalize_pkg_query(name_part.trim());
    let inner = rest
        .trim()
        .strip_suffix(')')
        .with_context(|| format!("unclosed '(' in dependency `{trimmed}`"))?
        .trim();
    let range = parse_version_range(inner)?;
    Ok((name, range))
}

struct XranPubGrubProvider<'a> {
    index: &'a RegistryIndex,
    root_deps: Map<String, Range<CranVersion>>,
}

impl DependencyProvider<String, CranVersion> for XranPubGrubProvider<'_> {
    fn choose_package_version<T: Borrow<String>, U: Borrow<Range<CranVersion>>>(
        &self,
        potential_packages: impl Iterator<Item = (T, U)>,
    ) -> Result<(T, Option<CranVersion>), Box<dyn std::error::Error>> {
        let mut best: Option<(T, Option<CranVersion>, usize)> = None;
        for (pkg, range) in potential_packages {
            let name = pkg.borrow();
            if name == ROOT_PKG {
                return Ok((pkg, Some(CranVersion::lowest().bump())));
            }
            let candidates = self
                .index
                .packages
                .get(name)
                .map(|vs| {
                    let mut parsed: Vec<CranVersion> = vs
                        .iter()
                        .filter_map(|v| CranVersion::parse(&v.version).ok())
                        .filter(|cv| range.borrow().contains(cv))
                        .collect();
                    parsed.sort();
                    parsed
                })
                .unwrap_or_default();
            let count = candidates.len();
            let chosen = candidates.into_iter().next_back();
            match &best {
                Some((_, _, prev_count)) if count >= *prev_count => {}
                _ => {
                    best = Some((pkg, chosen, count));
                }
            }
        }
        let (pkg, ver, _) = best.ok_or("no potential packages to choose from")?;
        Ok((pkg, ver))
    }

    fn get_dependencies(
        &self,
        package: &String,
        version: &CranVersion,
    ) -> Result<Dependencies<String, CranVersion>, Box<dyn std::error::Error>> {
        if package == ROOT_PKG {
            return Ok(Dependencies::Known(self.root_deps.clone()));
        }
        let Some(versions) = self.index.packages.get(package) else {
            return Ok(Dependencies::Unknown);
        };
        let Some(entry) = versions
            .iter()
            .find(|v| CranVersion::parse(&v.version).is_ok_and(|cv| &cv == version))
        else {
            return Ok(Dependencies::Unknown);
        };

        let mut deps: Map<String, Range<CranVersion>> = Map::default();
        for raw_dep in entry
            .depends
            .iter()
            .chain(entry.imports.iter())
            .chain(entry.linking_to.iter())
        {
            if raw_dep.trim().is_empty() {
                continue;
            }
            let (dep_name, dep_range) = parse_cran_dep_entry(raw_dep)?;
            if dep_name == "R"
                || BASE_R_PACKAGES.contains(&dep_name.as_str())
                || !self.index.packages.contains_key(&dep_name)
            {
                continue;
            }
            deps.entry(dep_name)
                .and_modify(|existing| *existing = existing.intersection(&dep_range))
                .or_insert(dep_range);
        }
        Ok(Dependencies::Known(deps))
    }
}

/// Resolve `xr.toml` dependencies via `PubGrub` SAT solver and return `(XrLockfile, ordered_pkgs)`.
pub fn resolve_manifest_with_pubgrub(
    manifest: &XrProjectManifest,
    index: &RegistryIndex,
    registry_url: &str,
) -> anyhow::Result<(XrLockfile, Vec<RegistryPackageVersion>)> {
    let mut root_deps: Map<String, Range<CranVersion>> = Map::default();
    for (raw_name, spec) in &manifest.dependencies {
        let name = normalize_pkg_query(raw_name);
        ensure_pkg_allowed(&name)?;
        if name == "R" || BASE_R_PACKAGES.contains(&name.as_str()) {
            continue;
        }
        let range = match spec {
            DependencySpec::Simple(v) | DependencySpec::Cran { version: v } => {
                parse_version_range(v)?
            }
            _ => Range::any(),
        };
        root_deps
            .entry(name)
            .and_modify(|existing| *existing = existing.intersection(&range))
            .or_insert(range);
    }

    let provider = XranPubGrubProvider { index, root_deps };
    let root_ver = CranVersion::lowest().bump();
    let solution = match resolve(&provider, ROOT_PKG.to_string(), root_ver) {
        Ok(sol) => sol,
        Err(PubGrubError::NoSolution(mut tree)) => {
            tree.collapse_no_versions();
            let report = DefaultStringReporter::report(&tree);
            bail!("dependency resolution conflict:\n{report}");
        }
        Err(err) => bail!("dependency resolution failed: {err}"),
    };

    let mut chosen_by_name: BTreeMap<String, RegistryPackageVersion> = BTreeMap::new();
    let mut deps_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (pkg_name, ver) in solution {
        if pkg_name == ROOT_PKG {
            continue;
        }
        let versions = index
            .packages
            .get(&pkg_name)
            .with_context(|| format!("resolved package `{pkg_name}` missing from index"))?;
        let entry = versions
            .iter()
            .find(|v| CranVersion::parse(&v.version).is_ok_and(|cv| cv == ver))
            .with_context(|| format!("resolved `{pkg_name}` {ver} missing from index"))?
            .clone();
        let mut deps = Vec::new();
        for raw_dep in entry
            .depends
            .iter()
            .chain(entry.imports.iter())
            .chain(entry.linking_to.iter())
        {
            if let Ok((dname, _)) = parse_cran_dep_entry(raw_dep) {
                deps.push(dname);
            }
        }
        deps_map.insert(pkg_name.clone(), deps);
        chosen_by_name.insert(pkg_name, entry);
    }

    let all_names: Vec<String> = chosen_by_name.keys().cloned().collect();
    let topo_names = topological_sort_packages(&all_names, &deps_map)?;

    let mut packages = Vec::with_capacity(topo_names.len());
    let mut ordered = Vec::with_capacity(topo_names.len());
    for name in topo_names {
        let pkg = chosen_by_name
            .remove(&name)
            .context("missing resolved pkg")?;
        packages.push(LockedPackage {
            name: pkg.name.clone(),
            version: pkg.version.clone(),
            source: Some(format!("xran+{registry_url}")),
            source_tarball_sha256: pkg.tarball_sha256.clone(),
            d_xr_sha256: pkg.d_xr_sha256.clone(),
            tree_sha256: (!pkg.tree_sha256.is_empty()).then(|| pkg.tree_sha256.clone()),
            audit_sha256: pkg.audit_sha256.clone(),
            signer_pubkey: pkg.signer_pubkey_hex.clone(),
            ed25519_signature: pkg.signature_hex.clone(),
        });
        ordered.push(pkg);
    }

    let mut lock = XrLockfile {
        lock_version: crate::lockfile::LOCK_VERSION,
        packages,
    };
    lock.canonicalize();
    lock.validate()?;
    Ok((lock, ordered))
}

/// Topological sort (Kahn's algorithm): dependencies strictly precede dependents.
pub fn topological_sort_packages(
    names: &[String],
    deps_map: &BTreeMap<String, Vec<String>>,
) -> anyhow::Result<Vec<String>> {
    let active: BTreeSet<String> = names.iter().cloned().collect();
    let mut in_degree: BTreeMap<String, usize> = active.iter().map(|n| (n.clone(), 0)).collect();
    let mut rev_edges: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for pkg in &active {
        let mut seen_deps = BTreeSet::new();
        if let Some(deps) = deps_map.get(pkg) {
            for dep in deps {
                if dep != pkg && active.contains(dep) && seen_deps.insert(dep.clone()) {
                    *in_degree.entry(pkg.clone()).or_insert(0) += 1;
                    rev_edges.entry(dep.clone()).or_default().push(pkg.clone());
                }
            }
        }
    }

    let mut ready: BTreeSet<String> = in_degree
        .iter()
        .filter_map(|(k, &deg)| if deg == 0 { Some(k.clone()) } else { None })
        .collect();
    let mut ordered = Vec::with_capacity(active.len());

    while let Some(node) = ready.pop_first() {
        ordered.push(node.clone());
        if let Some(dependents) = rev_edges.get(&node) {
            for dep_pkg in dependents {
                if let Some(deg) = in_degree.get_mut(dep_pkg) {
                    *deg -= 1;
                    if *deg == 0 {
                        ready.insert(dep_pkg.clone());
                    }
                }
            }
        }
    }

    if ordered.len() != active.len() {
        let stuck: Vec<String> = in_degree
            .into_iter()
            .filter_map(|(k, d)| if d > 0 { Some(k) } else { None })
            .collect();
        bail!(
            "cyclic package dependency detected among: {}",
            stuck.join(", ")
        );
    }
    Ok(ordered)
}
