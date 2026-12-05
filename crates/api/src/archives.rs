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
//!
//! # An archive is untrusted input
//!
//! The library bounds the *shape* of an archive (entry names, expanded size,
//! entry count). What is left for this layer is everything that depends on
//! knowing what a profile is:
//!
//! * the manifest's values are checked against the same domain rules a locally
//!   created profile has to satisfy, so an archive cannot smuggle a CRLF into a
//!   header or a reserved Chrome argument into a launch;
//! * attachment ids and extension paths that only mean something on the source
//!   machine are dropped;
//! * the scratch directory an import unpacks into, and the half-written zip an
//!   export leaves if it dies, are swept on the next run;
//! * every failure path removes what it created, so a refused import leaves no
//!   directory without a row and no row without a directory.

use hollow_core::{Profile, ProfileId};
use hollow_profile::{export, inspect, unpack, ArchiveError, Inspected, Manifest};
use serde::{Deserialize, Serialize};
use std::io::Read;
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
            // Everything an importer refuses about the *contents* is the
            // caller's problem, not ours: a bad manifest, a traversal entry, a
            // zip bomb, an archive from a newer build.
            ArchiveError::MissingManifest(_)
            | ArchiveError::VersionMismatch { .. }
            | ArchiveError::UnsafePath(_)
            | ArchiveError::TooManyEntries { .. }
            | ArchiveError::TooLarge { .. }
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
            ArchiveOpError::Conflict(m) => ApiError::Conflict {
                message: m,
                detail: None,
            },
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
    /// True when the archived profile had a proxy attached or required a proxy,
    /// meaning an imported copy will block direct launches until a proxy is
    /// attached or direct access is explicitly approved.
    #[serde(default)]
    pub proxy_required: bool,
}

impl ArchiveInspectView {
    fn from_inspected(inspected: &Inspected) -> Self {
        Self {
            manifest_version: inspected.manifest.manifest_version,
            profile_name: inspected.manifest.profile.name.clone(),
            source_profile_id: inspected.manifest.profile.id,
            file_count: inspected.file_count,
            has_identity: inspected.manifest.identity.is_some(),
            proxy_required: inspected.manifest.profile.proxy_id.is_some()
                || inspected.manifest.profile.proxy_required,
        }
    }
}

/// Body for inspect / import: a path under the data root, or an absolute
/// path to an existing archive file anywhere on disk.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ArchivePathBody {
    /// Relative to the data root, or an absolute path to an existing regular file.
    pub path: String,
    /// Passphrase for an encrypted `.hollow` handoff. Omitted for a plain zip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}

/// Body for `POST /profiles/{id}/handoff`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HandoffBody {
    /// At least 8 characters. The other machine needs the same passphrase.
    pub passphrase: String,
}

const HANDOFF_MAGIC: &[u8] = b"HOLLOW1";
const HANDOFF_SALT: usize = 16;
const HANDOFF_NONCE: usize = 24;

pub fn is_encrypted_handoff(bytes: &[u8]) -> bool {
    bytes.starts_with(HANDOFF_MAGIC)
}

/// Wraps a profile zip so a second machine can import it without the zip
/// sitting in plaintext on a shared drive. The key is derived from the
/// passphrase; Hollow does not keep a copy.
pub fn seal_handoff(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, ArchiveOpError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};

    let passphrase = passphrase.trim();
    if passphrase.len() < 8 {
        return Err(ArchiveOpError::BadRequest(
            "handoff passphrase must be at least 8 characters".into(),
        ));
    }
    let salt = random_bytes(HANDOFF_SALT);
    let nonce = random_bytes(HANDOFF_NONCE);
    let key = derive_handoff_key(passphrase.as_bytes(), &salt);
    let cipher = XChaCha20Poly1305::new((&key).into());
    let nonce_bytes: [u8; HANDOFF_NONCE] = nonce
        .as_slice()
        .try_into()
        .map_err(|_| ArchiveOpError::Internal("handoff nonce was the wrong length".into()))?;
    let sealed = cipher
        .encrypt(
            &XNonce::from(nonce_bytes),
            Payload {
                msg: plaintext,
                aad: HANDOFF_MAGIC,
            },
        )
        .map_err(|_| ArchiveOpError::Internal("could not seal the handoff".into()))?;
    let mut out = Vec::with_capacity(HANDOFF_MAGIC.len() + salt.len() + nonce.len() + sealed.len());
    out.extend_from_slice(HANDOFF_MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

pub fn open_handoff(blob: &[u8], passphrase: &str) -> Result<Vec<u8>, ArchiveOpError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};

    let passphrase = passphrase.trim();
    if passphrase.len() < 8 {
        return Err(ArchiveOpError::BadRequest(
            "handoff passphrase must be at least 8 characters".into(),
        ));
    }
    let header = HANDOFF_MAGIC.len() + HANDOFF_SALT + HANDOFF_NONCE;
    if blob.len() <= header || !blob.starts_with(HANDOFF_MAGIC) {
        return Err(ArchiveOpError::BadRequest(
            "file is not an encrypted Hollow handoff".into(),
        ));
    }
    let salt = &blob[HANDOFF_MAGIC.len()..HANDOFF_MAGIC.len() + HANDOFF_SALT];
    let nonce = &blob[HANDOFF_MAGIC.len() + HANDOFF_SALT..header];
    let key = derive_handoff_key(passphrase.as_bytes(), salt);
    let cipher = XChaCha20Poly1305::new((&key).into());
    let nonce_bytes: [u8; HANDOFF_NONCE] = nonce
        .try_into()
        .map_err(|_| ArchiveOpError::BadRequest("handoff nonce was the wrong length".into()))?;
    cipher
        .decrypt(
            &XNonce::from(nonce_bytes),
            Payload {
                msg: &blob[header..],
                aad: HANDOFF_MAGIC,
            },
        )
        .map_err(|_| {
            ArchiveOpError::BadRequest(
                "could not open the handoff; the passphrase does not match".into(),
            )
        })
}

fn derive_handoff_key(passphrase: &[u8], salt: &[u8]) -> [u8; 32] {
    use pbkdf2::pbkdf2_hmac;
    use sha2::Sha256;
    let mut key = [0u8; 32];
    pbkdf2_hmac::<Sha256>(passphrase, salt, 100_000, &mut key);
    key
}

fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        out.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    out.truncate(n);
    out
}

fn is_windows_reserved_device_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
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
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err(ArchiveOpError::BadRequest(
                    "archive path must not contain '..'".into(),
                ));
            }
            Component::Normal(seg) => {
                if let Some(s) = seg.to_str() {
                    if s.contains(':') {
                        return Err(ArchiveOpError::BadRequest(
                            "archive path segment must not contain ':'".into(),
                        ));
                    }
                    if is_windows_reserved_device_name(s) {
                        return Err(ArchiveOpError::BadRequest(format!(
                            "archive path segment {s:?} is a reserved Windows device name"
                        )));
                    }
                }
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    Ok(raw)
}

fn join_under_root(root: &Path, relative: &Path) -> Result<PathBuf, ArchiveOpError> {
    let mut out = root.to_path_buf();
    for comp in relative.components() {
        match comp {
            Component::Normal(c) => out.push(c),
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) | Component::ParentDir => {
                return Err(ArchiveOpError::BadRequest(
                    "relative archive path must not contain a root, drive prefix, or '..'".into(),
                ));
            }
        }
    }
    Ok(out)
}

/// Canonicalises the deepest ancestor of `path` that exists.
///
/// A destination that does not exist yet cannot be canonicalised, but its
/// parent usually can — and a path with no `..` in it can still escape through
/// a symlinked directory (`archives/link-out/x.zip`). Resolving the nearest
/// real ancestor is what closes that hole.
fn canonical_ancestor(path: &Path) -> PathBuf {
    let mut cur = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&cur) {
            return real;
        }
        let Some(parent) = cur.parent().map(Path::to_path_buf) else {
            return cur;
        };
        if parent == cur {
            return cur;
        }
        cur = parent;
    }
}

/// Resolves `user_path` so the result is under `data_root`.
///
/// Used for **export** destinations. Relative paths are joined to the root.
/// Absolute paths are allowed only when they land inside the root. Any `..`
/// component is refused up front so a missing target cannot be used to probe
/// outside the tree, and symlinked directories are resolved before the check
/// for the same reason.
pub fn resolve_under_root(data_root: &Path, user_path: &str) -> Result<PathBuf, ArchiveOpError> {
    let raw = validate_user_path(user_path)?;
    let path = Path::new(raw);
    let root = std::fs::canonicalize(data_root).unwrap_or_else(|_| data_root.to_path_buf());

    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        join_under_root(&root, path)?
    };

    let resolved = if candidate.exists() {
        std::fs::canonicalize(&candidate).map_err(|source| {
            ArchiveOpError::Archive(format!("resolving {}: {source}", candidate.display()))
        })?
    } else {
        match candidate.file_name() {
            Some(name) => {
                let parent = candidate.parent().unwrap_or(&root);
                canonical_ancestor(parent).join(name)
            }
            None => canonical_ancestor(&candidate),
        }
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
pub fn resolve_archive_source(
    data_root: &Path,
    user_path: &str,
) -> Result<PathBuf, ArchiveOpError> {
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

fn profiles_dir(data_root: &Path) -> PathBuf {
    data_root.join("profiles")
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

/// How much of a user-agent file is read.
///
/// The value itself is capped at 512 bytes by [`looks_like_user_agent`]; this
/// only stops a large file being pulled into memory to find one line of it,
/// which matters because the file's size is chosen by whoever built the
/// archive.
const MAX_USER_AGENT_FILE_BYTES: u64 = 64 * 1024;

fn looks_like_user_agent(s: &str) -> bool {
    let s = s.trim();
    s.len() >= 20 && s.len() <= 512 && s.to_ascii_lowercase().contains("mozilla/")
}

/// If the unpacked tree contains a dedicated user-agent file, return its text.
fn read_user_agent_from_zip(archive: &Path) -> Option<String> {
    let file = std::fs::File::open(archive).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    let mut candidates: Vec<(u8, String)> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).ok()?;
        let name = entry.name().ok()?.into_owned();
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
        (&mut entry)
            .take(MAX_USER_AGENT_FILE_BYTES)
            .read_to_end(&mut buf)
            .ok()?;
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
            // A non-UTF-8 sibling must not abandon the search: `?` here would
            // end it for the whole tree.
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let name = name.to_ascii_lowercase();
            if !USER_AGENT_FILE_NAMES.iter().any(|n| *n == name) {
                continue;
            }
            let Ok(file) = std::fs::File::open(&path) else {
                continue;
            };
            let mut text = String::new();
            if file
                .take(MAX_USER_AGENT_FILE_BYTES)
                .read_to_string(&mut text)
                .is_err()
            {
                continue;
            }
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
    let manifest = Manifest::new(profile.clone(), None);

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

/// Exports a stopped profile as an encrypted `.hollow` file and removes the
/// plaintext zip. The other machine imports it with the same passphrase.
pub async fn export_handoff(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    passphrase: &str,
) -> Result<ArchiveExport, ArchiveOpError> {
    let exported = export_profile(service, launcher, id).await?;
    let data_root = launcher.data_root();
    let zip_path = resolve_under_root(data_root, &exported.path)?;
    let zip = std::fs::read(&zip_path)
        .map_err(|source| ArchiveOpError::Internal(format!("reading exported zip: {source}")))?;
    let sealed = seal_handoff(&zip, passphrase)?;
    let relative = format!("{}.hollow", exported.path.trim_end_matches(".zip"));
    let dest = resolve_under_root(data_root, &relative)?;
    std::fs::write(&dest, &sealed)
        .map_err(|source| ArchiveOpError::Internal(format!("writing handoff: {source}")))?;
    let _ = std::fs::remove_file(&zip_path);
    Ok(ArchiveExport {
        path: relative,
        bytes: sealed.len() as u64,
        source_profile_id: exported.source_profile_id,
    })
}

/// Reads an archive's manifest without unpacking it.
pub fn inspect_archive(
    data_root: &Path,
    user_path: &str,
) -> Result<ArchiveInspectView, ArchiveOpError> {
    inspect_archive_with(data_root, user_path, None)
}

pub fn inspect_archive_with(
    data_root: &Path,
    user_path: &str,
    passphrase: Option<&str>,
) -> Result<ArchiveInspectView, ArchiveOpError> {
    let path = resolve_archive_source(data_root, user_path)?;
    if !path.is_file() {
        return Err(ArchiveOpError::NotFound(format!(
            "archive at {}",
            user_path.trim()
        )));
    }
    let head = std::fs::read(&path)
        .map_err(|source| ArchiveOpError::Archive(format!("reading archive: {source}")))?;
    if is_encrypted_handoff(&head) {
        let Some(passphrase) = passphrase.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(ArchiveOpError::BadRequest(
                "this is an encrypted handoff; provide the passphrase".into(),
            ));
        };
        let zip = open_handoff(&head, passphrase)?;
        let tmp_rel = format!("archives/.handoff-inspect-{}.zip", uuid::Uuid::new_v4());
        let tmp = resolve_under_root(data_root, &tmp_rel)?;
        std::fs::write(&tmp, &zip).map_err(|source| {
            ArchiveOpError::Internal(format!("staging handoff inspect: {source}"))
        })?;
        let view = inspect_plain(&tmp);
        let _ = std::fs::remove_file(&tmp);
        return view;
    }
    inspect_plain(&path)
}

fn inspect_plain(path: &Path) -> Result<ArchiveInspectView, ArchiveOpError> {
    let inspected = inspect(path)?;
    Ok(ArchiveInspectView::from_inspected(&inspected))
}

/// How long a `.import-*` scratch directory may sit in `archives/` before the
/// next import treats it as debris.
const STALE_STAGING_AGE: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Removes scratch directories and half-written zips left by an import or an
/// export that was killed mid-flight.
///
/// Best-effort by design: another operation may be using one of these right
/// now, so only old ones are swept and every failure is ignored. Without this,
/// a crash leaves a copy of a profile's data behind forever, invisible to the
/// UI: an export writes `<name>.zip.tmp-<uuid>` and an import stages into
/// `.import-<uuid>`.
fn sweep_stale_staging(archives: &Path) {
    sweep_staging_older_than(archives, std::time::SystemTime::now(), STALE_STAGING_AGE);
}

/// The testable half of [`sweep_stale_staging`].
///
/// `now` and `age` are parameters so a test can age a directory without
/// waiting an hour for one.
fn sweep_staging_older_than(archives: &Path, now: std::time::SystemTime, age: std::time::Duration) {
    let Ok(read) = std::fs::read_dir(archives) else {
        return;
    };
    for entry in read.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let is_staging_dir = meta.is_dir() && name.starts_with(".import-");
        let is_partial_zip = meta.is_file() && name.contains(".tmp-");
        if !is_staging_dir && !is_partial_zip {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        // A modification time in the future is not an error, it just means the
        // entry is not old.
        let stale = now
            .duration_since(modified)
            .map(|elapsed| elapsed > age)
            .unwrap_or(false);
        if !stale {
            continue;
        }
        let _ = if is_staging_dir {
            std::fs::remove_dir_all(entry.path())
        } else {
            std::fs::remove_file(entry.path())
        };
    }
}

/// Domain checks the library cannot make, applied to a manifest that arrived
/// from another machine.
///
/// Everything here is a value a locally created profile could never hold: a
/// blank or overlong name, a user agent with a CRLF in it, a reserved Chrome
/// argument. Those are refused rather than quietly repaired, because silently
/// changing a transfer is how a profile ends up not being what it says it is.
/// The one exception is an extension path: it names a directory on the machine
/// that made the archive, so a path that does not exist here is dropped.
fn sanitise_imported_manifest(manifest: &mut Manifest) -> Result<(), ArchiveOpError> {
    let name = manifest.profile.name.trim().to_string();
    if name.is_empty() {
        return Err(ArchiveOpError::BadRequest(
            "archive profile has no name".into(),
        ));
    }
    if name.len() > hollow_core::MAX_PROFILE_NAME_BYTES {
        return Err(ArchiveOpError::BadRequest(format!(
            "archive profile name is longer than {} bytes",
            hollow_core::MAX_PROFILE_NAME_BYTES
        )));
    }
    manifest.profile.name = name;

    manifest
        .profile
        .settings
        .validate()
        .map_err(|e| ArchiveOpError::BadRequest(format!("archive profile settings: {e}")))?;

    manifest
        .profile
        .settings
        .extensions
        .retain(|p| Path::new(p).is_dir());
    Ok(())
}

/// Unpacks an archive into a new profile directory and inserts the store row.
///
/// The imported profile always gets a fresh id (library rule). Proxy and
/// identity attachments are cleared so a transfer cannot leave dangling
/// foreign keys on the destination machine.
pub async fn import_archive(
    service: &Service,
    launcher: &Launcher,
    user_path: &str,
) -> Result<Profile, ArchiveOpError> {
    import_archive_with(service, launcher, user_path, None).await
}

pub async fn import_archive_with(
    service: &Service,
    launcher: &Launcher,
    user_path: &str,
    passphrase: Option<&str>,
) -> Result<Profile, ArchiveOpError> {
    let data_root = launcher.data_root();
    let source = resolve_archive_source(data_root, user_path)?;
    struct RemoveOnDrop(Option<PathBuf>);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            if let Some(path) = self.0.take() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    let mut cleanup = RemoveOnDrop(None);
    let path = if source.is_file() {
        if let Ok(head) = std::fs::read(&source) {
            if is_encrypted_handoff(&head) {
                let Some(passphrase) = passphrase.map(str::trim).filter(|s| !s.is_empty()) else {
                    return Err(ArchiveOpError::BadRequest(
                        "this is an encrypted handoff; provide the passphrase".into(),
                    ));
                };
                let zip = open_handoff(&head, passphrase)?;
                let tmp = data_root.join(format!("archives/.handoff-{}.zip", uuid::Uuid::new_v4()));
                std::fs::write(&tmp, &zip).map_err(|err| {
                    ArchiveOpError::Internal(format!("staging handoff import: {err}"))
                })?;
                cleanup.0 = Some(tmp.clone());
                tmp
            } else {
                source
            }
        } else {
            source
        }
    } else {
        source
    };
    if !path.is_file() {
        return Err(ArchiveOpError::NotFound(format!(
            "archive at {}",
            user_path.trim()
        )));
    }
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(ArchiveOpError::BadRequest(format!(
            "archive at {} is empty",
            user_path.trim()
        )));
    }

    sweep_stale_staging(&archives_dir(data_root));

    let inspected = inspect(&path)?;

    // Stage under archives/, then rename into profiles/<new_id> once the
    // library has assigned the fresh id.
    let staging = data_root.join(format!("archives/.import-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&staging).map_err(|source| {
        ArchiveOpError::Internal(format!("creating import staging dir: {source}"))
    })?;

    let mut manifest = match unpack(&inspected, &path, &staging) {
        Ok(manifest) => manifest,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e.into());
        }
    };

    manifest.profile.identity_id = None;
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
    if let Err(e) = sanitise_imported_manifest(&mut manifest) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }

    let dest = profile_dir(data_root, &manifest.profile.id);
    if dest.exists() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(ArchiveOpError::Conflict(format!(
            "profile directory already exists at {}",
            dest.display()
        )));
    }
    // The parent is created at boot for every other writer, but an import is
    // the one path that renames a directory into place, and a rename into a
    // missing parent fails with a bare ENOENT.
    std::fs::create_dir_all(profiles_dir(data_root)).map_err(|source| {
        let _ = std::fs::remove_dir_all(&staging);
        ArchiveOpError::Internal(format!("creating profiles dir: {source}"))
    })?;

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

    let profile = match service
        .insert_imported_profile(manifest.profile.clone())
        .await
    {
        Ok(profile) => profile,
        Err(e) => {
            // No row means nothing can ever refer to this directory: it would
            // be invisible to every listing and every delete, while holding the
            // archive's bytes on disk forever.
            let _ = std::fs::remove_dir_all(&dest);
            return Err(match e {
                ApiError::BadRequest(m) => ArchiveOpError::BadRequest(m),
                ApiError::Conflict { message: m, .. } => ArchiveOpError::Conflict(m),
                other => ArchiveOpError::Internal(other.to_string()),
            });
        }
    };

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
        assert!(format!("{err}").contains("data directory"), "got {err}");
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
        let missing =
            std::env::temp_dir().join(format!("hollow-missing-{}.zip", uuid::Uuid::new_v4()));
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
        let outside =
            std::env::temp_dir().join(format!("hollow-import-{}.zip", uuid::Uuid::new_v4()));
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

    // ---- hardening ----

    /// Builds a zip from `(name, body)` pairs, so a test can write archives
    /// our own exporter never would.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        let f = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        for (name, body) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap();
    }

    fn manifest_json(m: &Manifest) -> Vec<u8> {
        serde_json::to_vec(m).unwrap()
    }

    /// Scratch directories an interrupted import would have left behind.
    fn staging_dirs(root: &Path) -> Vec<String> {
        let archives = root.join("archives");
        let Ok(read) = std::fs::read_dir(&archives) else {
            return Vec::new();
        };
        read.flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".import-"))
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn export_destination_cannot_escape_through_a_symlinked_directory() {
        let t = Tmp::new();
        let outside = Tmp::new();
        std::os::unix::fs::symlink(outside.path(), t.path().join("archives")).unwrap();

        // `archives` is a link, so the missing child is only outside the root
        // once the link is resolved. A `..` check alone would let it through.
        let err = resolve_under_root(t.path(), "archives/x.zip").unwrap_err();
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        assert!(format!("{err}").contains("data directory"), "got {err}");
    }

    #[test]
    fn archive_content_errors_are_bad_requests() {
        for e in [
            ArchiveError::TooLarge {
                what: "contents",
                limit: 1,
            },
            ArchiveError::TooManyEntries { got: 2, limit: 1 },
            ArchiveError::UnsafePath("data/../x".into()),
            ArchiveError::MissingManifest("manifest.json"),
            ArchiveError::VersionMismatch {
                found: 99,
                expected: 1,
            },
        ] {
            let op: ArchiveOpError = e.into();
            assert!(matches!(op, ArchiveOpError::BadRequest(_)), "got {op}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn stale_staging_is_swept_and_fresh_staging_is_kept() {
        let t = Tmp::new();
        let archives = t.path().join("archives");
        let old = archives.join(".import-old");
        let fresh = archives.join(".import-fresh");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        // A real profile directory must survive: only `.import-` is ours.
        std::fs::create_dir_all(archives.join("keepme")).unwrap();
        // As must an archive that has finished being written, and one that is
        // still being written right now.
        let done = archives.join("abc.zip");
        std::fs::write(&done, b"zip").unwrap();
        let abandoned = archives.join("abc.zip.tmp-1234");
        std::fs::write(&abandoned, b"half").unwrap();

        let two_hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        for path in [&old, &abandoned] {
            std::fs::File::open(path)
                .unwrap()
                .set_modified(two_hours_ago)
                .unwrap();
        }

        sweep_stale_staging(&archives);

        assert!(
            !old.exists(),
            "an hour-old scratch dir should have been swept"
        );
        assert!(
            !abandoned.exists(),
            "a half-written zip from a killed export should have been swept"
        );
        assert!(
            fresh.exists(),
            "a fresh scratch dir may belong to a live import"
        );
        assert!(done.is_file(), "a finished archive must never be swept");
        assert!(archives.join("keepme").is_dir());
    }

    #[tokio::test]
    async fn import_rejects_an_empty_archive() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        std::fs::create_dir_all(t.path().join("archives")).unwrap();
        let arc = t.path().join("archives/empty.zip");
        std::fs::write(&arc, b"").unwrap();

        let err = import_archive(&service, &launcher, "archives/empty.zip")
            .await
            .unwrap_err();
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        assert!(format!("{err}").contains("empty"), "got {err}");
    }

    #[tokio::test]
    async fn a_failed_import_leaves_no_staging_directory() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let profile = service.create_profile("evil".into()).await.unwrap();
        let m = Manifest::new(profile, None);

        std::fs::create_dir_all(t.path().join("archives")).unwrap();
        let arc = t.path().join("archives/evil.zip");
        let json = manifest_json(&m);
        write_zip(
            &arc,
            &[("manifest.json", &json), ("data/../../escape", b"pwned")],
        );

        let err = import_archive(&service, &launcher, "archives/evil.zip")
            .await
            .unwrap_err();
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        let left = staging_dirs(t.path());
        assert!(left.is_empty(), "staging directories left behind: {left:?}");
    }

    #[tokio::test]
    async fn import_trims_a_padded_name() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let mut profile = service.create_profile("padded".into()).await.unwrap();
        profile.name = "  padded  ".into();
        let m = Manifest::new(profile, None);

        std::fs::create_dir_all(t.path().join("archives")).unwrap();
        let arc = t.path().join("archives/name.zip");
        let json = manifest_json(&m);
        write_zip(&arc, &[("manifest.json", &json)]);

        let imported = import_archive(&service, &launcher, "archives/name.zip")
            .await
            .unwrap();
        assert_eq!(imported.name, "padded");
    }

    #[tokio::test]
    async fn import_refuses_a_blank_or_overlong_name() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        std::fs::create_dir_all(t.path().join("archives")).unwrap();

        for (i, bad) in [
            "   ".to_string(),
            "x".repeat(hollow_core::MAX_PROFILE_NAME_BYTES + 1),
        ]
        .into_iter()
        .enumerate()
        {
            let mut profile = service.create_profile("named".into()).await.unwrap();
            profile.name = bad;
            let m = Manifest::new(profile, None);
            let rel = format!("archives/name-{i}.zip");
            let json = manifest_json(&m);
            write_zip(&t.path().join(&rel), &[("manifest.json", &json)]);

            let err = import_archive(&service, &launcher, &rel).await.unwrap_err();
            assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
            assert!(format!("{err}").contains("name"), "got {err}");
        }
    }

    #[tokio::test]
    async fn import_refuses_settings_that_would_inject_a_header() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let mut profile = service.create_profile("faked".into()).await.unwrap();
        // A CRLF in the user agent is header splitting, not cosmetics: this
        // string reaches the engine as a header value.
        profile.settings.user_agent = Some("Mozilla/5.0\r\nX-Injected: 1".into());
        let m = Manifest::new(profile, None);

        std::fs::create_dir_all(t.path().join("archives")).unwrap();
        let arc = t.path().join("archives/ua.zip");
        let json = manifest_json(&m);
        write_zip(&arc, &[("manifest.json", &json)]);

        let err = import_archive(&service, &launcher, "archives/ua.zip")
            .await
            .unwrap_err();
        assert!(matches!(err, ArchiveOpError::BadRequest(_)), "got {err}");
        assert!(format!("{err}").contains("settings"), "got {err}");
        // Nothing was inserted, so the archive left no profile behind.
        assert_eq!(service.list_profiles().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn import_drops_extension_paths_missing_on_this_machine() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let ext = t.path().join("ext-on-this-machine");
        std::fs::create_dir_all(&ext).unwrap();
        let here = ext.to_string_lossy().into_owned();
        let mut profile = service.create_profile("exts".into()).await.unwrap();
        profile.settings.extensions = vec![here.clone(), "/from/another/machine/ext".into()];
        let m = Manifest::new(profile, None);

        std::fs::create_dir_all(t.path().join("archives")).unwrap();
        let arc = t.path().join("archives/ext.zip");
        let json = manifest_json(&m);
        write_zip(&arc, &[("manifest.json", &json)]);

        let imported = import_archive(&service, &launcher, "archives/ext.zip")
            .await
            .unwrap();
        assert_eq!(imported.settings.extensions, vec![here]);
    }

    #[tokio::test]
    async fn import_takes_a_user_agent_from_a_file_in_the_archive() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let profile = service.create_profile("ua-file".into()).await.unwrap();
        let data = user_data_dir(t.path(), &profile.id);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("user_agent.txt"),
            b"# carried over from the source profile\nMozilla/5.0 (Macintosh) HollowTest/1.0\n",
        )
        .unwrap();

        let exported = export_profile(&service, &launcher, &profile.id)
            .await
            .unwrap();
        let imported = import_archive(&service, &launcher, &exported.path)
            .await
            .unwrap();

        assert_eq!(
            imported.settings.user_agent.as_deref(),
            Some("Mozilla/5.0 (Macintosh) HollowTest/1.0")
        );
        assert!(
            staging_dirs(t.path()).is_empty(),
            "a successful import must clean up its staging directory"
        );
    }

    #[tokio::test]
    async fn an_overlong_user_agent_line_is_ignored() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let profile = service.create_profile("ua-long".into()).await.unwrap();
        let data = user_data_dir(t.path(), &profile.id);
        std::fs::create_dir_all(&data).unwrap();
        // Longer than any header value the API will accept, so it is not a user
        // agent: leaving it unset is better than importing a truncated one.
        std::fs::write(
            data.join("user_agent.txt"),
            format!("Mozilla/5.0 {}\n", "x".repeat(2000)),
        )
        .unwrap();

        let exported = export_profile(&service, &launcher, &profile.id)
            .await
            .unwrap();
        let imported = import_archive(&service, &launcher, &exported.path)
            .await
            .unwrap();
        assert!(imported.settings.user_agent.is_none());
    }

    #[tokio::test]
    async fn encrypted_handoff_round_trips_with_the_passphrase_only() {
        let t = Tmp::new();
        let (service, launcher) = service_and_launcher(t.path());
        let profile = service.create_profile("move-me".into()).await.unwrap();
        let exported = export_handoff(&service, &launcher, &profile.id, "correct horse")
            .await
            .unwrap();
        assert!(exported.path.ends_with(".hollow"));
        let err = import_archive(&service, &launcher, &exported.path)
            .await
            .unwrap_err();
        assert!(format!("{err}").contains("passphrase"), "{err}");
        let imported =
            import_archive_with(&service, &launcher, &exported.path, Some("correct horse"))
                .await
                .unwrap();
        assert_eq!(imported.name, "move-me");
        assert_ne!(imported.id, profile.id);
        let wrong = import_archive_with(&service, &launcher, &exported.path, Some("wrong pass"))
            .await
            .unwrap_err();
        assert!(format!("{wrong}").contains("passphrase"), "{wrong}");
    }
}
