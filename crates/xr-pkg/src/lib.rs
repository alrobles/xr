//! xr package management: `xr.toml` manifests, canonical `xr.lock`, and a
//! verified content-addressable store (CAS) for package tarballs.

pub mod cas;
pub mod library;
pub mod lockfile;
pub mod manifest;
pub mod pkg_stubs;
pub mod porter;
pub mod r_install;
pub mod r_metadata;
pub mod registry;
pub mod resolver;

pub use cas::{CasEntry, CasStore, CasVerification};
pub use library::{
    LibraryMaterializeReport, MaterializedPackageEntry, discover_library_exports,
    load_materialized_library_stubs, materialize_offline_library,
};
pub use lockfile::{LockedPackage, XrLockfile};
pub use manifest::{DependencySpec, ProjectSection, RegistryConfig, XrProjectManifest};
pub use pkg_stubs::{
    PackageStubReport, generate_package_d_xr_stub, verify_s2_d_xr_parity,
    verify_s2_tarball_d_xr_parity, write_package_d_xr_stub,
};
pub use porter::{PortReport, port_r_package};
pub use r_install::{RLibCompileReport, compile_materialized_r_library};
pub use r_metadata::{
    BASE_R_PACKAGES, DescriptionFile, NamespaceFile, NamespaceUseDynLib, resolve_r_source_files,
};
pub use registry::{
    RegistryIndex, RegistryPackageVersion, XranClient, build_dual_xran_tarball, default_cas_dir,
    ensure_pkg_allowed, normalize_pkg_query, resolve_manifest_to_lockfile,
};
