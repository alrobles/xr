//! Sprint 2B: `xr.toml` manifest, canonical `xr.lock`, and anti-poisoning CAS.

use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::path::Path;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::Digest;
use tempfile::TempDir;
use xr_pkg::cas::CasStore;
use xr_pkg::manifest::{DependencySpec, XrProjectManifest};
use xr_pkg::{LockedPackage, XrLockfile};

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(data))
}

fn locked(name: &str, version: &str, sha: &str) -> LockedPackage {
    LockedPackage {
        name: name.to_owned(),
        version: version.to_owned(),
        source: None,
        source_tarball_sha256: sha.to_owned(),
        d_xr_sha256: None,
        tree_sha256: None,
        audit_sha256: None,
        signer_pubkey: None,
        ed25519_signature: None,
    }
}

#[test]
fn manifest_parses_project_and_dependency_kinds() {
    let text = r#"
[project]
name = "demo"
version = "0.1.0"
r_version = "4.5.1"

[dependencies]
ggplot2 = { version = "3.5.1" }
revdep = { url = "https://example.org/revdep.git", rev = "0123abcd" }
helper = { path = "vendor/helper" }
"#;
    let manifest = XrProjectManifest::from_toml_str(text).unwrap();
    assert_eq!(manifest.project.name, "demo");
    assert_eq!(manifest.project.r_version, "4.5.1");
    assert_eq!(
        manifest.dependencies["ggplot2"],
        DependencySpec::Cran {
            version: "3.5.1".to_owned()
        }
    );
    assert_eq!(
        manifest.dependencies["revdep"],
        DependencySpec::Git {
            url: "https://example.org/revdep.git".to_owned(),
            rev: "0123abcd".to_owned(),
        }
    );
    assert_eq!(
        manifest.dependencies["helper"],
        DependencySpec::Path {
            path: "vendor/helper".to_owned()
        }
    );

    let pretty = manifest.to_toml_pretty().unwrap();
    let reparsed = XrProjectManifest::from_toml_str(&pretty).unwrap();
    assert_eq!(reparsed, manifest);
}

#[test]
fn lockfile_canonicalizes_and_validates() {
    let sha_a = "a".repeat(64);
    let sha_b = "b".repeat(64);
    let sha_c = "c".repeat(64);

    let mut lock = XrLockfile {
        lock_version: 1,
        packages: vec![
            locked("zeta", "3.0.0", &sha_c),
            locked("beta", "2.0.0", &sha_b),
            locked("alpha", "1.0.0", &sha_a),
        ],
    };
    lock.packages[2].d_xr_sha256 = Some(sha_b.clone());
    lock.packages[0].source = Some("cran".to_owned());

    let out = lock.to_toml_pretty().unwrap();
    let p_1 = out.find("version = \"1.0.0\"").unwrap();
    let p_2 = out.find("version = \"2.0.0\"").unwrap();
    let p_3 = out.find("version = \"3.0.0\"").unwrap();
    assert!(
        p_1 < p_2 && p_2 < p_3,
        "packages not canonically sorted:\n{out}"
    );

    let parsed = XrLockfile::from_toml_str(&out).unwrap();
    parsed.validate().unwrap();
    assert!(!out.contains("abi_fingerprint"));

    // canonicalize sorts by (name, version): same name, ascending version.
    let mut tie = XrLockfile {
        lock_version: 1,
        packages: vec![
            locked("pkg", "2.0.0", &sha_b),
            locked("pkg", "1.0.0", &sha_a),
        ],
    };
    tie.canonicalize();
    assert_eq!(tie.packages[0].version, "1.0.0");
    assert_eq!(tie.packages[1].version, "2.0.0");

    // Rejections.
    let mut bad = parsed.clone();
    bad.packages[0].source_tarball_sha256 = "abcd".to_owned();
    assert!(bad.validate().is_err(), "short sha256 accepted");

    let mut bad = parsed.clone();
    bad.packages[0].source_tarball_sha256 = "A".repeat(64);
    assert!(bad.validate().is_err(), "uppercase sha256 accepted");

    let mut bad = parsed.clone();
    bad.packages[0].source_tarball_sha256 = "g".repeat(64);
    assert!(bad.validate().is_err(), "non-hex sha256 accepted");

    let mut bad = parsed.clone();
    bad.packages[0].d_xr_sha256 = Some("short".to_owned());
    assert!(bad.validate().is_err(), "bad d_xr_sha256 accepted");

    let mut bad = parsed.clone();
    bad.packages.push(locked("alpha", "9.9.9", &sha_a));
    assert!(bad.validate().is_err(), "duplicate package name accepted");

    let mut bad = parsed.clone();
    bad.packages[0].name.clear();
    assert!(bad.validate().is_err(), "empty name accepted");

    let mut bad = parsed.clone();
    bad.lock_version = 2;
    assert!(bad.validate().is_err(), "lock_version != 1 accepted");

    // abi_fingerprint is not part of the xr.lock schema.
    let with_abi = format!(
        "lock_version = 1\n\n[[packages]]\nname = \"a\"\nversion = \"1.0.0\"\nsource_tarball_sha256 = \"{sha_a}\"\nabi_fingerprint = \"deadbeef\"\n"
    );
    assert!(XrLockfile::from_toml_str(&with_abi).is_err());
}

fn build_tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut raw = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut raw);
        for (name, data) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, *name, *data).unwrap();
        }
        builder.finish().unwrap();
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&raw).unwrap();
    encoder.finish().unwrap()
}

fn sample_tar_gz() -> Vec<u8> {
    build_tar_gz(&[
        ("DESCRIPTION", b"Package: demo\nVersion: 0.1.0\n".as_slice()),
        ("R/demo.R", b"demo <- function() 1\n".as_slice()),
        ("man/demo.Rd", b"\\name{demo}\n".as_slice()),
    ])
}

#[cfg(unix)]
fn assert_frozen_tree(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let mode = entry.metadata().unwrap().permissions().mode();
            if entry.file_type().unwrap().is_dir() {
                assert_eq!(mode & 0o777, 0o555, "dir not frozen: {}", path.display());
                stack.push(path);
            } else {
                assert_eq!(mode & 0o777, 0o444, "file not frozen: {}", path.display());
            }
        }
    }
}

#[test]
fn cas_ingest_verify_and_permissions() {
    let tmp = TempDir::new().unwrap();
    let cas = CasStore::new(tmp.path().join("cas"));

    let tgz = sample_tar_gz();
    let sha = sha256_hex(&tgz);
    let entry = cas
        .ingest_tarball("demo", "0.1.0", &tgz, &sha, "abi-fingerprint-x")
        .unwrap();

    assert_eq!(entry.package, "demo");
    assert_eq!(entry.version, "0.1.0");
    assert_eq!(entry.tarball_sha256, sha);
    assert_eq!(entry.abi_fingerprint, "abi-fingerprint-x");
    assert!(entry.entry_dir.is_dir());
    assert!(entry.entry_dir.join(".xr-cas-meta.toml").is_file());

    #[cfg(unix)]
    assert_frozen_tree(&entry.entry_dir);

    let verification = cas.verify_entry(&sha).unwrap();
    assert_eq!(verification.entry_dir, entry.entry_dir);
    assert_eq!(verification.tree_sha256, entry.tree_sha256);
    assert_eq!(verification.file_count, 3);

    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[test]
fn cas_rejects_wrong_and_malformed_sha256() {
    let tmp = TempDir::new().unwrap();
    let cas = CasStore::new(tmp.path().join("cas"));
    let tgz = sample_tar_gz();
    let sha = sha256_hex(&tgz);

    let wrong = "0".repeat(64);
    assert!(
        cas.ingest_tarball("demo", "0.1.0", &tgz, &wrong, "abi")
            .is_err()
    );
    assert!(
        cas.ingest_tarball("demo", "0.1.0", &tgz, "tooshort", "abi")
            .is_err()
    );

    // Nothing was published for the real digest.
    let entry_dir = tmp
        .path()
        .join("cas")
        .join("sha256")
        .join(&sha[..2])
        .join(&sha);
    assert!(!entry_dir.exists());

    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[test]
fn cas_link_into_library_materializes_package() {
    let tmp = TempDir::new().unwrap();
    let cas = CasStore::new(tmp.path().join("cas"));

    let tgz = sample_tar_gz();
    let sha = sha256_hex(&tgz);
    cas.ingest_tarball("demo", "0.1.0", &tgz, &sha, "abi")
        .unwrap();

    let library = tmp.path().join(".xr").join("library");
    let dest = cas.link_into_library(&sha, &library, "demo").unwrap();
    assert_eq!(dest, library.join("demo"));
    assert_eq!(
        fs::read(dest.join("R").join("demo.R")).unwrap(),
        b"demo <- function() 1\n"
    );
    assert!(dest.join("DESCRIPTION").is_file());
    assert!(dest.join("man").join("demo.Rd").is_file());
    // CAS metadata is not materialized into the library.
    assert!(!dest.join(".xr-cas-meta.toml").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let cas_file = tmp
            .path()
            .join("cas")
            .join("sha256")
            .join(&sha[..2])
            .join(&sha)
            .join("DESCRIPTION");
        assert_eq!(
            fs::metadata(&cas_file).unwrap().ino(),
            fs::metadata(dest.join("DESCRIPTION")).unwrap().ino(),
            "library file is not a hard link to the CAS entry"
        );
    }

    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[test]
fn cas_detects_same_uid_poisoning() {
    let tmp = TempDir::new().unwrap();
    let cas = CasStore::new(tmp.path().join("cas"));

    let tgz = sample_tar_gz();
    let sha = sha256_hex(&tgz);
    let entry = cas
        .ingest_tarball("demo", "0.1.0", &tgz, &sha, "abi")
        .unwrap();

    let target = entry.entry_dir.join("DESCRIPTION");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    }
    #[cfg(not(unix))]
    #[allow(clippy::permissions_set_readonly_false)]
    {
        let mut perms = fs::metadata(&target).unwrap().permissions();
        perms.set_readonly(false);
        fs::set_permissions(&target, perms).unwrap();
    }
    let mut data = fs::read(&target).unwrap();
    data[0] ^= 0xFF;
    fs::write(&target, &data).unwrap();

    let err = cas.verify_entry(&sha).unwrap_err();
    assert!(
        err.to_string().contains("cache poisoning"),
        "verify_entry did not report poisoning: {err}"
    );

    let library = tmp.path().join(".xr").join("library");
    let err = cas.link_into_library(&sha, &library, "demo").unwrap_err();
    assert!(
        err.to_string().contains("cache poisoning"),
        "link_into_library did not report poisoning: {err}"
    );

    // Even if the attacker restores read-only bits, the flipped byte must
    // still be caught by the digest audit.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o444)).unwrap();
    }
    #[cfg(not(unix))]
    {
        let mut perms = fs::metadata(&target).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&target, perms).unwrap();
    }
    let err = cas.verify_entry(&sha).unwrap_err();
    assert!(
        err.to_string().contains("cache poisoning"),
        "verify_entry missed content mutation: {err}"
    );

    cas.unfreeze_cas_for_cleanup().unwrap();
}

/// Minimal ustar archive containing a single regular file with a raw,
/// unvalidated name — `tar::Builder` refuses `..` paths, so we write the
/// 512-byte header by hand to exercise the CAS-side traversal defense.
fn raw_tar_with_name(name: &str, data: &[u8]) -> Vec<u8> {
    assert!(name.len() <= 100);
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let sum: u32 = header.iter().map(|&b| b as u32).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());

    let mut tar = Vec::with_capacity(2048);
    tar.extend_from_slice(&header);
    tar.extend_from_slice(data);
    tar.resize(512 + data.len().div_ceil(512) * 512, 0);
    tar.resize(tar.len() + 1024, 0);
    tar
}

#[test]
fn cas_rejects_tarball_with_unsafe_paths() {
    let tmp = TempDir::new().unwrap();
    let cas = CasStore::new(tmp.path().join("cas"));

    let tar = raw_tar_with_name("../escape.txt", b"evil");
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&tar).unwrap();
    let tgz = encoder.finish().unwrap();
    let sha = sha256_hex(&tgz);

    assert!(
        cas.ingest_tarball("evil", "0.0.1", &tgz, &sha, "abi")
            .is_err()
    );

    cas.unfreeze_cas_for_cleanup().unwrap();
}
