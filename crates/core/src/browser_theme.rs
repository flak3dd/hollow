//! Generates a Chrome extension that themes the browser's own UI.
//!
//! # What this can and cannot do
//!
//! Chrome's theming system is not CSS. A theme is a fixed table of named colour
//! slots, listed in Chromium's `kOverwritableColorTable`:
//! `frame`, `toolbar`, `tab_text`, `background_tab`, `bookmark_text`,
//! `omnibox_background`, `ntp_background` and a handful more. It can recolour
//! the chrome and it cannot reshape it. In particular,
//! `COLOR_TAB_BACKGROUND_ACTIVE_FRAME_ACTIVE`, `COLOR_TAB_STROKE_FRAME_ACTIVE`
//! and the window control buttons are in `NotOverwritableByUserThemeProperties`
//! upstream, which means no manifest can reach them.
//!
//! So [`Skin`]'s `radius` and `density` have no representation here and are
//! deliberately not mapped. Pretending otherwise would mean shipping controls
//! that silently do nothing.
//!
//! # Why an extension at all
//!
//! This is the only supported way to theme Chrome's own UI. It also means the
//! theme is a *file on disk* rather than process state, which is what lets a
//! fresh profile pick up a skin without Hollow running.
//!
//! # Why the engine is pinned
//!
//! `--load-extension` is ignored by Chrome-branded builds as of Chrome 137, and
//! the `--disable-features=DisableLoadExtensionCommandLineSwitch` escape hatch
//! was removed in 142. Unbranded builds — Chrome for Testing, Chromium, Brave —
//! still honour it. That is a property of the engine, not of the theme, which is
//! why pinning the engine is a precondition for this file being useful at all.

use std::fmt::Write as _;

use serde_json::{json, Value};

use crate::skin::{Skin, Theme};

/// A Chrome colour slot: red, green, blue in 0..=255.
///
/// Held as a `u8` triple rather than a `u16` so that converting to the array
/// form `chrome.theme` wants cannot produce a value out of range. The manifest
/// format is `[r, g, b]`, not a CSS string, which surprises people who have
/// only written themes by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parses `#rrggbb` or `#rgb`.
    ///
    /// The short form is accepted because it is what people type, and it is
    /// unambiguous: three hex digits is always three nibbles, never anything
    /// else. Rejects anything else rather than guessing, because a theme that
    /// silently renders the wrong colour is indistinguishable from a theme that
    /// failed to load.
    pub fn parse_hex(s: &str) -> Option<Rgb> {
        let h = s.strip_prefix('#')?;
        // Bytes rather than chars: a hex digit is one byte, and a multi-byte
        // char in this position is a rejection rather than something to decode.
        // `nibble` maps any non-hex byte to `None`, which covers UTF-8 too.
        let b = h.as_bytes();
        let nibble = |c: u8| (c as char).to_digit(16).map(|n| n as u8);
        if b.len() == 6 {
            let mut out = [0u8; 3];
            for (i, slot) in out.iter_mut().enumerate() {
                let (hi, lo) = (nibble(b[i * 2])?, nibble(b[i * 2 + 1])?);
                *slot = (hi << 4) | lo;
            }
            Some(Rgb(out[0], out[1], out[2]))
        } else if b.len() == 3 {
            let mut out = [0u8; 3];
            for (i, slot) in out.iter_mut().enumerate() {
                let n = nibble(b[i])?;
                *slot = (n << 4) | n;
            }
            Some(Rgb(out[0], out[1], out[2]))
        } else {
            None
        }
    }

    fn to_array(self) -> Value {
        json!([self.0, self.1, self.2])
    }
}

/// The resolved colours of a skin, one set per appearance.
///
/// `Theme::Auto` has no representation in a theme manifest: there is no media
/// query to put in one, and the browser does not tell a theme which way the OS
/// is set. It is resolved to dark, because that is the case a themed browser is
/// usually opened in, and — more importantly — because the alternative is a
/// theme that silently changes appearance depending on machine state that Hollow
/// cannot observe or report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    pub frame: Rgb,
    pub frame_inactive: Rgb,
    pub toolbar: Rgb,
    pub toolbar_text: Rgb,
    pub toolbar_button_icon: Rgb,
    pub tab_text: Rgb,
    pub background_tab: Rgb,
    pub background_tab_inactive: Rgb,
    pub omnibox_background: Rgb,
    pub omnibox_text: Rgb,
    pub ntp_background: Rgb,
    pub ntp_text: Rgb,
    pub ntp_link: Rgb,
    pub bookmark_text: Rgb,
}

impl ThemeColors {
    /// Builds the colour set for a skin.
    ///
    /// This is the only place the panel palette and the browser palette meet.
    /// They are written out separately rather than derived from one another
    /// because they serve different surfaces: the panel's `--bg` is a page
    /// background behind its own content, while the browser's `frame` is the
    /// tab strip, which is drawn against the window and has to stay
    /// distinguishable from an unfocused window.
    pub fn for_skin(skin: &Skin) -> ThemeColors {
        let dark = match skin.theme {
            Theme::Light => false,
            Theme::Dark | Theme::Auto => true,
        };
        let accent = skin.accent.rgb();

        if dark {
            ThemeColors {
                // The accent, not the panel's background: the frame is the one
                // surface where a brand colour reads as intentional.
                frame: accent,
                frame_inactive: Rgb(0x2a, 0x2a, 0x2e),
                toolbar: Rgb(0x1f, 0x1f, 0x24),
                toolbar_text: Rgb(0xe8, 0xe8, 0xea),
                toolbar_button_icon: Rgb(0xe8, 0xe8, 0xea),
                // Active tab text sits on the toolbar colour, so it takes the
                // toolbar's foreground rather than the accent's. Using the
                // accent's foreground here is the mistake that makes a themed
                // Chrome unreadable.
                tab_text: Rgb(0xe8, 0xe8, 0xea),
                background_tab: Rgb(0x2a, 0x2a, 0x2e),
                background_tab_inactive: Rgb(0x24, 0x24, 0x28),
                omnibox_background: Rgb(0x2a, 0x2a, 0x30),
                omnibox_text: Rgb(0xe8, 0xe8, 0xea),
                ntp_background: Rgb(0x16, 0x16, 0x1a),
                ntp_text: Rgb(0xe8, 0xe8, 0xea),
                ntp_link: accent,
                bookmark_text: Rgb(0x9a, 0x9a, 0xa2),
            }
        } else {
            ThemeColors {
                frame: accent,
                frame_inactive: Rgb(0xd8, 0xd8, 0xdc),
                toolbar: Rgb(0xf6, 0xf6, 0xf4),
                toolbar_text: Rgb(0x1a, 0x1a, 0x1a),
                toolbar_button_icon: Rgb(0x1a, 0x1a, 0x1a),
                tab_text: Rgb(0x1a, 0x1a, 0x1a),
                background_tab: Rgb(0xe4, 0xe4, 0xe8),
                background_tab_inactive: Rgb(0xd0, 0xd0, 0xd6),
                omnibox_background: Rgb(0xff, 0xff, 0xff),
                omnibox_text: Rgb(0x1a, 0x1a, 0x1a),
                ntp_background: Rgb(0xf6, 0xf6, 0xf4),
                ntp_text: Rgb(0x1a, 0x1a, 0x1a),
                ntp_link: accent,
                bookmark_text: Rgb(0x5c, 0x5c, 0x5c),
            }
        }
    }

    /// The `theme.colors` object.
    pub fn to_manifest_colors(&self) -> Value {
        json!({
            "frame": self.frame.to_array(),
            "frame_inactive": self.frame_inactive.to_array(),
            "toolbar": self.toolbar.to_array(),
            "toolbar_text": self.toolbar_text.to_array(),
            "toolbar_button_icon": self.toolbar_button_icon.to_array(),
            "tab_text": self.tab_text.to_array(),
            "background_tab": self.background_tab.to_array(),
            "background_tab_inactive": self.background_tab_inactive.to_array(),
            "omnibox_background": self.omnibox_background.to_array(),
            "omnibox_text": self.omnibox_text.to_array(),
            "ntp_background": self.ntp_background.to_array(),
            "ntp_text": self.ntp_text.to_array(),
            "ntp_link": self.ntp_link.to_array(),
            "bookmark_text": self.bookmark_text.to_array(),
        })
    }
}

/// Renders the `manifest.json` for the theme extension.
///
/// Pure: the same skin always produces byte-identical output, so a caller can
/// compare files to decide whether a reload is needed.
///
/// `name` and `version` are parameters because the manifest requires both and
/// because the name is shown in `chrome://extensions`. Neither can contain a
/// character that breaks the document: the output is built through
/// `serde_json`, so escaping is the serialiser's problem and not this
/// function's.
pub fn theme_manifest(skin: &Skin, name: &str, version: &str) -> String {
    let colors = ThemeColors::for_skin(skin);
    let manifest = json!({
        "manifest_version": 3,
        "name": name,
        "version": version,
        "description": "Applies the Hollow skin to this browser's own UI.",
        "theme": {
            "colors": colors.to_manifest_colors(),
        },
    });
    // `serde_json` is not configured to pretty-print, and a one-line manifest is
    // still valid — but an unreadable generated file is a maintenance problem
    // for whoever debugs it next, so it is pretty-printed deliberately.
    let mut out = serde_json::to_string_pretty(&manifest).expect("manifest is serialisable");
    out.push('\n');
    out
}

/// A comment header for the generated manifest, so the file explains itself to
/// the next person who opens it and finds it in a profile directory.
pub fn generated_notice(skin: &Skin) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "Generated by Hollow. Do not edit: this file is rewritten whenever the\n\
         skin changes. Delete the directory to uninstall the theme.\n\
         \n\
         Skin: theme={:?} accent={:?} radius={:?} density={:?}\n\
         \n\
         radius and density are not in the manifest because Chrome's theme\n\
         system has no CSS and cannot express them.\n",
        skin.theme, skin.accent, skin.radius, skin.density
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{Accent, Density, Radius};

    fn all_skins() -> Vec<Skin> {
        let mut out = Vec::new();
        for theme in [Theme::Light, Theme::Dark, Theme::Auto] {
            for accent in Accent::ALL {
                for radius in [Radius::Sharp, Radius::Rounded, Radius::Pill] {
                    for density in [Density::Compact, Density::Comfortable] {
                        out.push(Skin {
                            theme,
                            accent,
                            radius,
                            density,
                        });
                    }
                }
            }
        }
        out
    }

    #[test]
    fn hex_parses_both_forms() {
        assert_eq!(Rgb::parse_hex("#5b8c4a"), Some(Rgb(0x5b, 0x8c, 0x4a)));
        assert_eq!(Rgb::parse_hex("#fff"), Some(Rgb(255, 255, 255)));
        assert_eq!(Rgb::parse_hex("#abc"), Some(Rgb(0xaa, 0xbb, 0xcc)));
    }

    #[test]
    fn hex_refuses_anything_else() {
        // A theme that renders the wrong colour is indistinguishable from one
        // that failed to load, so this is a refusal rather than a guess.
        for bad in [
            "#", "#12", "#1234", "#12345", "#1234567", "5b8c4a", "#gggggg", "#5b8c4g", "",
            "#-12345",
        ] {
            assert_eq!(Rgb::parse_hex(bad), None, "{bad} should not parse");
        }
    }

    /// Every skin must produce a manifest Chrome will accept. The slot names are
    /// the load-bearing part: an unknown one is silently ignored by Chrome, so a
    /// typo here would ship a theme that looks like it did nothing.
    #[test]
    fn every_skin_produces_a_valid_manifest() {
        // Taken from `kOverwritableColorTable` in
        // chrome/browser/themes/browser_theme_pack.cc.
        const ALLOWED: &[&str] = &[
            "background_tab",
            "background_tab_inactive",
            "background_tab_incognito",
            "background_tab_incognito_inactive",
            "bookmark_text",
            "button_background",
            "frame",
            "frame_inactive",
            "frame_incognito",
            "frame_incognito_inactive",
            "ntp_background",
            "ntp_header",
            "ntp_link",
            "ntp_section",
            "ntp_text",
            "omnibox_background",
            "omnibox_text",
            "tab_background_text",
            "tab_background_text_inactive",
            "tab_text",
            "toolbar",
            "toolbar_button_icon",
            "toolbar_text",
        ];

        for skin in all_skins() {
            let doc: Value =
                serde_json::from_str(&theme_manifest(&skin, "Hollow", "1.0.0")).unwrap();
            assert_eq!(doc["manifest_version"], 3);
            assert_eq!(doc["name"], "Hollow");
            assert_eq!(doc["version"], "1.0.0");

            let colors = &doc["theme"]["colors"];
            let obj = colors.as_object().expect("colors is an object");
            assert!(!obj.is_empty());
            for (k, v) in obj {
                assert!(ALLOWED.contains(&k.as_str()), "unknown theme slot {k}");
                let arr = v.as_array().expect("slot is an array");
                assert_eq!(arr.len(), 3, "{k} is not rgb");
                for c in arr {
                    let n = c.as_u64().expect("component is a number");
                    assert!(n <= 255, "{k} component {n} out of range");
                }
            }
        }
    }

    /// The accent has to reach the frame, or the theme is just a dark Chrome.
    #[test]
    fn the_accent_reaches_the_frame() {
        for skin in all_skins() {
            let doc: Value =
                serde_json::from_str(&theme_manifest(&skin, "Hollow", "1.0.0")).unwrap();
            let frame = doc["theme"]["colors"]["frame"].as_array().unwrap();
            let accent = skin.accent.rgb();
            assert_eq!(frame[0].as_u64().unwrap(), accent.0 as u64);
            assert_eq!(frame[1].as_u64().unwrap(), accent.1 as u64);
            assert_eq!(frame[2].as_u64().unwrap(), accent.2 as u64);
        }
    }

    /// Chrome draws the active tab's text on the toolbar, not on the frame. If
    /// the two ever collapsed to the same value, an active tab's label would
    /// vanish into its own background — which is the classic broken-theme look.
    #[test]
    fn text_is_readable_against_its_own_background() {
        for skin in all_skins() {
            let c = ThemeColors::for_skin(&skin);
            for (fg, bg, what) in [
                (c.toolbar_text, c.toolbar, "toolbar text"),
                (c.tab_text, c.toolbar, "tab text"),
                (c.omnibox_text, c.omnibox_background, "omnibox text"),
                (c.ntp_text, c.ntp_background, "ntp text"),
                (c.bookmark_text, c.toolbar, "bookmark text"),
            ] {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{what} is {ratio:.2}:1 against its own background, below 4.5:1 (skin {skin:?})"
                );
            }
        }
    }

    /// WCAG relative luminance, for the contrast assertions above.
    fn channel(c: u8) -> f64 {
        let c = c as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(c: Rgb) -> f64 {
        0.2126 * channel(c.0) + 0.7152 * channel(c.1) + 0.0722 * channel(c.2)
    }

    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let (hi, lo) = {
            let (x, y) = (luminance(a), luminance(b));
            if x > y {
                (x, y)
            } else {
                (y, x)
            }
        };
        (hi + 0.05) / (lo + 0.05)
    }

    /// `Auto` has no meaning in a manifest, so it must resolve deterministically
    /// rather than depending on anything the server cannot see.
    #[test]
    fn auto_resolves_to_a_fixed_palette() {
        let auto = Skin {
            theme: Theme::Auto,
            ..Default::default()
        };
        assert_eq!(
            ThemeColors::for_skin(&auto),
            ThemeColors::for_skin(&Skin {
                theme: Theme::Dark,
                ..Default::default()
            })
        );
    }

    /// Radius and density cannot be expressed. This pins that they do not
    /// silently leak into the manifest as a slot Chrome would ignore.
    #[test]
    fn radius_and_density_do_not_reach_the_manifest() {
        let sharp = Skin {
            radius: Radius::Sharp,
            density: Density::Compact,
            ..Default::default()
        };
        let pill = Skin {
            radius: Radius::Pill,
            density: Density::Comfortable,
            ..Default::default()
        };
        let doc_sharp: Value =
            serde_json::from_str(&theme_manifest(&sharp, "Hollow", "1.0")).unwrap();
        let doc_pill: Value =
            serde_json::from_str(&theme_manifest(&pill, "Hollow", "1.0")).unwrap();
        assert_eq!(doc_sharp, doc_pill, "radius/density changed the manifest");

        // The notice still names them, so the omission is documented rather than
        // merely absent.
        let notice = generated_notice(&sharp);
        assert!(notice.contains("radius=Sharp"));
        assert!(notice.contains("density=Compact"));
        assert!(notice.contains("no CSS"));
    }

    #[test]
    fn the_manifest_is_deterministic() {
        let skin = Skin::default();
        assert_eq!(
            theme_manifest(&skin, "Hollow", "1.0.0"),
            theme_manifest(&skin, "Hollow", "1.0.0")
        );
    }

    /// The name lands in a JSON document, so a quote in it must not break out.
    #[test]
    fn a_hostile_name_cannot_break_the_manifest() {
        let skin = Skin::default();
        let doc: Value = serde_json::from_str(&theme_manifest(
            &skin,
            r#"</theme></script><script>alert(1)</script>"#,
            r#"1.0.0","evil":true,"x":"#,
        ))
        .unwrap();
        assert_eq!(doc["name"], r#"</theme></script><script>alert(1)</script>"#);
        // The injected key must not have become a real key.
        assert!(doc.get("evil").is_none());
        assert!(doc.get("x").is_none());
    }
}
