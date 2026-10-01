//! Per-profile browser settings: the knobs a person actually turns.
//!
//! # Why this is a domain type and not a bag of launch flags
//!
//! The browser is launched by [`crate::profile::Profile`], and the obvious way
//! to let someone configure it is "here is a list of extra Chrome arguments".
//! That is refused. Chrome flags are not a settings surface, they are a
//! privilege surface: `--user-data-dir` pointed somewhere else shares cookies
//! with another profile, `--remote-debugging-port` hands the whole browser to
//! whoever can reach the port, `--disable-web-security` removes the same-origin
//! boundary the rest of this crate exists to keep, and `--load-extension`
//! executes code the user cannot see. A settings field that silently accepts
//! those turns a typo in a GUI into a cross-profile data leak.
//!
//! So the configurable surface is a closed set of typed fields, and
//! [`BrowserSettings::extra_args`] is an escape hatch with a deny list rather
//! than an open door. Isolation-critical flags cannot be set at all, and saying
//! so out loud is better than a validation error discovered at launch time.
//!
//! # Defaults are the shipped behaviour
//!
//! Every field defaults to what the browser already did before this type
//! existed, so adding it to a profile cannot change how an existing profile
//! launches. That matters for profiles that are already running sessions: a
//! schema addition should be invisible until someone edits a value.

use serde::{Deserialize, Serialize};

use crate::DomainError;

/// Launch arguments that Hollow always sets itself and refuses to let a caller
/// override.
///
/// Each one carries a correctness or isolation guarantee. Allowing an override
/// would mean a stored profile could launch into a state the rest of the
/// system does not account for - a shared cookie jar, an unreachable debug
/// port, no proxy enforcement - and that state would be persisted silently and
/// reused every time afterwards.
pub const RESERVED_ARGS: &[&str] = &[
    "--user-data-dir",
    "--remote-debugging-port",
    "--remote-debugging-address",
    "--proxy-server",
    "--host-resolver-rules",
    "--no-first-run",
    "--no-default-browser-check",
    // Managed through `BrowserSettings::extensions`. Chrome uses only the last
    // `--load-extension` it sees, so one in `extra_args` would silently drop
    // the theme extension and every custom extension, or vice versa.
    "--load-extension",
    // Would silently undo every extension, including the theme.
    "--disable-extensions",
    // Managed through `BrowserSettings::homepage`. A free-form override would
    // disagree with Preferences / startup URLs Hollow writes at launch.
    "--homepage",
];

/// Maximum number of extra arguments, as a denial-of-service guard on the
/// command line itself.
pub const MAX_EXTRA_ARGS: usize = 32;

/// Maximum length of a single extra argument, in bytes.
pub const MAX_EXTRA_ARG_BYTES: usize = 512;

/// Maximum length of a user-agent override, in bytes.
///
/// A real user-agent string is a few hundred bytes. Anything near this limit is
/// a mistake, not a user agent.
pub const MAX_USER_AGENT_BYTES: usize = 1024;

/// Maximum number of custom extension directories a profile may load.
///
/// Each extension is a Chrome process resource and an unpacked directory the
/// browser treats as code, so this cap is both a DoS guard and a complexity
/// bound. The theme extension is not counted here — it is Hollow's own.
pub const MAX_EXTENSIONS: usize = 16;

/// Maximum length of a single extension path, in bytes.
pub const MAX_EXTENSION_PATH_BYTES: usize = 4096;

/// Maximum length of a homepage URL, in bytes.
///
/// Real homepage URLs are short. A multi-kilobyte value is a mistake or an
/// attempt to stuff Preferences / the command line, not a URL.
pub const MAX_HOMEPAGE_BYTES: usize = 2048;

/// The per-profile browser configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct BrowserSettings {
    /// Run without a visible window.
    ///
    /// Off by default, and not merely because a GUI would look odd: a headful
    /// browser is what the shipped isolation relies on, and headless changes
    /// enough about rendering and hardware that "same behaviour, no window" is
    /// a claim this crate does not otherwise make.
    pub headless: bool,

    /// Override the user-agent string.
    ///
    /// `None` means "send whatever Chrome sends", which is the honest default:
    /// an override that disagrees with the rest of the profile's identity is
    /// worse than none.
    pub user_agent: Option<String>,

    /// `Accept-Language`, as a header value.
    pub accept_languages: Option<String>,

    /// IANA timezone for `Emulation.setTimezoneOverride`.
    pub timezone: Option<String>,

    /// Custom default homepage for this profile.
    ///
    /// `None` leaves Chrome's own default (typically the new-tab page). When
    /// set, launch passes `--homepage=`, writes `session.startup_urls` into the
    /// profile Preferences (so the home button and restore-on-startup agree),
    /// and opens the URL as the first window via the positional launch URL —
    /// the same three surfaces Chrome itself uses for a homepage.
    ///
    /// Only `http:`, `https:`, `about:`, and `chrome:` URLs are accepted.
    ///
    /// Field-level `serde(default)` yields `None` when an older settings blob
    /// omits the key (so upgrades do not redirect existing profiles). New
    /// profiles still get [`DEFAULT_HOMEPAGE`] via [`Default`].
    #[serde(default)]
    pub homepage: Option<String>,

    /// When true, fill timezone and Accept-Language from the attached proxy's
    /// `expected_country` at save and at launch (see [`crate::geo_locale`]).
    ///
    /// Off by default so existing profiles keep their free-form values.
    /// An attached [`crate::GeoIdentity`] still wins over these defaults at
    /// launch. When the proxy has no country, or the country is not in the
    /// lookup table, free-form settings are left alone — Hollow does not invent
    /// a locale from an unknown geo.
    #[serde(default)]
    pub auto_adjust_from_proxy_geo: bool,

    /// Suppress `--disable-blink-features=AutomationControlled`.
    ///
    /// Named as the negative because the *safe* state is the default: leaving
    /// it absent means the browser's honest automation signal is visible to the
    /// page. Turning it on is a deliberate choice to reduce that signal, and
    /// Hollow records it as such rather than burying it in a flag list.
    pub hide_automation: bool,

    /// Extra Chrome arguments, subject to [`RESERVED_ARGS`].
    pub extra_args: Vec<String>,

    /// Unpacked extension directories to load alongside the profile.
    ///
    /// Each entry is an absolute path to a directory containing a Chrome
    /// extension `manifest.json`. At launch these are merged with Hollow's own
    /// extensions (the theme, if themed) into a single `--load-extension` flag.
    ///
    /// This is a typed field rather than a path in `extra_args` for the same
    /// reason `--load-extension` is reserved: Chrome reads only the *last*
    /// `--load-extension` on the command line, so an entry in `extra_args`
    /// would silently override Hollow's own extensions, or be silently
    /// overridden by them. A typed list lets the launcher merge safely.
    ///
    /// **Security note:** each path is loaded by Chrome as code. Hollow
    /// validates that paths are syntactically reasonable (non-empty, bounded
    /// length, no control characters), but it does *not* verify what lives at
    /// the path. The caller is responsible for pointing these at directories
    /// they trust, exactly as they would be if they installed an extension by
    /// hand.
    pub extensions: Vec<String>,
}

/// The default homepage for newly created profiles and settings blobs that
/// predate the per-profile homepage field.
pub const DEFAULT_HOMEPAGE: &str = "https://amiunique.org/";

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            headless: false,
            user_agent: None,
            accept_languages: None,
            timezone: None,
            homepage: Some(DEFAULT_HOMEPAGE.to_string()),
            auto_adjust_from_proxy_geo: false,
            hide_automation: false,
            extra_args: Vec::new(),
            extensions: Vec::new(),
        }
    }
}

/// The settings that cannot be expressed as a command-line flag, and so have to
/// be applied over CDP once the browser is attached.
///
/// A separate type rather than a flag on `BrowserSettings` because the two
/// groups have genuinely different lifecycles: launch flags are fixed the
/// instant the process starts, while an override can be re-applied to a page,
/// inspected, or changed without restarting the browser. Keeping them apart
/// also makes the set that is *not* launch-time explicit, so nobody reaches
/// for a flag that does not work.
///
/// This exists now, and is applied by the gateway once that is built. Until
/// then these settings are stored and validated but have no effect, which is
/// why [`BrowserSettings::headless`] and the rest of the flag group is the part
/// worth testing end to end.
/// Coordinates for `Emulation.setGeolocationOverride`.
///
/// Separate from the string fields so a free-form `BrowserSettings` row does
/// not grow lat/lon columns that only a [`crate::GeoIdentity`] owns.
#[derive(Debug, Clone, PartialEq)]
pub struct GeolocationOverride {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_metres: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostLaunchOverrides {
    pub user_agent: Option<String>,
    pub accept_languages: Option<String>,
    pub timezone: Option<String>,
    pub geolocation: Option<GeolocationOverride>,
}

impl BrowserSettings {
    /// The part of these settings that a launch flag cannot express.
    pub fn post_launch_overrides(&self) -> PostLaunchOverrides {
        PostLaunchOverrides {
            user_agent: self.user_agent.clone(),
            accept_languages: self.accept_languages.clone(),
            timezone: self.timezone.clone(),
            geolocation: None,
        }
    }

    /// Validates the settings, returning the first problem found.
    ///
    /// Called on every write rather than only at launch, so a bad value is
    /// rejected while the person who typed it is still looking at the form.
    pub fn validate(&self) -> Result<(), DomainError> {
        if let Some(ua) = &self.user_agent {
            if ua.len() > MAX_USER_AGENT_BYTES {
                return Err(DomainError::UserAgentTooLong {
                    max: MAX_USER_AGENT_BYTES,
                    got: ua.len(),
                });
            }
            // A user agent containing a newline can inject a second header. The
            // engine takes this string as a header value, so a CRLF here is a
            // header-splitting bug, not a cosmetic one.
            if ua.contains(['\r', '\n']) {
                return Err(DomainError::InvalidUserAgent);
            }
        }

        if let Some(langs) = &self.accept_languages {
            if langs.contains(['\r', '\n']) {
                return Err(DomainError::InvalidAcceptLanguages);
            }
        }

        if let Some(home) = &self.homepage {
            validate_homepage(home)?;
        }

        if self.extra_args.len() > MAX_EXTRA_ARGS {
            return Err(DomainError::TooManyExtraArgs {
                max: MAX_EXTRA_ARGS,
                got: self.extra_args.len(),
            });
        }

        for arg in &self.extra_args {
            if arg.len() > MAX_EXTRA_ARG_BYTES {
                return Err(DomainError::ExtraArgTooLong {
                    max: MAX_EXTRA_ARG_BYTES,
                    got: arg.len(),
                });
            }
            if arg.contains(['\r', '\n', '\0']) {
                return Err(DomainError::InvalidExtraArg {
                    arg: truncate_for_error(arg),
                    reason: "it contains a line break or a null byte",
                });
            }
            // The name is everything up to the first `=` or whitespace, so
            // `--proxy-server=x`, `--proxy-server x` and a leading-space variant
            // all reduce to the same reserved name. A deny list that only
            // matched one spelling would be bypassed by using another.
            let name = arg
                .split_once('=')
                .map(|(n, _)| n)
                .unwrap_or(arg.as_str())
                .split_whitespace()
                .next()
                .unwrap_or_default();
            if RESERVED_ARGS.iter().any(|r| r.eq_ignore_ascii_case(name)) {
                return Err(DomainError::ReservedArg {
                    arg: truncate_for_error(arg),
                });
            }
        }

        if self.extensions.len() > MAX_EXTENSIONS {
            return Err(DomainError::TooManyExtensions {
                max: MAX_EXTENSIONS,
                got: self.extensions.len(),
            });
        }

        for ext in &self.extensions {
            if ext.trim().is_empty() {
                return Err(DomainError::EmptyExtensionPath);
            }
            if ext.len() > MAX_EXTENSION_PATH_BYTES {
                return Err(DomainError::ExtensionPathTooLong {
                    max: MAX_EXTENSION_PATH_BYTES,
                    got: ext.len(),
                });
            }
            // Control characters in a path are either a mistake or an attempt to
            // confuse something that logs or displays the value. Null bytes would
            // truncate the path at the OS level.
            if ext.contains(|c: char| c.is_control()) {
                return Err(DomainError::InvalidExtensionPath {
                    path: truncate_for_error(ext),
                    reason: "it contains a control character",
                });
            }
        }

        Ok(())
    }

    /// The extra arguments as name/value pairs, for the engine to render.
    pub fn extra_arg_names(&self) -> Vec<&str> {
        self.extra_args
            .iter()
            .map(|a| a.split_once('=').map(|(n, _)| n).unwrap_or(a.as_str()))
            .collect()
    }
}

/// Validates a homepage URL stored on [`BrowserSettings`].
fn validate_homepage(home: &str) -> Result<(), DomainError> {
    let trimmed = home.trim();
    if trimmed.is_empty() {
        return Err(DomainError::InvalidHomepage {
            reason: "it must not be empty",
        });
    }
    if home.len() > MAX_HOMEPAGE_BYTES {
        return Err(DomainError::HomepageTooLong {
            max: MAX_HOMEPAGE_BYTES,
            got: home.len(),
        });
    }
    if home.contains(['\r', '\n', '\0']) {
        return Err(DomainError::InvalidHomepage {
            reason: "it contains a line break or a null byte",
        });
    }
    // Schemes Chrome treats as a navigable homepage. Reject everything else
    // (javascript:, data:, file:, …) so a stored value cannot become a script
    // URL or a local-file pivot via Preferences / the home button.
    let lower = trimmed.to_ascii_lowercase();
    let ok = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("about:")
        || lower.starts_with("chrome://");
    if !ok {
        return Err(DomainError::InvalidHomepage {
            reason: "it must be an http(s), about:, or chrome: URL",
        });
    }
    Ok(())
}

/// Keeps an error message bounded.
///
/// The offending argument is echoed back so the person can see which one was
/// wrong, but a caller who pasted an entire file into the field should not get
/// it all reflected back into an error toast.
fn truncate_for_error(arg: &str) -> String {
    const MAX: usize = 64;
    if arg.chars().count() <= MAX {
        return arg.to_string();
    }
    let head: String = arg.chars().take(MAX).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_what_the_browser_already_did() {
        let s = BrowserSettings::default();
        assert!(!s.headless, "headful is the shipped behaviour");
        assert!(s.user_agent.is_none(), "no user agent override by default");
        assert!(!s.auto_adjust_from_proxy_geo, "proxy geo auto-adjust is opt-in");
        assert_eq!(s.homepage.as_deref(), Some(DEFAULT_HOMEPAGE));
        assert!(!s.hide_automation);
        assert!(s.extra_args.is_empty());
        assert_eq!(s, BrowserSettings::default());
    }

    /// A profile that gains this field must launch exactly as it did before.
    #[test]
    fn defaults_validate() {
        assert!(BrowserSettings::default().validate().is_ok());
    }

    #[test]
    fn deserialising_a_partial_object_fills_in_the_defaults() {
        // A stored settings blob written by an older version will be missing
        // fields added later. Missing must mean "default", never "error", or
        // every profile breaks on upgrade.
        let s: BrowserSettings = serde_json::from_str(r#"{"headless":true}"#).unwrap();
        assert!(s.headless);
        assert!(!s.hide_automation, "an absent field takes the default");
        assert!(s.user_agent.is_none());
        assert!(
            !s.auto_adjust_from_proxy_geo,
            "absent auto_adjust_from_proxy_geo must default off"
        );
    }

    #[test]
    fn the_empty_object_fills_field_defaults_not_new_profile_defaults() {
        // Container `serde(default)` fills most fields from `Default`, but
        // `homepage` has a field-level default of `None` so an older stored
        // blob that omits the key is not redirected to amiunique on upgrade.
        // New profiles still get `DEFAULT_HOMEPAGE` via `BrowserSettings::default()`.
        let s: BrowserSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.headless);
        assert!(s.homepage.is_none());
        assert_eq!(
            BrowserSettings::default().homepage.as_deref(),
            Some(DEFAULT_HOMEPAGE)
        );
    }

    /// The whole point of the deny list. Each of these, if settable, breaks an
    /// isolation guarantee rather than a preference.
    #[test]
    fn isolation_critical_flags_cannot_be_overridden() {
        for flag in [
            "--user-data-dir=/tmp/shared",
            "--user-data-dir /tmp/shared",
            "--remote-debugging-port=9222",
            "--proxy-server=socks5://elsewhere:1080",
            "--host-resolver-rules=MAP * 127.0.0.1:1",
            "--no-first-run",
        ] {
            let s = BrowserSettings {
                extra_args: vec![flag.to_string()],
                ..Default::default()
            };
            assert!(
                matches!(s.validate(), Err(DomainError::ReservedArg { .. })),
                "{flag} should be refused"
            );
        }
    }

    /// A deny list that only matched one spelling would be bypassed by using
    /// the other, so the match is on the name alone and case-insensitively.
    #[test]
    fn the_deny_list_is_not_case_sensitive() {
        let s = BrowserSettings {
            extra_args: vec!["--USER-DATA-DIR=/tmp/shared".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn a_prefix_of_a_reserved_flag_is_not_reserved() {
        // `--user-data-dir-extra` is a different flag. Refusing it would be the
        // deny list being wrong in the other direction.
        let s = BrowserSettings {
            extra_args: vec!["--user-data-dir-extra=1".into()],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn ordinary_flags_are_allowed() {
        let s = BrowserSettings {
            extra_args: vec![
                "--disable-gpu".into(),
                "--window-size=800,600".into(),
                "--lang=en-GB".into(),
            ],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    /// The user agent goes into a header, so a CRLF in it is a header split.
    #[test]
    fn a_user_agent_cannot_inject_a_header() {
        let s = BrowserSettings {
            user_agent: Some("Mozilla/5.0\r\nX-Injected: 1".into()),
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::InvalidUserAgent)));
    }

    #[test]
    fn an_overlong_user_agent_is_rejected() {
        let s = BrowserSettings {
            user_agent: Some("x".repeat(MAX_USER_AGENT_BYTES + 1)),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::UserAgentTooLong { .. })
        ));
    }

    #[test]
    fn accept_languages_cannot_inject_a_header() {
        let s = BrowserSettings {
            accept_languages: Some("en\nX: 1".into()),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidAcceptLanguages)
        ));
    }

    #[test]
    fn an_extra_arg_cannot_carry_a_null_byte() {
        let s = BrowserSettings {
            extra_args: vec!["--flag=a\0b".into()],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidExtraArg { .. })
        ));
    }

    #[test]
    fn too_many_extra_args_is_a_dos_guard() {
        let s = BrowserSettings {
            extra_args: (0..=MAX_EXTRA_ARGS).map(|i| format!("--f{i}")).collect(),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::TooManyExtraArgs { .. })
        ));
    }

    #[test]
    fn an_error_does_not_echo_an_entire_pasted_file() {
        let long = format!("--flag={}", "a".repeat(4096));
        let s = BrowserSettings {
            extra_args: vec![long],
            ..Default::default()
        };
        let msg = s.validate().unwrap_err().to_string();
        assert!(msg.len() < 200, "error message was {} bytes", msg.len());
    }

    #[test]
    fn arg_names_are_extracted_without_their_values() {
        let s = BrowserSettings {
            extra_args: vec!["--lang=en-GB".into(), "--mute-audio".into()],
            ..Default::default()
        };
        assert_eq!(s.extra_arg_names(), vec!["--lang", "--mute-audio"]);
    }

    #[test]
    fn a_settings_blob_round_trips() {
        let s = BrowserSettings {
            headless: true,
            user_agent: Some("Test/1.0".into()),
            accept_languages: Some("en-GB".into()),
            timezone: Some("Europe/London".into()),
            homepage: Some("https://example.com/".into()),
            auto_adjust_from_proxy_geo: true,
            hide_automation: true,
            extra_args: vec!["--mute-audio".into()],
            extensions: vec!["/opt/extensions/ublock".into()],
        };
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<BrowserSettings>(&j).unwrap(), s);
    }

    // ---- homepage validation ----

    #[test]
    fn a_https_homepage_is_accepted() {
        let s = BrowserSettings {
            homepage: Some("https://example.com/home".into()),
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn about_blank_is_an_allowed_homepage() {
        let s = BrowserSettings {
            homepage: Some("about:blank".into()),
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn a_javascript_homepage_is_rejected() {
        let s = BrowserSettings {
            homepage: Some("javascript:alert(1)".into()),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidHomepage { .. })
        ));
    }

    #[test]
    fn a_homepage_cannot_carry_a_line_break() {
        let s = BrowserSettings {
            homepage: Some("https://example.com/\r\nX".into()),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidHomepage { .. })
        ));
    }

    #[test]
    fn an_overlong_homepage_is_rejected() {
        let s = BrowserSettings {
            homepage: Some(format!("https://example.com/{}", "x".repeat(MAX_HOMEPAGE_BYTES))),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::HomepageTooLong { .. })
        ));
    }

    #[test]
    fn homepage_in_extra_args_is_refused() {
        let s = BrowserSettings {
            extra_args: vec!["--homepage=https://evil.example/".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn deserialising_without_homepage_gives_none() {
        let s: BrowserSettings = serde_json::from_str(r#"{"headless":true}"#).unwrap();
        assert!(s.homepage.is_none(), "absent homepage must not invent a URL on upgrade");
    }

    // ---- extension validation ----

    #[test]
    fn a_valid_extension_path_is_accepted() {
        let s = BrowserSettings {
            extensions: vec!["/opt/extensions/ublock".into()],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn multiple_valid_extension_paths_are_accepted() {
        let s = BrowserSettings {
            extensions: vec![
                "/opt/extensions/ublock".into(),
                "/home/user/.config/hollow/my-ext".into(),
            ],
            ..Default::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn an_empty_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::EmptyExtensionPath)));
    }

    #[test]
    fn a_whitespace_only_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["   ".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::EmptyExtensionPath)));
    }

    #[test]
    fn an_overlong_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["x".repeat(MAX_EXTENSION_PATH_BYTES + 1)],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::ExtensionPathTooLong { .. })
        ));
    }

    #[test]
    fn too_many_extensions_is_rejected() {
        let s = BrowserSettings {
            extensions: (0..=MAX_EXTENSIONS).map(|i| format!("/ext/{i}")).collect(),
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::TooManyExtensions { .. })
        ));
    }

    #[test]
    fn a_control_character_in_an_extension_path_is_rejected() {
        let s = BrowserSettings {
            extensions: vec!["/opt/ext/bad\0dir".into()],
            ..Default::default()
        };
        assert!(matches!(
            s.validate(),
            Err(DomainError::InvalidExtensionPath { .. })
        ));
    }

    /// `--load-extension` is now managed through the `extensions` field,
    /// so it must be refused in `extra_args`.
    #[test]
    fn load_extension_in_extra_args_is_refused() {
        let s = BrowserSettings {
            extra_args: vec!["--load-extension=/tmp/evil".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn disable_extensions_in_extra_args_is_refused() {
        let s = BrowserSettings {
            extra_args: vec!["--disable-extensions".into()],
            ..Default::default()
        };
        assert!(matches!(s.validate(), Err(DomainError::ReservedArg { .. })));
    }

    #[test]
    fn the_defaults_have_no_extensions() {
        assert!(BrowserSettings::default().extensions.is_empty());
    }

    #[test]
    fn deserialising_without_extensions_gives_an_empty_list() {
        let s: BrowserSettings = serde_json::from_str(r#"{"headless":true}"#).unwrap();
        assert!(s.extensions.is_empty());
    }
}
