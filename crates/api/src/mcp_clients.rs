//! Which AI apps have connected to `hollow-mcp`, and when they were last seen.
//!
//! `hollow-mcp` is a child process of the AI app (Claude Desktop, Cursor), so
//! the Hollow app can't see it directly. Each running `hollow-mcp` writes one
//! small JSON file per client under `<data_root>/mcp-clients/`, refreshed on a
//! heartbeat while connected and stamped `ended_at` on a clean disconnect.
//! `GET /mcp/clients` reads them back.
//!
//! What is recorded is deliberately tiny: the client's self-reported name and
//! version from the MCP handshake, plus timestamps. Never tokens, keys,
//! arguments, tool inputs or results.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How often a connected `hollow-mcp` refreshes its record.
pub const HEARTBEAT_SECS: u64 = 60;
/// A record older than this (with no `ended_at`) is treated as disconnected:
/// the process died without a clean exit.
pub const STALE_AFTER_SECS: u64 = HEARTBEAT_SECS * 2 + 30;

const DIR: &str = "mcp-clients";
const MAX_FIELD: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientRecord {
    /// The client's self-reported name (`clientInfo.name`), trimmed.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Unix seconds.
    pub first_seen: u64,
    /// Unix seconds.
    pub last_seen: u64,
    /// Unix seconds; set on a clean disconnect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
}

/// What `GET /mcp/clients` returns for one client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientStatus {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub first_seen: u64,
    pub last_seen: u64,
    pub connected: bool,
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Keeps printable characters only and caps the length, so a hostile or
/// buggy client can't write paths, control characters or huge strings.
pub fn clean_field(raw: &str) -> String {
    let s: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_FIELD)
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() {
        "unknown".into()
    } else {
        s
    }
}

/// A file-name-safe slug for a client name.
fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "unknown".into()
    } else {
        s
    }
}

fn dir(data_root: &Path) -> PathBuf {
    data_root.join(DIR)
}

fn path_for(data_root: &Path, name: &str) -> PathBuf {
    dir(data_root).join(format!("{}.json", slug(name)))
}

/// Records a connection or heartbeat for `name`. `first_seen` survives
/// across connections; `ended_at` is cleared while connected.
pub fn touch(
    data_root: &Path,
    name: &str,
    version: Option<&str>,
    now: u64,
) -> std::io::Result<ClientRecord> {
    let name = clean_field(name);
    let path = path_for(data_root, &name);
    let first_seen = read(&path).map(|r| r.first_seen).unwrap_or(now);
    let record = ClientRecord {
        name,
        version: version.map(clean_field),
        first_seen,
        last_seen: now,
        ended_at: None,
    };
    write(&path, &record)?;
    Ok(record)
}

/// Marks `name` as cleanly disconnected at `now`.
pub fn end(data_root: &Path, name: &str, now: u64) -> std::io::Result<()> {
    let name = clean_field(name);
    let path = path_for(data_root, &name);
    if let Some(mut r) = read(&path) {
        r.last_seen = now;
        r.ended_at = Some(now);
        write(&path, &r)?;
    }
    Ok(())
}

/// Every recorded client, most recently seen first.
pub fn list(data_root: &Path, now: u64) -> Vec<ClientStatus> {
    let Ok(entries) = std::fs::read_dir(dir(data_root)) else {
        return Vec::new();
    };
    let mut out: Vec<ClientStatus> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| read(&e.path()))
        .map(|r| ClientStatus {
            connected: r.ended_at.is_none() && now.saturating_sub(r.last_seen) <= STALE_AFTER_SECS,
            name: r.name,
            version: r.version,
            first_seen: r.first_seen,
            last_seen: r.last_seen,
        })
        .collect();
    out.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then(a.name.cmp(&b.name)));
    out
}

fn read(path: &Path) -> Option<ClientRecord> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write(path: &Path, record: &ClientRecord) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(record)?)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway folder under the system temp dir, removed on drop.
    struct Scratch(PathBuf);
    impl Scratch {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn scratch() -> Scratch {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "hollow-mcp-clients-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    #[test]
    fn a_connection_is_recorded_refreshed_and_ended() {
        let dir = scratch();
        touch(dir.path(), "claude-ai", Some("0.1.0"), 1_000).unwrap();
        touch(dir.path(), "claude-ai", Some("0.1.0"), 1_060).unwrap();
        let l = list(dir.path(), 1_070);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].first_seen, 1_000);
        assert_eq!(l[0].last_seen, 1_060);
        assert!(l[0].connected);

        end(dir.path(), "claude-ai", 1_100).unwrap();
        let l = list(dir.path(), 1_101);
        assert!(!l[0].connected);
        assert_eq!(l[0].last_seen, 1_100);
    }

    #[test]
    fn a_silent_client_goes_stale() {
        let dir = scratch();
        touch(dir.path(), "cursor-vscode", None, 1_000).unwrap();
        assert!(
            list(dir.path(), 1_000 + STALE_AFTER_SECS)
                .first()
                .unwrap()
                .connected
        );
        assert!(
            !list(dir.path(), 1_001 + STALE_AFTER_SECS)
                .first()
                .unwrap()
                .connected
        );
    }

    #[test]
    fn names_are_cleaned_and_cannot_escape_the_folder() {
        let dir = scratch();
        let r = touch(dir.path(), "../../etc/passwd\u{7}", None, 5).unwrap();
        assert_eq!(r.name, "../../etc/passwd");
        let files: Vec<_> = std::fs::read_dir(dir.path().join(DIR)).unwrap().collect();
        assert_eq!(files.len(), 1);
        assert!(!dir.path().join("etc").exists());
        let long = "x".repeat(500);
        assert_eq!(
            touch(dir.path(), &long, None, 5).unwrap().name.len(),
            MAX_FIELD
        );
    }

    #[test]
    fn only_name_version_and_times_are_stored() {
        let dir = scratch();
        touch(dir.path(), "claude-ai", Some("1.2"), 7).unwrap();
        let raw = std::fs::read_to_string(path_for(dir.path(), "claude-ai")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["first_seen", "last_seen", "name", "version"]);
    }

    #[test]
    fn no_folder_means_no_clients() {
        let dir = scratch();
        assert!(list(dir.path(), 0).is_empty());
    }
}
