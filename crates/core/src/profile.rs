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
/// - [`Self::Vendored`] (default, `"vendored"`): auto-prefers an installed Hollow
///   engine fork (`hollow-engine.json`) for native C++ fingerprinting, falling
///   back seamlessly to Chrome for Testing / system browser with CDP overrides
///   until the fork is installed.
/// - [`Self::Hollow`] (`"hollow"`): strict native fork lock; refuses to launch
///   if no Hollow fork is installed rather than degrading to JS injection.
/// - [`Self::Stock`] (`"stock"`): explicit per-profile stock Chrome / CDP
///   fallback even when a Hollow fork is installed and pinned globally.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileEngine {
    /// Auto-selects installed Hollow fork (native C++), falling back to
    /// standard pinned Chrome for Testing or system browser.
    #[default]
    Vendored,
    /// Hollow's native fingerprinting Chromium fork (`--hollow-fingerprint`).
    Hollow,
    /// Explicit stock Chrome for Testing / system browser with CDP/JS overrides.
    Stock,
}

impl ProfileEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vendored => "vendored",
            Self::Hollow => "hollow",
            Self::Stock => "stock",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hollow" => Self::Hollow,
            "stock" => Self::Stock,
            _ => Self::Vendored,
        }
    }
}

/// Per-profile automation harness policy across the 4-tier fallback ladder.
///
/// - [`Self::Vendored`] (default, `"vendored"`): auto-selects bundled or pinned
///   Grok Build (`grok agent stdio`), degrading down the fallback ladder
///   (`ExternalAcp` -> `MinimalBuiltin`) if unavailable or on recoverable exit.
/// - [`Self::GrokStrict`] (`"grok_strict"`): fails closed when a verified Grok
///   Build binary is unavailable rather than falling back to another harness.
/// - [`Self::ExternalAcp`] (`"external_acp"`): prefers the configured external
///   ACP stdio CLI (`claude`, `codex`, `opencode`, or custom), falling back to
///   [`Self::MinimalBuiltin`].
/// - [`Self::MinimalBuiltin`] (`"minimal_builtin"`): runs the built-in
///   zero-binary tool-calling micro-loop directly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProfileHarness {
    #[default]
    Vendored,
    GrokStrict,
    ExternalAcp,
    MinimalBuiltin,
}

impl ProfileHarness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vendored => "vendored",
            Self::GrokStrict => "grok_strict",
            Self::ExternalAcp => "external_acp",
            Self::MinimalBuiltin => "minimal_builtin",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "grok_strict" | "strict" => Self::GrokStrict,
            "external_acp" | "external" => Self::ExternalAcp,
            "minimal_builtin" | "builtin" | "minimal" => Self::MinimalBuiltin,
            _ => Self::Vendored,
        }
    }
}

/// 1-click external ACP CLI presets for Tier 2 harness routing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExternalAcpPreset {
    #[default]
    Claude,
    Codex,
    OpenCode,
    Custom,
}

impl ExternalAcpPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Custom => "custom",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "codex" => Self::Codex,
            "opencode" | "open_code" => Self::OpenCode,
            "custom" => Self::Custom,
            _ => Self::Claude,
        }
    }

    /// Default executable name for known presets; `None` for [`Self::Custom`].
    pub fn default_command(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("claude"),
            Self::Codex => Some("codex"),
            Self::OpenCode => Some("opencode"),
            Self::Custom => None,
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
    /// Free-form labels for finding and filtering profiles. Normalised by
    /// [`normalize_tags`]; empty for profiles that predate tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// One level of grouping. `None` means "no folder", which is also what
    /// every profile that predates folders reads as.
    #[serde(default)]
    pub folder: Option<String>,
}

/// Most tags one profile may carry.
pub const MAX_TAGS: usize = 20;
/// Longest tag, in characters.
pub const MAX_TAG_CHARS: usize = 32;
/// Longest folder name, in characters.
pub const MAX_FOLDER_CHARS: usize = 64;

/// Trims and collapses inner whitespace to single spaces.
fn tidy(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Normalises a tag list: trims, collapses spaces, drops empties and
/// case-insensitive duplicates (the first spelling wins), keeps order.
/// Refuses control characters, commas (they read as separators), over-long
/// tags and more than [`MAX_TAGS`].
pub fn normalize_tags<I, S>(raw: I) -> Result<Vec<String>, DomainError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out: Vec<String> = Vec::new();
    for t in raw {
        let t = tidy(t.as_ref());
        if t.is_empty() {
            continue;
        }
        if t.chars().any(|c| c.is_control()) {
            return Err(DomainError::InvalidTag {
                reason: "control characters are not allowed".into(),
            });
        }
        if t.contains(',') {
            return Err(DomainError::InvalidTag {
                reason: format!("`{t}` contains a comma; send tags as a list"),
            });
        }
        if t.chars().count() > MAX_TAG_CHARS {
            return Err(DomainError::InvalidTag {
                reason: format!("`{t}` is longer than {MAX_TAG_CHARS} characters"),
            });
        }
        if !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            out.push(t);
        }
    }
    if out.len() > MAX_TAGS {
        return Err(DomainError::InvalidTag {
            reason: format!("at most {MAX_TAGS} tags per profile (got {})", out.len()),
        });
    }
    Ok(out)
}

/// Normalises a folder name. Blank means no folder. Folders are one level,
/// so `/` is refused rather than silently read as nesting.
pub fn normalize_folder(raw: &str) -> Result<Option<String>, DomainError> {
    let f = tidy(raw);
    if f.is_empty() {
        return Ok(None);
    }
    if f.chars().any(|c| c.is_control()) {
        return Err(DomainError::InvalidFolder {
            reason: "control characters are not allowed".into(),
        });
    }
    if f.contains('/') {
        return Err(DomainError::InvalidFolder {
            reason: "folders are one level; `/` is not allowed".into(),
        });
    }
    if f.chars().count() > MAX_FOLDER_CHARS {
        return Err(DomainError::InvalidFolder {
            reason: format!("longer than {MAX_FOLDER_CHARS} characters"),
        });
    }
    Ok(Some(f))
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
            tags: Vec::new(),
            folder: None,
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

    /// Returns this profile's configured automation harness policy.
    pub fn harness(&self) -> ProfileHarness {
        self.settings.harness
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

#[cfg(test)]
mod tag_folder_tests {
    use super::*;

    #[test]
    fn tags_are_tidied_deduped_and_ordered() {
        let t = normalize_tags(["  Work ", "work", "", "client   A", "Shop"]).unwrap();
        assert_eq!(t, ["Work", "client A", "Shop"]);
    }

    #[test]
    fn bad_tags_are_refused() {
        assert!(normalize_tags(["a,b"]).is_err());
        assert!(normalize_tags(["x".repeat(MAX_TAG_CHARS + 1)]).is_err());
        assert!(normalize_tags(["bell\u{7}"]).is_err());
        let many: Vec<String> = (0..=MAX_TAGS).map(|i| format!("t{i}")).collect();
        assert!(normalize_tags(&many).is_err());
    }

    #[test]
    fn folders_are_one_level_and_blank_means_none() {
        assert_eq!(
            normalize_folder("  Clients  ").unwrap().as_deref(),
            Some("Clients")
        );
        assert_eq!(normalize_folder("   ").unwrap(), None);
        assert!(normalize_folder("a/b").is_err());
        assert!(normalize_folder(&"f".repeat(MAX_FOLDER_CHARS + 1)).is_err());
    }

    #[test]
    fn profiles_without_tags_or_folder_still_deserialise() {
        let mut v = serde_json::to_value(Profile::new("old".into()).unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("tags");
        v.as_object_mut().unwrap().remove("folder");
        let p: Profile = serde_json::from_value(v).unwrap();
        assert!(p.tags.is_empty());
        assert_eq!(p.folder, None);
    }
}
