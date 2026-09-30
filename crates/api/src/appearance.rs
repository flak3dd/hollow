//! Persistence for the control panel's skin.
//!
//! A single global value in a file rather than a row in the database. Three
//! reasons, in the order they mattered:
//!
//! * One preference does not need a [`hollow_store`] migration. Every migration
//!   is a version bump that every install has to run, and this is not worth
//!   adding one to the profiles database for.
//! * A file is inspectable. `cat appearance.json` answers "what is my skin set
//!   to" without a client, a token, or a query tool.
//! * It is deletable. Removing it returns the install to the default with no
//!   residue, which is what someone restoring a machine expects.
//!
//! The write is atomic in the same sense as
//! [`hollow_profile::ProfileManager::write_manifest`]: temp file, then rename.
//! A half-written appearance file is worse than none, because it parses as
//! corrupt rather than as absent - and although this one *does* fall back on
//! absent, the fallback is silent and a user who has just picked a skin should
//! not be silently un-picked.

use hollow_core::Skin;
use std::path::{Path, PathBuf};
use tokio::sync::RwLock;

/// The panel's current skin, and the file it came from.
///
/// Owned by [`crate::service::Service`] rather than by either front end, so the
/// HTTP route and the MCP tool are the same operation on the same value. Two
/// front ends holding their own copy is how a skin set over MCP stops being the
/// skin the panel renders.
pub struct Appearance {
    path: PathBuf,
    /// The data root, when there is one. `None` only for
    /// [`Appearance::transient`].
    ///
    /// Held so that setting a skin can regenerate the browser theme extension in
    /// the same call. That has to happen here rather than in the HTTP route and
    /// the MCP tool separately: the extension is a *derived* file, and two
    /// callers writing it independently is how the panel's skin and the
    /// browser's theme end up disagreeing.
    data_root: Option<PathBuf>,
    /// False only for [`Appearance::transient`], which is test-only. Kept as a
    /// field rather than as a separate type so there is one implementation of
    /// "set the skin" rather than one that persists and one that quietly does not.
    persist: bool,
    current: RwLock<Skin>,
}

impl Appearance {
    /// Loads the skin, falling back to the default for anything unreadable.
    ///
    /// A missing file, an unparseable file, and a file whose contents are valid
    /// but partial all resolve to a usable skin rather than an error. This is a
    /// cosmetic preference: refusing to start the API because a 40-byte JSON
    /// file is malformed would be a poor trade, and a panel that renders in the
    /// wrong colours is a problem a user can see and fix.
    pub fn load(data_root: &Path) -> Self {
        let path = appearance_path(data_root);
        let skin = match std::fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str(&raw) {
                Ok(s) => s,
                Err(e) => {
                    // The parse error can quote the offending bytes. This file
                    // is not a secret, but the message is going to a log line,
                    // so keep it to the message rather than the whole document.
                    tracing::warn!(path = %path.display(), %e, "the skin file is not a valid skin; using the default");
                    Skin::default()
                }
            },
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(path = %path.display(), %e, "could not read the skin; using the default");
                }
                Skin::default()
            }
        };
        Self {
            path,
            data_root: Some(data_root.to_path_buf()),
            persist: true,
            current: RwLock::new(skin),
        }
    }

    /// An appearance that holds the skin in memory and never writes it.
    ///
    /// Test-only. In a real process the file *is* the feature - it is what makes
    /// a skin outlive a restart - so a caller reaching for this in production
    /// has misunderstood something, and making it `pub` outside tests is how
    /// that mistake would ship.
    #[cfg(test)]
    pub fn transient() -> Self {
        Self {
            path: PathBuf::new(),
            data_root: None,
            persist: false,
            current: RwLock::new(Skin::default()),
        }
    }

    pub async fn get(&self) -> Skin {
        *self.current.read().await
    }

    /// Replaces the skin in memory, then writes it.
    ///
    /// The in-memory value is left as the new one even if the write fails, and
    /// the caller surfaces the failure. The alternative - reverting - means a
    /// skin that could not be persisted silently reverts on the next reload
    /// with nothing to explain why, and the user concludes the panel ignores
    /// them.
    pub async fn set(&self, skin: Skin) -> Result<(), std::io::Error> {
        *self.current.write().await = skin;
        self.write(&skin)?;
        self.write_theme(&skin)
    }

    /// Regenerates the browser theme extension for `skin`.
    ///
    /// Best-effort, and deliberately not part of the error the caller sees. The
    /// skin has already been stored by the time this runs, and the user asked
    /// for a panel skin; failing the whole request because a generated file
    /// could not be written would report "could not save the skin" for a skin
    /// that saved fine. The panel is the primary surface and it renders from the
    /// in-memory value regardless.
    ///
    /// The browser only picks this up on its next start either way, so there is
    /// nothing to retry - the next `set` or the next launch regenerates it.
    fn write_theme(&self, skin: &Skin) -> std::io::Result<()> {
        let Some(root) = self.data_root.as_ref() else {
            return Ok(());
        };
        if let Err(e) = crate::theme_extension::write_theme_extension(root, skin) {
            tracing::warn!(path = %root.display(), %e, "could not write the browser theme extension");
        }
        Ok(())
    }

    fn write(&self, skin: &Skin) -> std::io::Result<()> {
        if !self.persist {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(skin)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, &json)?;
        std::fs::rename(&tmp, &self.path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Where the skin lives inside the data root.
pub fn appearance_path(data_root: &Path) -> PathBuf {
    data_root.join("appearance.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::{Accent, Density, Theme};

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hollow-appearance-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn skin() -> Skin {
        Skin {
            theme: Theme::Dark,
            accent: Accent::Amber,
            radius: hollow_core::Radius::Pill,
            density: Density::Compact,
        }
    }

    #[tokio::test]
    async fn a_skin_survives_a_reload() {
        let root = temp_root("roundtrip");
        let a = Appearance::load(&root);
        assert_eq!(a.get().await, Skin::default());
        a.set(skin()).await.unwrap();

        // A second Appearance over the same root is what a restart looks like.
        let reloaded = Appearance::load(&root);
        assert_eq!(reloaded.get().await, skin());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_set_is_visible_to_the_next_read_without_reloading() {
        let root = temp_root("visible");
        let a = Appearance::load(&root);
        a.set(skin()).await.unwrap();
        assert_eq!(a.get().await, skin());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_missing_file_is_the_default_not_an_error() {
        let root = temp_root("missing");
        let a = Appearance::load(&root);
        assert_eq!(a.get().await, Skin::default());
        assert!(!appearance_path(&root).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_corrupt_file_degrades_rather_than_failing() {
        let root = temp_root("corrupt");
        std::fs::write(appearance_path(&root), b"{ not json").unwrap();
        assert_eq!(Appearance::load(&root).get().await, Skin::default());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_partial_file_keeps_what_it_can_and_defaults_the_rest() {
        let root = temp_root("partial");
        std::fs::write(appearance_path(&root), br#"{"accent":"moss"}"#).unwrap();
        let a = Appearance::load(&root);
        assert_eq!(a.get().await.accent, Accent::Moss);
        assert_eq!(a.get().await.theme, Theme::Auto);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_file_naming_a_colour_field_is_refused_rather_than_half_honoured() {
        // A skin carrying a field nothing renders would load, then quietly
        // rewrite itself on the next save. Refusing it is louder and correct.
        let root = temp_root("unknown");
        std::fs::write(
            appearance_path(&root),
            br##"{"accent":"moss","colour":"#ff0000"}"##,
        )
        .unwrap();
        assert_eq!(Appearance::load(&root).get().await, Skin::default());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_set_leaves_no_temp_file_behind() {
        let root = temp_root("tmpfile");
        Appearance::load(&root).set(Skin::default()).await.unwrap();
        // Asserted on the absence of `.tmp` residue rather than on an exact
        // listing, because a set legitimately produces more than one artifact
        // now: the skin file and the generated browser theme.
        let leftovers: Vec<String> = walk(&root)
            .into_iter()
            .filter(|p| p.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "left {leftovers:?}");
        assert!(root.join("appearance.json").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Setting a skin has to produce the browser theme, because the browser can
    /// only be told about a theme through a file that exists before it starts.
    #[tokio::test]
    async fn a_set_regenerates_the_browser_theme() {
        let root = temp_root("theme");
        let app = Appearance::load(&root);
        let skin = Skin {
            theme: Theme::Dark,
            accent: Accent::Rose,
            ..Default::default()
        };
        app.set(skin).await.unwrap();
        let manifest = std::fs::read_to_string(crate::theme_extension::theme_manifest_path(&root))
            .expect("setting a skin should have written the theme extension");
        let doc: serde_json::Value = serde_json::from_str(&manifest).unwrap();
        assert_eq!(doc["name"], "Hollow Theme");
        let frame = doc["theme"]["colors"]["frame"].as_array().unwrap();
        assert_eq!(frame[0].as_u64().unwrap(), 0xc4, "expected the rose frame");
    }

    /// A reload must not lose the theme, or the two artifacts would disagree
    /// after any restart.
    #[tokio::test]
    async fn the_theme_survives_a_reload_of_the_skin() {
        let root = temp_root("theme-reload");
        Appearance::load(&root)
            .set(Skin {
                theme: Theme::Light,
                accent: Accent::Teal,
                ..Default::default()
            })
            .await
            .unwrap();
        // A second Appearance over the same root, as a restart would produce.
        assert_eq!(Appearance::load(&root).get().await.accent, Accent::Teal);
        let doc: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(crate::theme_extension::theme_manifest_path(&root)).unwrap(),
        )
        .unwrap();
        let frame = doc["theme"]["colors"]["frame"].as_array().unwrap();
        assert_eq!(frame[1].as_u64().unwrap(), 0x8b, "expected the teal frame");
    }

    /// Every path under `root`, for the residue checks above.
    fn walk(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push(p.to_string_lossy().into_owned());
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn the_file_is_readable_json() {
        // It is a file a user might open, so it should not be a serialisation
        // detail like a tuple struct or a raw byte string.
        let root = temp_root("readable");
        Appearance::load(&root).set(Skin::default()).await.unwrap();
        let raw = std::fs::read_to_string(appearance_path(&root)).unwrap();
        assert!(raw.contains("\"theme\""), "got {raw:?}");
        assert!(raw.contains("\"accent\""), "got {raw:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
