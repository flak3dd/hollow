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
//!
//! # Reading one
//!
//! Since an archive may be one somebody else handed us, every size and every
//! name in it is assumed hostile:
//!
//! * [`Limits`] bounds the entry count and the expanded byte count, so a few
//!   kilobytes of deflate cannot fill the disk (a zip bomb).
//! * [`safe_relative`] admits only plain path components, so `..`, absolute
//!   names, and drive prefixes cannot write outside the profile.
//! * Directory entries are skipped rather than written, symlink entries are
//!   skipped rather than recreated, and the manifest is size-capped before it
//!   is parsed.
//! * A failed export leaves no file behind: the zip is written to a sibling
//!   and renamed into place.

use crate::{Manifest, MANIFEST_VERSION};
use hollow_core::ProfileId;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

const MANIFEST_ENTRY: &str = "manifest.json";
const DATA_DIR: &str = "data";
/// Files that must never leave the machine in an archive.
const EXCLUDED: &[&str] = &[
    "SingletonLock",
    "SingletonCookie",
    "SingletonSocket",
    "lockfile",
];

/// Longest entry name accepted from an archive.
///
/// Well above `PATH_MAX` on every platform we run on, but short enough that a
/// header claiming a megabyte-long name cannot be used as memory pressure.
const MAX_ENTRY_NAME_BYTES: usize = 4096;

/// Caps applied when writing and reading an archive.
///
/// These are a struct rather than constants so the failure paths can be tested
/// with a handful of bytes instead of gigabyte fixtures; production uses
/// [`Limits::default`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Most entries an archive may contain. The default is far above any real
    /// profile: a Chrome user-data-dir with a warm cache is tens of thousands
    /// of files, not hundreds of thousands.
    pub max_entries: usize,
    /// Most bytes the archive may expand to, counted as they are written so a
    /// lying header cannot get past it. Used in both directions: a profile
    /// larger than this is refused on export rather than filling the disk.
    pub max_uncompressed_bytes: u64,
    /// Most bytes the manifest may occupy. The manifest is small by
    /// construction; anything approaching this is padding.
    pub max_manifest_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 200_000,
            // 8 GiB: roughly eight times a well-used profile, and four orders
            // of magnitude below what a small zip bomb expands to.
            max_uncompressed_bytes: 8 * 1024 * 1024 * 1024,
            max_manifest_bytes: 1024 * 1024,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("archive already exists at {0}")]
    Exists(std::path::PathBuf),

    #[error("not a hollow archive: {0} is missing")]
    MissingManifest(&'static str),

    #[error("manifest in archive is version {found}, this build reads version {expected}")]
    VersionMismatch { found: u32, expected: u32 },

    /// An entry name that would write outside the archive's own tree.
    #[error("refusing unsafe path in archive: {0:?}")]
    UnsafePath(String),

    /// More entries than [`Limits::max_entries`] allows.
    #[error("archive has {got} entries, over the {limit} allowed")]
    TooManyEntries { got: usize, limit: usize },

    /// More bytes than a [`Limits`] cap allows, counting the manifest and the
    /// expanded data separately so the message says which one blew up.
    #[error("archive {what} is over the {limit}-byte limit")]
    TooLarge { what: &'static str, limit: u64 },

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
    export_with(manifest, data_dir, dest, &Limits::default())
}

/// Exports with explicit caps, for tests and for callers that want a stricter
/// budget than the default.
pub fn export_with(
    manifest: &Manifest,
    data_dir: &Path,
    dest: &Path,
    limits: &Limits,
) -> Result<(), ArchiveError> {
    if dest.exists() {
        return Err(ArchiveError::Exists(dest.to_path_buf()));
    }
    // Written beside the target and renamed, so a failure half-way through
    // cannot leave a truncated zip wearing the caller's chosen name. An
    // importer would then report a checksum error and blame the transport.
    let tmp = temp_sibling(dest);
    let result = write_archive(manifest, data_dir, &tmp, limits).and_then(|()| {
        std::fs::rename(&tmp, dest).map_err(|source| ArchiveError::Io {
            path: dest.display().to_string(),
            source,
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// A hidden, unique name next to `dest`, so the rename is same-directory and
/// therefore atomic on every filesystem we care about.
fn temp_sibling(dest: &Path) -> PathBuf {
    let mut name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive.zip".to_string());
    name.push_str(&format!(".tmp-{}", uuid::Uuid::new_v4()));
    dest.with_file_name(name)
}

/// The body of [`export_with`], writing to a path that does not yet exist.
fn write_archive(
    manifest: &Manifest,
    data_dir: &Path,
    dest: &Path,
    limits: &Limits,
) -> Result<(), ArchiveError> {
    let file = std::fs::File::create(dest).map_err(|source| ArchiveError::Io {
        path: dest.display().to_string(),
        source,
    })?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));

    let json = serde_json::to_vec_pretty(manifest)
        .map_err(|e| ArchiveError::Zip(format!("serialising manifest: {e}")))?;
    if json.len() as u64 > limits.max_manifest_bytes {
        return Err(ArchiveError::TooLarge {
            what: "manifest",
            limit: limits.max_manifest_bytes,
        });
    }
    zip.start_file(MANIFEST_ENTRY, zip::write::SimpleFileOptions::default())
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;
    zip.write_all(&json)
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;

    let mut entries = 1usize; // the manifest
    let mut written = 0u64;

    if data_dir.is_dir() {
        let mut stack = vec![data_dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read_dir.flatten() {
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
                // Opened before the entry is started, so a file that vanished
                // between the walk and the open leaves no empty entry behind.
                // That race is real: the browser has been asked to stop, but
                // its own shutdown can still be unlinking temp files.
                let mut f = match std::fs::File::open(&path) {
                    Ok(f) => f,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(source) => {
                        return Err(ArchiveError::Io {
                            path: path.display().to_string(),
                            source,
                        })
                    }
                };
                entries += 1;
                if entries > limits.max_entries {
                    return Err(ArchiveError::TooManyEntries {
                        got: entries,
                        limit: limits.max_entries,
                    });
                }
                zip.start_file(
                    format!("{DATA_DIR}/{rel}"),
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .map_err(|e| ArchiveError::Zip(e.to_string()))?;
                // Streamed rather than buffered whole: one large file is
                // normal, and reading it into a `Vec` first is an allocation
                // nobody asked for.
                let copied =
                    std::io::copy(&mut f, &mut zip).map_err(|source| ArchiveError::Io {
                        path: path.display().to_string(),
                        source,
                    })?;
                written = written.saturating_add(copied);
                if written > limits.max_uncompressed_bytes {
                    return Err(ArchiveError::TooLarge {
                        what: "contents",
                        limit: limits.max_uncompressed_bytes,
                    });
                }
            }
        }
    }

    // `finish` hands back the buffered writer, and an unflushed `BufWriter`
    // drops its tail silently: the flush is checked rather than implied.
    let mut inner = zip.finish().map_err(|e| ArchiveError::Zip(e.to_string()))?;
    inner.flush().map_err(|source| ArchiveError::Io {
        path: dest.display().to_string(),
        source,
    })?;
    Ok(())
}

/// Entry names arrive as whatever the writer put there: Windows tools separate
/// with `\`, and some writers prefix `./`. Both describe the same tree.
fn normalise_entry_name(name: &str) -> String {
    let replaced = name.replace('\\', "/");
    let mut s = replaced.as_str();
    while let Some(rest) = s.strip_prefix("./") {
        s = rest;
    }
    s.to_string()
}

/// Turns an archive-relative name into a path that cannot escape its parent.
///
/// Every component has to be a plain name. An absolute path, a drive prefix, a
/// `..` step, a NUL, or an empty name all mean the archive was built to write
/// somewhere other than its own directory. (`Path::components` already folds an
/// interior `.` away, so only a leading one reaches the match as `CurDir`.)
///
/// Checked component by component rather than by searching for `".."`, so a
/// file legitimately named `notes..txt` survives the trip.
fn safe_relative(rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return None;
    }
    let mut out = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// The result of inspecting an archive, before it is written to disk.
#[derive(Debug, Clone)]
pub struct Inspected {
    pub manifest: Manifest,
    pub file_count: usize,
}

/// Reads an archive's manifest without unpacking it.
pub fn inspect(path: &Path) -> Result<Inspected, ArchiveError> {
    inspect_with(path, &Limits::default())
}

/// Reads an archive's manifest under explicit caps.
///
/// Only the manifest is parsed, but the archive is walked in full, so the entry
/// count and the manifest's size are both bounded here: a zip can declare
/// millions of entries, and the manifest entry can itself be padded to
/// gigabytes.
pub fn inspect_with(path: &Path, limits: &Limits) -> Result<Inspected, ArchiveError> {
    let file = std::fs::File::open(path).map_err(|source| ArchiveError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| ArchiveError::Zip(e.to_string()))?;

    if zip.len() > limits.max_entries {
        return Err(ArchiveError::TooManyEntries {
            got: zip.len(),
            limit: limits.max_entries,
        });
    }

    let mut file_count = 0usize;
    let mut manifest: Option<Manifest> = None;
    for i in 0..zip.len() {
        // Read the name and any manifest body in one scoped borrow: ZipFile
        // holds a mutable borrow of the archive, so the two cannot overlap.
        let raw = {
            let mut entry = zip
                .by_index(i)
                .map_err(|e| ArchiveError::Zip(e.to_string()))?;
            let name = normalise_entry_name(
                &entry
                    .name()
                    .map_err(|e| ArchiveError::Zip(e.to_string()))?,
            );
            let is_dir = entry.is_dir();
            let is_symlink = entry.is_symlink();

            if name == MANIFEST_ENTRY && !is_dir {
                if manifest.is_some() {
                    // Two manifests means two possible profiles, and picking
                    // one silently is how a transfer gets replaced by a
                    // different one.
                    return Err(ArchiveError::Zip(
                        "archive contains more than one manifest.json".into(),
                    ));
                }
                if entry.size() > limits.max_manifest_bytes {
                    return Err(ArchiveError::TooLarge {
                        what: "manifest",
                        limit: limits.max_manifest_bytes,
                    });
                }
                let mut raw = String::new();
                // Capped even though the declared size was checked: the header
                // is part of the untrusted input.
                (&mut entry)
                    .take(limits.max_manifest_bytes + 1)
                    .read_to_string(&mut raw)
                    .map_err(|e| ArchiveError::Zip(e.to_string()))?;
                if raw.len() as u64 > limits.max_manifest_bytes {
                    return Err(ArchiveError::TooLarge {
                        what: "manifest",
                        limit: limits.max_manifest_bytes,
                    });
                }
                Some(raw)
            } else {
                // Directory entries are how most zip writers record a tree; we
                // write none ourselves, and counting them would make a
                // re-imported archive report a different file count than the
                // one it came from.
                let counts = !is_dir
                    && !is_symlink
                    && name.starts_with(&format!("{DATA_DIR}/"))
                    && name.len() > DATA_DIR.len() + 1;
                if counts {
                    file_count += 1;
                }
                None
            }
        };

        if let Some(raw) = raw {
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
    unpack_with(inspected, archive, dest, &Limits::default())
}

/// Unpacks under explicit caps.
///
/// On error the caller owns whatever was written: this function does not clean
/// up `dest`, because the API layer stages into a scratch directory it can
/// delete wholesale, and a half-unpacked tree left in place is easier to look at
/// than a half-unpacked tree deleted underneath a debugger.
pub fn unpack_with(
    inspected: &Inspected,
    archive: &Path,
    dest: &Path,
    limits: &Limits,
) -> Result<Manifest, ArchiveError> {
    let mut manifest = inspected.manifest.clone();
    let had_proxy = manifest.profile.proxy_id.is_some() || manifest.profile.proxy_required;
    manifest.profile.id = ProfileId::new();
    manifest.profile.proxy_id = None;
    manifest.profile.proxy_required = had_proxy;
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

    if zip.len() > limits.max_entries {
        return Err(ArchiveError::TooManyEntries {
            got: zip.len(),
            limit: limits.max_entries,
        });
    }

    let mut written = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| ArchiveError::Zip(e.to_string()))?;
        // A directory entry carries no data, and `data/` itself would be
        // written as a file and fail with "is a directory". `zip -r` emits
        // these, so skipping them is what makes a foreign archive importable.
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|e| ArchiveError::Zip(e.to_string()))?
            .into_owned();
        if name.len() > MAX_ENTRY_NAME_BYTES {
            // Sliced on a character boundary: the name came off a header, so it
            // may be any UTF-8 at all.
            let end = name
                .char_indices()
                .map(|(i, _)| i)
                .take_while(|i| *i <= MAX_ENTRY_NAME_BYTES)
                .last()
                .unwrap_or(0);
            return Err(ArchiveError::UnsafePath(format!(
                "{}… ({} bytes)",
                &name[..end],
                name.len()
            )));
        }
        let name = normalise_entry_name(&name);
        let Some(rel) = name.strip_prefix(&format!("{DATA_DIR}/")) else {
            continue;
        };
        // Reject traversal: an archive is untrusted input.
        let Some(rel) = safe_relative(rel) else {
            return Err(ArchiveError::UnsafePath(name));
        };
        // A symlink entry stores its target as the body. Writing that body as a
        // file is harmless but wrong, and recreating the link would let the
        // archive point at anything on this machine, so neither is done.
        if entry.is_symlink() {
            continue;
        }

        let out = data_dest.join(&rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ArchiveError::Io {
                path: parent.display().to_string(),
                source,
            })?;
        }

        let remaining = limits.max_uncompressed_bytes.saturating_sub(written);
        if entry.size() > remaining {
            return Err(ArchiveError::TooLarge {
                what: "contents",
                limit: limits.max_uncompressed_bytes,
            });
        }
        // Written straight to the file rather than through a `Vec`: the point of
        // the cap is that a claimed size can be a lie, and streaming is what
        // keeps a lying header from becoming an allocation.
        let mut f = std::fs::File::create(&out).map_err(|source| ArchiveError::Io {
            path: out.display().to_string(),
            source,
        })?;
        let copied =
            std::io::copy(&mut (&mut entry).take(remaining + 1), &mut f).map_err(|source| {
                ArchiveError::Io {
                    path: out.display().to_string(),
                    source,
                }
            })?;
        if copied > remaining {
            return Err(ArchiveError::TooLarge {
                what: "contents",
                limit: limits.max_uncompressed_bytes,
            });
        }
        written += copied;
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
        fn path(&self) -> &Path {
            &self.0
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
        let m = Manifest::new(Profile::new("alpha".into()).unwrap(), None);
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
        let m = Manifest::new(Profile::new("x".into()).unwrap(), None);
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

    // ---- hardening ----

    /// Builds a zip from `(name, body, unix mode)` triples, so a test can write
    /// archives our own exporter never would: directory entries, symlink
    /// entries, absolute names, backslash separators, and padded manifests.
    fn write_zip(path: &Path, entries: &[(&str, &[u8], u32)]) {
        let f = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(f);
        for (name, body, mode) in entries {
            zip.start_file(
                *name,
                zip::write::SimpleFileOptions::default().unix_permissions(*mode),
            )
            .unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap();
    }

    fn manifest_body(m: &Manifest) -> Vec<u8> {
        serde_json::to_vec(m).unwrap()
    }

    #[test]
    fn safe_relative_admits_only_plain_names() {
        assert_eq!(
            safe_relative("Default/History").unwrap(),
            PathBuf::from("Default/History")
        );
        // A name that merely contains dots is not traversal. The old
        // `contains("..")` check refused this one.
        assert!(safe_relative("notes..txt").is_some());
        // An interior `.` is folded away by `Path::components`, and harmless.
        assert!(safe_relative("a/./b").is_some());
        for bad in ["", "../x", "a/../../b", "/etc/passwd", "./a", "a\0b"] {
            assert!(safe_relative(bad).is_none(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn entry_names_are_normalised_for_both_separators() {
        assert_eq!(normalise_entry_name("data\\Cookies"), "data/Cookies");
        assert_eq!(normalise_entry_name("./manifest.json"), "manifest.json");
        assert_eq!(
            normalise_entry_name("data/Default/History"),
            "data/Default/History"
        );
    }

    #[test]
    fn a_failed_export_leaves_neither_a_destination_nor_a_temp_file() {
        let t = Tmp::new();
        let (m, data, _keep) = sample();
        let arc = t.join("a.zip");
        let limits = Limits {
            max_uncompressed_bytes: 4,
            ..Limits::default()
        };

        let err = export_with(&m, &data, &arc, &limits).unwrap_err();
        assert!(
            matches!(
                err,
                ArchiveError::TooLarge {
                    what: "contents",
                    ..
                }
            ),
            "got {err}"
        );
        assert!(!arc.exists(), "a partial archive was left at {arc:?}");
        let leftovers: Vec<String> = std::fs::read_dir(t.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".tmp-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn export_enforces_the_entry_cap() {
        let t = Tmp::new();
        let (m, data, _keep) = sample();
        let limits = Limits {
            max_entries: 1, // the manifest alone
            ..Limits::default()
        };
        let err = export_with(&m, &data, &t.join("a.zip"), &limits).unwrap_err();
        assert!(
            matches!(err, ArchiveError::TooManyEntries { limit: 1, .. }),
            "got {err}"
        );
    }

    #[test]
    fn a_large_file_survives_the_streamed_round_trip() {
        let t = Tmp::new();
        let dir = Tmp::new();
        let data = dir.join("srcdata");
        std::fs::create_dir_all(&data).unwrap();
        // Big enough that a buffered copy and a truncated one would differ,
        // small enough to stay fast.
        let body: Vec<u8> = (0..256 * 1024).map(|i| (i % 251) as u8).collect();
        std::fs::write(data.join("blob"), &body).unwrap();
        let m = Manifest::new(Profile::new("big".into()).unwrap(), None);

        let arc = t.join("a.zip");
        export(&m, &data, &arc).unwrap();
        let dest = t.join("u");
        unpack(&inspect(&arc).unwrap(), &arc, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("data/blob")).unwrap(), body);
    }

    #[test]
    fn directory_entries_are_skipped_rather_than_written() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("dirs".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("d.zip");
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("data/", b"", 0o040755),
                ("data/Default/", b"", 0o040755),
                ("data/Default/History", b"history-bytes", 0o100644),
            ],
        );

        let inspected = inspect(&arc).unwrap();
        assert_eq!(inspected.file_count, 1, "directories are not data files");

        let dest = t.join("u");
        unpack(&inspected, &arc, &dest).unwrap();
        assert!(dest.join("data/Default/History").is_file());
        assert!(
            dest.join("data").is_dir(),
            "the `data/` entry must not overwrite the data directory"
        );
    }

    #[test]
    fn a_name_that_merely_contains_dots_is_kept() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("dots".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("d.zip");
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("data/notes..txt", b"kept", 0o100644),
            ],
        );
        let dest = t.join("u");
        unpack(&inspect(&arc).unwrap(), &arc, &dest).unwrap();
        assert_eq!(
            std::fs::read(dest.join("data/notes..txt")).unwrap(),
            b"kept"
        );
    }

    #[test]
    fn an_absolute_entry_name_is_refused() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("abs".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("abs.zip");
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("data//etc/passwd", b"pwned", 0o100644),
            ],
        );
        let inspected = inspect(&arc).unwrap();
        let err = unpack(&inspected, &arc, &t.join("u")).unwrap_err();
        assert!(matches!(err, ArchiveError::UnsafePath(_)), "got {err}");
    }

    #[test]
    fn backslash_separators_are_normalised_on_unpack() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("win".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("win.zip");
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("data\\Default\\History", b"from-windows", 0o100644),
            ],
        );
        let dest = t.join("u");
        unpack(&inspect(&arc).unwrap(), &arc, &dest).unwrap();
        assert_eq!(
            std::fs::read(dest.join("data/Default/History")).unwrap(),
            b"from-windows"
        );
    }

    #[test]
    fn symlink_entries_are_not_materialised() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("links".into()).unwrap(), None);
        let arc = t.join("links.zip");
        {
            let f = std::fs::File::create(&arc).unwrap();
            let mut zip = zip::ZipWriter::new(f);
            zip.start_file(MANIFEST_ENTRY, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&manifest_body(&m)).unwrap();
            // Written through `add_symlink` because the ordinary builder masks
            // the file-type bits off its mode, and those bits are exactly what
            // marks an entry as a link.
            zip.add_symlink(
                "data/escape",
                "/etc/passwd",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zip.start_file("data/Cookies", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"cookie").unwrap();
            zip.finish().unwrap();
        }

        let inspected = inspect(&arc).unwrap();
        assert_eq!(inspected.file_count, 1, "a symlink is not a data file");

        let dest = t.join("u");
        unpack(&inspected, &arc, &dest).unwrap();
        assert!(!dest.join("data/escape").exists());
        assert_eq!(std::fs::read(dest.join("data/Cookies")).unwrap(), b"cookie");
    }

    #[test]
    fn unpack_enforces_the_expansion_cap() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("bomb".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("bomb.zip");
        let payload = vec![b'a'; 4096];
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("data/big", &payload, 0o100644),
            ],
        );

        let inspected = inspect(&arc).unwrap();
        let limits = Limits {
            max_uncompressed_bytes: 1024,
            ..Limits::default()
        };
        let err = unpack_with(&inspected, &arc, &t.join("u"), &limits).unwrap_err();
        assert!(
            matches!(
                err,
                ArchiveError::TooLarge {
                    what: "contents",
                    ..
                }
            ),
            "got {err}"
        );
    }

    #[test]
    fn inspect_enforces_the_manifest_cap() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("pad".into()).unwrap(), None);
        let mut body = manifest_body(&m);
        body.resize(2048, b' '); // trailing whitespace is still valid JSON
        let arc = t.join("pad.zip");
        write_zip(&arc, &[(MANIFEST_ENTRY, &body, 0o100644)]);

        let limits = Limits {
            max_manifest_bytes: 512,
            ..Limits::default()
        };
        let err = inspect_with(&arc, &limits).unwrap_err();
        assert!(
            matches!(
                err,
                ArchiveError::TooLarge {
                    what: "manifest",
                    ..
                }
            ),
            "got {err}"
        );
    }

    #[test]
    fn inspect_enforces_the_entry_cap() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("many".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("many.zip");
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("data/a", b"a", 0o100644),
                ("data/b", b"b", 0o100644),
            ],
        );
        let limits = Limits {
            max_entries: 2, // the manifest plus one data file
            ..Limits::default()
        };
        let err = inspect_with(&arc, &limits).unwrap_err();
        assert!(
            matches!(err, ArchiveError::TooManyEntries { limit: 2, .. }),
            "got {err}"
        );
    }

    #[test]
    fn two_manifests_are_refused() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("dup".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("dup.zip");
        write_zip(
            &arc,
            &[
                (MANIFEST_ENTRY, &body, 0o100644),
                ("./manifest.json", &body, 0o100644),
            ],
        );
        let err = inspect(&arc).unwrap_err();
        assert!(
            format!("{err}").contains("more than one manifest"),
            "got {err}"
        );
    }

    #[test]
    fn a_dot_slash_manifest_is_still_found() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("dot".into()).unwrap(), None);
        let body = manifest_body(&m);
        let arc = t.join("dot.zip");
        write_zip(&arc, &[("./manifest.json", &body, 0o100644)]);
        let inspected = inspect(&arc).unwrap();
        assert_eq!(inspected.manifest.profile.name, "dot");
    }

    #[test]
    fn an_overlong_entry_name_is_refused() {
        let t = Tmp::new();
        let m = Manifest::new(Profile::new("long".into()).unwrap(), None);
        let body = manifest_body(&m);
        let name = format!("data/{}", "x".repeat(MAX_ENTRY_NAME_BYTES + 1));
        let arc = t.join("long.zip");
        write_zip(
            &arc,
            &[(MANIFEST_ENTRY, &body, 0o100644), (&name, b"x", 0o100644)],
        );
        let inspected = inspect(&arc).unwrap();
        let err = unpack(&inspected, &arc, &t.join("u")).unwrap_err();
        assert!(matches!(err, ArchiveError::UnsafePath(_)), "got {err}");
        assert!(format!("{err}").contains("bytes"), "got {err}");
    }
}
