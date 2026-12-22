//! Gate G-E3 tests for `xr-pkg`: CranVersion + PubGrub diamond resolution,
//! topological `LinkingTo` `R CMD INSTALL`, `0700` CAS, `< 50 ms` gzip-bomb guard,
//! `file://` SHA-256 verification, and cold install of 22 seed packages.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use tar::Builder;
use xr_pkg::manifest::{DependencySpec, ProjectSection, XrProjectManifest};
use xr_pkg::registry::{RegistryIndex, RegistryPackageVersion};
use xr_pkg::{
    CasStore, XranClient, compile_materialized_r_library, materialize_offline_library,
    resolve_manifest_to_lockfile,
};

fn append_tar_file<W: Write>(builder: &mut Builder<W>, path: &str, data: &[u8]) {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, path, data).unwrap();
}

fn build_tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar_buf = Vec::new();
    {
        let mut builder = Builder::new(&mut tar_buf);
        for (path, data) in entries {
            append_tar_file(&mut builder, path, data);
        }
        builder.finish().unwrap();
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&tar_buf).unwrap();
    gz.finish().unwrap()
}

fn make_index_entry(
    mirror_dir: &Path,
    name: &str,
    version: &str,
    imports: Vec<String>,
    linking_to: Vec<String>,
    bytes: &[u8],
) -> RegistryPackageVersion {
    let sha = hex::encode(Sha256::digest(bytes));
    let cas_rel = format!("cas/{sha}.tar.gz");
    let cas_abs = mirror_dir.join(&cas_rel);
    fs::create_dir_all(cas_abs.parent().unwrap()).unwrap();
    fs::write(&cas_abs, bytes).unwrap();
    RegistryPackageVersion {
        name: name.to_string(),
        cli_alias: name.to_string(),
        version: version.to_string(),
        title: name.to_string(),
        license: "MIT".to_string(),
        needs_compilation: if linking_to.is_empty() { "no" } else { "yes" }.to_string(),
        depends: Vec::new(),
        imports,
        suggests: Vec::new(),
        linking_to,
        tarball_sha256: sha,
        tree_sha256: String::new(),
        d_xr_sha256: None,
        tarball_path: cas_rel,
        stub_path: None,
        size_bytes: bytes.len() as u64,
        audit_sha256: None,
        signing_payload: None,
        signer_pubkey_hex: None,
        signature_hex: None,
    }
}

fn dummy_entry(
    name: &str,
    version: &str,
    imports: Vec<&str>,
    linking_to: Vec<&str>,
) -> RegistryPackageVersion {
    RegistryPackageVersion {
        name: name.to_string(),
        cli_alias: name.to_string(),
        version: version.to_string(),
        title: name.to_string(),
        license: "MIT".to_string(),
        needs_compilation: "no".to_string(),
        depends: Vec::new(),
        imports: imports.into_iter().map(str::to_string).collect(),
        suggests: Vec::new(),
        linking_to: linking_to.into_iter().map(str::to_string).collect(),
        tarball_sha256: "a".repeat(64),
        tree_sha256: "b".repeat(64),
        d_xr_sha256: None,
        tarball_path: "cas/dummy.tar.gz".to_string(),
        stub_path: None,
        size_bytes: 1,
        audit_sha256: None,
        signing_payload: None,
        signer_pubkey_hex: None,
        signature_hex: None,
    }
}

fn manifest_with(deps: &[(&str, &str)]) -> XrProjectManifest {
    let mut map = BTreeMap::new();
    for (k, v) in deps {
        map.insert((*k).to_string(), DependencySpec::Simple((*v).to_string()));
    }
    XrProjectManifest {
        project: ProjectSection {
            name: "e3_proj".to_string(),
            version: "0.1.0".to_string(),
            r_version: "4.3.3".to_string(),
        },
        registry: None,
        dependencies: map,
    }
}

#[test]
fn gate_g_e3_pubgrub_version_ordering_and_diamond_conflict() {
    let mut packages = BTreeMap::new();
    packages.insert(
        "core".to_string(),
        vec![
            dummy_entry("core", "0.9.0", vec![], vec![]),
            dummy_entry("core", "0.10.0", vec![], vec![]),
            dummy_entry("core", "1.0", vec![], vec![]),
            dummy_entry("core", "1.0.0.9000", vec![], vec![]),
            dummy_entry("core", "1.10.0", vec![], vec![]),
        ],
    );
    packages.insert(
        "left".to_string(),
        vec![dummy_entry("left", "1.0.0", vec!["core (< 1.0.0)"], vec![])],
    );
    packages.insert(
        "right".to_string(),
        vec![dummy_entry(
            "right",
            "1.0.0",
            vec!["core (>= 1.0.0)"],
            vec![],
        )],
    );
    packages.insert(
        "compat".to_string(),
        vec![dummy_entry(
            "compat",
            "1.0.0",
            vec!["core (>= 0.10.0, < 1.10.0)"],
            vec![],
        )],
    );
    let idx = RegistryIndex {
        registry_version: 1,
        packages,
    };

    // Unconstrained picks 1.10.0 (not lexicographic 0.9.0)
    let (lock_top, _) =
        resolve_manifest_to_lockfile(&manifest_with(&[("core", "*")]), &idx, "http://local")
            .unwrap();
    assert_eq!(lock_top.packages[0].version, "1.10.0");

    // Range >= 0.10.0, < 1.10.0 picks 1.0.0.9000
    let (lock_rng, _) =
        resolve_manifest_to_lockfile(&manifest_with(&[("compat", "*")]), &idx, "http://local")
            .unwrap();
    let core_ver = lock_rng
        .packages
        .iter()
        .find(|p| p.name == "core")
        .unwrap()
        .version
        .as_str();
    assert_eq!(core_ver, "1.0.0.9000");

    // Diamond conflict fails with PubGrub explanation naming left, right, core
    let err = resolve_manifest_to_lockfile(
        &manifest_with(&[("left", "*"), ("right", "*")]),
        &idx,
        "http://local",
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("left") && err.contains("right") && err.contains("core"),
        "expected PubGrub diamond conflict explanation, got:\n{err}"
    );
}

#[test]
fn gate_g_e3_linking_to_topological_install_and_cas_0700() {
    let tmp = tempfile::tempdir().unwrap();
    let mirror = tmp.path().join("mirror");
    let proj = tmp.path().join("proj");
    let cas_dir = tmp.path().join("cas");
    fs::create_dir_all(&proj).unwrap();

    // z.dep provides header <z_dep_magic.h>; alphabetically AFTER a.dep!
    let z_tb = build_tar_gz(&[
        (
            "z.dep/DESCRIPTION",
            b"Package: z.dep\nVersion: 0.1.0\nTitle: Z\nLicense: MIT\n",
        ),
        ("z.dep/NAMESPACE", b"export(z_fn)\n"),
        ("z.dep/R/z.R", b"z_fn <- function() 1L\n"),
        (
            "z.dep/inst/include/z_dep_magic.h",
            b"#define Z_DEP_MAGIC 42\n",
        ),
    ]);
    // a.dep has LinkingTo: z.dep and C code including <z_dep_magic.h>
    let a_c = br#"#include <R.h>
#include <Rinternals.h>
#include <z_dep_magic.h>
SEXP C_a_magic(void) { return Rf_ScalarInteger(Z_DEP_MAGIC); }
"#;
    let a_tb = build_tar_gz(&[
        (
            "a.dep/DESCRIPTION",
            b"Package: a.dep\nVersion: 0.1.0\nTitle: A\nLicense: MIT\nLinkingTo: z.dep\nNeedsCompilation: yes\n",
        ),
        ("a.dep/NAMESPACE", b"useDynLib(a.dep)\nexport(a_magic)\n"),
        ("a.dep/R/a.R", b"a_magic <- function() .Call(\"C_a_magic\")\n"),
        ("a.dep/src/a.c", a_c),
    ]);

    let mut packages = BTreeMap::new();
    packages.insert(
        "a.dep".to_string(),
        vec![make_index_entry(
            &mirror,
            "a.dep",
            "0.1.0",
            vec![],
            vec!["z.dep".to_string()],
            &a_tb,
        )],
    );
    packages.insert(
        "z.dep".to_string(),
        vec![make_index_entry(
            &mirror,
            "z.dep",
            "0.1.0",
            vec![],
            vec![],
            &z_tb,
        )],
    );
    let idx = RegistryIndex {
        registry_version: 1,
        packages,
    };
    fs::write(mirror.join("index.json"), serde_json::to_vec(&idx).unwrap()).unwrap();

    let manifest = manifest_with(&[("a.dep", "*")]);
    let (lock, ordered) =
        resolve_manifest_to_lockfile(&manifest, &idx, &format!("file://{}", mirror.display()))
            .unwrap();
    // Topological order MUST put z.dep before a.dep
    let names: Vec<&str> = ordered.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["z.dep", "a.dep"]);
    fs::write(proj.join("xr.lock"), lock.to_toml_pretty().unwrap()).unwrap();

    let client = XranClient::new(&format!("file://{}", mirror.display())).unwrap();
    let cas = CasStore::new(&cas_dir);
    for pkg in &ordered {
        client.download_into_cas(&cas, pkg).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&cas_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "CAS root must be 0700 (got {mode:o})");
    }

    materialize_offline_library(&proj, &cas, None).unwrap();
    if let Some(rscript) = xr_worker::find_rscript_bin() {
        let rep = compile_materialized_r_library(&proj, &lock).unwrap();
        assert_eq!(rep.compiled_count, 2);
        let r_lib = rep.r_lib_dir.to_string_lossy().replace('\\', "/");
        let out = Command::new(rscript)
            .args([
                "--vanilla",
                "-e",
                &format!(".libPaths(c(\"{r_lib}\", .libPaths())); library(a.dep); stopifnot(a_magic() == 42L)"),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "Rscript LinkingTo check failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[test]
fn gate_g_e3_cas_gzip_bomb_aborted_under_50ms() {
    let huge = vec![0u8; 80 * 1024 * 1024];
    let mut tar_buf = Vec::new();
    {
        let mut builder = Builder::new(&mut tar_buf);
        append_tar_file(&mut builder, "bomb/big.bin", &huge);
        builder.finish().unwrap();
    }
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&tar_buf).unwrap();
    let bomb = gz.finish().unwrap();
    let sha = hex::encode(Sha256::digest(&bomb));

    let tmp = tempfile::tempdir().unwrap();
    let cas = CasStore::new(tmp.path().join("cas"));
    let t0 = Instant::now();
    let err = cas
        .ingest_tarball("bomb", "0.1.0", &bomb, &sha, "noarch")
        .unwrap_err();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(50),
        "CAS gzip-bomb abort took {:?}: {err}",
        elapsed
    );
    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[test]
fn gate_g_e3_cold_install_22_seeds() {
    let tmp = tempfile::tempdir().unwrap();
    let mirror = tmp.path().join("mirror");
    let proj = tmp.path().join("proj");
    let cas_dir = tmp.path().join("cas");
    fs::create_dir_all(&proj).unwrap();

    let ws_seeds = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .map(|ws| ws.join("xran-devel").join("seed-packages"));

    let mut packages: BTreeMap<String, Vec<RegistryPackageVersion>> = BTreeMap::new();
    let mut root_deps = Vec::new();

    if let Some(ref sdir) = ws_seeds
        && sdir.is_dir()
    {
        let mut tbs: Vec<PathBuf> = fs::read_dir(sdir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("gz"))
            .collect();
        tbs.sort();
        for tb in tbs {
            let bytes = fs::read(&tb).unwrap();
            let fname = tb.file_name().unwrap().to_string_lossy();
            let (pkg_name, rest) = fname.split_once('_').unwrap();
            let ver = rest.strip_suffix(".tar.gz").unwrap();
            let entry = make_index_entry(&mirror, pkg_name, ver, vec![], vec![], &bytes);
            packages.insert(pkg_name.to_string(), vec![entry]);
            root_deps.push((pkg_name.to_string(), "*".to_string()));
        }
    } else {
        for i in 0..22 {
            let pkg_name = format!("seed{i:02}.xr");
            let desc = format!("Package: {pkg_name}\nVersion: 0.1.0\nTitle: Seed\nLicense: MIT\n");
            let bytes = build_tar_gz(&[
                (&format!("{pkg_name}/DESCRIPTION"), desc.as_bytes()),
                (&format!("{pkg_name}/NAMESPACE"), b"export(sfn)\n"),
                (&format!("{pkg_name}/R/s.R"), b"sfn <- function() 1L\n"),
            ]);
            let entry = make_index_entry(&mirror, &pkg_name, "0.1.0", vec![], vec![], &bytes);
            packages.insert(pkg_name.clone(), vec![entry]);
            root_deps.push((pkg_name, "*".to_string()));
        }
    }
    let expected_seeds = packages.len();
    assert!(
        expected_seeds >= 22,
        "expected >= 22 seeds, got {expected_seeds}"
    );

    let idx = RegistryIndex {
        registry_version: 1,
        packages,
    };
    fs::write(mirror.join("index.json"), serde_json::to_vec(&idx).unwrap()).unwrap();

    let dep_refs: Vec<(&str, &str)> = root_deps
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let manifest = manifest_with(&dep_refs);
    let url = format!("file://{}", mirror.display());
    let (lock, ordered) = resolve_manifest_to_lockfile(&manifest, &idx, &url).unwrap();
    assert_eq!(ordered.len(), expected_seeds);
    fs::write(proj.join("xr.lock"), lock.to_toml_pretty().unwrap()).unwrap();

    let client = XranClient::new(&url).unwrap();
    let cas = CasStore::new(&cas_dir);
    for pkg in &ordered {
        client.download_into_cas(&cas, pkg).unwrap();
    }
    let mat = materialize_offline_library(&proj, &cas, None).unwrap();
    assert_eq!(mat.materialized_packages.len(), expected_seeds);
    cas.unfreeze_cas_for_cleanup().unwrap();
}
