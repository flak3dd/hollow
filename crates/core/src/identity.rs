use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// Identifier for a reusable geo identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdentityId(Uuid);

impl IdentityId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }

    pub fn from_uuid(u: Uuid) -> Self {
        Self(u)
    }
}

impl Default for IdentityId {
    fn default() -> Self {
        Self::new()
    }
}

impl JsonSchema for IdentityId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "IdentityId".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <String as JsonSchema>::json_schema(generator)
    }
}

impl fmt::Display for IdentityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn default_accuracy() -> u32 {
    100
}

/// A geo identity: where a profile claims to be, and in what locale.
///
/// The expensive, coherent-to-construct part: timezone, coordinates, and
/// language must agree with each other, which is why it is its own reusable
/// entity rather than fields on a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeoIdentity {
    pub id: IdentityId,
    /// IANA timezone, e.g. `Australia/Melbourne`.
    pub timezone: String,
    /// UTC offset in minutes, east positive.
    #[serde(default)]
    pub timezone_offset_minutes: i32,
    /// Primary language tag, e.g. `en-AU`.
    pub language: String,
    /// Full `Accept-Language` style list, most-preferred first.
    #[serde(default)]
    pub languages: Vec<String>,
    pub latitude: f64,
    pub longitude: f64,
    /// Geolocation accuracy radius in metres.
    #[serde(default = "default_accuracy")]
    pub accuracy_metres: u32,
    /// Platform the identity claims to be running on.
    #[serde(default)]
    pub claimed_os: ClaimedOs,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ClaimedOs {
    #[default]
    Macos,
    Windows,
    Linux,
}

impl ClaimedOs {
    /// Lowercase OS token matching `std::env::consts::OS` and `hollow_validator`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }

    /// Canonical desktop Chrome User-Agent for this operating system.
    pub fn default_user_agent(&self) -> &'static str {
        match self {
            Self::Macos => {
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
            }
            Self::Windows => {
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
            }
            Self::Linux => {
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36"
            }
        }
    }

    /// Canonical WebGL `UNMASKED_VENDOR_WEBGL` for this operating system.
    pub fn default_webgl_vendor(&self) -> &'static str {
        match self {
            Self::Macos => "Google Inc. (Apple)",
            Self::Windows => "Google Inc. (Intel)",
            Self::Linux => "Google Inc. (AMD)",
        }
    }

    /// Canonical WebGL `UNMASKED_RENDERER_WEBGL` for this operating system.
    pub fn default_webgl_renderer(&self) -> &'static str {
        match self {
            Self::Macos => "ANGLE (Apple, ANGLE Metal Renderer: Apple M1, Unspecified Version)",
            Self::Windows => {
                "ANGLE (Intel, Intel(R) UHD Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11)"
            }
            Self::Linux => "ANGLE (AMD, AMD Radeon RX 6700 XT (navi22, LLVM 15.0.7), OpenGL 4.6)",
        }
    }

    /// Default logical CPU core count for this operating system blueprint.
    ///
    /// Uses `8` across desktop platforms because 8 logical cores is the single
    /// highest-frequency value in real-world Chrome telemetry and AmIUnique
    /// datasets (`>35%` share on both macOS Apple Silicon and Windows x86_64).
    pub fn default_hardware_concurrency(&self) -> u32 {
        match self {
            Self::Macos => 8,
            Self::Windows => 8,
            Self::Linux => 8,
        }
    }

    /// Default device memory (in GB) for this operating system blueprint.
    ///
    /// Official Chromium (`ApproximatedDeviceMemory`) clamps `navigator.deviceMemory`
    /// to a maximum of `8` GB on all machines with >= 8 GB RAM. Reporting `16` or `32`
    /// immediately flags the browser as rare (`<1.5%` similarity).
    pub fn default_device_memory(&self) -> u32 {
        match self {
            Self::Macos => 8,
            Self::Windows => 8,
            Self::Linux => 8,
        }
    }

    /// Default screen resolution `(width, height)` for this operating system blueprint.
    pub fn default_screen_size(&self) -> (u32, u32) {
        match self {
            Self::Macos => (1440, 900),
            Self::Windows => (1920, 1080),
            Self::Linux => (1920, 1080),
        }
    }
}

/// Parses an IANA time zone name (`Australia/Melbourne`, `UTC`, `Etc/GMT+10`).
///
/// Returns `None` for anything not in the IANA database, so a made-up zone such
/// as `Mars/Base` is refused instead of being stored and later handed to
/// Chrome's `Emulation.setTimezoneOverride`, which would reject it at launch.
pub fn parse_timezone(name: &str) -> Option<chrono_tz::Tz> {
    name.parse::<chrono_tz::Tz>().ok()
}

/// The zone's UTC offset in minutes (east positive) at the given instant.
pub fn utc_offset_minutes_at(name: &str, at: chrono::DateTime<chrono::Utc>) -> Option<i32> {
    use chrono::{Offset, TimeZone};
    let tz = parse_timezone(name)?;
    Some(
        tz.offset_from_utc_datetime(&at.naive_utc())
            .fix()
            .local_minus_utc()
            / 60,
    )
}

/// The zone's UTC offset in minutes (east positive) right now, daylight saving
/// included. `Australia/Melbourne` is +600 in winter and +660 in summer.
pub fn current_utc_offset_minutes(name: &str) -> Option<i32> {
    utc_offset_minutes_at(name, chrono::Utc::now())
}

impl GeoIdentity {
    pub fn new(
        timezone: impl Into<String>,
        language: impl Into<String>,
        latitude: f64,
        longitude: f64,
    ) -> Self {
        let language = language.into();
        let timezone = timezone.into();
        Self {
            id: IdentityId::new(),
            timezone_offset_minutes: 0,
            timezone,
            language: language.clone(),
            languages: vec![language],
            latitude,
            longitude,
            accuracy_metres: 100,
            claimed_os: ClaimedOs::Macos,
        }
    }

    /// Checks that the identity fields are structurally valid and finite.
    pub fn validate(&self) -> Result<(), crate::DomainError> {
        if self.timezone.is_empty()
            || self.timezone.contains(char::is_whitespace)
            || parse_timezone(&self.timezone).is_none()
        {
            return Err(crate::DomainError::InvalidTimezone(self.timezone.clone()));
        }
        if !(-840..=840).contains(&self.timezone_offset_minutes) {
            return Err(crate::DomainError::InvalidTimezoneOffset(
                self.timezone_offset_minutes,
            ));
        }
        if !self.latitude.is_finite() || !(-90.0..=90.0).contains(&self.latitude) {
            return Err(crate::DomainError::InvalidGeolocation {
                reason: "latitude must be finite and within -90..=90",
            });
        }
        if !self.longitude.is_finite() || !(-180.0..=180.0).contains(&self.longitude) {
            return Err(crate::DomainError::InvalidGeolocation {
                reason: "longitude must be finite and within -180..=180",
            });
        }
        if self.language.trim().is_empty() || self.language.contains(['\r', '\n', '\0']) {
            return Err(crate::DomainError::InvalidIdentityLanguage {
                reason: "language must not be empty or contain control characters",
            });
        }
        for lang in &self.languages {
            if lang.trim().is_empty() || lang.contains(['\r', '\n', '\0']) {
                return Err(crate::DomainError::InvalidIdentityLanguage {
                    reason: "languages entry must not be empty or contain control characters",
                });
            }
        }
        Ok(())
    }

    /// A best-effort region tag derived from the language tag.
    ///
    /// `en-AU` yields `AU`. Returns `None` when the tag has no subtag
    /// (`en`, `de`): a bare two-letter tag is a language, not a region, and
    /// guessing "de -> DE" would be wrong often enough to matter. This is a
    /// hint for the validator, not a rule; real verification happens in the
    /// validator crate against live egress data.
    pub fn language_region_hint(&self) -> Option<&str> {
        let mut parts = self.language.split(['-', '_']);
        let _primary = parts.next()?;
        let region = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        (region.len() == 2 && region.chars().all(|c| c.is_ascii_alphabetic())).then_some(region)
    }
}

impl Default for GeoIdentity {
    fn default() -> Self {
        Self::new("UTC", "en", 0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_timezone_is_rejected() {
        let id = GeoIdentity {
            timezone: String::new(),
            ..Default::default()
        };
        assert!(matches!(
            id.validate(),
            Err(crate::DomainError::InvalidTimezone(_))
        ));
    }

    #[test]
    fn region_hint_derived_from_language_subtag() {
        let id = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8, 144.9);
        assert_eq!(id.language_region_hint(), Some("AU"));
    }

    #[test]
    fn regionless_language_yields_no_hint() {
        let id = GeoIdentity::new("Europe/Berlin", "de", 52.5, 13.4);
        assert_eq!(id.language_region_hint(), None);
    }

    #[test]
    fn languages_always_contains_primary() {
        let id = GeoIdentity::new("Europe/Berlin", "de-DE", 52.5, 13.4);
        assert_eq!(id.languages, vec!["de-DE"]);
    }

    #[test]
    fn invalid_coordinates_offset_and_language_are_rejected() {
        let bad_lat = GeoIdentity::new("UTC", "en", 95.0, 0.0);
        assert!(matches!(
            bad_lat.validate(),
            Err(crate::DomainError::InvalidGeolocation { .. })
        ));
        let nan_lon = GeoIdentity::new("UTC", "en", 0.0, f64::NAN);
        assert!(matches!(
            nan_lon.validate(),
            Err(crate::DomainError::InvalidGeolocation { .. })
        ));
        let mut bad_offset = GeoIdentity::new("UTC", "en", 0.0, 0.0);
        bad_offset.timezone_offset_minutes = 1500;
        assert!(matches!(
            bad_offset.validate(),
            Err(crate::DomainError::InvalidTimezoneOffset(1500))
        ));
        let bad_lang = GeoIdentity::new("UTC", "en-US\r\nX: 1", 0.0, 0.0);
        assert!(matches!(
            bad_lang.validate(),
            Err(crate::DomainError::InvalidIdentityLanguage { .. })
        ));
    }

    #[test]
    fn default_user_agents_align_to_chrome_146() {
        for os in [ClaimedOs::Macos, ClaimedOs::Windows, ClaimedOs::Linux] {
            let ua = os.default_user_agent();
            assert!(
                ua.contains("Chrome/146.0.0.0"),
                "expected Chrome/146.0.0.0 in {ua}"
            );
        }
    }

    #[test]
    fn made_up_time_zones_are_refused() {
        for tz in ["Mars/Base", "Not/AZone", "Australia/Melbourn", "GMT+25"] {
            let id = GeoIdentity::new(tz, "en-AU", -37.8, 144.9);
            assert!(
                matches!(id.validate(), Err(crate::DomainError::InvalidTimezone(_))),
                "{tz} should be refused"
            );
        }
        for tz in [
            "Australia/Melbourne",
            "UTC",
            "Etc/GMT+10",
            "America/New_York",
        ] {
            GeoIdentity::new(tz, "en-AU", -37.8, 144.9)
                .validate()
                .unwrap_or_else(|e| panic!("{tz} should be accepted: {e}"));
        }
    }

    #[test]
    fn offsets_follow_daylight_saving() {
        use chrono::TimeZone;
        let summer = chrono::Utc.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap();
        let winter = chrono::Utc.with_ymd_and_hms(2026, 7, 15, 0, 0, 0).unwrap();
        assert_eq!(
            utc_offset_minutes_at("Australia/Melbourne", summer),
            Some(660)
        );
        assert_eq!(
            utc_offset_minutes_at("Australia/Melbourne", winter),
            Some(600)
        );
        assert_eq!(
            utc_offset_minutes_at("America/New_York", winter),
            Some(-240)
        );
        assert_eq!(utc_offset_minutes_at("UTC", winter), Some(0));
        assert_eq!(utc_offset_minutes_at("Mars/Base", winter), None);
        assert!(current_utc_offset_minutes("Australia/Melbourne").is_some());
    }
}
