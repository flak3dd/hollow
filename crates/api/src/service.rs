//! The operations the HTTP API and the MCP server both expose.
//!
//! Both front ends are thin. Anything they do that is more than
//! parse-request-and-call-one-of-these belongs in this module instead, because
//! the alternative is two implementations of the same rule drifting apart -
//! and a rule that only one front end enforces is a rule the other one leaks.
//!
//! # Credentials cannot leave this module
//!
//! The read types here have no field for a password. A `ProxyView` can say
//! *whether* a proxy has credentials, never what they are. That is a structural
//! guarantee rather than a review checklist: there is nowhere in the type for a
//! secret to go, so no handler, no serialiser, and no future endpoint can leak
//! one by forgetting to strip a field.
//!
//! Credentials are still *written*, because a proxy cannot be configured
//! without them. They are taken as input, sealed by the store, and dropped.

use crate::appearance::Appearance;
use axum::http::StatusCode;
use axum::Json;
use hollow_core::{
    BrowserSettings, ClaimedOs, GeoIdentity, IdentityId, Persona, PersonaId, Profile, ProfileId,
    ProxyConfig, ProxyId, ProxyKind, Skin, WindowColor, WindowGeometry,
};
use hollow_store::{IdentityStore, PersonaStore, ProxyStore, SecretBox, StoreError};
use rusqlite::Connection;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::Mutex;

/// What a caller may set on a profile.
///
/// Two deliberate choices here. There is no `id` and no `running` field, so a
/// body cannot rename itself onto another profile or claim a session. And every
/// optional field is `#[serde(default)]`, so an omitted field takes the
/// documented default rather than failing the request - which is what lets the
/// same type serve the panel, which sends everything, and an agent, which
/// usually does not.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct ProfileSpec {
    /// Required and never defaulted: a profile with no name is not a profile a
    /// person can pick out of a list.
    pub name: String,
    /// A CSS hex colour, e.g. `#adb1eb`. Omitted keeps the palette default
    /// chosen from the profile id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<WindowGeometry>,
    /// The profile's browser settings. Omitted means the shipped defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<BrowserSettings>,
    /// Attached proxy. Nested `Option` so PATCH can distinguish three states:
    /// key absent → leave alone; `null` → detach; id → attach (must exist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_id: Option<Option<ProxyId>>,
    /// Attached geo identity. Same three-state merge as `proxy_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<Option<IdentityId>>,
    /// Attached persona. Same three-state merge as `proxy_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_id: Option<Option<PersonaId>>,
}

/// A proxy as the outside world is allowed to see it.
///
/// Note what is absent: no password, and no generic "extra fields" escape hatch
/// through which one could arrive later.
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct ProxyView {
    pub id: ProxyId,
    pub name: String,
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub socks_remote_dns: bool,
    pub expected_country: Option<String>,
    pub expected_ip: Option<String>,
    /// Whether credentials are stored, never their contents.
    pub has_credentials: bool,
}

impl ProxyView {
    fn from_summary(p: &hollow_store::ProxySummary, has_credentials: bool) -> Self {
        Self {
            id: p.id,
            name: p.name.clone(),
            kind: p.kind,
            host: p.host.clone(),
            port: p.port,
            socks_remote_dns: p.socks_remote_dns,
            expected_country: p.expected_country.clone(),
            expected_ip: p.expected_ip.clone(),
            has_credentials,
        }
    }
}

/// A proxy as supplied by a client, credentials included.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
pub struct ProxyInput {
    pub name: String,
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: Option<String>,
    /// Write-only. There is deliberately no read counterpart anywhere in this
    /// crate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default)]
    pub socks_remote_dns: bool,
    #[serde(default)]
    pub expected_country: Option<String>,
    #[serde(default)]
    pub expected_ip: Option<String>,
}

impl ProxyInput {
    fn to_config(&self, id: ProxyId) -> Result<ProxyConfig, ApiError> {
        // A username without a password is a half-configured proxy that will
        // fail to authenticate at the far end, where the error will look like a
        // proxy problem rather than a configuration one.
        match (&self.username, &self.password) {
            (Some(_), None) => {
                return Err(ApiError::BadRequest(
                    "username was supplied without a password".into(),
                ))
            }
            (None, Some(_)) => {
                return Err(ApiError::BadRequest(
                    "password was supplied without a username".into(),
                ))
            }
            _ => {}
        }

        let mut p = ProxyConfig::new(self.name.clone(), self.kind, self.host.clone(), self.port);
        p.socks_remote_dns = self.socks_remote_dns;
        p.expected_country = self.expected_country.clone();
        p.expected_ip = self.expected_ip.clone();
        if let (Some(u), Some(pw)) = (&self.username, &self.password) {
            p = p.with_credentials(u.clone(), pw.clone());
        }
        // The store validates; surface that as a 400 rather than a 500, since it
        // is the client's input that is wrong.
        p.validate()?;
        p.id = id;
        Ok(p)
    }
}

/// A geo identity as supplied by a client. The id is assigned on create and
/// taken from the path on update, so the body never chooses its own identity.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct IdentityInput {
    pub timezone: String,
    #[serde(default)]
    pub timezone_offset_minutes: i32,
    pub language: String,
    #[serde(default)]
    pub languages: Vec<String>,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default = "default_accuracy_metres")]
    pub accuracy_metres: u32,
    #[serde(default)]
    pub claimed_os: ClaimedOs,
}

fn default_accuracy_metres() -> u32 {
    100
}

impl IdentityInput {
    fn to_identity(&self, id: IdentityId) -> Result<GeoIdentity, ApiError> {
        let mut languages = self.languages.clone();
        if languages.is_empty() {
            languages.push(self.language.clone());
        }
        let identity = GeoIdentity {
            id,
            timezone: self.timezone.clone(),
            timezone_offset_minutes: self.timezone_offset_minutes,
            language: self.language.clone(),
            languages,
            latitude: self.latitude,
            longitude: self.longitude,
            accuracy_metres: self.accuracy_metres,
            claimed_os: self.claimed_os,
        };
        identity.validate()?;
        Ok(identity)
    }
}

/// A persona as supplied by a client. Id is assigned like [`IdentityInput`].
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct PersonaInput {
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

impl PersonaInput {
    fn to_persona(&self, id: PersonaId) -> Result<Persona, ApiError> {
        let persona = Persona {
            id,
            fields: self.fields.clone(),
        };
        persona.validate()?;
        Ok(persona)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("{0}")]
    BadRequest(String),

    #[error("{0} not found")]
    NotFound(String),

    #[error("{0}")]
    Conflict(String),

    #[error("internal error: {0}")]
    Internal(String),
}

impl From<hollow_core::DomainError> for ApiError {
    fn from(d: hollow_core::DomainError) -> Self {
        ApiError::BadRequest(d.to_string())
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound(id) => ApiError::NotFound(id.to_string()),
            StoreError::RowNotFound(what) => ApiError::NotFound(what),
            StoreError::Domain(d) => ApiError::BadRequest(d.to_string()),
            StoreError::StillReferenced { kind, id, count } => ApiError::Conflict(format!(
                "{kind} {id} is still referenced by {count} profile(s)"
            )),
            // A decrypt failure is a real fault - wrong key, damaged data - and
            // is reported as such rather than dressed up as a client error.
            other => ApiError::Internal(other.to_string()),
        }
    }
}

impl axum::response::IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        // The client is told the status and a safe message. The full chain is
        // logged instead, so a store fault is diagnosable without handing an
        // internal detail to whoever is probing the port.
        let status =
            StatusCode::from_u16(self.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        if status.is_server_error() {
            tracing::error!(error = %self, "api request failed");
        }
        let message = match &self {
            ApiError::BadRequest(m) | ApiError::NotFound(m) | ApiError::Conflict(m) => m.clone(),
            ApiError::Internal(_) => "internal error".to_string(),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

impl ApiError {
    pub fn status(&self) -> u16 {
        match self {
            ApiError::BadRequest(_) => 400,
            ApiError::NotFound(_) => 404,
            ApiError::Conflict(_) => 409,
            ApiError::Internal(_) => 500,
        }
    }
}

/// The shared operations.
pub struct Service {
    /// `tokio::sync::Mutex` because rusqlite's `Connection` is `Send` but not
    /// `Sync`, and the handlers are async.
    ///
    /// Every query here is a single indexed row lookup on a local file, so
    /// holding a lock across one is measured in microseconds and there is
    /// nothing to gain from a connection pool. The first genuinely slow query
    /// added to this path should be the one that reopens this decision.
    conn: Mutex<Connection>,
    /// Needed to seal credentials on write. Held here rather than passed per
    /// call so no handler can forget it, and never handed back out.
    #[allow(dead_code)]
    secrets: Arc<SecretBox>,
    /// The control panel's skin. Owned here so the HTTP route and the MCP tool
    /// are one operation on one value rather than two that can disagree.
    appearance: Arc<Appearance>,
}

impl Service {
    pub fn new(conn: Connection, secrets: Arc<SecretBox>, appearance: Arc<Appearance>) -> Self {
        Self {
            conn: Mutex::new(conn),
            secrets,
            appearance,
        }
    }

    // ---- proxies ----

    pub async fn list_proxies(&self) -> Result<Vec<ProxyView>, ApiError> {
        let conn = self.conn.lock().await;
        let listed = ProxyStore::new(&conn, &self.secrets)
            .list_with_credential_flags()
            .map_err(ApiError::from)?;
        Ok(listed
            .iter()
            .map(|(summary, has)| ProxyView::from_summary(summary, *has))
            .collect())
    }

    pub async fn get_proxy(&self, id: &ProxyId) -> Result<ProxyView, ApiError> {
        let conn = self.conn.lock().await;
        let store = ProxyStore::new(&conn, &self.secrets);
        let stored = store.get_with_credentials(id).map_err(ApiError::from)?;
        Ok(ProxyView::from_summary(
            &stored.config,
            stored.has_credentials,
        ))
    }

    pub async fn create_proxy(&self, input: ProxyInput) -> Result<ProxyView, ApiError> {
        let id = ProxyId::new();
        let config = input.to_config(id)?;
        let conn = self.conn.lock().await;
        ProxyStore::new(&conn, &self.secrets)
            .upsert(&config)
            .map_err(ApiError::from)?;
        Ok(ProxyView {
            id,
            name: config.name,
            kind: config.kind,
            host: config.host,
            port: config.port,
            socks_remote_dns: config.socks_remote_dns,
            expected_country: config.expected_country,
            expected_ip: config.expected_ip,
            has_credentials: config.credentials.is_some(),
        })
    }

    /// Replaces a proxy. Credentials are replaced wholesale, including with
    /// nothing: sending no password clears it rather than leaving the old one.
    pub async fn update_proxy(
        &self,
        id: &ProxyId,
        input: ProxyInput,
    ) -> Result<ProxyView, ApiError> {
        let config = input.to_config(*id)?;
        let conn = self.conn.lock().await;
        let store = ProxyStore::new(&conn, &self.secrets);
        store.get_summary(id).map_err(ApiError::from)?;
        store.upsert(&config).map_err(ApiError::from)?;
        Ok(ProxyView {
            id: *id,
            name: config.name,
            kind: config.kind,
            host: config.host,
            port: config.port,
            socks_remote_dns: config.socks_remote_dns,
            expected_country: config.expected_country,
            expected_ip: config.expected_ip,
            has_credentials: config.credentials.is_some(),
        })
    }

    pub async fn delete_proxy(&self, id: &ProxyId) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        let store = ProxyStore::new(&conn, &self.secrets);
        // Refuse while profiles still point at it, rather than leaving them
        // silently broken.
        let refs = store.referencing_profiles(id).map_err(ApiError::from)?;
        if !refs.is_empty() {
            return Err(ApiError::Conflict(format!(
                "proxy is used by {} profile(s)",
                refs.len()
            )));
        }
        store.delete(id).map_err(ApiError::from)?;
        Ok(())
    }

    // ---- identities ----

    pub async fn list_identities(&self) -> Result<Vec<GeoIdentity>, ApiError> {
        let conn = self.conn.lock().await;
        IdentityStore::new(&conn).list().map_err(ApiError::from)
    }

    pub async fn get_identity(&self, id: &IdentityId) -> Result<GeoIdentity, ApiError> {
        let conn = self.conn.lock().await;
        IdentityStore::new(&conn).get(id).map_err(ApiError::from)
    }

    pub async fn create_identity(&self, input: IdentityInput) -> Result<GeoIdentity, ApiError> {
        let identity = input.to_identity(IdentityId::new())?;
        let conn = self.conn.lock().await;
        IdentityStore::new(&conn)
            .upsert(&identity)
            .map_err(ApiError::from)?;
        Ok(identity)
    }

    pub async fn update_identity(
        &self,
        id: &IdentityId,
        input: IdentityInput,
    ) -> Result<GeoIdentity, ApiError> {
        let identity = input.to_identity(*id)?;
        let conn = self.conn.lock().await;
        let store = IdentityStore::new(&conn);
        store.get(id).map_err(ApiError::from)?;
        store.upsert(&identity).map_err(ApiError::from)?;
        Ok(identity)
    }

    pub async fn delete_identity(&self, id: &IdentityId) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        IdentityStore::new(&conn).delete(id).map_err(ApiError::from)
    }

    // ---- personas ----

    pub async fn list_personas(&self) -> Result<Vec<Persona>, ApiError> {
        let conn = self.conn.lock().await;
        PersonaStore::new(&conn).list().map_err(ApiError::from)
    }

    pub async fn get_persona(&self, id: &PersonaId) -> Result<Persona, ApiError> {
        let conn = self.conn.lock().await;
        PersonaStore::new(&conn).get(id).map_err(ApiError::from)
    }

    pub async fn create_persona(&self, input: PersonaInput) -> Result<Persona, ApiError> {
        let persona = input.to_persona(PersonaId::new())?;
        let conn = self.conn.lock().await;
        PersonaStore::new(&conn)
            .upsert(&persona)
            .map_err(ApiError::from)?;
        Ok(persona)
    }

    pub async fn update_persona(
        &self,
        id: &PersonaId,
        input: PersonaInput,
    ) -> Result<Persona, ApiError> {
        let persona = input.to_persona(*id)?;
        let conn = self.conn.lock().await;
        let store = PersonaStore::new(&conn);
        store.get(id).map_err(ApiError::from)?;
        store.upsert(&persona).map_err(ApiError::from)?;
        Ok(persona)
    }

    pub async fn delete_persona(&self, id: &PersonaId) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        PersonaStore::new(&conn).delete(id).map_err(ApiError::from)
    }

    // ---- profiles ----

    pub async fn list_profiles(&self) -> Result<Vec<Profile>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::list_profiles(&conn).map_err(ApiError::from)
    }

    pub async fn get_profile(&self, id: &ProfileId) -> Result<Profile, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::get_profile(&conn, id).map_err(ApiError::from)
    }

    pub async fn create_profile(&self, name: String) -> Result<Profile, ApiError> {
        self.create_profile_spec(ProfileSpec {
            name,
            ..Default::default()
        })
        .await
    }

    /// Creates a profile from a full specification.
    ///
    /// An omitted field takes its documented default, and the response echoes
    /// the stored profile so the client can see what it actually got rather
    /// than what it asked for.
    pub async fn create_profile_spec(&self, spec: ProfileSpec) -> Result<Profile, ApiError> {
        let mut profile = Profile::new(spec.name.clone())?;
        Self::apply_spec(&mut profile, &spec)?;
        let conn = self.conn.lock().await;
        self.check_proxy_exists(&conn, &spec)?;
        self.check_identity_exists(&conn, &spec)?;
        self.check_persona_exists(&conn, &spec)?;
        self.apply_proxy_geo_defaults(&conn, &mut profile)?;
        hollow_store::upsert_profile(&conn, &profile)?;
        Ok(profile)
    }

    /// Applies a specification to an existing profile.
    ///
    /// Per-field, and the rule is deliberately not uniform:
    ///
    /// - `name` is required, so there is no question of it being absent.
    /// - `settings` is **atomic**: if the key is present the stored settings are
    ///   replaced wholesale, and `{}` means "reset to the defaults". It could
    ///   not work any other way, because [`BrowserSettings`] defaults every one
    ///   of its own fields, so a partial `settings` object is already a
    ///   complete one and there is no way to tell "leave headless alone" from
    ///   "set headless to false".
    /// - `color` and `geometry` are **merge**: absent means leave the current
    ///   value alone.
    /// - `proxy_id`, `identity_id` and `persona_id` are **three-state merge**:
    ///   key absent → leave alone; JSON `null` → clear; id → attach. A plain
    ///   `Option<Id>` cannot express clear, because absent and null both
    ///   deserialize to `None`.
    pub async fn update_profile(
        &self,
        id: &ProfileId,
        spec: ProfileSpec,
    ) -> Result<Profile, ApiError> {
        let conn = self.conn.lock().await;
        self.check_proxy_exists(&conn, &spec)?;
        self.check_identity_exists(&conn, &spec)?;
        self.check_persona_exists(&conn, &spec)?;
        let mut profile = hollow_store::get_profile(&conn, id)?;
        profile.name = spec.name.clone();
        profile.updated_at = hollow_store::now();
        Self::apply_spec(&mut profile, &spec)?;
        self.apply_proxy_geo_defaults(&conn, &mut profile)?;
        hollow_store::upsert_profile(&conn, &profile)?;
        Ok(profile)
    }

    /// Refuses a proxy id that does not exist.
    ///
    /// Worth enforcing here rather than leaving to the launch. `proxy_id` is
    /// not a preference: it decides whether the browser's traffic leaves through
    /// someone else's network. A dangling id would resolve to no local
    /// endpoint, and the result is a launch that browses *directly* - the real
    /// IP, to the real site, believing it is proxied. Failing a form submission
    /// is a much better outcome than a silent leak.
    fn check_proxy_exists(&self, conn: &Connection, spec: &ProfileSpec) -> Result<(), ApiError> {
        let Some(Some(proxy_id)) = spec.proxy_id else {
            return Ok(());
        };
        let store = ProxyStore::new(conn, &self.secrets);
        store.get_summary(&proxy_id).map_err(ApiError::from)?;
        Ok(())
    }

    fn check_identity_exists(&self, conn: &Connection, spec: &ProfileSpec) -> Result<(), ApiError> {
        let Some(Some(identity_id)) = spec.identity_id else {
            return Ok(());
        };
        IdentityStore::new(conn)
            .get(&identity_id)
            .map_err(ApiError::from)?;
        Ok(())
    }

    fn check_persona_exists(&self, conn: &Connection, spec: &ProfileSpec) -> Result<(), ApiError> {
        let Some(Some(persona_id)) = spec.persona_id else {
            return Ok(());
        };
        PersonaStore::new(conn)
            .get(&persona_id)
            .map_err(ApiError::from)?;
        Ok(())
    }

    /// Copies the parts of a specification a caller is allowed to set.
    ///
    /// Deliberately not a method on `Profile`: the id and timestamps are the
    /// store's business, and a method that could set them would be a method
    /// that could rewrite history.
    fn apply_spec(profile: &mut Profile, spec: &ProfileSpec) -> Result<(), ApiError> {
        if let Some(color) = &spec.color {
            profile.color = WindowColor::parse(color.clone());
        }
        if let Some(geometry) = spec.geometry {
            profile.geometry = geometry;
        }
        if let Some(proxy_id) = spec.proxy_id {
            profile.proxy_id = proxy_id;
        }
        if let Some(identity_id) = spec.identity_id {
            profile.identity_id = identity_id;
        }
        if let Some(persona_id) = spec.persona_id {
            profile.persona_id = persona_id;
        }
        if let Some(settings) = &spec.settings {
            // Validated here, not on launch. A browser that refuses to start
            // because of a typo in a field the user filled in two weeks ago is
            // a far worse experience than a form that will not submit.
            settings.validate()?;
            profile.settings = settings.clone();
        }
        Ok(())
    }

    /// Fills timezone / Accept-Language from the attached proxy's expected
    /// country when the profile has opted in.
    ///
    /// No-ops when the toggle is off, no proxy is attached, the proxy has no
    /// `expected_country`, or the country is not in
    /// [`hollow_core::locale_for_country`]. In those "geo unknown" cases the
    /// free-form settings are left untouched — see `hollow_core::geo_locale`.
    ///
    /// An attached identity is not consulted here: save only updates stored
    /// settings for the form; launch still lets identity win over these values.
    fn apply_proxy_geo_defaults(
        &self,
        conn: &Connection,
        profile: &mut Profile,
    ) -> Result<(), ApiError> {
        if !profile.settings.auto_adjust_from_proxy_geo {
            return Ok(());
        }
        let Some(proxy_id) = profile.proxy_id else {
            return Ok(());
        };
        let summary = ProxyStore::new(conn, &self.secrets)
            .get_summary(&proxy_id)
            .map_err(ApiError::from)?;
        hollow_core::apply_proxy_geo_to_settings(
            &mut profile.settings,
            summary.expected_country.as_deref(),
        );
        Ok(())
    }

    pub async fn delete_profile(&self, id: &ProfileId) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::delete_profile(&conn, id).map_err(ApiError::from)
    }

    /// Inserts a profile that was unpacked from an archive.
    ///
    /// Unlike [`Self::create_profile_spec`], the id is taken from the archive
    /// (already reassigned by `hollow_profile::archive::unpack`) rather than
    /// minted here. Attachments must already have been cleared by the caller.
    pub async fn insert_imported_profile(&self, profile: Profile) -> Result<Profile, ApiError> {
        if profile.proxy_id.is_some()
            || profile.identity_id.is_some()
            || profile.persona_id.is_some()
        {
            return Err(ApiError::BadRequest(
                "imported profiles must not carry proxy, identity, or persona attachments".into(),
            ));
        }
        let conn = self.conn.lock().await;
        hollow_store::upsert_profile(&conn, &profile)?;
        Ok(profile)
    }

    // ---- appearance ----

    /// The proxy a profile is configured to use, with credentials resolved.
    ///
    /// `None` when the profile has no proxy, which is a valid configuration that
    /// means "browse directly" rather than an error.
    ///
    /// This is the only way a caller can learn a profile's proxy, and it exists
    /// so a launch cannot be pointed at a different proxy than the profile has.
    /// Credentials are unsealed here and go no further: they reach
    /// `hollow-proxy`, which holds them in memory, and are never returned.
    ///
    /// A profile that names a proxy which is not there is an error rather than
    /// `None`. Falling back to "no proxy" would launch the profile onto a direct
    /// connection, so the DNS and IP leaks the proxy was configured to prevent
    /// would happen silently, and the browser would look like it was working.
    pub async fn profile_proxy(&self, id: &ProfileId) -> Result<Option<ProxyConfig>, ApiError> {
        let Some(proxy_id) = self.get_profile(id).await?.proxy_id else {
            return Ok(None);
        };
        let conn = self.conn.lock().await;
        let stored = ProxyStore::new(&conn, &self.secrets)
            .get_with_credentials(&proxy_id)
            .map_err(ApiError::from)?;
        Ok(Some(stored.config))
    }

    /// The control panel's current skin.
    pub async fn get_skin(&self) -> Skin {
        self.appearance.get().await
    }

    /// Replaces the control panel's skin.
    ///
    /// A replacement, not a merge, for the same reason `update_proxy` is: a
    /// partial update to an appearance is a skin the user did not choose and
    /// cannot reproduce. Fields are optional on the way in, so an omitted field
    /// takes its default rather than its current value - which is why the panel
    /// always sends the whole skin.
    pub async fn set_skin(&self, skin: Skin) -> Result<Skin, ApiError> {
        self.appearance
            .set(skin)
            .await
            .map_err(|e| ApiError::Internal(format!("could not save the skin: {e}")))?;
        Ok(skin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_store::MasterKey;

    fn service() -> Service {
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([5u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        Service::new(conn, secrets, Arc::new(Appearance::transient()))
    }

    fn input(password: Option<&str>) -> ProxyInput {
        ProxyInput {
            name: "residential".into(),
            kind: ProxyKind::Socks5,
            host: "proxy.example".into(),
            port: 1080,
            username: password.map(|_| "alice".to_string()),
            password: password.map(|p| p.to_string()),
            socks_remote_dns: true,
            expected_country: Some("AU".into()),
            expected_ip: None,
        }
    }

    /// The guarantee this module exists for.
    #[tokio::test]
    async fn a_created_proxy_never_echoes_its_password() {
        let s = service();
        let view = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        assert!(view.has_credentials);

        let rendered = serde_json::to_string(&view).unwrap();
        assert!(
            !rendered.contains("hunter2"),
            "password in JSON: {rendered}"
        );
        assert!(!rendered.contains("alice"), "username in JSON: {rendered}");
    }

    #[tokio::test]
    async fn listing_proxies_never_echoes_a_password() {
        let s = service();
        s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let listed = serde_json::to_string(&s.list_proxies().await.unwrap()).unwrap();
        assert!(!listed.contains("hunter2"), "password in list: {listed}");
    }

    #[tokio::test]
    async fn fetching_one_proxy_never_echoes_a_password() {
        let s = service();
        let created = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let got = s.get_proxy(&created.id).await.unwrap();
        assert!(got.has_credentials);
        let rendered = serde_json::to_string(&got).unwrap();
        assert!(!rendered.contains("hunter2"));
    }

    #[tokio::test]
    async fn credentials_are_stored_and_still_work() {
        // Redaction on the way out must not mean the password was thrown away:
        // a proxy the API cannot actually use would be worse than a leak.
        let s = service();
        let created = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let conn = s.conn.lock().await;
        let stored = ProxyStore::new(&conn, &s.secrets)
            .get_with_credentials(&created.id)
            .unwrap();
        assert_eq!(stored.config.credentials.unwrap().password, "hunter2");
    }

    #[tokio::test]
    async fn a_username_without_a_password_is_rejected() {
        let s = service();
        let mut i = input(None);
        i.username = Some("alice".into());
        assert!(matches!(
            s.create_proxy(i).await.unwrap_err(),
            ApiError::BadRequest(_)
        ));
    }

    #[tokio::test]
    async fn an_invalid_proxy_is_a_client_error() {
        let s = service();
        let mut i = input(None);
        i.host = String::new();
        let err = s.create_proxy(i).await.unwrap_err();
        assert_eq!(err.status(), 400);
    }

    #[tokio::test]
    async fn updating_replaces_rather_than_merges() {
        let s = service();
        let created = s.create_proxy(input(Some("hunter2"))).await.unwrap();

        // Same id, different name and no credentials.
        let mut second = input(None);
        second.name = "renamed".into();
        let updated = s.update_proxy(&created.id, second).await.unwrap();

        assert_eq!(updated.name, "renamed");
        assert!(!updated.has_credentials, "the old credential survived");

        let conn = s.conn.lock().await;
        let stored = ProxyStore::new(&conn, &s.secrets)
            .get_with_credentials(&created.id)
            .unwrap();
        assert!(stored.config.credentials.is_none());
    }

    #[tokio::test]
    async fn updating_a_missing_proxy_is_a_404() {
        let s = service();
        let err = s
            .update_proxy(&ProxyId::new(), input(None))
            .await
            .unwrap_err();
        assert_eq!(err.status(), 404);
    }

    #[tokio::test]
    async fn deleting_a_proxy_in_use_is_a_conflict() {
        let s = service();
        let proxy = s.create_proxy(input(None)).await.unwrap();
        let mut profile = s.create_profile("uses it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        let conn = s.conn.lock().await;
        hollow_store::upsert_profile(&conn, &profile).unwrap();
        drop(conn);

        assert_eq!(s.delete_proxy(&proxy.id).await.unwrap_err().status(), 409);
        // And it is still there.
        assert!(s.get_proxy(&proxy.id).await.is_ok());
    }

    #[tokio::test]
    async fn profiles_round_trip() {
        let s = service();
        let p = s.create_profile("alpha".into()).await.unwrap();
        assert_eq!(s.get_profile(&p.id).await.unwrap().name, "alpha");
        assert_eq!(s.list_profiles().await.unwrap().len(), 1);
        s.delete_profile(&p.id).await.unwrap();
        assert_eq!(s.get_profile(&p.id).await.unwrap_err().status(), 404);
    }

    /// The plain create must still work, because the existing panel sends only
    /// a name. This is the regression test for adding a richer body.
    #[tokio::test]
    async fn creating_with_only_a_name_still_works() {
        let s = service();
        let p = s.create_profile("alpha".into()).await.unwrap();
        assert_eq!(p.settings, hollow_core::BrowserSettings::default());
        // The colour is picked from the palette by profile id, so it is not
        // the default entry. Asserting it is a parseable colour rather than
        // pinning one value that is derived, not chosen.
        assert_eq!(WindowColor::parse(p.color.as_str()), p.color);
    }

    #[tokio::test]
    async fn settings_can_be_set_at_creation() {
        let s = service();
        let spec = ProfileSpec {
            name: "quiet".into(),
            settings: Some(hollow_core::BrowserSettings {
                headless: true,
                timezone: Some("Europe/London".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let p = s.create_profile_spec(spec).await.unwrap();
        assert!(p.settings.headless);
        assert_eq!(p.settings.timezone.as_deref(), Some("Europe/London"));
    }

    #[tokio::test]
    async fn homepage_persists_on_create_and_update() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "home".into(),
                settings: Some(hollow_core::BrowserSettings {
                    homepage: Some("https://example.com/start".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            p.settings.homepage.as_deref(),
            Some("https://example.com/start")
        );

        let updated = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(hollow_core::BrowserSettings {
                        homepage: Some("https://hollow.test/".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            updated.settings.homepage.as_deref(),
            Some("https://hollow.test/")
        );

        let reset = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(hollow_core::BrowserSettings::default()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            reset.settings.homepage.as_deref(),
            Some(hollow_core::browser::DEFAULT_HOMEPAGE),
            "resetting settings restores the shipped default homepage"
        );

        let cleared = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(hollow_core::BrowserSettings {
                        homepage: None,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            cleared.settings.homepage.is_none(),
            "explicit null homepage clears the default"
        );
    }

    #[tokio::test]
    async fn an_invalid_homepage_is_refused_at_creation() {
        let s = service();
        let err = s
            .create_profile_spec(ProfileSpec {
                name: "bad home".into(),
                settings: Some(hollow_core::BrowserSettings {
                    homepage: Some("javascript:alert(1)".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(err.status(), 400);
    }

    /// Opting in writes timezone / Accept-Language from the proxy's expected
    /// country on save, so the form shows what launch will apply.
    #[tokio::test]
    async fn auto_adjust_fills_locale_from_proxy_country_on_save() {
        let s = service();
        let proxy = s.create_proxy(input(None)).await.unwrap();
        assert_eq!(proxy.expected_country.as_deref(), Some("AU"));

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "geo sync".into(),
                proxy_id: Some(Some(proxy.id)),
                settings: Some(hollow_core::BrowserSettings {
                    auto_adjust_from_proxy_geo: true,
                    timezone: Some("UTC".into()),
                    accept_languages: Some("en".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(p.settings.timezone.as_deref(), Some("Australia/Sydney"));
        assert!(
            p.settings
                .accept_languages
                .as_deref()
                .unwrap()
                .contains("en-AU"),
            "{:?}",
            p.settings.accept_languages
        );
        assert!(p.settings.auto_adjust_from_proxy_geo);
    }

    /// No expected_country (and unlisted codes) must leave free-form values alone.
    #[tokio::test]
    async fn auto_adjust_leaves_settings_when_proxy_geo_unknown() {
        let s = service();
        let mut bare = input(None);
        bare.expected_country = None;
        let proxy = s.create_proxy(bare).await.unwrap();

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "unknown geo".into(),
                proxy_id: Some(Some(proxy.id)),
                settings: Some(hollow_core::BrowserSettings {
                    auto_adjust_from_proxy_geo: true,
                    timezone: Some("Europe/London".into()),
                    accept_languages: Some("en-GB".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(p.settings.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(p.settings.accept_languages.as_deref(), Some("en-GB"));
    }

    /// Validation belongs at the door. A profile that stores a reserved flag
    /// would fail at launch, minutes later, with a much worse error.
    #[tokio::test]
    async fn a_reserved_argument_is_refused_at_creation() {
        let s = service();
        let spec = ProfileSpec {
            name: "escapee".into(),
            settings: Some(hollow_core::BrowserSettings {
                extra_args: vec!["--user-data-dir=/tmp/shared".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        let err = s.create_profile_spec(spec).await.unwrap_err();
        assert_eq!(err.status(), 400);
        assert!(
            !s.list_profiles()
                .await
                .unwrap()
                .iter()
                .any(|p| p.name == "escapee"),
            "a rejected profile was stored anyway"
        );
    }

    #[tokio::test]
    async fn an_overlong_user_agent_is_refused_at_creation() {
        let s = service();
        let spec = ProfileSpec {
            name: "padded".into(),
            settings: Some(hollow_core::BrowserSettings {
                user_agent: Some("x".repeat(4096)),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 400);
    }

    #[tokio::test]
    async fn updating_changes_what_was_sent() {
        let s = service();
        let p = s.create_profile("before".into()).await.unwrap();
        let spec = ProfileSpec {
            name: "after".into(),
            settings: Some(hollow_core::BrowserSettings {
                headless: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let updated = s.update_profile(&p.id, spec).await.unwrap();
        assert_eq!(updated.name, "after");
        assert!(updated.settings.headless);
        assert_eq!(updated.id, p.id, "an update changed the profile's id");
    }

    /// `settings` is atomic, so an *empty* object is how a client asks for the
    /// defaults back. Omitting the key is how it asks to leave them alone.
    #[tokio::test]
    async fn settings_replace_wholesale_but_omitting_the_key_changes_nothing() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "was headful".into(),
                settings: Some(hollow_core::BrowserSettings {
                    headless: true,
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        let untouched = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            untouched.settings.headless,
            "leaving the key out should not clear a setting"
        );

        let reset = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(Default::default()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            !reset.settings.headless,
            "an empty object should reset settings"
        );
    }

    /// Merge, not replace, for the independently meaningful fields.
    #[tokio::test]
    async fn changing_one_field_leaves_the_others_alone() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "original".into(),
                color: Some("#112233".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let renamed = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: "renamed".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(renamed.name, "renamed");
        assert_eq!(
            renamed.color.as_str(),
            "#112233",
            "a rename cleared the colour"
        );
    }

    #[tokio::test]
    async fn updating_something_that_does_not_exist_is_a_404() {
        let s = service();
        let spec = ProfileSpec {
            name: "ghost".into(),
            ..Default::default()
        };
        assert_eq!(
            s.update_profile(&ProfileId::new(), spec)
                .await
                .unwrap_err()
                .status(),
            404
        );
    }

    /// A proxy id that does not exist would launch the browser with no proxy at
    /// all, thinking it was proxied. That is a silent leak of the real IP, so
    /// it is refused at the door instead.
    #[tokio::test]
    async fn attaching_an_unknown_proxy_is_refused() {
        let s = service();
        let spec = ProfileSpec {
            name: "dangling".into(),
            proxy_id: Some(Some(ProxyId::new())),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 404);
        assert!(s.list_profiles().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn attaching_a_real_proxy_is_accepted() {
        let s = service();
        let proxy = s.create_proxy(input(Some("secret"))).await.unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "proxied".into(),
                proxy_id: Some(Some(proxy.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.proxy_id, Some(proxy.id));
    }
    fn melbourne_identity() -> IdentityInput {
        IdentityInput {
            timezone: "Australia/Melbourne".into(),
            timezone_offset_minutes: 600,
            language: "en-AU".into(),
            languages: vec!["en-AU".into(), "en".into()],
            latitude: -37.8136,
            longitude: 144.9631,
            accuracy_metres: 50,
            claimed_os: ClaimedOs::Macos,
        }
    }

    #[tokio::test]
    async fn create_identity_attach_profile_get_returns_ids() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        let persona = s
            .create_persona(PersonaInput {
                fields: BTreeMap::from([("email".into(), "a@b.co".into())]),
            })
            .await
            .unwrap();

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "attached".into(),
                identity_id: Some(Some(identity.id)),
                persona_id: Some(Some(persona.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.identity_id, Some(identity.id));
        assert_eq!(p.persona_id, Some(persona.id));

        let got = s.get_profile(&p.id).await.unwrap();
        assert_eq!(got.identity_id, Some(identity.id));
        assert_eq!(got.persona_id, Some(persona.id));
    }

    #[tokio::test]
    async fn attaching_an_unknown_identity_is_refused() {
        let s = service();
        let spec = ProfileSpec {
            name: "dangling-identity".into(),
            identity_id: Some(Some(IdentityId::new())),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 404);
        assert!(s.list_profiles().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn attaching_an_unknown_persona_is_refused() {
        let s = service();
        let spec = ProfileSpec {
            name: "dangling-persona".into(),
            persona_id: Some(Some(PersonaId::new())),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 404);
    }

    #[tokio::test]
    async fn deleting_an_identity_in_use_is_a_conflict() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        s.create_profile_spec(ProfileSpec {
            name: "uses-it".into(),
            identity_id: Some(Some(identity.id)),
            ..Default::default()
        })
        .await
        .unwrap();
        assert_eq!(
            s.delete_identity(&identity.id).await.unwrap_err().status(),
            409
        );
        assert!(s.get_identity(&identity.id).await.is_ok());
    }

    #[tokio::test]
    async fn identities_and_personas_round_trip() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        let got = s.get_identity(&identity.id).await.unwrap();
        assert_eq!(got.timezone, "Australia/Melbourne");
        assert_eq!(s.list_identities().await.unwrap().len(), 1);

        let updated = s
            .update_identity(
                &identity.id,
                IdentityInput {
                    timezone: "Europe/Berlin".into(),
                    language: "de-DE".into(),
                    languages: vec!["de-DE".into()],
                    latitude: 52.52,
                    longitude: 13.405,
                    ..melbourne_identity()
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.timezone, "Europe/Berlin");

        let persona = s
            .create_persona(PersonaInput {
                fields: BTreeMap::from([("email".into(), "x@y.z".into())]),
            })
            .await
            .unwrap();
        assert_eq!(s.list_personas().await.unwrap().len(), 1);
        s.delete_persona(&persona.id).await.unwrap();
        assert_eq!(
            s.delete_persona(&persona.id).await.unwrap_err().status(),
            404
        );

        s.delete_identity(&identity.id).await.unwrap();
        assert_eq!(
            s.get_identity(&identity.id).await.unwrap_err().status(),
            404
        );
    }

    #[tokio::test]
    async fn clearing_proxy_id_with_null_detaches() {
        let s = service();
        let proxy = s.create_proxy(input(Some("secret"))).await.unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "proxied".into(),
                proxy_id: Some(Some(proxy.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.proxy_id, Some(proxy.id));

        let cleared = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    proxy_id: Some(None),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(cleared.proxy_id, None, "JSON null must detach the proxy");

        // Re-attach, then omit the key — merge must leave the proxy alone.
        let reattached = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    proxy_id: Some(Some(proxy.id)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(reattached.proxy_id, Some(proxy.id));
        let renamed = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: "still-proxied".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            renamed.proxy_id,
            Some(proxy.id),
            "absent proxy_id must not clear an attached proxy"
        );
    }

    #[tokio::test]
    async fn clearing_identity_and_persona_with_null_detaches() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        let persona = s
            .create_persona(PersonaInput {
                fields: BTreeMap::from([("email".into(), "a@b.co".into())]),
            })
            .await
            .unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "attached".into(),
                identity_id: Some(Some(identity.id)),
                persona_id: Some(Some(persona.id)),
                ..Default::default()
            })
            .await
            .unwrap();

        let cleared = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    identity_id: Some(None),
                    persona_id: Some(None),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(cleared.identity_id, None);
        assert_eq!(cleared.persona_id, None);
    }

    #[tokio::test]
    async fn the_id_survives_a_round_trip_through_the_store() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "kept".into(),
                color: Some("#112233".into()),
                settings: Some(hollow_core::BrowserSettings {
                    extra_args: vec!["--mute-audio".into()],
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(s.get_profile(&p.id).await.unwrap(), p);
    }

    /// A colour that cannot be parsed degrades to the palette default rather
    /// than failing the request, matching how a corrupt stored row is read.
    #[tokio::test]
    async fn a_bad_colour_does_not_fail_the_request() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "odd colour".into(),
                color: Some("chartreuse".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.color, WindowColor::default());
    }
}
