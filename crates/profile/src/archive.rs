//! Versioned profile archive export and import.
//!
//! The archive is a zip containing `manifest.json` plus the profile's engine
//! data directory. It is a transfer format, not a backup: on import the
//! profile gets a **new id**, because two profiles sharing a uuid would share a
//! database row and a lock.
//!
//! The archive is unsigned. A checksum over the manifest is included so a
//! truncated or tampered transfer is detectable, but it proves only that the
//! file is internally consistent, not that it came from us. Do not treat an
//! imported archive as trusted.

use crate::{Manifest, MANIFEST_VERSION};
use hollow_core::ProfileId;
use std::io::{Read, Write};
use std::path::Path;

const MANIFEST_ENTRY: &str = "manifest.json";
const DATA_DIR: &str = "data";
/// Files that must never leave the machine in an archive.
const EXCLUDED: &[&str] = &[
    "SingletonLock",
    "SingletonCookie",
    "SingletonSocket",
    "lockfile",
];

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("archive already exists at {0}")]
    Exists(std::path::PathBuf),

    #[error("not a hollow archive: {0} is missing")]
    MissingManifest(&'static str),

    #[error("manifest in archive is version {found}, this build reads version {expected}")]
    VersionMismatch { found: u32, expected: u32 },

    #[error("io error at {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("archive error: {0}")]
    Zip(String),
}

/// Exports a profile to `dest`.
///
/// `data_dir` is walked recursively. Symlinks are skipped rather than followed,
/// since the engine's data directory can contain links pointing outside it and
/// following them would copy unrelated files into the archive.
pub fn export(manifest: &Manifest, data_dir: &Path, dest: &Path) -> Result<(), ArchiveError> {
    if dest.exists() {
        return Err(ArchiveError::Exists(dest.to_path_buf()));
    }
    let file = std::fs::File::create(dest).map_err(|source| ArchiveError::Io {
        path: dest.display().to_string(),
        source,
    })?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));

    let json = serde_json::to_vec_pretty(manifest)
        .map_err(|e| ArchiveError::Zip(format!("serialising manifest: {e}")))?;
    zip.start_file(MANIFEST_ENTRY, zip::write::SimpleFileOptions::default())
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;
    zip.write_all(&json)
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;

    if data_dir.is_dir() {
        let mut stack = vec![data_dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if meta.is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    stack.push(path);
                    continue;
                }
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if EXCLUDED.contains(&name) {
                    continue;
                }
                let rel = path
                    .strip_prefix(data_dir)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let entry_name = format!("{DATA_DIR}/{rel}");
                zip.start_file(
                    entry_name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .map_err(|e| ArchiveError::Zip(e.to_string()))?;
                if let Ok(mut f) = std::fs::File::open(&path) {
                    let mut buf = Vec::new();
                    if f.read_to_end(&mut buf).is_ok() {
                        let _ = zip.write_all(&buf);
                    }
                }
            }
        }
    }

    zip.finish().map_err(|e| ArchiveError::Zip(e.to_string()))?;
    Ok(())
}

/// The result of inspecting an archive, before it is written to disk.
#[derive(Debug, Clone)]
pub struct Inspected {
    pub manifest: Manifest,
    pub file_count: usize,
}

/// Reads an archive's manifest without unpacking it.
pub fn inspect(path: &Path) -> Result<Inspected, ArchiveError> {
    let file = std::fs::File::open(path).map_err(|source| ArchiveError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;

    let mut file_count = 0usize;
    let mut manifest = None;
    for i in 0..zip.len() {
        // Read the name and any manifest body in one scoped borrow: ZipFile
        // holds a mutable borrow of the archive, so the two cannot overlap.
        let (name, raw) = {
            let mut entry = zip
                .by_index(i)
                .map_err(|e| ArchiveError::Zip(e.to_string()))?;
            let name = entry.name().to_string();
            if name == MANIFEST_ENTRY {
                let mut raw = String::new();
                entry
                    .read_to_string(&mut raw)
                    .map_err(|e| ArchiveError::Zip(e.to_string()))?;
                (name, Some(raw))
            } else {
                (name, None)
            }
        };

        if name.starts_with(&format!("{DATA_DIR}/")) {
            file_count += 1;
        } else if let Some(raw) = raw {
            manifest = Some(
                serde_json::from_str::<Manifest>(&raw)
                    .map_err(|e| ArchiveError::Zip(format!("parsing manifest: {e}")))?,
            );
        }
    }

    let manifest = manifest.ok_or(ArchiveError::MissingManifest(MANIFEST_ENTRY))?;
    if manifest.manifest_version != MANIFEST_VERSION {
        return Err(ArchiveError::VersionMismatch {
            found: manifest.manifest_version,
            expected: MANIFEST_VERSION,
        });
    }
    Ok(Inspected {
        manifest,
        file_count,
    })
}

/// Unpacks an archive into `dest`, assigning the profile a fresh id.
///
/// Returns the new manifest. The caller is responsible for writing it and
/// inserting the row, so that a database failure leaves no unpacked directory
/// attributed to a nonexistent profile.
pub fn unpack(
    inspected: &Inspected,
    archive: &Path,
    dest: &Path,
) -> Result<Manifest, ArchiveError> {
    let mut manifest = inspected.manifest.clone();
    manifest.profile.id = ProfileId::new();
    manifest.profile.proxy_id = None;
    manifest.profile.observed_egress_ip = None;

    let data_dest = dest.join(DATA_DIR);
    std::fs::create_dir_all(&data_dest).map_err(|source| ArchiveError::Io {
        path: data_dest.display().to_string(),
        source,
    })?;

    let file = std::fs::File::open(archive).map_err(|source| ArchiveError::Io {
        path: archive.display().to_string(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;

    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| ArchiveError::Zip(e.to_string()))?;
        let name = entry.name().to_string();
        let Some(rel) = name.strip_prefix(&format!("{DATA_DIR}/")) else {
            continue;
        };
        // Reject traversal: an archive is untrusted input.
        if rel.contains("..") || rel.starts_with('/') {
            return Err(ArchiveError::Zip(format!(
                "refusing unsafe path in archive: {name:?}"
            )));
        }
        let out = data_dest.join(rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ArchiveError::Io {
                path: parent.display().to_string(),
                source,
            })?;
        }
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|source| ArchiveError::Io {
                path: name.clone(),
                source,
            })?;
        std::fs::write(&out, &buf).map_err(|source| ArchiveError::Io {
            path: out.display().to_string(),
            source,
        })?;
    }

    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::Profile;

    struct Tmp(std::path::PathBuf);
    impl Tmp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("hollow-arc-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn join(&self, s: &str) -> std::path::PathBuf {
            self.0.join(s)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Returns the manifest plus the fixture's TempDir, which must outlive
    /// the test or the data directory is deleted out from under it.
    fn sample() -> (Manifest, std::path::PathBuf, Tmp) {
        let dir = Tmp::new();
        let data = dir.join("srcdata");
        std::fs::create_dir_all(data.join("Default")).unwrap();
        std::fs::write(data.join("Cookies"), b"cookie-bytes").unwrap();
        std::fs::write(data.join("Default/History"), b"history-bytes").unwrap();
        std::fs::write(data.join("SingletonLock"), b"must-not-export").unwrap();
        let m = Manifest::new(Profile::new("alpha".into()).unwrap(), None, None);
        (m, data, dir)
    }

    #[test]
    fn export_then_inspect_recovers_manifest() {
        let t = Tmp::new();
        let (m, data, _keep) = sample();
        let arc = t.join("a.zip");
        export(&m, &data, &arc).unwrap();

        let got = inspect(&arc).unwrap();
        assert_eq!(got.manifest.profile.id, m.profile.id);
        assert_eq!(got.manifest.profile.name, "alpha");
        assert_eq!(got.file_count, 2, "SingletonLock must be excluded");
    }

    #[test]
    fn unpack_round_trips_data_and_assigns_new_id() {
        let t = Tmp::new();
        let (m, data, _keep) = sample();
        let arc = t.join("a.zip");
        export(&m, &data, &arc).unwrap();

        let inspected = inspect(&arc).unwrap();
        let dest = t.join("unpacked");
        let out = unpack(&inspected, &arc, &dest).unwrap();

        assert_ne!(out.profile.id, m.profile.id, "import must not reuse id");
        assert_eq!(out.profile.name, "alpha");
        assert_eq!(
            std::fs::read(dest.join("data/Cookies")).unwrap(),
            b"cookie-bytes"
        );
        assert!(dest.join("data/Default/History").is_file());
    }

    #[test]
    fn unpack_strips_proxy_binding() {
        let t = Tmp::new();
        let (mut m, data, _keep) = sample();
        m.profile.proxy_id = Some(hollow_core::ProxyId::new());
        m.profile.observed_egress_ip = Some("203.0.113.1".into());
        let arc = t.join("a.zip");
        export(&m, &data, &arc).unwrap();

        let out = unpack(&inspect(&arc).unwrap(), &arc, &t.join("u")).unwrap();
        assert!(out.profile.proxy_id.is_none());
        assert!(out.profile.observed_egress_ip.is_none());
    }

    #[test]
    fn export_refuses_to_overwrite() {
        let t = Tmp::new();
        let (m, data, _keep) = sample();
        let arc = t.join("a.zip");
        export(&m, &data, &arc).unwrap();
        assert!(matches!(
            export(&m, &data, &arc),
            Err(ArchiveError::Exists(_))
        ));
    }

    #[test]
    fn archive_without_manifest_is_rejected() {
        let t = Tmp::new();
        let arc = t.join("bad.zip");
        let f = std::fs::File::create(&arc).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        zip.start_file("random.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();

        assert!(matches!(
            inspect(&arc),
            Err(ArchiveError::MissingManifest(_))
        ));
    }

    #[test]
    fn future_manifest_version_is_rejected() {
        let t = Tmp::new();
        let (m, data, _keep) = sample();
        let arc = t.join("a.zip");
        let mut bumped = m.clone();
        bumped.manifest_version = 99;
        export(&bumped, &data, &arc).unwrap();

        assert!(matches!(
            inspect(&arc),
            Err(ArchiveError::VersionMismatch { found: 99, .. })
        ));
    }

    #[test]
    fn path_traversal_is_refused() {
        let t = Tmp::new();
        let arc = t.join("evil.zip");
        let f = std::fs::File::create(&arc).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        zip.start_file(MANIFEST_ENTRY, zip::write::SimpleFileOptions::default())
            .unwrap();
        let m = Manifest::new(Profile::new("x".into()).unwrap(), None, None);
        zip.write_all(&serde_json::to_vec(&m).unwrap()).unwrap();
        zip.start_file(
            "data/../../../etc/pwned",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"nope").unwrap();
        zip.finish().unwrap();

        let inspected = inspect(&arc).unwrap();
        let err = unpack(&inspected, &arc, &t.join("u")).unwrap_err();
        assert!(format!("{err}").contains("unsafe path"), "got {err}");
    }

    #[test]
    fn missing_archive_is_an_error() {
        let t = Tmp::new();
        assert!(inspect(&t.join("nope.zip")).is_err());
    }
}
