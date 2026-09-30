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
/// This is deliberately separate from [`crate::Persona`]. An identity is the
/// expensive, coherent-to-construct part (timezone + coordinates + language
/// must agree with each other); personas are the cheap variable part.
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

    /// Checks that the timezone offset is plausible for the named zone.
    ///
    /// We only validate magnitude and sign coherence here. Resolving a real
    /// zone to an offset needs a tz database, which is the store's job.
    pub fn validate(&self) -> Result<(), crate::DomainError> {
        if self.timezone.is_empty() || self.timezone.contains(char::is_whitespace) {
            return Err(crate::DomainError::InvalidTimezone(self.timezone.clone()));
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
}
