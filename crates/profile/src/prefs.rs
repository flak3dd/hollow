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

/// Updates `browser.window_placement` in `<user_data_dir>/Default/Preferences`
/// before spawn so a profile switched to a new blueprint (e.g. `1512×982` desktop
/// → `360×780` or `412×915` Android mobile) opens at its configured dimensions
/// rather than restoring a stale saved window rectangle.
pub fn apply_window_prefs(user_data_dir: &Path, width: u32, height: u32) -> std::io::Result<()> {
    let default_dir = user_data_dir.join("Default");
    std::fs::create_dir_all(&default_dir)?;
    let path = default_dir.join("Preferences");

    let mut root = read_object(&path).unwrap_or_else(|| json!({}));
    let left: i64 = 80;
    let top: i64 = 60;
    let right: i64 = left + i64::from(width.max(320));
    let bottom: i64 = top + i64::from(height.max(480));

    let browser = root
        .as_object_mut()
        .expect("root is object")
        .entry("browser")
        .or_insert_with(|| json!({}));
    if !browser.is_object() {
        *browser = json!({});
    }
    let placement = browser
        .as_object_mut()
        .expect("browser is object")
        .entry("window_placement")
        .or_insert_with(|| json!({}));
    if !placement.is_object() {
        *placement = json!({});
    }
    placement["left"] = json!(left);
    placement["top"] = json!(top);
    placement["right"] = json!(right);
    placement["bottom"] = json!(bottom);
    placement["maximized"] = json!(false);
    placement["minimized"] = json!(false);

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
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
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

    #[test]
    fn window_prefs_merge_into_existing_placement_and_failed_rename_cleans_up_tmp() {
        let dir = temp_dir();
        let default_dir = dir.join("Default");
        std::fs::create_dir_all(&default_dir).unwrap();
        std::fs::write(
            default_dir.join("Preferences"),
            r#"{"browser":{"window_placement":{"work_area_left":0,"work_area_top":25,"work_area_right":1512,"work_area_bottom":982,"maximized":true}}}"#,
        )
        .unwrap();

        apply_window_prefs(&dir, 390, 844).unwrap();
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(default_dir.join("Preferences")).unwrap(),
        )
        .unwrap();
        assert_eq!(v["browser"]["window_placement"]["work_area_top"], 25);
        assert_eq!(v["browser"]["window_placement"]["work_area_right"], 1512);
        assert_eq!(v["browser"]["window_placement"]["left"], 80);
        assert_eq!(v["browser"]["window_placement"]["top"], 60);
        assert_eq!(v["browser"]["window_placement"]["right"], 80 + 390);
        assert_eq!(v["browser"]["window_placement"]["bottom"], 60 + 844);
        assert_eq!(v["browser"]["window_placement"]["maximized"], false);

        // Make target a directory so `std::fs::rename` fails; verify `.prefs.tmp-*` is removed.
        let blocked_dir = dir.join("blocked_target");
        std::fs::create_dir_all(&blocked_dir).unwrap();
        assert!(write_atomic(&blocked_dir, &json!({"a": 1})).is_err());
        let leftover_tmps: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("prefs.tmp-"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "failed rename must remove temp file: {leftover_tmps:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
