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
use hollow_core::cookie::SkippedCookie;
use hollow_core::{
    BrowserSettings, ClaimedOs, Cookie, GeoIdentity, IdentityId, Profile, ProfileId, ProxyConfig,
    ProxyId, ProxyKind, Skin, WindowColor, WindowGeometry,
};
use hollow_store::{
    CookieStagingStore, CryptoError, IdentityStore, ProxyStore, SecretBox, StagedCookieImport,
    StoreError,
};
use rusqlite::Connection;
use serde_json::json;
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
fn deserialize_explicit_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    Option::<T>::deserialize(deserializer).map(Some)
}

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
    #[serde(
        default,
        deserialize_with = "deserialize_explicit_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub proxy_id: Option<Option<ProxyId>>,
    /// Attached geo identity. Same three-state merge as `proxy_id`.
    #[serde(
        default,
        deserialize_with = "deserialize_explicit_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub identity_id: Option<Option<IdentityId>>,
    /// Whether this profile refuses direct launches when `proxy_id` is `None`.
    /// Omitted leaves the current flag unchanged unless a proxy is attached
    /// (which defaults `proxy_required` to `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_required: Option<bool>,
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
    pub socks_remote_dns: Option<bool>,
    #[serde(default)]
    pub expected_country: Option<String>,
    #[serde(default)]
    pub expected_ip: Option<String>,
    /// When `true` on an update and both `username` and `password` are omitted,
    /// keep the proxy's existing sealed credentials instead of clearing them.
    #[serde(default)]
    pub preserve_credentials: bool,
}

impl ProxyInput {
    fn to_config(&self, id: ProxyId) -> Result<ProxyConfig, ApiError> {
        if self.kind == ProxyKind::WireGuard {
            return Err(ApiError::BadRequest(
                "WireGuard proxies are not yet supported; use HTTP or SOCKS5".into(),
            ));
        }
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
        p.socks_remote_dns = self
            .socks_remote_dns
            .unwrap_or(self.kind == ProxyKind::Socks5);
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
    /// Ignored: the stored offset is always derived from `timezone` (current
    /// UTC offset, daylight saving included), so it can't disagree with the
    /// zone. Still accepted so older clients that send it keep working.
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
        // An unknown zone gets no offset here and is refused by `validate`.
        let timezone_offset_minutes =
            hollow_core::identity::current_utc_offset_minutes(self.timezone.trim())
                .unwrap_or(self.timezone_offset_minutes);
        let identity = GeoIdentity {
            id,
            timezone: self.timezone.clone(),
            timezone_offset_minutes,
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

/// Reason code for a 409 whose remedy is "re-enter that proxy's stored
/// password". On the wire as the body's `code` key; paired with
/// `subject_id`/`subject_name` naming the proxy row.
pub const PROXY_CREDENTIAL_UNLOCK: &str = "proxy_credential_unlock";

/// The error type of the API layer.
///
/// `Display` is kept byte-identical to the previous `thiserror` derive
/// (`"{0}"` / `"{0} not found"` / `"internal error: {0}"`): tests and logs
/// assert on these strings, and nothing about adding structured remediation to
/// one variant should change what they say.
#[derive(Debug, Clone)]
pub enum ApiError {
    BadRequest(String),
    NotFound(String),
    /// A 409 the client may be able to resolve itself. `detail` names what to
    /// fix (e.g. which proxy's stored password no longer opens); the sentence
    /// alone already said it, but in prose a client cannot act on.
    Conflict {
        message: String,
        detail: Option<ActionableDetail>,
    },
    Internal(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::BadRequest(m) => write!(f, "{m}"),
            ApiError::NotFound(m) => write!(f, "{m} not found"),
            ApiError::Conflict { message, .. } => write!(f, "{message}"),
            ApiError::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    pub fn status(&self) -> u16 {
        match self {
            ApiError::BadRequest(_) => 400,
            ApiError::NotFound(_) => 404,
            ApiError::Conflict { .. } => 409,
            ApiError::Internal(_) => 500,
        }
    }

    /// The sentence shown to a user: exactly the wire body's `error` key.
    pub fn sentence(&self) -> String {
        match &self {
            ApiError::BadRequest(m) => m.clone(),
            // "<id> not found", not a bare id: the sentence is shown to people.
            ApiError::NotFound(m) => format!("{m} not found"),
            ApiError::Conflict { message, .. } => message.clone(),
            ApiError::Internal(_) => "internal error".to_string(),
        }
    }

    /// Structured remediation, when this failure is one the client can fix.
    pub fn detail(&self) -> Option<&ActionableDetail> {
        match &self {
            ApiError::Conflict { detail, .. } => detail.as_ref(),
            _ => None,
        }
    }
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
            StoreError::Validation(m) => ApiError::BadRequest(m),
            StoreError::StillReferenced { kind, id, count } => ApiError::Conflict {
                message: format!("{kind} {id} is still referenced by {count} profile(s)"),
                detail: None,
            },
            // A decrypt failure is a real fault - wrong key, damaged data - and
            // is reported as such rather than dressed up as a client error.
            other => ApiError::Internal(other.to_string()),
        }
    }
}

/// Maps a store error raised while reading a proxy's sealed credentials.
///
/// A sealed credential that will not open is not a fault the caller can retry
/// away, and not a bug in the running process either: the row was sealed under
/// a key this installation no longer holds, which is the state left behind when
/// a master key is generated next to an existing database. Re-entering the
/// password is the only recovery there is, so this says which proxy and what to
/// do about it - and it says it with a status the clients treat as actionable.
///
/// The plain [`ApiError::from`] would be true but useless here: `Internal`
/// deliberately reports only "internal error" to the client (see
/// `IntoResponse`), so a launch blocked by an unreadable password looked like a
/// crash with no cause and no remedy.
fn credential_error(id: &ProxyId, name: &str, e: StoreError) -> ApiError {
    match e {
        StoreError::Crypto(CryptoError::Open) => ApiError::conflict_with_detail(
            format!(
                "the stored credentials for proxy '{name}' could not be opened with this \
                 installation's key; re-enter the proxy's password and try again"
            ),
            ActionableDetail {
                code: PROXY_CREDENTIAL_UNLOCK.to_string(),
                subject_id: id.to_string(),
                subject_name: name.to_string(),
            },
        ),
        other => ApiError::from(other),
    }
}

/// The name of a proxy row, read without touching its sealed credentials.
///
/// Only used to name the proxy in an error *about* those credentials, so a
/// failure to read the name falls back to the id rather than replacing the
/// fault with a second one.
fn proxy_label(store: &ProxyStore<'_>, id: &ProxyId) -> String {
    store
        .get_summary(id)
        .map(|summary| summary.name)
        .unwrap_or_else(|_| id.to_string())
}

/// A conflict the client can resolve itself, with fields naming what to fix.
///
/// This exists for exactly one shape of error today: a proxy whose sealed
/// credentials will not open. The flat message already names the proxy and the
/// remedy, but a client cannot act on prose. The structured fields let an app
/// offer "fix this proxy" as a button instead of asking the user to go find the
/// tab, the list, and the row named in the sentence.
///
/// The wire body keeps `error` first-class and unchanged — only additive keys
/// are appended — so a client that decodes nothing but the message sees the
/// same bytes it always did.
#[derive(Debug, Clone)]
pub struct ActionableDetail {
    /// Machine-readable reason code, e.g. `proxy_credential_unlock`.
    pub code: String,
    /// The id of the row the client should open, when known.
    pub subject_id: String,
    /// The human name of that row, for a button label.
    pub subject_name: String,
}

impl ApiError {
    /// A 409 carrying structured remediation alongside the sentence.
    ///
    /// `detail` rides in the body's `code` / `subject_id` / `subject_name`
    /// keys; the sentence stays the thing a human reads.
    pub fn conflict_with_detail(message: String, detail: ActionableDetail) -> Self {
        Self::Conflict {
            message,
            detail: Some(detail),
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
        let code = match &self {
            ApiError::BadRequest(_) => "bad_request",
            ApiError::NotFound(_) => "not_found",
            ApiError::Conflict { .. } => "conflict",
            ApiError::Internal(_) => "internal",
        };
        let mut body = json!({ "error": self.sentence(), "code": code });
        if let Some(detail) = self.detail() {
            // Additive keys only; a client that ignores them still decodes the
            // message exactly as before.
            body["code"] = json!(detail.code);
            body["subject_id"] = json!(detail.subject_id);
            body["subject_name"] = json!(detail.subject_name);
        }
        (status, Json(body)).into_response()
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
        let stored = match store.get_with_credentials(id) {
            Ok(stored) => stored,
            // Naming the proxy is the difference between "something broke" and
            // "that proxy's password needs re-entering".
            Err(e) => return Err(credential_error(id, &proxy_label(&store, id), e)),
        };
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

    /// Replaces a proxy. Credentials are replaced wholesale by default,
    /// including with nothing: sending no password clears it unless
    /// `preserve_credentials` is explicitly set to `true`.
    pub async fn update_proxy(
        &self,
        id: &ProxyId,
        input: ProxyInput,
    ) -> Result<ProxyView, ApiError> {
        let mut config = input.to_config(*id)?;
        let conn = self.conn.lock().await;
        let store = ProxyStore::new(&conn, &self.secrets);
        if input.preserve_credentials && input.username.is_none() && input.password.is_none() {
            let existing = match store.get_with_credentials(id) {
                Ok(stored) => stored,
                Err(e) => return Err(credential_error(id, &proxy_label(&store, id), e)),
            };
            config.credentials = existing.config.credentials;
        } else {
            store.get_summary(id).map_err(ApiError::from)?;
        }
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
            return Err(ApiError::Conflict {
                message: format!("proxy is used by {} profile(s)", refs.len()),
                detail: None,
            });
        }
        store.delete(id).map_err(ApiError::from)?;
        Ok(())
    }

    /// Probes a saved proxy (using its sealed credentials, or an optional
    /// unsaved draft override) through TCP, proxy handshake/auth, tunnel,
    /// live egress IP/geo lookup, and expectation matching.
    pub async fn test_proxy(
        &self,
        id: &ProxyId,
        draft: Option<ProxyInput>,
    ) -> Result<hollow_proxy::ProxyTestReport, ApiError> {
        let config = {
            let conn = self.conn.lock().await;
            let store = ProxyStore::new(&conn, &self.secrets);
            match draft {
                None => {
                    let stored = match store.get_with_credentials(id) {
                        Ok(stored) => stored,
                        Err(e) => return Err(credential_error(id, &proxy_label(&store, id), e)),
                    };
                    stored.config
                }
                Some(input) => {
                    let mut cfg = input.to_config(*id)?;
                    if input.preserve_credentials
                        && input.username.is_none()
                        && input.password.is_none()
                    {
                        let existing = match store.get_with_credentials(id) {
                            Ok(stored) => stored,
                            Err(e) => {
                                return Err(credential_error(id, &proxy_label(&store, id), e))
                            }
                        };
                        cfg.credentials = existing.config.credentials;
                    } else {
                        store.get_summary(id).map_err(ApiError::from)?;
                    }
                    cfg
                }
            }
        };
        Self::run_proxy_probe(config).await
    }

    /// Probes an unsaved proxy draft without persisting it.
    pub async fn test_proxy_input(
        &self,
        input: ProxyInput,
    ) -> Result<hollow_proxy::ProxyTestReport, ApiError> {
        let config = input.to_config(ProxyId::new())?;
        Self::run_proxy_probe(config).await
    }

    async fn run_proxy_probe(
        config: ProxyConfig,
    ) -> Result<hollow_proxy::ProxyTestReport, ApiError> {
        tokio::task::spawn_blocking(move || {
            hollow_proxy::test_proxy(&config, std::time::Duration::from_secs(12))
        })
        .await
        .map_err(|e| ApiError::Internal(format!("proxy probe task failed: {e}")))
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
    /// - `proxy_id` and `identity_id` are **three-state merge**:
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
            if proxy_id.is_some() {
                profile.proxy_required = spec.proxy_required.unwrap_or(true);
            } else if let Some(req) = spec.proxy_required {
                profile.proxy_required = req;
            }
        } else if let Some(req) = spec.proxy_required {
            profile.proxy_required = req;
        }
        if let Some(identity_id) = spec.identity_id {
            profile.identity_id = identity_id;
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
        if profile.proxy_id.is_some() || profile.identity_id.is_some() {
            return Err(ApiError::BadRequest(
                "imported profiles must not carry proxy or identity attachments".into(),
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
    /// Persists the verified egress IP observed when a profile launches.
    pub async fn record_observed_egress_ip(
        &self,
        id: &ProfileId,
        egress_ip: Option<String>,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        let mut profile = hollow_store::get_profile(&conn, id)?;
        if profile.observed_egress_ip != egress_ip {
            profile.observed_egress_ip = egress_ip;
            profile.updated_at = hollow_store::now();
            hollow_store::upsert_profile(&conn, &profile)?;
        }
        Ok(())
    }

    pub async fn profile_proxy(&self, id: &ProfileId) -> Result<Option<ProxyConfig>, ApiError> {
        let Some(proxy_id) = self.get_profile(id).await?.proxy_id else {
            return Ok(None);
        };
        let conn = self.conn.lock().await;
        let store = ProxyStore::new(&conn, &self.secrets);
        let stored = match store.get_with_credentials(&proxy_id) {
            Ok(stored) => stored,
            // This is the launch path, so the message has to survive all the
            // way to a banner: an unopenable password is the one way a launch
            // can fail that the user can fix themselves, and only if told.
            Err(e) => {
                return Err(credential_error(
                    &proxy_id,
                    &proxy_label(&store, &proxy_id),
                    e,
                ))
            }
        };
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

    // ---- cookie staging ----

    /// Parks one parsed cookie import for a profile.
    ///
    /// The import was parsed and validated by the caller, so this is a pure
    /// write: what goes in is what the next launch hands to the browser. An
    /// unknown profile fails here, at POST time, rather than as a confused
    /// read when the profile launches.
    pub async fn stage_cookie_import(
        &self,
        profile_id: &ProfileId,
        cookies: Vec<Cookie>,
        skipped: Vec<SkippedCookie>,
    ) -> Result<(), ApiError> {
        let profile_id = *profile_id;
        let conn = self.conn.lock().await;
        CookieStagingStore::with_secrets(&conn, &self.secrets)
            .stage(&profile_id, cookies, skipped)
            .map_err(ApiError::from)?;
        Ok(())
    }

    /// How many imports are parked for a profile.
    ///
    /// A guard against silently overwriting a staged import: a caller holding
    /// an older one can ask what would be evicted before it stages over it.
    pub async fn staged_cookie_import_count(
        &self,
        profile_id: &ProfileId,
    ) -> Result<u64, ApiError> {
        let profile_id = *profile_id;
        let conn = self.conn.lock().await;
        CookieStagingStore::with_secrets(&conn, &self.secrets)
            .count(&profile_id)
            .map_err(ApiError::from)
    }

    /// Reads staged imports alongside row ids without deleting them, so launch
    /// drains can acknowledge each batch only after CDP injection completes.
    pub async fn peek_staged_cookie_imports(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Vec<(i64, StagedCookieImport)>, ApiError> {
        let profile_id = *profile_id;
        let conn = self.conn.lock().await;
        CookieStagingStore::with_secrets(&conn, &self.secrets)
            .peek_with_ids(&profile_id)
            .map_err(ApiError::from)
    }

    /// Deletes acknowledged staged cookie import row ids for a profile.
    pub async fn ack_staged_cookie_imports(
        &self,
        profile_id: &ProfileId,
        ids: &[i64],
    ) -> Result<(), ApiError> {
        let profile_id = *profile_id;
        let conn = self.conn.lock().await;
        CookieStagingStore::with_secrets(&conn, &self.secrets)
            .delete_ids(&profile_id, ids)
            .map_err(ApiError::from)
    }

    /// Removes and returns every staged import for a profile, oldest first.
    ///
    /// Shared by every launch caller — the HTTP route, the MCP tool, and the
    /// agent runner — so there is one drain contract rather than three.
    pub async fn take_staged_cookie_imports(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Vec<StagedCookieImport>, ApiError> {
        let profile_id = *profile_id;
        let conn = self.conn.lock().await;
        CookieStagingStore::with_secrets(&conn, &self.secrets)
            .take(&profile_id)
            .map_err(ApiError::from)
    }

    // ---- secret vault (Pillar 4 / Decision A2) ----

    pub async fn list_vault_secrets(&self) -> Result<Vec<crate::vault::VaultSecretView>, ApiError> {
        let conn = self.conn.lock().await;
        let list = hollow_store::VaultStore::new(&conn, &self.secrets)
            .list()
            .map_err(ApiError::from)?;
        Ok(list
            .into_iter()
            .map(crate::vault::VaultSecretView::from)
            .collect())
    }

    pub async fn get_vault_secret(
        &self,
        id: &str,
    ) -> Result<crate::vault::VaultSecretView, ApiError> {
        let conn = self.conn.lock().await;
        let (rec, _) = hollow_store::VaultStore::new(&conn, &self.secrets)
            .get_by_id(id)
            .map_err(ApiError::from)?;
        Ok(crate::vault::VaultSecretView::from(rec))
    }

    pub(crate) async fn open_vault_secret_by_alias(
        &self,
        alias: &str,
    ) -> Result<
        (
            hollow_store::VaultSecretRecord,
            hollow_store::SealedVaultMaterial,
        ),
        ApiError,
    > {
        let conn = self.conn.lock().await;
        hollow_store::VaultStore::new(&conn, &self.secrets)
            .get_by_alias(alias)
            .map_err(ApiError::from)
    }

    pub async fn create_vault_secret(
        &self,
        input: crate::vault::VaultSecretInput,
    ) -> Result<crate::vault::VaultSecretView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let mat = hollow_store::SealedVaultMaterial {
            username: input.username.filter(|s| !s.is_empty()),
            password: input.password.filter(|s| !s.is_empty()),
            totp_secret: input.totp_secret.filter(|s| !s.is_empty()),
            api_token: input.api_token.filter(|s| !s.is_empty()),
        };
        let conn = self.conn.lock().await;
        let store = hollow_store::VaultStore::new(&conn, &self.secrets);
        if store.get_by_alias(&input.alias).is_ok() {
            return Err(ApiError::Conflict {
                message: format!("vault secret with alias {:?} already exists", input.alias),
                detail: None,
            });
        }
        let rec = store
            .upsert(
                &id,
                &input.alias,
                &input.primary_origin,
                &input.allowed_origins,
                input.profile_id,
                input.allow_non_password_input,
                &mat,
            )
            .map_err(ApiError::from)?;
        Ok(crate::vault::VaultSecretView::from(rec))
    }

    pub async fn update_vault_secret(
        &self,
        id: &str,
        input: crate::vault::VaultSecretInput,
    ) -> Result<crate::vault::VaultSecretView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let conn = self.conn.lock().await;
        let store = hollow_store::VaultStore::new(&conn, &self.secrets);
        let (_, prev_mat) = store.get_by_id(id).map_err(ApiError::from)?;
        let mat = hollow_store::SealedVaultMaterial {
            username: match input.username {
                Some(s) if s.is_empty() => None,
                Some(s) => Some(s),
                None => prev_mat.username.clone(),
            },
            password: match input.password {
                Some(s) if s.is_empty() => None,
                Some(s) => Some(s),
                None => prev_mat.password.clone(),
            },
            totp_secret: match input.totp_secret {
                Some(s) if s.is_empty() => None,
                Some(s) => Some(s),
                None => prev_mat.totp_secret.clone(),
            },
            api_token: match input.api_token {
                Some(s) if s.is_empty() => None,
                Some(s) => Some(s),
                None => prev_mat.api_token.clone(),
            },
        };
        let rec = store
            .upsert(
                id,
                &input.alias,
                &input.primary_origin,
                &input.allowed_origins,
                input.profile_id,
                input.allow_non_password_input,
                &mat,
            )
            .map_err(ApiError::from)?;
        Ok(crate::vault::VaultSecretView::from(rec))
    }

    pub async fn delete_vault_secret(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::VaultStore::new(&conn, &self.secrets)
            .delete(id)
            .map_err(ApiError::from)
    }

    // ---- wallet: cards and personal-detail presets ----

    pub async fn list_wallet(&self) -> Result<crate::wallet::WalletListing, ApiError> {
        let conn = self.conn.lock().await;
        let store = hollow_store::WalletStore::new(&conn, &self.secrets);
        Ok(crate::wallet::WalletListing {
            cards: store.list_cards()?,
            presets: store.list_details()?,
        })
    }

    /// The masked listing a given profile may use.
    pub async fn list_wallet_for_profile(
        &self,
        profile_id: Option<ProfileId>,
    ) -> Result<crate::wallet::WalletListing, ApiError> {
        let mut l = self.list_wallet().await?;
        l.cards.retain(|c| c.meta.permits_profile(profile_id));
        l.presets.retain(|p| p.meta.permits_profile(profile_id));
        Ok(l)
    }

    pub async fn create_wallet_card(
        &self,
        input: crate::wallet::CardInput,
    ) -> Result<hollow_store::CardView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let Some(number) = input.number.clone().filter(|n| !n.trim().is_empty()) else {
            return Err(ApiError::BadRequest("a card number is required".into()));
        };
        let mut card = hollow_store::CardSecret::default();
        card.number = number;
        card.exp_month = input.exp_month;
        card.exp_year = input.exp_year;
        card.cvc = if input.clear_cvc {
            None
        } else {
            input.cvc.clone()
        };
        card.holder_name = input.holder_name.clone();
        card.billing = input.billing.clone().map(Into::into);
        let id = uuid::Uuid::new_v4().to_string();
        let conn = self.conn.lock().await;
        Ok(
            hollow_store::WalletStore::new(&conn, &self.secrets).upsert_card(
                &id,
                &input.label,
                input.profile_id,
                &input.allowed_domains,
                input.billing_details_id.as_deref(),
                card,
            )?,
        )
    }

    pub async fn update_wallet_card(
        &self,
        id: &str,
        input: crate::wallet::CardInput,
    ) -> Result<hollow_store::CardView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let conn = self.conn.lock().await;
        let store = hollow_store::WalletStore::new(&conn, &self.secrets);
        let (_, prev) = store.open_card(id)?;
        let mut card = hollow_store::CardSecret::default();
        card.number = match input.number.as_deref().map(str::trim) {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => prev.number.clone(),
        };
        card.exp_month = input.exp_month;
        card.exp_year = input.exp_year;
        card.cvc = if input.clear_cvc {
            None
        } else {
            match input.cvc.as_deref().map(str::trim) {
                Some(c) if !c.is_empty() => Some(c.to_string()),
                _ => prev.cvc.clone(),
            }
        };
        card.holder_name = input.holder_name.clone();
        card.billing = input.billing.clone().map(Into::into);
        Ok(store.upsert_card(
            id,
            &input.label,
            input.profile_id,
            &input.allowed_domains,
            input.billing_details_id.as_deref(),
            card,
        )?)
    }

    pub async fn create_wallet_details(
        &self,
        input: crate::wallet::DetailsInput,
    ) -> Result<hollow_store::DetailsView, ApiError> {
        let id = uuid::Uuid::new_v4().to_string();
        self.write_wallet_details(&id, input, false).await
    }

    pub async fn update_wallet_details(
        &self,
        id: &str,
        input: crate::wallet::DetailsInput,
    ) -> Result<hollow_store::DetailsView, ApiError> {
        self.write_wallet_details(id, input, true).await
    }

    async fn write_wallet_details(
        &self,
        id: &str,
        input: crate::wallet::DetailsInput,
        must_exist: bool,
    ) -> Result<hollow_store::DetailsView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let conn = self.conn.lock().await;
        let store = hollow_store::WalletStore::new(&conn, &self.secrets);
        if must_exist {
            store.open_details(id)?;
        }
        Ok(store.upsert_details(
            id,
            &input.label,
            input.profile_id,
            &input.allowed_domains,
            input.require_approval,
            input.values.into(),
        )?)
    }

    pub async fn delete_wallet_item(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).delete(id)?)
    }

    /// Owner-only: the card's non-PAN fields for the edit form.
    pub async fn wallet_card_editable(
        &self,
        id: &str,
    ) -> Result<crate::wallet::CardEditable, ApiError> {
        let (card, secret) = self.open_wallet_card(id).await?;
        Ok(crate::wallet::CardEditable {
            card,
            holder_name: secret.holder_name.clone(),
            billing: secret.billing.as_ref().map(Into::into),
        })
    }

    /// Owner-only: a preset's values for the edit form.
    pub async fn wallet_details_editable(
        &self,
        id: &str,
    ) -> Result<crate::wallet::DetailsEditable, ApiError> {
        let (preset, secret) = self.open_wallet_details(id).await?;
        Ok(crate::wallet::DetailsEditable {
            preset,
            values: (&secret).into(),
        })
    }

    pub(crate) async fn open_wallet_card(
        &self,
        id: &str,
    ) -> Result<(hollow_store::CardView, hollow_store::CardSecret), ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).open_card(id)?)
    }

    pub(crate) async fn open_wallet_details(
        &self,
        id: &str,
    ) -> Result<(hollow_store::DetailsView, hollow_store::DetailsSecret), ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).open_details(id)?)
    }

    /// A redactor loaded with every stored card number.
    pub async fn wallet_redactor(&self) -> crate::wallet::Redactor {
        let conn = self.conn.lock().await;
        let pans = hollow_store::WalletStore::new(&conn, &self.secrets)
            .card_numbers()
            .unwrap_or_default();
        crate::wallet::Redactor::new(pans)
    }

    #[allow(clippy::too_many_arguments)]
    /// Records a pending fill approval. Only the owner can answer it.
    pub async fn request_fill_approval(
        &self,
        prepared: &crate::wallet::PreparedFill,
        profile_id: Option<ProfileId>,
        requested_by: &str,
        task_id: Option<&str>,
        ttl_secs: u64,
    ) -> Result<hollow_store::FillApproval, ApiError> {
        let conn = self.conn.lock().await;
        Ok(
            hollow_store::WalletStore::new(&conn, &self.secrets).request_approval(
                prepared.kind.as_str(),
                &prepared.item_id,
                &prepared.approval_summary(),
                &prepared.domain,
                profile_id,
                requested_by,
                task_id,
                ttl_secs,
            )?,
        )
    }

    pub async fn get_fill_approval(
        &self,
        id: &str,
    ) -> Result<hollow_store::FillApproval, ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).get_approval(id)?)
    }

    pub async fn pending_fill_approvals(
        &self,
    ) -> Result<Vec<hollow_store::FillApproval>, ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).pending_approvals()?)
    }

    /// A person's answer. Reachable only from the owner's API token (the
    /// HTTP layer refuses scoped tokens) and never from MCP.
    pub async fn resolve_fill_approval(
        &self,
        id: &str,
        approve: bool,
    ) -> Result<hollow_store::FillApproval, ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).resolve_approval(id, approve)?)
    }

    pub(crate) async fn consume_fill_approval(&self, id: &str) -> Result<bool, ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).consume_approval(id)?)
    }

    pub(crate) async fn withdraw_fill_approval(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        Ok(hollow_store::WalletStore::new(&conn, &self.secrets).withdraw_approval(id)?)
    }

    // ---- scoped automation tokens (Pillar 7) ----

    pub async fn mint_scoped_token(
        &self,
        input: crate::vault::ScopedTokenInput,
    ) -> Result<crate::vault::MintedScopedToken, ApiError> {
        for pid in &input.allowed_profiles {
            let _ = self.get_profile(pid).await?;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let raw_token = crate::vault::generate_scoped_token_string();
        let caps: hollow_store::TokenCapabilities = input.capabilities.into();
        let rate = input.rate_limit_per_min.unwrap_or(120);
        let expires_at = crate::vault::compute_expiry_rfc3339(input.ttl_seconds);

        let conn = self.conn.lock().await;
        let rec = hollow_store::ScopedTokenStore::new(&conn)
            .insert(
                &id,
                &input.name,
                &raw_token,
                &input.allowed_profiles,
                &caps,
                rate,
                expires_at.as_deref(),
            )
            .map_err(ApiError::from)?;
        Ok(crate::vault::MintedScopedToken {
            token: raw_token,
            record: crate::vault::ScopedTokenView::from(rec),
        })
    }

    pub async fn list_scoped_tokens(&self) -> Result<Vec<crate::vault::ScopedTokenView>, ApiError> {
        let conn = self.conn.lock().await;
        let rows = hollow_store::ScopedTokenStore::new(&conn)
            .list()
            .map_err(ApiError::from)?;
        Ok(rows
            .into_iter()
            .map(crate::vault::ScopedTokenView::from)
            .collect())
    }

    pub async fn verify_scoped_token(
        &self,
        raw_token: &str,
    ) -> Result<Option<hollow_store::ScopedTokenRecord>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScopedTokenStore::new(&conn)
            .verify_and_touch(raw_token)
            .map_err(ApiError::from)
    }

    pub async fn revoke_scoped_token(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScopedTokenStore::new(&conn)
            .revoke(id)
            .map_err(ApiError::from)
    }

    // ---- durable task journal (Pillar 3) ----

    pub async fn get_task_by_idempotency(
        &self,
        key: &str,
    ) -> Result<Option<hollow_store::StoredTaskRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .get_by_idempotency_key(key)
            .map_err(ApiError::from)
    }

    pub async fn upsert_task_journal(
        &self,
        row: &hollow_store::StoredTaskRow,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .upsert_task(row)
            .map_err(ApiError::from)
    }

    pub async fn get_task_journal(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredTaskRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .get_task(id)
            .map_err(ApiError::from)
    }

    pub async fn list_task_journals(
        &self,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredTaskRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .list_tasks(limit)
            .map_err(ApiError::from)
    }

    pub async fn log_task_step_intent(
        &self,
        task_id: &str,
        step_index: u32,
        action_json: &str,
        url_before: Option<&str>,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .log_step_intent(task_id, step_index, action_json, url_before)
            .map_err(ApiError::from)
    }

    pub async fn complete_task_step(
        &self,
        task_id: &str,
        step_index: u32,
        phase: &str,
        outcome: &str,
        url_after: Option<&str>,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .complete_step(task_id, step_index, phase, outcome, url_after)
            .map_err(ApiError::from)
    }

    pub async fn list_task_steps(
        &self,
        task_id: &str,
    ) -> Result<Vec<hollow_store::StoredStepRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .list_steps(task_id)
            .map_err(ApiError::from)
    }

    pub async fn reconcile_tasks_cold_wake(&self) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .reconcile_cold_wake()
            .map_err(ApiError::from)
    }

    // ---- hybrid playbooks & quarantined heals (Pillar 6 / Decision A4) ----

    pub async fn create_playbook(
        &self,
        input: crate::playbooks::PlaybookInput,
    ) -> Result<crate::playbooks::PlaybookView, ApiError> {
        let id = format!("pbk_{}", uuid::Uuid::new_v4().simple());
        self.save_playbook_row(&id, input).await
    }

    pub async fn update_playbook(
        &self,
        id: &str,
        input: crate::playbooks::PlaybookInput,
    ) -> Result<crate::playbooks::PlaybookView, ApiError> {
        let _ = self.get_playbook(id).await?;
        self.save_playbook_row(id, input).await
    }

    async fn save_playbook_row(
        &self,
        id: &str,
        input: crate::playbooks::PlaybookInput,
    ) -> Result<crate::playbooks::PlaybookView, ApiError> {
        let name = input.name.trim().to_string();
        if name.is_empty() || name.len() > 128 {
            return Err(ApiError::BadRequest(
                "playbook name must be 1..=128 characters".into(),
            ));
        }
        if input.steps.is_empty() || input.steps.len() > 200 {
            return Err(ApiError::BadRequest(
                "playbook must contain 1..=200 steps".into(),
            ));
        }
        let now = hollow_store::now_rfc3339();
        let row = hollow_store::StoredPlaybookRow {
            id: id.to_string(),
            name,
            description: input.description.trim().to_string(),
            version: 1,
            parameters_json: serde_json::to_string(&input.parameters)
                .map_err(|e| ApiError::BadRequest(e.to_string()))?,
            steps_json: serde_json::to_string(&input.steps)
                .map_err(|e| ApiError::BadRequest(e.to_string()))?,
            proofs_json: serde_json::to_string(&input.proofs)
                .map_err(|e| ApiError::BadRequest(e.to_string()))?,
            on_locator_miss: input.on_locator_miss.as_str().to_string(),
            pending_heals_json: "[]".into(),
            created_at: now.clone(),
            updated_at: now,
        };
        let conn = self.conn.lock().await;
        let saved = hollow_store::PlaybookStore::new(&conn)
            .upsert(&row)
            .map_err(ApiError::from)?;
        Ok(crate::playbooks::PlaybookView::from_row(saved))
    }

    pub async fn get_playbook(&self, id: &str) -> Result<crate::playbooks::PlaybookView, ApiError> {
        let conn = self.conn.lock().await;
        let row = hollow_store::PlaybookStore::new(&conn)
            .get(id)
            .map_err(ApiError::from)?
            .ok_or_else(|| ApiError::NotFound(format!("playbook {id}")))?;
        Ok(crate::playbooks::PlaybookView::from_row(row))
    }

    pub async fn list_playbooks(&self) -> Result<Vec<crate::playbooks::PlaybookView>, ApiError> {
        let conn = self.conn.lock().await;
        let rows = hollow_store::PlaybookStore::new(&conn)
            .list()
            .map_err(ApiError::from)?;
        Ok(rows
            .into_iter()
            .map(crate::playbooks::PlaybookView::from_row)
            .collect())
    }

    pub async fn delete_playbook(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::PlaybookStore::new(&conn)
            .delete(id)
            .map_err(ApiError::from)
    }

    pub async fn record_playbook_heal(
        &self,
        id: &str,
        heal: hollow_store::PendingSelectorHeal,
    ) -> Result<Vec<crate::playbooks::PendingHealView>, ApiError> {
        let conn = self.conn.lock().await;
        let heals = hollow_store::PlaybookStore::new(&conn)
            .record_pending_heal(id, heal)
            .map_err(ApiError::from)?;
        Ok(heals
            .into_iter()
            .map(crate::playbooks::PendingHealView::from)
            .collect())
    }

    pub async fn promote_playbook_heals(
        &self,
        id: &str,
        heal_ids: &[String],
    ) -> Result<crate::playbooks::PlaybookView, ApiError> {
        let conn = self.conn.lock().await;
        let store = hollow_store::PlaybookStore::new(&conn);
        let row = store
            .get(id)
            .map_err(ApiError::from)?
            .ok_or_else(|| ApiError::NotFound(format!("playbook {id}")))?;
        let steps: Vec<crate::playbooks::PlaybookStep> =
            serde_json::from_str(&row.steps_json).unwrap_or_default();
        let heals: Vec<hollow_store::PendingSelectorHeal> =
            serde_json::from_str(&row.pending_heals_json).unwrap_or_default();
        let (next_steps, remaining_heals) =
            crate::playbooks::apply_promoted_heals(steps, heals, heal_ids);
        let next_steps_json =
            serde_json::to_string(&next_steps).map_err(|e| ApiError::Internal(e.to_string()))?;
        let updated = store
            .update_steps_and_heals(id, &next_steps_json, &remaining_heals)
            .map_err(ApiError::from)?;
        Ok(crate::playbooks::PlaybookView::from_row(updated))
    }

    pub async fn discard_playbook_heals(
        &self,
        id: &str,
    ) -> Result<crate::playbooks::PlaybookView, ApiError> {
        let conn = self.conn.lock().await;
        let store = hollow_store::PlaybookStore::new(&conn);
        let row = store
            .get(id)
            .map_err(ApiError::from)?
            .ok_or_else(|| ApiError::NotFound(format!("playbook {id}")))?;
        let updated = store
            .update_steps_and_heals(id, &row.steps_json, &[])
            .map_err(ApiError::from)?;
        Ok(crate::playbooks::PlaybookView::from_row(updated))
    }

    // ---- fleet batches (Pillar 7) ----

    pub async fn get_batch_by_idempotency(
        &self,
        key: &str,
    ) -> Result<Option<hollow_store::StoredBatchRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::BatchStore::new(&conn)
            .get_by_idempotency_key(key)
            .map_err(ApiError::from)
    }

    pub async fn upsert_batch(&self, row: &hollow_store::StoredBatchRow) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::BatchStore::new(&conn)
            .upsert(row)
            .map_err(ApiError::from)
    }

    pub async fn get_batch(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredBatchRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::BatchStore::new(&conn)
            .get(id)
            .map_err(ApiError::from)
    }

    pub async fn list_batches(
        &self,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredBatchRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::BatchStore::new(&conn)
            .list(limit)
            .map_err(ApiError::from)
    }

    // ---- recurring schedules (Schema v9) ----

    /// Verifies a profile exists before a schedule is written against it.
    pub async fn assert_profile_exists(&self, id: &ProfileId) -> Result<(), ApiError> {
        self.get_profile(id).await.map(|_| ())
    }

    pub async fn upsert_schedule(
        &self,
        row: &hollow_store::StoredScheduleRow,
    ) -> Result<hollow_store::StoredScheduleRow, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScheduleStore::new(&conn)
            .upsert(row)
            .map_err(ApiError::from)
    }

    pub async fn get_schedule(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredScheduleRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScheduleStore::new(&conn)
            .get(id)
            .map_err(ApiError::from)
    }

    pub async fn get_schedule_by_idempotency(
        &self,
        key: &str,
    ) -> Result<Option<hollow_store::StoredScheduleRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScheduleStore::new(&conn)
            .get_by_idempotency_key(key)
            .map_err(ApiError::from)
    }

    pub async fn list_schedules(
        &self,
        limit: usize,
        active_only: bool,
    ) -> Result<Vec<hollow_store::StoredScheduleRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScheduleStore::new(&conn)
            .list(limit, active_only)
            .map_err(ApiError::from)
    }

    pub async fn set_schedule_active(&self, id: &str, active: bool) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScheduleStore::new(&conn)
            .set_active(id, active)
            .map_err(ApiError::from)
    }

    pub async fn delete_schedule(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScheduleStore::new(&conn)
            .delete(id)
            .map_err(ApiError::from)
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
            socks_remote_dns: Some(true),
            expected_country: Some("AU".into()),
            expected_ip: None,
            preserve_credentials: false,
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

    /// Reseals one row's credentials under a key this service does not hold.
    ///
    /// That is the state a real install is left in when the master key is
    /// generated again beside an existing database: every sealed row stays
    /// exactly as it was and no longer opens. Reproduced at the row on purpose,
    /// rather than by building a second `Service` around another key: that would
    /// test a different thing (one store reading another store's file) and not
    /// the behaviour a caller sees.
    async fn reseal_under_another_key(s: &Service, id: &ProxyId) {
        let other = SecretBox::new(&MasterKey::from_bytes([9u8; 32]));
        let body = r#"{"username":"alice","password":"hunter2"}"#;
        let resealed = other.seal(&id.to_string(), body).unwrap();
        let conn = s.conn.lock().await;
        conn.execute(
            "UPDATE proxies SET credentials = ?1 WHERE id = ?2",
            rusqlite::params![resealed, id.to_string()],
        )
        .unwrap();
    }

    /// The fault the user actually hit: a launch stopped by a password that
    /// cannot be unsealed. It has to name the proxy and the remedy, because
    /// nothing about "internal error" suggests either.
    #[tokio::test]
    async fn a_launch_through_an_unopenable_password_names_the_proxy_and_the_remedy() {
        let s = service();
        let proxy = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let mut profile = s.create_profile("behind it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        {
            let conn = s.conn.lock().await;
            hollow_store::upsert_profile(&conn, &profile).unwrap();
        }
        reseal_under_another_key(&s, &proxy.id).await;

        let err = s.profile_proxy(&profile.id).await.unwrap_err();
        assert_eq!(
            err.status(),
            409,
            "a password the user can re-enter is a conflict, not a server fault: {err:?}"
        );
        let message = err.to_string();
        assert!(
            message.contains("residential"),
            "proxy not named: {message}"
        );
        assert!(message.contains("re-enter"), "no remedy offered: {message}");
        assert!(
            !message.contains("hunter2"),
            "the withheld secret must not be echoed back: {message}"
        );
    }

    /// The wire body for the same fault: additive `code`/`subject_id`/
    /// `subject_name` keys so a client can offer "Fix <proxy>" as a button,
    /// with the `error` sentence and its own message byte-identical to before.
    #[tokio::test]
    async fn an_unopenable_password_409_carries_structured_remediation() {
        let s = service();
        let proxy = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let mut profile = s.create_profile("behind it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        {
            let conn = s.conn.lock().await;
            hollow_store::upsert_profile(&conn, &profile).unwrap();
        }
        reseal_under_another_key(&s, &proxy.id).await;

        let err = s.profile_proxy(&profile.id).await.unwrap_err();
        let detail = err
            .detail()
            .expect("409 with a re-enterable password must carry detail");
        assert_eq!(detail.code, PROXY_CREDENTIAL_UNLOCK);
        assert_eq!(detail.subject_id, proxy.id.to_string());
        assert_eq!(detail.subject_name, "residential");
        // The sentence the body's `error` key carries must not grow a prefix or
        // a code: a human reads exactly what they read before this existed.
        assert_eq!(err.sentence(), err.to_string());

        // Sentence captured before `into_response` consumes the error.
        let sentence = err.sentence();
        let response = axum::response::IntoResponse::into_response(err);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], json!(sentence));
        assert_eq!(json["code"], json!(PROXY_CREDENTIAL_UNLOCK));
        assert_eq!(json["subject_id"], json!(proxy.id.to_string()));
        assert_eq!(json["subject_name"], json!("residential"));
    }

    /// The same fault seen through the proxy editor rather than a launch, which
    /// is where the user goes to fix it.
    #[tokio::test]
    async fn reading_an_unopenable_proxy_names_the_proxy_and_the_remedy() {
        let s = service();
        let proxy = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        reseal_under_another_key(&s, &proxy.id).await;

        let err = s.get_proxy(&proxy.id).await.unwrap_err();
        assert_eq!(err.status(), 409);
        let message = err.to_string();
        assert!(
            message.contains("residential"),
            "proxy not named: {message}"
        );
        assert!(message.contains("re-enter"), "no remedy: {message}");
        // The editor path carries the same structured remediation, so a client
        // fixing the proxy where the error surfaced is not a worse experience
        // than fixing it from a launch banner.
        let detail = err.detail().expect("editor path must carry detail too");
        assert_eq!(detail.code, PROXY_CREDENTIAL_UNLOCK);
        assert_eq!(detail.subject_id, proxy.id.to_string());
    }

    /// A conflict with no client-side fix (delete-in-use) must not grow the
    /// additive keys: only the one failure a user can clear themselves does.
    #[tokio::test]
    async fn a_plain_conflict_carries_no_detail() {
        let s = service();
        let proxy = s.create_proxy(input(None)).await.unwrap();
        let mut profile = s.create_profile("uses it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        {
            let conn = s.conn.lock().await;
            hollow_store::upsert_profile(&conn, &profile).unwrap();
        }
        let err = s.delete_proxy(&proxy.id).await.unwrap_err();
        assert_eq!(err.status(), 409);
        assert!(err.detail().is_none(), "no user-clearable remedy here");
    }

    /// A profile with no proxy has no credential to unseal, so nothing about
    /// this may reach an unproxied launch.
    #[tokio::test]
    async fn a_profile_without_a_proxy_needs_no_credentials() {
        let s = service();
        let profile = s.create_profile("direct".into()).await.unwrap();
        assert!(s.profile_proxy(&profile.id).await.unwrap().is_none());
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

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "attached".into(),
                identity_id: Some(Some(identity.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.identity_id, Some(identity.id));

        let got = s.get_profile(&p.id).await.unwrap();
        assert_eq!(got.identity_id, Some(identity.id));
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
    async fn identities_round_trip() {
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
    async fn clearing_identity_with_null_detaches() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "attached".into(),
                identity_id: Some(Some(identity.id)),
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
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(cleared.identity_id, None);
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
