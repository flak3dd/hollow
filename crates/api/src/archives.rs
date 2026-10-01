//! Profile archive export, inspect, and import.
//!
//! Wraps [`hollow_profile::archive`] with the API rules that library does not
//! know about: export destinations must stay under the data root, a running
//! profile cannot be exported (its lock files are live), and an import lands as
//! a **new** store row rather than overwriting an existing id.
//!
//! **Export** destinations are always under `data_root`. **Inspect** and
//! **import** accept relative paths under that root, or absolute paths to an
//! existing regular file anywhere on disk (so an Open panel can pick a zip from
//! Desktop/Downloads). Any path containing `..` or NUL is refused.

use hollow_core::{Profile, ProfileId};
use hollow_profile::{export, inspect, unpack, ArchiveError, Inspected, Manifest};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

use crate::launch::Launcher;
use crate::service::{ApiError, Service};

/// Why an archive operation could not complete.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveOpError {
    #[error("{0}")]
    BadRequest(String),

    #[error("{0} not found")]
    NotFound(String),

    #[error("{0}")]
    Conflict(String),

    #[error("archive error: {0}")]
    Archive(String),

    #[error("internal error: {0}")]
    Internal(String),
}

impl From<ArchiveError> for ArchiveOpError {
    fn from(e: ArchiveError) -> Self {
        match e {
            ArchiveError::Exists(p) => {
                ArchiveOpError::Conflict(format!("archive already exists at {}", p.display()))
            }
            ArchiveError::MissingManifest(_)
            | ArchiveError::VersionMismatch { .. }
            | ArchiveError::Zip(_) => ArchiveOpError::BadRequest(e.to_string()),
            ArchiveError::Io { .. } => ArchiveOpError::Archive(e.to_string()),
        }
    }
}

impl From<ArchiveOpError> for ApiError {
    fn from(e: ArchiveOpError) -> Self {
        match e {
            ArchiveOpError::BadRequest(m) => ApiError::BadRequest(m),
            ArchiveOpError::NotFound(m) => ApiError::NotFound(m),
            ArchiveOpError::Conflict(m) => ApiError::Conflict(m),
            ArchiveOpError::Archive(m) | ArchiveOpError::Internal(m) => ApiError::Internal(m),
        }
    }
}

/// Result of exporting a profile to a zip under the data root.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExport {
    /// Path relative to the data root, e.g. `archives/<id>.zip`.
    pub path: String,
    /// Size of the written archive in bytes.
    pub bytes: u64,
    /// The profile that was exported (unchanged).
    pub source_profile_id: ProfileId,
}

/// Summary of an archive without unpacking its data directory.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInspectView {
    pub manifest_version: u32,
    pub profile_name: String,
    pub source_profile_id: ProfileId,
    pub file_count: usize,
    /// True when the archive carries an embedded identity section.
    pub has_identity: bool,
    /// True when the archive carries an embedded persona section.
    pub has_persona: bool,
}

impl ArchiveInspectView {
    fn from_inspected(inspected: &Inspected) -> Self {
        Self {
            manifest_version: inspected.manifest.manifest_version,
            profile_name: inspected.manifest.profile.name.clone(),
            source_profile_id: inspected.manifest.profile.id,
            file_count: inspected.file_count,
            has_identity: inspected.manifest.identity.is_some(),
            has_persona: inspected.manifest.persona.is_some(),
        }
    }
}

/// Body for inspect / import: a path under the data root, or an absolute
/// path to an existing archive file anywhere on disk.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ArchivePathBody {
    /// Relative to the data root, or an absolute path to an existing regular file.
    pub path: String,
}

fn validate_user_path(user_path: &str) -> Result<&str, ArchiveOpError> {
    let raw = user_path.trim();
    if raw.is_empty() {
        return Err(ArchiveOpError::BadRequest(
            "archive path is required".into(),
        ));
    }
    if raw.contains('\0') {
        return Err(ArchiveOpError::BadRequest(
            "archive path must not contain NUL".into(),
        ));
    }
    let path = Path::new(raw);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(ArchiveOpError::BadRequest(
            "archive path must not contain '..'".into(),
        ));
    }
    Ok(raw)
}

fn join_under_root(root: &Path, relative: &Path) -> PathBuf {
    let mut out = root.to_path_buf();
    for comp in relative.components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) | Component::ParentDir => {
                unreachable!("absolute/parent rejected or relative-only join")
            }
        }
    }
    out
}

/// Resolves `user_path` so the result is under `data_root`.
///
/// Used for **export** destinations. Relative paths are joined to the root.
/// Absolute paths are allowed only when they land inside the root. Any `..`
/// component is refused up front so a missing target cannot be used to probe
/// outside the tree.
pub fn resolve_under_root(data_root: &Path, user_path: &str) -> Result<PathBuf, ArchiveOpError> {
    let raw = validate_user_path(user_path)?;
    let path = Path::new(raw);
    let root = std::fs::canonicalize(data_root).unwrap_or_else(|_| data_root.to_path_buf());

    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        join_under_root(&root, path)
    };

    let resolved = if candidate.exists() {
        std::fs::canonicalize(&candidate).map_err(|source| {
            ArchiveOpError::Archive(format!("resolving {}: {source}", candidate.display()))
        })?
    } else {
        candidate
    };

    if !resolved.starts_with(&root) {
        return Err(ArchiveOpError::BadRequest(
            "archive path must stay under the data directory".into(),
        ));
    }
    Ok(resolved)
}

/// Resolves a path for **inspect** / **import**.
///
/// Relative paths stay under `data_root` (same rules as [`resolve_under_root`]).
/// Absolute paths may point anywhere on disk, but must canonicalize to an
/// existing regular file. `..` and NUL are still refused.
pub fn resolve_archive_source(data_root: &Path, user_path: &str) -> Result<PathBuf, ArchiveOpError> {
    let raw = validate_user_path(user_path)?;
    let path = Path::new(raw);

    if path.is_absolute() {
        let resolved = std::fs::canonicalize(path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                ArchiveOpError::NotFound(format!("archive at {raw}"))
            } else {
                ArchiveOpError::Archive(format!("resolving {raw}: {source}"))
            }
        })?;
        if !resolved.is_file() {
            return Err(ArchiveOpError::BadRequest(format!(
                "archive path is not a regular file: {raw}"
            )));
        }
        return Ok(resolved);
    }

    resolve_under_root(data_root, raw)
}

fn profile_dir(data_root: &Path, id: &ProfileId) -> PathBuf {
    data_root.join("profiles").join(id.to_string())
}

fn user_data_dir(data_root: &Path, id: &ProfileId) -> PathBuf {
    profile_dir(data_root, id).join("data")
}

fn archives_dir(data_root: &Path) -> PathBuf {
    data_root.join("archives")
}


/// Filenames (case-insensitive basename) that may carry a User-Agent string
/// inside an uploaded archive. First non-empty line wins.
const USER_AGENT_FILE_NAMES: &[&str] = &[
    "user_agent.txt",
    "useragent.txt",
    "ua.txt",
    "user-agent.txt",
    "user_agent",
    "useragent",
];

fn looks_like_user_agent(s: &str) -> bool {
    let s = s.trim();
    s.len() >= 20
        && s.len() <= 512
        && s.to_ascii_lowercase().contains("mozilla/")
}

/// If the unpacked tree contains a dedicated user-agent file, return its text.

fn read_user_agent_from_zip(archive: &Path) -> Option<String> {
    let file = std::fs::File::open(archive).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    let mut candidates: Vec<(u8, String)> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).ok()?;
        let name = entry.name().to_string();
        let base = name
            .rsplit('/')
            .next()
            .unwrap_or(name.as_str())
            .to_ascii_lowercase();
        if !USER_AGENT_FILE_NAMES.iter().any(|n| *n == base) {
            continue;
        }
        // Prefer root-level files over nested ones.
        let depth = name.matches('/').count() as u8;
        let mut buf = Vec::new();
        use std::io::Read;
        entry.read_to_end(&mut buf).ok()?;
        let text = String::from_utf8_lossy(&buf);
        if let Some(line) = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#') && looks_like_user_agent(l))
        {
            candidates.push((depth, line.to_string()));
        }
    }
    candidates.sort_by_key(|(d, _)| *d);
    candidates.into_iter().next().map(|(_, ua)| ua)
}

fn read_user_agent_file(profile_root: &Path) -> Option<String> {
    let mut stack = vec![profile_root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                // Stay shallow-ish: profile root + data/ only (avoid walking huge trees).
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name == "data" || dir == profile_root {
                    stack.push(path);
                }
                continue;
            }
            let name = path.file_name()?.to_str()?.to_ascii_lowercase();
            if !USER_AGENT_FILE_NAMES.iter().any(|n| *n == name) {
                continue;
            }
            let text = std::fs::read_to_string(&path).ok()?;
            let line = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#'))?;
            if looks_like_user_agent(line) {
                return Some(line.to_string());
            }
        }
    }
    None
}

fn write_manifest(data_root: &Path, manifest: &Manifest) -> Result<(), ArchiveOpError> {
    let path = profile_dir(data_root, &manifest.profile.id).join("manifest.json");
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(manifest)
        .map_err(|e| ArchiveOpError::Internal(format!("serialising imported manifest: {e}")))?;
    std::fs::write(&tmp, &json).map_err(|source| {
        ArchiveOpError::Internal(format!("writing {}: {source}", tmp.display()))
    })?;
    std::fs::rename(&tmp, &path).map_err(|source| {
        ArchiveOpError::Internal(format!("renaming manifest into place: {source}"))
    })?;
    Ok(())
}

/// Exports a stopped profile to `archives/<id>-<uuid>.zip` under the data root.
pub async fn export_profile(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<ArchiveExport, ArchiveOpError> {
    let profile = service.get_profile(id).await.map_err(|e| match e {
        ApiError::NotFound(m) => ArchiveOpError::NotFound(m),
        other => ArchiveOpError::Internal(other.to_string()),
    })?;

    if launcher.is_running(id).await == Some(true) {
        return Err(ArchiveOpError::Conflict(
            "this profile is running; stop it before exporting".into(),
        ));
    }

    let data_root = launcher.data_root();
    let data_dir = user_data_dir(data_root, id);
    let manifest = Manifest::new(profile.clone(), None, None);

    std::fs::create_dir_all(archives_dir(data_root))
        .map_err(|source| ArchiveOpError::Internal(format!("creating archives dir: {source}")))?;

    let file_name = format!("{id}-{}.zip", uuid::Uuid::new_v4());
    let relative = format!("archives/{file_name}");
    let abs = resolve_under_root(data_root, &relative)?;

    export(&manifest, &data_dir, &abs)?;

    let bytes = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);

    Ok(ArchiveExport {
        path: relative,
        bytes,
        source_profile_id: profile.id,
    })
}

/// Reads an archive's manifest without unpacking it.
pub fn inspect_archive(
    data_root: &Path,
    user_path: &str,
) -> Result<ArchiveInspectView, ArchiveOpError> {
    let path = resolve_archive_source(data_root, user_path)?;
    if !path.is_file() {
        return Err(ArchiveOpError::NotFound(format!(
            "archive at {}",
            user_path.trim()
        )));
    }
    let inspected = inspect(&path)?;
    Ok(ArchiveInspectView::from_inspected(&inspected))
}

/// Unpacks an archive into a new profile directory and inserts the store row.
///
/// The imported profile always gets a fresh id (library rule). Proxy, identity,
/// and persona attachments are cleared so a transfer cannot leave dangling
/// foreign keys on the destination machine.
pub async fn import_archive(
    service: &Service,
    launcher: &Launcher,
    user_path: &str,
) -> Result<Profile, ArchiveOpError> {
    let data_root = launcher.data_root();
    let path = resolve_archive_source(data_root, user_path)?;
    if !path.is_file() {
        return Err(ArchiveOpError::NotFound(format!(
            "archive at {}",
            user_path.trim()
        )));
    }

    let inspected = inspect(&path)?;

    // Stage under archives/, then rename into profiles/<new_id> once the
    // library has assigned the fresh id.
    let staging = data_root.join(format!("archives/.import-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&staging).map_err(|source| {
        ArchiveOpError::Internal(format!("creating import staging dir: {source}"))
    })?;

    let manifest = match unpack(&inspected, &path, &staging) {
        Ok(mut manifest) => {
            manifest.profile.identity_id = None;
            manifest.profile.persona_id = None;
            manifest.profile.proxy_id = None;
            manifest.profile.observed_egress_ip = None;
            // Archives can carry unusable window sizes (e.g. 1×1). Reset to
            // defaults so the first launch is actually visible.
            let geo = &manifest.profile.geometry;
            if geo.max_width < 400 || geo.max_height < 300 {
                manifest.profile.geometry = hollow_core::WindowGeometry::default();
            }
            // Prefer an explicit user-agent file in the archive when the
            // manifest has none (or empty). Manifest UA already set wins.
            let need_ua = manifest
                .profile
                .settings
                .user_agent
                .as_ref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true);
            if need_ua {
                let from_zip = read_user_agent_from_zip(&path);
                let from_tree = read_user_agent_file(&staging);
                if let Some(ua) = from_zip.or(from_tree) {
                    manifest.profile.settings.user_agent = Some(ua);
                }
            }
            manifest
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e.into());
        }
    };

    let dest = profile_dir(data_root, &manifest.profile.id);
    if dest.exists() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(ArchiveOpError::Conflict(format!(
            "profile directory already exists at {}",
            dest.display()
        )));
    }

    if let Err(source) = std::fs::rename(&staging, &dest) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(ArchiveOpError::Internal(format!(
            "moving imported profile into place: {source}"
        )));
    }

    if let Err(e) = write_manifest(data_root, &manifest) {
        let _ = std::fs::remove_dir_all(&dest);
        return Err(e);
    }

    let profile = service
        .insert_imported_profile(manifest.profile.clone())
        .await
        .map_err(|e| match e {
            ApiError::BadRequest(m) => ArchiveOpError::BadRequest(m),
            ApiError::Conflict(m) => ArchiveOpError::Conflict(m),
            other => ArchiveOpError::Internal(other.to_string()),
        })?;

    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_store::{MasterKey, SecretBox};
    use std::sync::Arc;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "hollow-api-arc-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn service_and_launcher(root: &Path) -> (Service, Launcher) {
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([9u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::load(root));
        let service = Service::new(conn, secrets, appearance);
        let launcher = Launcher::new(root);
        (service, launcher)
    }

    #[test]
    fn relative_path_under_root_resolves() {
        let t = Tmp::new();
        let archives = t.path().join("archives");
        std::fs::create_dir_all(&archives).unwrap();
        let file = archives.join("a.zip");
        std::fs::write(&file, b"x").unwrap();

        let got = resolve_under_root(t.path(), "archives/a.zip").unwrap();
        assert_eq!(got, std::fs::canonicalize(&file).unwrap());
    }

    #[test]
    fn parent_dir_component_is_refused() {
        let t = Tmp::new();
        let err = resolve_under_root(t.path(), "archives/../secrets").unwrap_err();
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        assert!(format!("{err}").contains(".."), "got {err}");
    }

    #[test]
    fn absolute_path_outside_root_is_refused_for_export() {
        let t = Tmp::new();
        let outside = std::env::temp_dir().join(format!("hollow-outside-{}", uuid::Uuid::new_v4()));
        std::fs::write(&outside, b"nope").unwrap();
        let err = resolve_under_root(t.path(), outside.to_str().unwrap()).unwrap_err();
        let _ = std::fs::remove_file(&outside);
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        assert!(
            format!("{err}").contains("data directory"),
            "got {err}"
        );
    }

    #[test]
    fn absolute_existing_file_outside_root_is_allowed_for_source() {
        let t = Tmp::new();
        let outside = std::env::temp_dir().join(format!("hollow-outside-{}", uuid::Uuid::new_v4()));
        std::fs::write(&outside, b"zip-bytes").unwrap();
        let got = resolve_archive_source(t.path(), outside.to_str().unwrap()).unwrap();
        assert_eq!(got, std::fs::canonicalize(&outside).unwrap());
        let _ = std::fs::remove_file(&outside);
    }

    #[test]
    fn absolute_source_still_rejects_parent_dir() {
        let t = Tmp::new();
        let err = resolve_archive_source(t.path(), "/tmp/foo/../bar.zip").unwrap_err();
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        assert!(format!("{err}").contains(".."), "got {err}");
    }

    #[test]
    fn absolute_missing_source_is_not_found() {
        let t = Tmp::new();
        let missing = std::env::temp_dir().join(format!(
            "hollow-missing-{}.zip",
            uuid::Uuid::new_v4()
        ));
        let err = resolve_archive_source(t.path(), missing.to_str().unwrap()).unwrap_err();
        assert!(matches!(err, ArchiveOpError::NotFound(_)), "got {err}");
    }

    #[tokio::test]
    async fn export_inspect_import_round_trip() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());

        let profile = service.create_profile("alpha".into()).await.unwrap();
        let data = user_data_dir(t.path(), &profile.id);
        std::fs::create_dir_all(data.join("Default")).unwrap();
        std::fs::write(data.join("Cookies"), b"cookie-bytes").unwrap();
        std::fs::write(data.join("Default/History"), b"history").unwrap();

        let exported = export_profile(&service, &launcher, &profile.id)
            .await
            .unwrap();
        assert!(exported.path.starts_with("archives/"));
        assert!(exported.bytes > 0);
        assert_eq!(exported.source_profile_id, profile.id);
        assert!(t.path().join(&exported.path).is_file());

        let view = inspect_archive(t.path(), &exported.path).unwrap();
        assert_eq!(view.profile_name, "alpha");
        assert_eq!(view.source_profile_id, profile.id);
        assert_eq!(view.file_count, 2);

        let imported = import_archive(&service, &launcher, &exported.path)
            .await
            .unwrap();
        assert_ne!(imported.id, profile.id);
        assert_eq!(imported.name, "alpha");
        assert!(imported.proxy_id.is_none());
        assert!(imported.identity_id.is_none());

        let cookies = std::fs::read(user_data_dir(t.path(), &imported.id).join("Cookies")).unwrap();
        assert_eq!(cookies, b"cookie-bytes");

        let listed = service.list_profiles().await.unwrap();
        assert_eq!(listed.len(), 2);
    }

    #[tokio::test]
    async fn inspect_import_accept_absolute_path_outside_data_root() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());

        let profile = service.create_profile("beta".into()).await.unwrap();
        let data = user_data_dir(t.path(), &profile.id);
        std::fs::create_dir_all(data.join("Default")).unwrap();
        std::fs::write(data.join("Cookies"), b"cookie-outside").unwrap();

        let exported = export_profile(&service, &launcher, &profile.id)
            .await
            .unwrap();
        let under_root = t.path().join(&exported.path);
        let outside = std::env::temp_dir().join(format!(
            "hollow-import-{}.zip",
            uuid::Uuid::new_v4()
        ));
        std::fs::copy(&under_root, &outside).unwrap();

        let abs = outside.to_str().unwrap();
        let view = inspect_archive(t.path(), abs).unwrap();
        assert_eq!(view.profile_name, "beta");
        assert_eq!(view.source_profile_id, profile.id);

        let imported = import_archive(&service, &launcher, abs).await.unwrap();
        assert_ne!(imported.id, profile.id);
        assert_eq!(imported.name, "beta");
        let cookies = std::fs::read(user_data_dir(t.path(), &imported.id).join("Cookies")).unwrap();
        assert_eq!(cookies, b"cookie-outside");

        let _ = std::fs::remove_file(&outside);
    }

    #[tokio::test]
    async fn export_of_unknown_profile_is_not_found() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let err = export_profile(&service, &launcher, &ProfileId::new())
            .await
            .unwrap_err();
        assert!(matches!(err, ArchiveOpError::NotFound(_)), "got {err}");
    }

    #[test]
    fn inspect_missing_file_is_not_found() {
        let t = Tmp::new();
        std::fs::create_dir_all(t.path().join("archives")).unwrap();
        let err = inspect_archive(t.path(), "archives/missing.zip").unwrap_err();
        assert!(matches!(err, ArchiveOpError::NotFound(_)), "got {err}");
    }
}
