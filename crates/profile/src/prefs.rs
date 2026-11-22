//! Chrome Preferences patches applied before spawn.
//!
//! # Why this touches `data/`
//!
//! The profile layout docs say the engine's `--user-data-dir` is opaque. That
//! stays true for cookies, history, and Local Storage. Homepage is the one
//! exception: Chrome only honours a persistent homepage / startup URL through
//! `Default/Preferences` (`homepage`, `session.restore_on_startup`,
//! `session.startup_urls`). The `--homepage` flag alone sets the home-button
//! target; without Preferences, a reopen or a new window ignores the setting.
//!
//! These writes run only while the browser is not running (immediately before
//! spawn), merge into any existing Preferences object, and never delete keys
//! Hollow does not own.

use std::path::Path;

use serde_json::{json, Value};

/// Chrome `session.restore_on_startup` value: open the URLs in
/// `session.startup_urls`.
const RESTORE_OPEN_URLS: i64 = 4;

/// Merges homepage + startup URL keys into `<user_data_dir>/Default/Preferences`.
///
/// Creates `Default/` when missing. If Preferences already exists and parses as
/// a JSON object, unrelated keys are preserved. A corrupt or non-object file is
/// replaced with a minimal object carrying only the homepage keys — better a
/// fresh prefs file than refusing to launch.
pub fn apply_homepage_prefs(user_data_dir: &Path, homepage: &str) -> std::io::Result<()> {
    let default_dir = user_data_dir.join("Default");
    std::fs::create_dir_all(&default_dir)?;
    let path = default_dir.join("Preferences");

    let mut root = read_object(&path).unwrap_or_else(|| json!({}));

    root["homepage"] = Value::String(homepage.to_string());
    root["homepage_is_newtabpage"] = Value::Bool(false);

    let session = root
        .as_object_mut()
        .expect("root is object")
        .entry("session")
        .or_insert_with(|| json!({}));
    if !session.is_object() {
        *session = json!({});
    }
    session["restore_on_startup"] = Value::Number(RESTORE_OPEN_URLS.into());
    session["startup_urls"] = json!([homepage]);

    let profile = root
        .as_object_mut()
        .expect("root is object")
        .entry("profile")
        .or_insert_with(|| json!({}));
    if !profile.is_object() {
        *profile = json!({});
    }
    profile["exit_type"] = Value::String("Normal".into());
    profile["exited_cleanly"] = Value::Bool(true);

    write_atomic(&path, &root)
}

fn read_object(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    value.is_object().then_some(value)
}

fn write_atomic(path: &Path, value: &Value) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("prefs.tmp-{}", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> std::path::PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("hollow-prefs-{n}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_homepage_and_startup_urls_on_a_fresh_profile() {
        let dir = temp_dir();
        apply_homepage_prefs(&dir, "https://example.com/home").unwrap();
        let raw = std::fs::read_to_string(dir.join("Default/Preferences")).unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["homepage"], "https://example.com/home");
        assert_eq!(v["homepage_is_newtabpage"], false);
        assert_eq!(v["session"]["restore_on_startup"], 4);
        assert_eq!(
            v["session"]["startup_urls"],
            json!(["https://example.com/home"])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merges_without_clobbering_unrelated_keys() {
        let dir = temp_dir();
        let default_dir = dir.join("Default");
        std::fs::create_dir_all(&default_dir).unwrap();
        std::fs::write(
            default_dir.join("Preferences"),
            r#"{"profile":{"name":"Person 1"},"session":{"some_other":true}}"#,
        )
        .unwrap();
        apply_homepage_prefs(&dir, "https://hollow.test/").unwrap();
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(default_dir.join("Preferences")).unwrap(),
        )
        .unwrap();
        assert_eq!(v["profile"]["name"], "Person 1");
        assert_eq!(v["session"]["some_other"], true);
        assert_eq!(
            v["session"]["startup_urls"],
            json!(["https://hollow.test/"])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
