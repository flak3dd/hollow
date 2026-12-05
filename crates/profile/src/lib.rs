//! Profile lifecycle and on-disk layout.
//!
//! # Layout
//!
//! ```text
//! <data_root>/
//!   hollow.db
//!   profiles/<profile_uuid>/
//!     manifest.json     <- versioned, the only file we own
//!     data/             <- the engine's --user-data-dir
//! ```
//!
//! The engine treats `data/` as opaque. We never read or write inside it: it is
//! the engine's to manage, and reaching into it is how profile state gets
//! corrupted. Everything we persist about a profile lives in `manifest.json`.

mod archive;
mod branding;
mod engine;
mod manager;
mod prefs;

pub use archive::{
    export, export_with, inspect, inspect_with, unpack, unpack_with, ArchiveError, Inspected,
    Limits,
};
pub use branding::{brand, bundle_of, display_name, BrandStamp, Branded, STAMP_FILE};
pub use engine::{
    Engine, EngineError, EngineKind, HollowEngineManifest, LaunchOptions, HOLLOW_ENGINE_MARKER,
    HOST_RESOLVER_RULES,
};
pub use manager::{
    fingerprint_spec_path_at, write_fingerprint_spec_at, ProfileError, ProfileManager,
};
pub use prefs::{
    apply_download_prefs, apply_fingerprint_prefs, apply_homepage_prefs, apply_window_prefs,
    fit_profile_window_size, resolve_profile_work_area,
};

use serde::{Deserialize, Serialize};

/// Bumped whenever the manifest shape changes incompatibly.
pub const MANIFEST_VERSION: u32 = 1;

/// The persisted form of a profile's own configuration.
///
/// Distinct from [`hollow_core::Profile`], which is the in-memory domain type.
/// The manifest is a versioned on-disk format and must stay stable even if the
/// domain type evolves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub manifest_version: u32,
    pub profile: hollow_core::Profile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<hollow_core::GeoIdentity>,
}

impl Manifest {
    pub fn new(profile: hollow_core::Profile, identity: Option<hollow_core::GeoIdentity>) -> Self {
        Self {
            manifest_version: MANIFEST_VERSION,
            profile,
            identity,
        }
    }
}

/// Minimal probe for reading just the manifest version.
///
/// Separate from [`Manifest`] so a version check cannot fail because of
/// unknown or ill-typed fields in the rest of the document.
#[derive(serde::Deserialize)]
pub(crate) struct ManifestVersion {
    manifest_version: u32,
}

impl ManifestVersion {
    pub fn get(&self) -> u32 {
        self.manifest_version
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_round_trips() {
        let p = hollow_core::Profile::new("alpha".into()).unwrap();
        let m = Manifest::new(p, None);
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), m);
    }

    #[test]
    fn manifest_tolerates_absent_optional_sections() {
        let json = r##"{"manifest_version":1,"profile":{"id":"00000000-0000-0000-0000-000000000000","name":"x","color":"#adb1eb","geometry":{"max_width":1,"max_height":1},"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}}"##;
        assert!(serde_json::from_str::<Manifest>(json).is_ok());
    }
}
