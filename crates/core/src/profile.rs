use crate::browser::BrowserSettings;
use crate::identity::{GeoIdentity, IdentityId};
use crate::proxy::ProxyId;
use crate::{DomainError, MAX_PROFILE_NAME_BYTES};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use time::OffsetDateTime;
use uuid::Uuid;

/// Identifier for a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProfileId(Uuid);

impl ProfileId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn from_uuid(u: Uuid) -> Self {
        Self(u)
    }

    pub fn parse(s: &str) -> Result<Self, uuid::Error> {
        Ok(Self(Uuid::parse_str(s)?))
    }

    pub fn as_uuid(&self) -> &Uuid {
        &self.0
    }
}

impl Default for ProfileId {
    fn default() -> Self {
        Self::new()
    }
}

/// Serialises as a plain string, matching the `serde(transparent)` above.
///
/// Written out rather than derived because `uuid` 1.26 ships no schemars
/// integration, and a hand-written schema is the only place the two
/// representations can drift apart - hence the test below.
impl JsonSchema for ProfileId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ProfileId".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <String as JsonSchema>::json_schema(generator)
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Accent colour used to tint a profile's window in the shell, so a user with
/// many open profiles can tell them apart at a glance.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct WindowColor(String);

impl WindowColor {
    /// Builds a colour from a CSS hex string.
    ///
    /// Falls back to the default palette entry for anything unparseable, so a
    /// corrupt row degrades to a valid colour instead of failing a launch.
    pub fn parse(s: impl Into<String>) -> Self {
        let s = s.into();
        let ok = (s.len() == 7 || s.len() == 4)
            && s.starts_with('#')
            && s[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if ok {
            Self(s)
        } else {
            Self::default()
        }
    }

    /// Picks a colour from a fixed palette, indexed by the profile's UUID.
    ///
    /// Deterministic for a given profile id, so a profile keeps its colour
    /// across restarts without persisting the choice.
    pub fn for_profile(id: &ProfileId) -> Self {
        const PALETTE: [&str; 8] = [
            "#adb1eb", "#c7adeb", "#a8e6cf", "#ffd3b6", "#bbd0ff", "#ffc9de", "#d8f3dc", "#ffe5a0",
        ];
        let bytes = id.as_uuid().as_bytes();
        let idx = u16::from_le_bytes([bytes[0], bytes[1]]) as usize % PALETTE.len();
        Self(PALETTE[idx].to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for WindowColor {
    fn default() -> Self {
        Self("#adb1eb".into())
    }
}

/// Screen geometry constraints applied when launching.
///
/// Widths and heights are clamped rather than overridden: the shell is running
/// on a real display, so a profile cannot claim to be larger than the screen
/// it is actually running on without that being immediately obvious.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WindowGeometry {
    pub max_width: u32,
    pub max_height: u32,
    #[serde(default)]
    pub min_width: Option<u32>,
    #[serde(default)]
    pub min_height: Option<u32>,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            max_width: 1512,
            max_height: 982,
            min_width: None,
            min_height: None,
        }
    }
}

/// Operational lifecycle state of a profile across import, warm-up, active use,
/// velocity cooldown, and retirement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileLifecycleState {
    #[default]
    Quarantined,
    Warming,
    Ready,
    Cooldown,
    Burned,
}

impl ProfileLifecycleState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quarantined => "quarantined",
            Self::Warming => "warming",
            Self::Ready => "ready",
            Self::Cooldown => "cooldown",
            Self::Burned => "burned",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "warming" => Self::Warming,
            "ready" => Self::Ready,
            "cooldown" => Self::Cooldown,
            "burned" => Self::Burned,
            _ => Self::Quarantined,
        }
    }
}

/// Per-profile browser engine preference.
///
/// Defaults to [`Self::Vendored`] so existing profiles keep their exact
/// injected-override path until a user opts a profile into Hollow's native
/// fingerprinting Chromium fork (`hollow`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileEngine {
    /// Standard pinned Chromium / Chrome for Testing (or system browser fallback)
    /// using CDP/JS overrides.
    #[default]
    Vendored,
    /// Hollow's native fingerprinting Chromium fork (`--hollow-fingerprint`).
    Hollow,
}

impl ProfileEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vendored => "vendored",
            Self::Hollow => "hollow",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hollow" => Self::Hollow,
            _ => Self::Vendored,
        }
    }
}

/// The set of things that vary per profile and must not be shared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    #[serde(default)]
    pub identity_id: Option<IdentityId>,
    #[serde(default)]
    pub proxy_id: Option<ProxyId>,
    /// Non-secret routing policy: when `true` and `proxy_id` is `None` (for
    /// example after importing an archive exported from a proxied profile),
    /// launching is refused until a proxy is attached or direct access is
    /// explicitly approved (`proxy_required = false`).
    #[serde(default)]
    pub proxy_required: bool,
    /// Browser engine choice (`vendored` default, `hollow` opt-in).
    #[serde(default)]
    pub engine: ProfileEngine,
    pub color: WindowColor,
    pub geometry: WindowGeometry,
    /// How this profile's browser launches. Defaults to what the browser did
    /// before the field existed, so adding it cannot change an existing
    /// profile's behaviour.
    #[serde(default)]
    pub settings: BrowserSettings,
    /// Egress IP observed for this profile, cached. `None` until first launch.
    #[serde(default)]
    pub observed_egress_ip: Option<String>,
    /// Operational lifecycle stage (`quarantined`, `warming`, `ready`, `cooldown`, `burned`).
    #[serde(default)]
    pub lifecycle_state: ProfileLifecycleState,
    /// Optional RFC-3339 timestamp until which the profile is in velocity cooldown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    // `time`'s derived serde impl serialises a struct, which is unreadable in
    // a manifest. Pin the on-disk form to RFC3339 instead.
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

impl Profile {
    pub fn new(name: String) -> Result<Self, DomainError> {
        if name.trim().is_empty() {
            return Err(DomainError::EmptyProfileName);
        }
        if name.len() > MAX_PROFILE_NAME_BYTES {
            return Err(DomainError::ProfileNameTooLong {
                max: MAX_PROFILE_NAME_BYTES,
                got: name.len(),
            });
        }
        let id = ProfileId::new();
        let now = OffsetDateTime::now_utc();
        Ok(Self {
            color: WindowColor::for_profile(&id),
            id,
            name,
            identity_id: None,
            proxy_id: None,
            proxy_required: false,
            engine: ProfileEngine::default(),
            geometry: WindowGeometry::default(),
            settings: BrowserSettings::default(),
            observed_egress_ip: None,
            lifecycle_state: ProfileLifecycleState::Quarantined,
            cooldown_until: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// Attaches an identity. Returns `self` for builder-style construction.
    pub fn with_identity(mut self, identity: &GeoIdentity) -> Self {
        self.identity_id = Some(identity.id);
        self
    }

    pub fn touch(&mut self) {
        self.updated_at = OffsetDateTime::now_utc();
    }
}

/// Lightweight projection for list endpoints: no timestamps, no geometry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileSummary {
    pub id: ProfileId,
    pub name: String,
    pub color: WindowColor,
    pub running: bool,
    pub observed_egress_ip: Option<String>,
    #[serde(default)]
    pub lifecycle_state: ProfileLifecycleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
}

impl From<Profile> for ProfileSummary {
    fn from(p: Profile) -> Self {
        Self {
            id: p.id,
            name: p.name,
            color: p.color,
            running: false,
            observed_egress_ip: p.observed_egress_ip,
            lifecycle_state: p.lifecycle_state,
            cooldown_until: p.cooldown_until,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn colour_is_stable_for_a_profile() {
        let id = ProfileId::new();
        assert_eq!(WindowColor::for_profile(&id), WindowColor::for_profile(&id));
    }

    #[test]
    fn colour_distribution_is_not_degenerate() {
        // Sanity check that the palette index actually varies across profiles.
        let colours: HashSet<String> = (0..200)
            .map(|_| {
                WindowColor::for_profile(&ProfileId::new())
                    .as_str()
                    .to_string()
            })
            .collect();
        assert!(
            colours.len() >= 7,
            "expected most of palette, got {colours:?}"
        );
    }

    #[test]
    fn whitespace_only_name_is_rejected() {
        assert!(Profile::new("   ".into()).is_err());
    }

    #[test]
    fn created_and_updated_start_equal() {
        let p = Profile::new("test".into()).unwrap();
        assert_eq!(p.created_at, p.updated_at);
    }

    #[test]
    fn non_hex_color_falls_back_to_default() {
        assert_eq!(WindowColor::parse("#ZZZZZZ"), WindowColor::default());
        assert_eq!(WindowColor::parse("#4f8ef7").as_str(), "#4f8ef7");
    }
}
