//! Core domain types.

pub mod browser;
pub mod browser_theme;
pub mod cookie;
pub mod design_tokens;
pub mod display;
pub mod geo_locale;
pub mod identity;
pub mod profile;
pub mod proxy;
pub mod skin;

pub use browser::{
    resolve_post_launch_overrides, resolve_post_launch_overrides_with_geo, AgentPresenceMode,
    BrowserSettings, FingerprintAppliedBy, FingerprintSpec, GeolocationOverride,
    PostLaunchOverrides, FINGERPRINT_SPEC_VERSION,
};
pub use browser_theme::{theme_manifest, Rgb, ThemeColors};
pub use cookie::{Cookie, CookieFormat, CookieParse, SameSite};
pub use display::{
    fit_mobile_emulation_viewport, fit_window_to_work_area, primary_host_work_area,
    FittedWindowRect, HostWorkArea, CHROME_TOP_UI_HEIGHT,
};
pub use geo_locale::{
    apply_proxy_geo_hint_to_settings, apply_proxy_geo_to_settings,
    infer_iana_timezone_from_city_region, is_valid_iana_timezone, language_agrees_with_country,
    locale_for_country, resolve_proxy_geo_locale, timezone_plausible_for_country, CountryLocale,
    ProxyGeoHint,
};
pub use identity::{ClaimedOs, GeoIdentity, IdentityId};
pub use profile::{
    normalize_folder, normalize_tags, ExternalAcpPreset, Profile, ProfileEngine, ProfileHarness,
    ProfileId, ProfileLifecycleState, ProfileSummary, WindowColor, WindowGeometry,
    MAX_FOLDER_CHARS, MAX_TAGS, MAX_TAG_CHARS,
};
pub use proxy::{ProxyConfig, ProxyCredentials, ProxyId, ProxyKind};
pub use skin::{Accent, Density, Radius, Skin, Theme};

/// Errors that can arise from domain-level validation.
#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("profile name must not be empty")]
    EmptyProfileName,

    #[error("profile name is too long (max {max} bytes, got {got})")]
    ProfileNameTooLong { max: usize, got: usize },

    #[error("profile {0} is already running")]
    ProfileRunning(ProfileId),

    #[error("profile {0} does not exist")]
    ProfileNotFound(ProfileId),

    #[error("identity {0} does not exist")]
    IdentityNotFound(IdentityId),

    #[error("proxy {id} is not a valid upstream: {reason}")]
    InvalidProxy { id: ProxyId, reason: String },

    #[error("timezone `{0}` is not a valid IANA identifier")]
    InvalidTimezone(String),

    #[error("timezone offset {0} minutes is out of valid UTC range (-840..=840)")]
    InvalidTimezoneOffset(i32),

    #[error("geolocation is invalid: {reason}")]
    InvalidGeolocation { reason: &'static str },

    #[error("identity language is invalid: {reason}")]
    InvalidIdentityLanguage { reason: &'static str },

    #[error("user agent must not contain a line break")]
    InvalidUserAgent,

    #[error("accept-language must not contain a line break")]
    InvalidAcceptLanguages,

    #[error("user agent is too long (max {max} bytes, got {got})")]
    UserAgentTooLong { max: usize, got: usize },

    #[error("too many extra browser arguments (max {max}, got {got})")]
    TooManyExtraArgs { max: usize, got: usize },

    #[error("browser argument is too long (max {max} bytes, got {got})")]
    ExtraArgTooLong { max: usize, got: usize },

    #[error("browser argument `{arg}` is invalid: {reason}")]
    InvalidExtraArg { arg: String, reason: &'static str },

    /// Reserved because setting it would break profile isolation, not because
    /// it is stylistically disallowed. Said plainly so the message is useful.
    #[error("`{arg}` is managed by Hollow and cannot be set as an extra browser argument")]
    ReservedArg { arg: String },

    #[error("too many extension paths (max {max}, got {got})")]
    TooManyExtensions { max: usize, got: usize },

    #[error("extension path must not be empty")]
    EmptyExtensionPath,

    #[error("extension path is too long (max {max} bytes, got {got})")]
    ExtensionPathTooLong { max: usize, got: usize },

    #[error("extension path `{path}` is invalid: {reason}")]
    InvalidExtensionPath { path: String, reason: &'static str },

    #[error("homepage is too long (max {max} bytes, got {got})")]
    HomepageTooLong { max: usize, got: usize },

    #[error("homepage is invalid: {reason}")]
    InvalidHomepage { reason: &'static str },

    #[error("hardware concurrency must be between 1 and {max} cores (got {got})")]
    InvalidHardwareConcurrency { max: u32, got: u32 },

    #[error("device memory must be between 1 and {max} GB (got {got})")]
    InvalidDeviceMemory { max: u32, got: u32 },

    #[error("WebGL vendor is invalid: {reason}")]
    InvalidWebglVendor { reason: &'static str },

    #[error("WebGL renderer is invalid: {reason}")]
    InvalidWebglRenderer { reason: &'static str },

    #[error("screen dimension must be between {min} and {max} pixels (got {got})")]
    InvalidScreenDimension { min: u32, max: u32, got: u32 },

    #[error("default max steps must be between 1 and {max} (got {got})")]
    InvalidDefaultMaxSteps { max: u32, got: u32 },

    #[error("tag is invalid: {reason}")]
    InvalidTag { reason: String },

    #[error("folder name is invalid: {reason}")]
    InvalidFolder { reason: String },

    #[error("fingerprint spec is version {found}, this build reads version {expected}")]
    FingerprintSpecVersion { found: u32, expected: u32 },

    #[error("fingerprint spec could not be read: {reason}")]
    FingerprintSpecUnreadable { reason: String },
}

/// Maximum length of a profile display name, in bytes.
pub const MAX_PROFILE_NAME_BYTES: usize = 128;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_profile_name_is_rejected() {
        assert!(matches!(
            Profile::new(String::new()).unwrap_err(),
            DomainError::EmptyProfileName
        ));
    }

    #[test]
    fn overlong_profile_name_is_rejected() {
        let name = "x".repeat(MAX_PROFILE_NAME_BYTES + 1);
        assert!(matches!(
            Profile::new(name).unwrap_err(),
            DomainError::ProfileNameTooLong { .. }
        ));
    }

    #[test]
    fn multibyte_name_is_measured_in_bytes() {
        // "é" is 2 bytes in UTF-8, so 65 chars is 130 bytes - over the
        // 128-byte limit, even though it is well under 128 characters.
        let name = "é".repeat(65);
        assert!(matches!(
            Profile::new(name).unwrap_err(),
            DomainError::ProfileNameTooLong { got: 130, .. }
        ));
    }

    #[test]
    fn multibyte_name_within_limit_is_accepted() {
        assert!(Profile::new("é".repeat(64)).is_ok());
    }
}
