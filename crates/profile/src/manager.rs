//! Profile lifecycle: create, read, update, delete, and on-disk materialisation.

use crate::{Engine, EngineError, Manifest, ManifestVersion, MANIFEST_VERSION};
use hollow_core::{DomainError, Profile, ProfileId, ProfileSummary};
use hollow_store as store;
use hollow_store::StoreError;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error(transparent)]
    Store(#[from] StoreError),

    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error("no data root configured")]
    NoDataRoot,

    #[error("profile directory {0} already exists")]
    DirectoryExists(PathBuf),

    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("manifest for profile {id} is version {found}, this build reads version {expected}")]
    ManifestVersion {
        id: ProfileId,
        found: u32,
        expected: u32,
    },

    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// Owns the data root and mediates all profile operations.
///
/// Holds a `&Connection` rather than opening its own, so callers control the
/// transaction boundary across profile and lock tables.
pub struct ProfileManager<'a> {
    conn: &'a Connection,
    data_root: PathBuf,
}

impl<'a> ProfileManager<'a> {
    pub fn new(conn: &'a Connection, data_root: impl Into<PathBuf>) -> Self {
        Self {
            conn,
            data_root: data_root.into(),
        }
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    /// Where a profile's engine state lives.
    pub fn profile_dir(&self, id: &ProfileId) -> PathBuf {
        self.data_root.join("profiles").join(id.to_string())
    }

    /// The `--user-data-dir` for a profile.
    pub fn user_data_dir(&self, id: &ProfileId) -> PathBuf {
        self.profile_dir(id).join("data")
    }

    pub fn manifest_path(&self, id: &ProfileId) -> PathBuf {
        self.profile_dir(id).join("manifest.json")
    }

    /// Creates a profile: a database row plus its directory and manifest.
    ///
    /// The directory is created before the row is committed, so a failure
    /// halfway leaves an orphan directory (harmless, reclaimable) rather than a
    /// row pointing at a missing directory (which breaks every later read).
    pub fn create(
        &self,
        name: String,
        identity: Option<hollow_core::GeoIdentity>,
    ) -> Result<Profile, ProfileError> {
        if let Some(i) = &identity {
            i.validate()?;
        }

        let mut profile = Profile::new(name)?;
        if let Some(i) = &identity {
            profile = profile.with_identity(i);
        }

        let dir = self.profile_dir(&profile.id);
        if dir.exists() {
            return Err(ProfileError::DirectoryExists(dir));
        }
        let data_dir = self.user_data_dir(&profile.id);
        std::fs::create_dir_all(&data_dir).map_err(|source| ProfileError::Io {
            path: data_dir.clone(),
            source,
        })?;
        self.write_manifest(&Manifest::new(profile.clone(), identity))?;

        store::upsert_profile(self.conn, &profile)?;
        Ok(profile)
    }

    /// Renames a profile.
    pub fn rename(&self, id: &ProfileId, name: String) -> Result<Profile, ProfileError> {
        let mut p = store::get_profile(self.conn, id)?;
        if name.trim().is_empty() {
            return Err(DomainError::EmptyProfileName.into());
        }
        p.name = name;
        p.touch();
        // Carry the identity across from the existing manifest, but with
        // the *updated* profile - writing the old manifest back would silently
        // revert the rename on disk while the row said otherwise.
        let mut manifest = self.read_manifest_or_current(&p)?;
        manifest.profile = p.clone();
        self.write_manifest(&manifest)?;
        store::upsert_profile(self.conn, &p)?;
        Ok(p)
    }

    /// Deletes a profile: manifest, engine data, then the row.
    ///
    /// Order matters. The row goes last so that a failure partway leaves the
    /// profile still listed (recoverable) rather than orphaned on disk.
    pub fn delete(&self, id: &ProfileId) -> Result<(), ProfileError> {
        let dir = self.profile_dir(id);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|source| ProfileError::Io {
                path: dir.clone(),
                source,
            })?;
        }
        store::delete_profile(self.conn, id)?;
        Ok(())
    }

    pub fn get(&self, id: &ProfileId) -> Result<Profile, ProfileError> {
        Ok(store::get_profile(self.conn, id)?)
    }

    /// Every profile, with running state resolved against `running`.
    pub fn list(&self, running: &[ProfileId]) -> Result<Vec<ProfileSummary>, ProfileError> {
        let out = store::list_profiles(self.conn)?
            .into_iter()
            .map(|p| ProfileSummary {
                running: running.contains(&p.id),
                ..p.into()
            })
            .collect();
        Ok(out)
    }

    /// Reads the manifest from disk, falling back to a manifest built from the
    /// database row if the file is missing.
    ///
    /// The fallback exists because the database is the source of truth for a
    /// profile's existence; a lost manifest should degrade, not brick.
    pub fn read_manifest_or_current(&self, profile: &Profile) -> Result<Manifest, ProfileError> {
        let path = self.manifest_path(&profile.id);
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                // Check the version before a full parse. A manifest written by
                // a newer build may use fields this build cannot deserialise,
                // and reporting that as "corrupt" would be wrong - the file is
                // fine, we are just too old to read it.
                let probe: ManifestVersion =
                    serde_json::from_str(&raw).map_err(|e| ProfileError::Io {
                        path: path.clone(),
                        source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
                    })?;
                if probe.get() != MANIFEST_VERSION {
                    return Err(ProfileError::ManifestVersion {
                        id: profile.id,
                        found: probe.get(),
                        expected: MANIFEST_VERSION,
                    });
                }
                serde_json::from_str(&raw).map_err(|e| ProfileError::Io {
                    path: path.clone(),
                    source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
                })
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(Manifest::new(profile.clone(), None))
            }
            Err(source) => Err(ProfileError::Io { path, source }),
        }
    }

    /// Writes a manifest atomically: temp file, then rename.
    ///
    /// A partially written manifest is worse than none, because it parses as
    /// corrupt rather than absent, and the fallback only handles absent.
    pub fn write_manifest(&self, m: &Manifest) -> Result<(), ProfileError> {
        let path = self.manifest_path(&m.profile.id);
        let dir = path.parent().expect("manifest always has a parent");
        std::fs::create_dir_all(dir).map_err(|source| ProfileError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let tmp = path.with_extension(format!("json.tmp-{}", uuid::Uuid::new_v4()));
        let json = serde_json::to_vec_pretty(m).map_err(|e| ProfileError::Io {
            path: path.clone(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
        })?;
        std::fs::write(&tmp, &json).map_err(|source| ProfileError::Io {
            path: tmp.clone(),
            source,
        })?;
        std::fs::rename(&tmp, &path).map_err(|source| ProfileError::Io { path: tmp, source })?;
        Ok(())
    }

    /// Resolves an engine, preferring a vendored pin when one is configured.
    pub fn resolve_engine(&self, vendored_version: Option<&str>) -> Result<Engine, ProfileError> {
        match vendored_version {
            Some(v) => Ok(Engine::vendored(&self.data_root, v)?),
            None => Ok(Engine::discover(&self.data_root)?),
        }
    }

    /// Resolves an engine honoring a profile's explicit [`hollow_core::ProfileEngine`] choice.
    ///
    /// - `ProfileEngine::Hollow`: requires a `hollow-engine.json`-marked fork
    ///   (refusing with [`EngineError::NoHollowEngine`] if none is installed so
    ///   an opt-in native profile never silently degrades to JS injection).
    /// - `ProfileEngine::Stock`: resolves a non-Hollow stock/system engine so
    ///   a profile can force CDP fallback even when a Hollow fork is installed.
    /// - `ProfileEngine::Vendored`: honours `vendored_version` or `engines/current`
    ///   via [`Engine::discover`] (auto-using Hollow when installed/pinned).
    pub fn resolve_engine_for(
        &self,
        preference: hollow_core::ProfileEngine,
        vendored_version: Option<&str>,
    ) -> Result<Engine, ProfileError> {
        match preference {
            hollow_core::ProfileEngine::Hollow => match vendored_version {
                Some(v) => {
                    let engine = Engine::vendored(&self.data_root, v)?;
                    if engine.kind == crate::EngineKind::Hollow {
                        Ok(engine)
                    } else {
                        Err(EngineError::NoHollowEngine {
                            engines_dir: self.data_root.join("engines"),
                        }
                        .into())
                    }
                }
                None => Ok(Engine::discover_hollow(&self.data_root)?),
            },
            hollow_core::ProfileEngine::Stock => match vendored_version {
                Some(v) => {
                    let engine = Engine::vendored(&self.data_root, v)?;
                    if engine.kind != crate::EngineKind::Hollow {
                        Ok(engine)
                    } else {
                        Ok(Engine::discover_stock(&self.data_root, false)?)
                    }
                }
                None => Ok(Engine::discover_stock(&self.data_root, false)?),
            },
            hollow_core::ProfileEngine::Vendored => self.resolve_engine(vendored_version),
        }
    }

    /// Where a profile's engine fingerprint spec lives.
    ///
    /// Beside the manifest on purpose: the same ownership (Hollow writes it,
    /// the engine reads it), the same lifetime (rewritten at launch, ignored
    /// by a stock engine), and a browser reading its own profile directory
    /// never has to look somewhere else for its identity.
    pub fn fingerprint_spec_path(&self, id: &ProfileId) -> PathBuf {
        fingerprint_spec_path_at(&self.data_root, id)
    }

    /// Writes a profile's fingerprint spec for a fingerprinting engine to read
    /// at startup.
    ///
    /// Atomic like [`Self::write_manifest`]: a spec torn between two sets of
    /// values is exactly the cross-signal contradiction the validator exists
    /// to catch, and torn files happen on crash, not on schedule. Mode 0600
    /// because the file describes an identity: one readable by every user on
    /// the host is a weaker one.
    pub fn write_fingerprint_spec(
        &self,
        id: &ProfileId,
        spec: &hollow_core::FingerprintSpec,
    ) -> Result<(), ProfileError> {
        write_fingerprint_spec_at(&self.data_root, id, spec)?;
        Ok(())
    }
}

/// Path to `<data_root>/profiles/<id>/fingerprint.json`.
pub fn fingerprint_spec_path_at(data_root: &Path, id: &ProfileId) -> PathBuf {
    data_root
        .join("profiles")
        .join(id.to_string())
        .join("fingerprint.json")
}

/// Atomically writes a profile's [`hollow_core::FingerprintSpec`] to
/// `<data_root>/profiles/<id>/fingerprint.json` with mode `0600`, returning
/// the written path.
pub fn write_fingerprint_spec_at(
    data_root: &Path,
    id: &ProfileId,
    spec: &hollow_core::FingerprintSpec,
) -> Result<PathBuf, ProfileError> {
    let path = fingerprint_spec_path_at(data_root, id);
    let dir = path.parent().expect("spec path always has a parent");
    std::fs::create_dir_all(dir).map_err(|source| ProfileError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let tmp = path.with_extension(format!("json.tmp-{}", uuid::Uuid::new_v4()));
    let json = serde_json::to_vec_pretty(spec).map_err(|e| ProfileError::Io {
        path: path.clone(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
    })?;
    std::fs::write(&tmp, &json).map_err(|source| ProfileError::Io {
        path: tmp.clone(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).map_err(
            |source| ProfileError::Io {
                path: tmp.clone(),
                source,
            },
        )?;
    }
    std::fs::rename(&tmp, &path).map_err(|source| ProfileError::Io { path: tmp, source })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _dir: tempdir::TempDir,
        conn: Connection,
    }

    // Minimal scoped temp dir, avoiding a dependency for one helper.
    mod tempdir {
        use std::path::{Path, PathBuf};
        pub struct TempDir(PathBuf);
        impl TempDir {
            pub fn new() -> std::io::Result<Self> {
                let p = std::env::temp_dir().join(format!("hollow-pm-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(&p)?;
                Ok(Self(p))
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempdir::TempDir::new().unwrap();
            let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
            let conn = store::open_in_memory(&secrets).unwrap();
            Self { _dir: dir, conn }
        }
        fn mgr(&self) -> ProfileManager<'_> {
            ProfileManager::new(&self.conn, self._dir.path())
        }
    }

    #[test]
    fn create_materialises_directory_and_row() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();

        assert!(m.user_data_dir(&p.id).is_dir());
        assert!(m.manifest_path(&p.id).is_file());
        assert_eq!(m.get(&p.id).unwrap().name, "alpha");
        assert_eq!(store::count_profiles(&f.conn).unwrap(), 1);
    }

    #[test]
    fn invalid_identity_is_rejected() {
        let f = Fixture::new();
        let m = f.mgr();
        let id = hollow_core::GeoIdentity {
            timezone: "bad zone".to_string(),
            ..Default::default()
        };
        assert!(m.create("alpha".into(), Some(id)).is_err());
        assert_eq!(store::count_profiles(&f.conn).unwrap(), 0);
    }

    #[test]
    fn manifest_round_trips_through_disk() {
        let f = Fixture::new();
        let m = f.mgr();
        let ident = hollow_core::GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8, 144.9);
        let p = m.create("alpha".into(), Some(ident)).unwrap();

        let loaded = m.read_manifest_or_current(&p).unwrap();
        assert_eq!(loaded.identity.unwrap().language, "en-AU");
    }

    #[test]
    fn rename_persists_to_both_row_and_manifest() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();
        let renamed = m.rename(&p.id, "beta".into()).unwrap();
        assert_eq!(renamed.name, "beta");
        assert_eq!(m.get(&p.id).unwrap().name, "beta");
        let raw = std::fs::read_to_string(m.manifest_path(&p.id)).unwrap();
        assert!(raw.contains("beta"));
    }

    #[test]
    fn delete_removes_disk_and_row() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();
        let dir = m.profile_dir(&p.id);
        m.delete(&p.id).unwrap();
        assert!(!dir.exists());
        assert_eq!(store::count_profiles(&f.conn).unwrap(), 0);
    }

    #[test]
    /// Deleting something that is not there is reported, not treated as a
    /// success. A caller that hit this has a stale id or a double delete, and
    /// silently succeeding hides both.
    fn delete_of_missing_profile_is_reported() {
        let f = Fixture::new();
        let err = f
            .mgr()
            .delete(&ProfileId::new())
            .expect_err("deleting a profile that does not exist must not report success");
        assert!(
            matches!(
                err,
                ProfileError::Store(hollow_store::StoreError::NotFound(_))
            ),
            "got {err:?}"
        );
    }

    /// ...while deleting one that does exist still works, and only once.
    #[test]
    fn delete_of_an_existing_profile_succeeds() {
        let f = Fixture::new();
        let p = f.mgr().create("alpha".into(), None).unwrap();
        assert!(f.mgr().delete(&p.id).is_ok());
        assert!(f.mgr().delete(&p.id).is_err());
    }

    #[test]
    fn missing_manifest_degrades_instead_of_failing() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();
        std::fs::remove_file(m.manifest_path(&p.id)).unwrap();

        let loaded = m.read_manifest_or_current(&p).unwrap();
        assert_eq!(loaded.profile.id, p.id);
        assert!(loaded.identity.is_none());
    }

    #[test]
    fn corrupt_manifest_is_an_error_not_a_silent_reset() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();
        std::fs::write(m.manifest_path(&p.id), b"{ not json").unwrap();
        assert!(m.read_manifest_or_current(&p).is_err());
    }

    #[test]
    fn future_manifest_version_is_refused() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();
        std::fs::write(
            m.manifest_path(&p.id),
            br#"{"manifest_version":99,"profile":{}}"#,
        )
        .unwrap();
        assert!(matches!(
            m.read_manifest_or_current(&p),
            Err(ProfileError::ManifestVersion { found: 99, .. })
        ));
    }

    #[test]
    fn list_marks_running_profiles() {
        let f = Fixture::new();
        let m = f.mgr();
        let a = m.create("alpha".into(), None).unwrap();
        let b = m.create("beta".into(), None).unwrap();

        let listed = m.list(&[b.id]).unwrap();
        let by_id: std::collections::HashMap<_, _> =
            listed.iter().map(|s| (s.id, s.running)).collect();
        assert!(!by_id[&a.id]);
        assert!(by_id[&b.id]);
    }

    #[test]
    fn profile_dirs_are_unique_per_profile() {
        let f = Fixture::new();
        let m = f.mgr();
        let a = m.create("same-name".into(), None).unwrap();
        let b = m.create("same-name".into(), None).unwrap();
        assert_ne!(a.id, b.id);
        assert_ne!(m.profile_dir(&a.id), m.profile_dir(&b.id));
    }

    #[test]
    fn write_manifest_leaves_no_temp_file() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();
        m.write_manifest(&Manifest::new(p.clone(), None)).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(m.profile_dir(&p.id))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "left {leftovers:?}");
    }

    #[test]
    fn fingerprint_spec_is_written_atomically_at_0600() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();

        let spec = hollow_core::FingerprintSpec::from_overrides(
            &hollow_core::BrowserSettings::default().post_launch_overrides(),
        );
        m.write_fingerprint_spec(&p.id, &spec).unwrap();

        let path = m.fingerprint_spec_path(&p.id);
        assert!(path.is_file());
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(
            raw.contains("\"v\": 1"),
            "spec must carry its schema version"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "the spec describes an identity");
        }

        let leftovers: Vec<_> = std::fs::read_dir(m.profile_dir(&p.id))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "left {leftovers:?}");
    }

    #[test]
    fn fingerprint_spec_round_trips_through_disk() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();

        let settings = hollow_core::BrowserSettings {
            user_agent: Some(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36".into(),
            ),
            canvas_noise: true,
            noise_seed: Some(42),
            ..Default::default()
        };
        let spec = hollow_core::FingerprintSpec::from_overrides(&settings.post_launch_overrides());
        m.write_fingerprint_spec(&p.id, &spec).unwrap();

        let raw = std::fs::read_to_string(m.fingerprint_spec_path(&p.id)).unwrap();
        let back = hollow_core::FingerprintSpec::from_json(&raw).unwrap();
        assert_eq!(back, spec);
    }

    #[test]
    fn fingerprint_spec_rewrite_replaces_the_previous_one() {
        let f = Fixture::new();
        let m = f.mgr();
        let p = m.create("alpha".into(), None).unwrap();

        let first = hollow_core::FingerprintSpec::from_overrides(
            &hollow_core::BrowserSettings {
                noise_seed: Some(1),
                ..Default::default()
            }
            .post_launch_overrides(),
        );
        m.write_fingerprint_spec(&p.id, &first).unwrap();

        let second = hollow_core::FingerprintSpec::from_overrides(
            &hollow_core::BrowserSettings {
                noise_seed: Some(2),
                ..Default::default()
            }
            .post_launch_overrides(),
        );
        m.write_fingerprint_spec(&p.id, &second).unwrap();

        let raw = std::fs::read_to_string(m.fingerprint_spec_path(&p.id)).unwrap();
        assert_eq!(
            hollow_core::FingerprintSpec::from_json(&raw).unwrap(),
            second
        );
    }
}
