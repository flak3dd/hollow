//! Materialises the skin as a Chrome theme extension on disk.
//!
//! # Why a directory of generated files
//!
//! Chrome's theming API has no equivalent that a process outside the browser can
//! call. The only supported way for anything that is not the browser itself to
//! set a theme is an extension, and the only way to install an extension at
//! launch is `--load-extension`, which takes a directory path. So the skin has
//! to exist on disk before the browser starts, which means it cannot be a purely
//! in-memory preference the way [`super::appearance`] is.
//!
//! # Why it is regenerated rather than edited
//!
//! The manifest is a pure function of the skin, so rewriting it whole is
//! simpler and safer than patching fields: there is no state to merge and no way
//! for a stale key to survive a rename. A skin change is cheap enough (one small
//! file) that the write cost does not matter, and it only happens on a `set`.
//!
//! # Why an already-running browser does not pick this up
//!
//! `--load-extension` is read once, at startup. Rewriting the manifest while a
//! browser is running changes nothing until it restarts. That is stated in the
//! notice written into the generated file rather than left to be discovered,
//! because "I changed the skin and nothing happened" is the obvious first
//! reaction and it has a cause, not a fault.

use hollow_core::Skin;
use std::path::{Path, PathBuf};

/// The directory name, under the data root, that holds the generated extension.
pub const THEME_DIR: &str = "browser-theme";

/// Where the theme extension lives inside the data root.
pub fn theme_dir(data_root: &Path) -> PathBuf {
    data_root.join(THEME_DIR)
}

/// The manifest path. Public because a caller building a launch command needs
/// the *directory*, but a caller verifying what was written needs this.
pub fn theme_manifest_path(data_root: &Path) -> PathBuf {
    theme_dir(data_root).join("manifest.json")
}

/// Writes the theme extension for `skin`, returning the directory to pass to
/// `--load-extension`.
///
/// Rewritten in full every call, and only on an actual change: Chrome reloads an
/// unpacked extension when its directory's mtime moves, so writing an identical
/// manifest on every `set` would churn a running browser's extension state for
/// no reason. The comparison is on the manifest bytes, which are deterministic
/// for a given skin, so this is exact rather than heuristic.
pub fn write_theme_extension(data_root: &Path, skin: &Skin) -> std::io::Result<PathBuf> {
    let dir = theme_dir(data_root);
    let manifest = hollow_core::theme_manifest(skin, "Hollow Theme", THEME_VERSION);
    // A human opening this file should know it is generated and why it lacks the
    // two skin fields that do not appear in it. Written as a sibling rather than
    // as a JSON field, because `chrome.theme` reads the whole document and an
    // unknown top-level key is a load-time warning.
    let notice = hollow_core::browser_theme::generated_notice(skin);

    std::fs::create_dir_all(&dir)?;

    // Each file is written only if its own contents would change.
    //
    // The two are independent on purpose. The manifest is the file Chrome
    // watches to decide whether to reload the extension, so rewriting it when
    // the skin changed in a way Chrome cannot express causes a reload that
    // changes nothing. The notice names the skin fields including the two the
    // manifest drops, so it *does* have to track those. Checking them together
    // would mean the notice's correctness forces an unnecessary browser reload.
    //
    // Compared as bytes rather than by mtime because mtime moves for reasons
    // unrelated to content, and a copy or restore can make two identical files
    // look different.
    let current =
        |p: PathBuf, want: &str| std::fs::read(&p).is_ok_and(|got| got == want.as_bytes());

    if !current(dir.join("manifest.json"), &manifest) {
        write_atomic(&dir.join("manifest.json"), manifest.as_bytes())?;
    }
    if !current(dir.join("README.txt"), &notice) {
        write_atomic(&dir.join("README.txt"), notice.as_bytes())?;
    }

    Ok(dir)
}

/// Writes bytes via a temp file and a rename.
///
/// The same rule as the appearance file, for the same reason: a browser reading
/// a half-written `manifest.json` either fails to load or loads a theme with
/// missing colours, and in both cases the symptom is a browser that looks
/// subtly wrong rather than one that reports an error.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// The extension's version, which Chrome requires and which must be a
/// dot-separated integer.
///
/// A constant rather than a skin-derived value: the extension has no code and
/// no behaviour to version, and a version that changed with the skin would make
/// Chrome treat a colour tweak as an upgrade, which is both noise in
/// `chrome://extensions` and a needless reload trigger.
const THEME_VERSION: &str = "1.0.0";

/// Removes the generated extension, returning whether anything was there.
///
/// Used to uninstall a theme. The directory is only removed when it still looks
/// like something Hollow wrote, so pointing this at the wrong path reports
/// "nothing to do" rather than deleting an unrelated directory.
pub fn remove_theme_extension(data_root: &Path) -> std::io::Result<bool> {
    let dir = theme_dir(data_root);
    let manifest = dir.join("manifest.json");
    if !manifest.exists() {
        return Ok(false);
    }
    // Confirm it is ours before removing it. `name` is the one field that both
    // identifies the extension and is not derivable, so it is the check.
    let ours = std::fs::read_to_string(&manifest)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_owned))
        .is_some_and(|n| n == "Hollow Theme");
    if !ours {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::{Accent, Theme};

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hollow-theme-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read_manifest(root: &Path) -> serde_json::Value {
        let s = std::fs::read_to_string(theme_manifest_path(root)).unwrap();
        serde_json::from_str(&s).unwrap()
    }

    #[test]
    fn the_manifest_lands_in_the_data_root() {
        let root = temp_root("location");
        let dir = write_theme_extension(&root, &Skin::default()).unwrap();
        assert!(dir.starts_with(&root), "{dir:?} escaped the data root");
        assert!(dir.ends_with(THEME_DIR));
        assert!(theme_manifest_path(&root).exists());
    }

    /// The manifest has to be loadable by Chrome, so this is the same shape
    /// check the browser performs: MV3, a version, and colour arrays.
    #[test]
    fn the_written_manifest_is_one_chrome_will_load() {
        let root = temp_root("valid");
        write_theme_extension(&root, &Skin::default()).unwrap();
        let m = read_manifest(&root);
        assert_eq!(m["manifest_version"], 3);
        assert_eq!(m["name"], "Hollow Theme");
        assert_eq!(m["version"], "1.0.0");
        for (slot, v) in m["theme"]["colors"].as_object().unwrap() {
            let arr = v
                .as_array()
                .unwrap_or_else(|| panic!("{slot} is not an array"));
            assert_eq!(arr.len(), 3, "{slot}");
        }
    }

    /// A new skin must overwrite the old one, or the browser would keep showing
    /// whatever was themed first.
    #[test]
    fn a_second_skin_replaces_the_first() {
        let root = temp_root("replace");
        write_theme_extension(&root, &Skin::default()).unwrap();
        let dark_rose = Skin {
            theme: Theme::Dark,
            accent: Accent::Rose,
            ..Default::default()
        };
        write_theme_extension(&root, &dark_rose).unwrap();
        let m = read_manifest(&root);
        let frame = m["theme"]["colors"]["frame"].as_array().unwrap();
        assert_eq!(frame[0].as_u64().unwrap(), 0xc4);
        assert_eq!(frame[1].as_u64().unwrap(), 0x57);
        assert_eq!(frame[2].as_u64().unwrap(), 0x7a);
    }

    /// Rewriting an identical manifest would make Chrome reload the extension on
    /// every `set` that did not actually change anything.
    #[test]
    fn an_unchanged_skin_does_not_rewrite_the_file() {
        let root = temp_root("stable");
        let skin = Skin::default();
        write_theme_extension(&root, &skin).unwrap();
        let first = std::fs::metadata(theme_manifest_path(&root))
            .unwrap()
            .modified()
            .unwrap();

        std::thread::sleep(std::time::Duration::from_millis(1100));
        write_theme_extension(&root, &skin).unwrap();
        let second = std::fs::metadata(theme_manifest_path(&root))
            .unwrap()
            .modified()
            .unwrap();

        assert_eq!(first, second, "an identical skin still touched the file");
    }

    /// A skin that differs only in a field Chrome cannot express produces the
    /// same manifest, so the manifest must not be rewritten - it is the file
    /// Chrome reloads an extension on. The notice does change, and is allowed
    /// to be rewritten; what matters is that the manifest stays byte-identical.
    #[test]
    fn radius_and_density_alone_do_not_touch_the_manifest() {
        let root = temp_root("inexpressible");
        let a = Skin {
            radius: hollow_core::Radius::Sharp,
            density: hollow_core::Density::Compact,
            ..Default::default()
        };
        let b = Skin {
            radius: hollow_core::Radius::Pill,
            density: hollow_core::Density::Comfortable,
            ..Default::default()
        };
        write_theme_extension(&root, &a).unwrap();
        let first = std::fs::metadata(theme_manifest_path(&root))
            .unwrap()
            .modified()
            .unwrap();
        let first_bytes = std::fs::read(theme_manifest_path(&root)).unwrap();

        std::thread::sleep(std::time::Duration::from_millis(1100));
        write_theme_extension(&root, &b).unwrap();
        let second = std::fs::metadata(theme_manifest_path(&root))
            .unwrap()
            .modified()
            .unwrap();

        assert_eq!(
            first, second,
            "a change Chrome cannot express rewrote the manifest"
        );
        assert_eq!(
            first_bytes,
            std::fs::read(theme_manifest_path(&root)).unwrap()
        );
        // The notice still names the new values, so the two skins stay
        // distinguishable to a human even though the manifest is identical.
        let notice = std::fs::read_to_string(theme_dir(&root).join("README.txt")).unwrap();
        assert!(notice.contains("radius=Pill"), "the notice went stale");
    }

    #[test]
    fn no_temp_files_are_left_behind() {
        let root = temp_root("tmp");
        write_theme_extension(&root, &Skin::default()).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(theme_dir(&root))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "left {leftovers:?}");
    }

    #[test]
    fn the_generated_file_says_it_is_generated() {
        let root = temp_root("notice");
        write_theme_extension(&root, &Skin::default()).unwrap();
        let notice = std::fs::read_to_string(theme_dir(&root).join("README.txt")).unwrap();
        assert!(notice.contains("Do not edit"));
        // The two dropped fields are the surprise, so they are named.
        assert!(notice.contains("radius"));
        assert!(notice.contains("density"));
    }

    #[test]
    fn removal_deletes_the_directory() {
        let root = temp_root("remove");
        write_theme_extension(&root, &Skin::default()).unwrap();
        assert!(remove_theme_extension(&root).unwrap());
        assert!(!theme_dir(&root).exists());
        // Second call is a no-op rather than an error.
        assert!(!remove_theme_extension(&root).unwrap());
    }

    /// Refusing to delete an unrecognised directory matters because this takes a
    /// path derived from the data root, and the data root is the one place a
    /// wrong guess does real damage.
    #[test]
    fn removal_refuses_a_directory_it_did_not_write() {
        let root = temp_root("foreign");
        let dir = theme_dir(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            br#"{"manifest_version":3,"name":"Someone Else","version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(!remove_theme_extension(&root).unwrap());
        assert!(dir.exists(), "a foreign extension was deleted");
    }
}
