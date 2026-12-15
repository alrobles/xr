//! xr package management: `xr.toml` manifests, canonical `xr.lock`, and a
//! verified content-addressable store (CAS) for package tarballs.

pub mod cas;
pub mod library;
pub mod lockfile;
pub mod manifest;
pub mod r_metadata;

pub use cas::{CasEntry, CasStore, CasVerification};
pub use library::{
    LibraryMaterializeReport, MaterializedPackageEntry, discover_library_exports,
    materialize_offline_library,
};
pub use lockfile::{LockedPackage, XrLockfile};
pub use manifest::{DependencySpec, ProjectSection, XrProjectManifest};
pub use r_metadata::{BASE_R_PACKAGES, DescriptionFile, NamespaceFile, resolve_r_source_files};
