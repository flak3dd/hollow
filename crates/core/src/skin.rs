//! The control panel's appearance.
//!
//! # Why every field is a closed enum
//!
//! A skin is rendered into a `<style>` block in the panel document. Anything
//! interpolated there is parsed as CSS by the browser, and a value that can
//! carry a `}` can close the rule and append declarations - or carry a `<style>`
//! and start a new element. So a skin that accepted a colour string would need
//! escaping, and escaping is a thing you get wrong once.
//!
//! Instead every value here is a variant of an enum and resolves to a constant
//! compiled into the binary. The output of [`Skin::css_variables`] cannot
//! contain a character the caller chose, because the caller never supplies
//! characters. That is a structural guarantee rather than a review checklist,
//! in the same way [`crate::proxy::ProxyView`] having no password field is.
//!
//! The cost is that a custom hex colour is not a thing. That is a deliberate
//! trade, and the way to reverse it is a validated colour type that parses to
//! a fixed-width hex string - not a pass-through.

use crate::design_tokens as tokens;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The full appearance of the control panel.
///
/// Global, not per profile. One skin describes the panel itself; a profile's
/// [`crate::WindowColor`] is a different thing entirely and is a tint applied
/// to that profile's entry in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(default, deny_unknown_fields)]
pub struct Skin {
    pub theme: Theme,
    pub accent: Accent,
    pub radius: Radius,
    pub density: Density,
}

impl Skin {
    /// The CSS custom properties that do not depend on light or dark.
    ///
    /// Owned `String`s so the caller can interpolate them without doing any
    /// formatting of its own - every byte here is either a constant from this
    /// module or a value derived from one by `format!`.
    ///
    /// `--skin-theme` and `--skin-accent` name the choices so the panel can show
    /// which ones are selected without reverse-engineering them from colours.
    fn shared_variables(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("--skin-theme", self.theme.name()),
            ("--skin-accent", self.accent.name()),
            ("--radius", self.radius.px()),
            ("--pad", self.density.pad()),
            ("--pad-y", self.density.pad_y()),
            ("--pad-x", self.density.pad_x()),
            ("--row-gap", self.density.row_gap()),
            ("--font", self.density.font()),
        ]
    }

    /// The colours that differ between light and dark.
    ///
    /// Taken from the shared design tokens (`design/tokens.json`), so the panel
    /// matches the Mac app: page on `bg.base`, sections on `bg.raised`, and the
    /// app's status colours. The default accent is the app's accent too, which
    /// has a dark and a light form, so the accent lives here rather than in the
    /// scheme-independent variables.
    fn palette(&self, dark: bool) -> Vec<(&'static str, &'static str)> {
        vec![
            ("--bg", tokens::BG_BASE.hex(dark)),
            ("--surface", tokens::BG_RAISED.hex(dark)),
            ("--text", tokens::TEXT_PRIMARY.hex(dark)),
            ("--dim", tokens::TEXT_TERTIARY.hex(dark)),
            ("--ok", tokens::STATUS_LIVE.hex(dark)),
            ("--warn", tokens::STATUS_STARTING.hex(dark)),
            ("--bad", tokens::STATUS_FAILED.hex(dark)),
            ("--accent", self.accent.hex(dark)),
            ("--on-accent", self.accent.on_hex(dark)),
        ]
    }

    /// The complete stylesheet prelude for this skin.
    ///
    /// A [`Theme::Auto`] skin emits *both* palettes with the dark one behind a
    /// `prefers-color-scheme` query, rather than the server picking one. The
    /// server cannot know the user's system preference, and guessing wrong means
    /// every load flashes the wrong colours before the page settles.
    ///
    /// A fixed theme emits one palette and no query at all. `prefers-color-scheme`
    /// reports the operating system, not what this skin asked for, so a query
    /// behind a fixed theme could only ever override the user's choice.
    ///
    /// Written here rather than in the panel so the guarantee that the output
    /// contains no caller-chosen characters is testable without an HTTP server.
    pub fn css_rule(&self) -> String {
        let mut out = String::from(":root{");
        for (name, value) in self.shared_variables() {
            Self::push_pair(&mut out, name, value);
        }
        for (name, value) in self.palette(self.theme == Theme::Dark) {
            Self::push_pair(&mut out, name, value);
        }
        out.push('}');

        if self.theme == Theme::Auto {
            out.push_str("@media (prefers-color-scheme:dark){:root{");
            for (name, value) in self.palette(true) {
                Self::push_pair(&mut out, name, value);
            }
            out.push_str("}}");
        }
        out
    }

    fn push_pair(out: &mut String, name: &str, value: &str) {
        out.push_str(name);
        out.push(':');
        out.push_str(value);
        out.push(';');
    }
}

/// Light or dark, or follow the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    /// Resolved by the panel in the browser, not here: the server has no way to
    /// know the user's system preference, and guessing wrong would mean serving
    /// a page that flashes the wrong colour on every load.
    #[default]
    Auto,
}

impl Theme {
    /// The wire name, as serde writes it.
    pub const fn name(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Auto => "auto",
        }
    }
}

/// The panel's accent colour.
///
/// Eight options, chosen to stay legible as foreground text on their own
/// contrast rules rather than to be distinguishable from each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum Accent {
    /// Shown as "Hollow blue": the shared token accent (`accent` in
    /// `design/tokens.json`). The wire name stays `indigo` so saved skins and
    /// every client keep working.
    #[default]
    Indigo,
    Teal,
    Amber,
    Rose,
    Moss,
    Slate,
}

/// A paired foreground, chosen so text on the accent stays readable.
///
/// Hand-picked per variant rather than computed, because contrast is a
/// judgement about how the two look together and computing it needs colour
/// maths this crate has no reason to carry.
const fn on_accent(a: Accent) -> &'static str {
    match a {
        Accent::Indigo | Accent::Teal | Accent::Slate => "#ffffff",
        Accent::Amber | Accent::Rose | Accent::Moss => "#1a1a1a",
    }
}

impl Accent {
    /// The wire name, as serde writes it.
    pub const fn name(self) -> &'static str {
        match self {
            Accent::Indigo => "indigo",
            Accent::Teal => "teal",
            Accent::Amber => "amber",
            Accent::Rose => "rose",
            Accent::Moss => "moss",
            Accent::Slate => "slate",
        }
    }

    const fn hex(self, dark: bool) -> &'static str {
        match self {
            Accent::Indigo => tokens::ACCENT.hex(dark),
            Accent::Teal => "#0f8b8d",
            Accent::Amber => "#e0a13a",
            Accent::Rose => "#c4577a",
            Accent::Moss => "#5b8c4a",
            Accent::Slate => "#4a5568",
        }
    }

    const fn on_hex(self, dark: bool) -> &'static str {
        match self {
            // The dark accent is light, so it takes dark ink; the light accent
            // is deep enough for white.
            Accent::Indigo if dark => tokens::TEXT_PRIMARY.light,
            _ => on_accent(self),
        }
    }

    /// The accent as an RGB triple, for callers that need the colour in a
    /// non-CSS format. `chrome.theme` wants `[r, g, b]`, not a string, and this
    /// is the one conversion point between the two representations.
    pub const fn rgb(self) -> crate::browser_theme::Rgb {
        use crate::browser_theme::Rgb;
        match self {
            // The deeper light-scheme accent: the frame carries white tab text
            // in both themes.
            Accent::Indigo => {
                let [r, g, b] = tokens::ACCENT.light_rgb;
                Rgb(r, g, b)
            }
            Accent::Teal => Rgb(0x0f, 0x8b, 0x8d),
            Accent::Amber => Rgb(0xe0, 0xa1, 0x3a),
            Accent::Rose => Rgb(0xc4, 0x57, 0x7a),
            Accent::Moss => Rgb(0x5b, 0x8c, 0x4a),
            Accent::Slate => Rgb(0x4a, 0x55, 0x68),
        }
    }

    /// Every accent, in the order the picker should offer them.
    pub const ALL: [Accent; 6] = [
        Accent::Indigo,
        Accent::Teal,
        Accent::Amber,
        Accent::Rose,
        Accent::Moss,
        Accent::Slate,
    ];
}

/// Corner rounding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum Radius {
    Sharp,
    #[default]
    Rounded,
    Pill,
}

impl Radius {
    const fn px(self) -> &'static str {
        match self {
            Radius::Sharp => "0px",
            Radius::Rounded => "6px",
            Radius::Pill => "999px",
        }
    }
}

/// Vertical rhythm, which is the main thing a panel with a list in it needs
/// adjusted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
}

impl Density {
    const fn pad(self) -> &'static str {
        match self {
            Density::Compact => "10px 12px",
            Density::Comfortable => "16px 18px",
        }
    }

    /// The two halves of [`Density::pad`], for shorthands that set one side.
    /// `--pad` is two values, so `padding: 0 var(--pad)` would be four values
    /// with the wrong meaning (or, with three, invalid and dropped).
    const fn pad_y(self) -> &'static str {
        match self {
            Density::Compact => "10px",
            Density::Comfortable => "16px",
        }
    }

    const fn pad_x(self) -> &'static str {
        match self {
            Density::Compact => "12px",
            Density::Comfortable => "18px",
        }
    }

    const fn row_gap(self) -> &'static str {
        match self {
            Density::Compact => "2px",
            Density::Comfortable => "6px",
        }
    }

    const fn font(self) -> &'static str {
        match self {
            Density::Compact => "13px",
            Density::Comfortable => "14px",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_skin_is_the_one_an_unconfigured_install_gets() {
        assert_eq!(
            Skin::default(),
            Skin {
                theme: Theme::Auto,
                accent: Accent::Indigo,
                radius: Radius::Rounded,
                density: Density::Comfortable,
            }
        );
    }

    #[test]
    fn a_partial_skin_document_takes_the_default_for_the_rest() {
        // `default` on the struct is what makes this work, and it is why the
        // file format does not need a version.
        let s: Skin = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.accent, Accent::Indigo);
        assert_eq!(s.density, Density::Comfortable);
    }

    #[test]
    fn an_empty_skin_document_is_the_default_skin() {
        assert_eq!(serde_json::from_str::<Skin>("{}").unwrap(), Skin::default());
    }

    #[test]
    fn no_skin_can_escape_its_style_block() {
        // The whole reason every field is a closed enum. If this ever fails,
        // `PUT /appearance` has become a way to inject markup into the panel.
        //
        // This is an allowlist rather than a search for a few bad characters,
        // because the point is that nothing a caller chose appears here at all -
        // not that a specific list of escapes happens to be blocked. The
        // structural characters (`{}`, `;`, `:` and the media query) are this
        // module's own, and every one of them is in the allowlist deliberately.
        const ALLOWED: &str = "abcdefghijklmnopqrstuvwxyz\
                               ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\
                               -#:;{}()@*/ ";

        for &accent in &Accent::ALL {
            for &theme in &[Theme::Light, Theme::Dark, Theme::Auto] {
                for &radius in &[Radius::Sharp, Radius::Rounded, Radius::Pill] {
                    for &density in &[Density::Compact, Density::Comfortable] {
                        let s = Skin {
                            theme,
                            accent,
                            radius,
                            density,
                        };
                        let rule = s.css_rule();

                        for c in rule.chars() {
                            assert!(ALLOWED.contains(c), "skin {s:?} emitted {c:?} in {rule:?}");
                        }

                        // Balanced braces: an unbalanced rule would swallow the
                        // rest of the panel's stylesheet, which is a denial of
                        // the panel's own styling even though it is not injection.
                        let opens = rule.matches('{').count();
                        let closes = rule.matches('}').count();
                        assert_eq!(opens, closes, "unbalanced in {rule:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_accent_has_text_that_reads_on_it() {
        // A smoke test on the hand-picked pairs: if one is ever left unset it
        // will read as the empty string, which is a silent contrast failure.
        for &a in &Accent::ALL {
            for dark in [true, false] {
                assert_eq!(a.hex(dark).len(), 7, "{} is not a 6-digit hex", a.hex(dark));
                assert_eq!(
                    a.on_hex(dark).len(),
                    7,
                    "{} is not a 6-digit hex",
                    a.on_hex(dark)
                );
            }
        }
    }

    #[test]
    fn an_unknown_field_is_refused_rather_than_ignored() {
        // A skin field nothing has decided what to do with should not be
        // accepted and silently dropped on the next write.
        let r = serde_json::from_str::<Skin>(r##"{"accent":"indigo","colour":"#fff"}"##);
        assert!(r.is_err());
    }

    #[test]
    fn auto_emits_both_palettes_and_a_fixed_theme_emits_one() {
        let auto = Skin {
            theme: Theme::Auto,
            ..Default::default()
        }
        .css_rule();
        assert!(auto.contains("prefers-color-scheme:dark"), "got {auto}");
        // Light is the base and dark overrides it, so both backgrounds appear.
        let (light_bg, dark_bg) = (
            format!("--bg:{}", tokens::BG_BASE.light),
            format!("--bg:{}", tokens::BG_BASE.dark),
        );
        assert!(auto.contains(&light_bg), "got {auto}");
        assert!(auto.contains(&dark_bg), "got {auto}");

        // A fixed theme emits one palette and no media query: the query reports
        // the operating system, so behind a fixed theme it could only override
        // the choice the user actually made.
        for (theme, want) in [
            (Theme::Light, light_bg.as_str()),
            (Theme::Dark, dark_bg.as_str()),
        ] {
            let rule = Skin {
                theme,
                ..Default::default()
            }
            .css_rule();
            assert!(!rule.contains('@'), "{theme:?} emitted a query: {rule}");
            let other = if want == light_bg {
                &dark_bg
            } else {
                &light_bg
            };
            assert!(!rule.contains(other), "{theme:?} emitted both: {rule}");
        }
    }

    #[test]
    fn every_accent_reaches_the_output() {
        for &a in &Accent::ALL {
            let s = Skin {
                accent: a,
                ..Default::default()
            };
            // The default theme is auto, which emits both schemes.
            let rule = s.css_rule();
            for dark in [true, false] {
                assert!(
                    rule.contains(a.hex(dark)),
                    "{} missing from {rule}",
                    a.hex(dark)
                );
                assert!(
                    rule.contains(a.on_hex(dark)),
                    "{} missing from {rule}",
                    a.on_hex(dark)
                );
            }
        }
    }

    #[test]
    fn the_default_skin_uses_the_shared_tokens() {
        let rule = Skin {
            theme: Theme::Dark,
            ..Default::default()
        }
        .css_rule();
        assert!(
            rule.contains(&format!("--bg:{}", tokens::BG_BASE.dark)),
            "{rule}"
        );
        assert!(
            rule.contains(&format!("--accent:{}", tokens::ACCENT.dark)),
            "{rule}"
        );
        assert!(
            rule.contains(&format!("--ok:{}", tokens::STATUS_LIVE.dark)),
            "{rule}"
        );
        assert!(rule.contains("--skin-theme:dark"), "{rule}");
        assert!(rule.contains("--skin-accent:indigo"), "{rule}");
    }
}
