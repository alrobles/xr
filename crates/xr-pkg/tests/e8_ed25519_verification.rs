use std::collections::BTreeMap;
use std::fs;

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use xr_pkg::{
    CasStore, DependencySpec, ProjectSection, RegistryConfig, RegistryIndex,
    RegistryPackageVersion, XrLockfile, XrProjectManifest, XranClient, build_dual_xran_tarball,
    resolve_manifest_to_lockfile,
};

#[test]
fn ed25519_end_to_end_verification_and_tamper_rejection() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg_src = tmp.path().join("signedpkg");
    fs::create_dir_all(pkg_src.join("R")).unwrap();
    fs::write(
        pkg_src.join("DESCRIPTION"),
        "Package: signedpkg.xr\nTitle: Signed Demo\nVersion: 0.1.0\nDescription: Ed25519 test.\nLicense: MIT\n",
    )
    .unwrap();
    fs::write(pkg_src.join("NAMESPACE"), "export(hello)\n").unwrap();
    fs::write(
        pkg_src.join("R/hello.xr"),
        "hello <- function(x: Numeric): Numeric { x + 1 }\n",
    )
    .unwrap();

    let (name, version, tb_bytes) = build_dual_xran_tarball(&pkg_src).unwrap();
    let tarball_sha = hex::encode(Sha256::digest(&tb_bytes));

    // Ingest into a scratch CAS first to get the exact canonical tree_sha256.
    let scratch_cas = CasStore::new(tmp.path().join("scratch_cas"));
    let scratch_tb = tmp.path().join("scratch.tar.gz");
    fs::write(&scratch_tb, &tb_bytes).unwrap();
    let tree_sha = scratch_cas
        .ingest_tarball_file(&name, &version, &scratch_tb, "noarch")
        .unwrap()
        .tree_sha256;
    let audit_sha = hex::encode(Sha256::digest(b"audit-ok"));

    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let verifying_key = signing_key.verifying_key();
    let pk_bytes = verifying_key.to_bytes();
    let pk_hex = hex::encode(pk_bytes);

    let payload = format!("xran-ed25519-v1:{name}:{version}:{tarball_sha}:{tree_sha}:{audit_sha}");
    let sig = signing_key.sign(payload.as_bytes());
    let sig_hex = hex::encode(sig.to_bytes());

    let mirror = tmp.path().join("mirror");
    let cas_rel = format!("cas/{tarball_sha}.tar.gz");
    fs::create_dir_all(mirror.join("cas")).unwrap();
    fs::write(mirror.join(&cas_rel), &tb_bytes).unwrap();

    let signed_entry = RegistryPackageVersion {
        name: name.clone(),
        cli_alias: "signedpkg-xr".to_string(),
        version: version.clone(),
        title: "Signed Demo".to_string(),
        license: "MIT".to_string(),
        needs_compilation: "no".to_string(),
        depends: Vec::new(),
        imports: Vec::new(),
        suggests: Vec::new(),
        linking_to: Vec::new(),
        tarball_sha256: tarball_sha.clone(),
        tree_sha256: tree_sha.clone(),
        d_xr_sha256: None,
        tarball_path: cas_rel,
        stub_path: None,
        size_bytes: tb_bytes.len() as u64,
        audit_sha256: Some(audit_sha.clone()),
        signing_payload: Some(payload),
        signer_pubkey_hex: Some(pk_hex.clone()),
        signature_hex: Some(sig_hex.clone()),
    };

    let mut packages = BTreeMap::new();
    packages.insert(name.clone(), vec![signed_entry.clone()]);
    let index = RegistryIndex {
        registry_version: 1,
        packages,
    };

    let manifest = XrProjectManifest {
        project: ProjectSection {
            name: "consumer".to_string(),
            version: "0.1.0".to_string(),
            r_version: "4.3.3".to_string(),
        },
        registry: Some(RegistryConfig::Table {
            url: Some(format!("file://{}", mirror.display())),
            trusted_pubkey: Some(pk_hex.clone()),
        }),
        dependencies: BTreeMap::from([(name.clone(), DependencySpec::Simple(version.clone()))]),
    };

    // Manifest roundtrip with [registry] table
    let toml_s = manifest.to_toml_pretty().unwrap();
    let parsed_manifest = XrProjectManifest::from_toml_str(&toml_s).unwrap();
    assert_eq!(
        parsed_manifest
            .registry
            .as_ref()
            .and_then(|r| r.trusted_pubkey()),
        Some(pk_hex.as_str())
    );

    let (lock, resolved) =
        resolve_manifest_to_lockfile(&manifest, &index, &format!("file://{}", mirror.display()))
            .unwrap();
    lock.validate().unwrap();
    assert_eq!(
        lock.packages[0].tree_sha256.as_deref(),
        Some(tree_sha.as_str())
    );
    assert_eq!(
        lock.packages[0].audit_sha256.as_deref(),
        Some(audit_sha.as_str())
    );
    assert_eq!(
        lock.packages[0].signer_pubkey.as_deref(),
        Some(pk_hex.as_str())
    );
    assert_eq!(
        lock.packages[0].ed25519_signature.as_deref(),
        Some(sig_hex.as_str())
    );

    let cas = CasStore::new(tmp.path().join("cas"));
    let client = XranClient::new(&format!("file://{}", mirror.display()))
        .unwrap()
        .with_trusted_pubkey(Some(pk_bytes));
    client.download_into_cas(&cas, &resolved[0]).unwrap();

    // 1) Unsigned entry rejected when trusted_pubkey is set
    let mut unsigned = signed_entry.clone();
    unsigned.signature_hex = None;
    let err = client.download_into_cas(&cas, &unsigned).unwrap_err();
    assert!(err.to_string().contains("unsigned"), "got: {err}");

    // 2) Untrusted signer rejected
    let other_key = SigningKey::from_bytes(&[9u8; 32]);
    let mut wrong_signer = signed_entry.clone();
    wrong_signer.signer_pubkey_hex = Some(hex::encode(other_key.verifying_key().to_bytes()));
    let err = client.download_into_cas(&cas, &wrong_signer).unwrap_err();
    assert!(
        err.to_string().contains("does not match trusted"),
        "got: {err}"
    );

    // 3) Tampered signature rejected
    let mut bad_sig = signed_entry.clone();
    bad_sig.signature_hex = Some("00".repeat(64));
    let err = client.download_into_cas(&cas, &bad_sig).unwrap_err();
    assert!(
        err.to_string().contains("verification failed"),
        "got: {err}"
    );

    // 4) Tampered tree_sha256 rejected on CAS hit
    let mut bad_tree = signed_entry.clone();
    bad_tree.tree_sha256 = "f".repeat(64);
    let bad_payload = format!(
        "xran-ed25519-v1:{name}:{version}:{tarball_sha}:{}:{audit_sha}",
        bad_tree.tree_sha256
    );
    bad_tree.signing_payload = Some(bad_payload.clone());
    bad_tree.signature_hex = Some(hex::encode(
        signing_key.sign(bad_payload.as_bytes()).to_bytes(),
    ));
    let err = client.download_into_cas(&cas, &bad_tree).unwrap_err();
    assert!(
        err.to_string().contains("tree_sha256 mismatch"),
        "got: {err}"
    );

    // 5) Tampered lockfile rejected by XrLockfile::validate()
    let mut tampered_lock: XrLockfile = lock.clone();
    tampered_lock.packages[0].version = "9.9.9".to_string();
    let err = tampered_lock.validate().unwrap_err();
    assert!(
        err.to_string().contains("verification failed"),
        "got: {err}"
    );
}
