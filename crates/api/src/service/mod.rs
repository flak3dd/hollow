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
    /// Per-profile browser engine preference (`vendored` default, `hollow` opt-in).
    /// Omitted leaves the current choice unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<hollow_core::ProfileEngine>,
    /// Labels for finding and filtering profiles. Atomic: present replaces
    /// the whole list (`[]` clears it); omitted leaves it alone. Trimmed and
    /// de-duplicated; at most 20 tags of 32 characters, no commas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// One-level folder. Three-state like `proxy_id`: omitted → leave alone;
    /// `null` or blank → no folder; a name → move into that folder.
    #[serde(
        default,
        deserialize_with = "deserialize_explicit_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub folder: Option<Option<String>>,
}

/// A proxy as the outside world is allowed to see it.
///
/// Note what is absent: no password, and no generic "extra fields" escape hatch
/// through which one could arrive later.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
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

fn same_proxy_endpoint(a: &ProxyConfig, b: &ProxyConfig) -> bool {
    a.host.trim().eq_ignore_ascii_case(b.host.trim()) && a.port == b.port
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
        p.socks_remote_dns = if self.kind == ProxyKind::Socks5 {
            self.socks_remote_dns.unwrap_or(true)
        } else {
            false
        };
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
            ApiError::BadRequest(m) | ApiError::NotFound(m) => m.clone(),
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
    secrets: Arc<SecretBox>,
    /// The control panel's skin. Owned here so the HTTP route and the MCP tool
    /// are one operation on one value rather than two that can disagree.
    appearance: Arc<Appearance>,
}

impl Service {
    /// The master-key box, for crate code that seals its own files
    /// (`agent.json` model keys).
    pub(crate) fn secret_box(&self) -> &SecretBox {
        &self.secrets
    }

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
    /// `preserve_credentials` is explicitly set to `true` for the same host
    /// and port.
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
            if !same_proxy_endpoint(&config, &existing.config) {
                return Err(ApiError::BadRequest(
                    "stored credentials cannot be reused for a different host or port; re-enter username and password or disable preserve_credentials"
                        .into(),
                ));
            }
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
        let is_saved_only = draft.is_none();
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
                        if !same_proxy_endpoint(&cfg, &existing.config) {
                            return Err(ApiError::BadRequest(
                                "stored credentials cannot be reused for a different host or port; re-enter username and password or disable preserve_credentials"
                                    .into(),
                            ));
                        }
                        cfg.credentials = existing.config.credentials;
                    } else {
                        store.get_summary(id).map_err(ApiError::from)?;
                    }
                    cfg
                }
            }
        };
        let report = Self::run_proxy_probe(config).await?;
        if is_saved_only {
            let _ = self.persist_proxy_probe(id, &report).await;
        }
        Ok(report)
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

    pub async fn persist_proxy_probe(
        &self,
        id: &ProxyId,
        report: &hollow_proxy::ProxyTestReport,
    ) -> Result<(), ApiError> {
        let report_json = serde_json::to_string(report)
            .map_err(|e| ApiError::Internal(format!("serialize proxy probe: {e}")))?;
        let ip_class = report
            .ip_class
            .or_else(|| report.egress.as_ref().map(|e| e.ip_class))
            .and_then(|c| serde_json::to_value(c).ok())
            .and_then(|v| v.as_str().map(str::to_string));
        let row = hollow_store::StoredProxyProbeRow {
            proxy_id: *id,
            tested_at: hollow_store::now_rfc3339(),
            ok: report.ok,
            stage: report.stage.clone(),
            tcp_ms: report.tcp_ms,
            total_ms: report.total_ms,
            egress_ip: report.egress.as_ref().map(|e| e.ip.clone()),
            egress_country: report.egress.as_ref().and_then(|e| e.country.clone()),
            egress_city: report.egress.as_ref().and_then(|e| e.city.clone()),
            egress_asn: report.egress.as_ref().and_then(|e| e.asn.clone()),
            ip_class,
            message: report.message.clone(),
            report_json,
        };
        let conn = self.conn.lock().await;
        hollow_store::upsert_proxy_probe(&conn, &row).map_err(ApiError::from)
    }

    pub async fn get_proxy_probe(
        &self,
        id: &ProxyId,
    ) -> Result<Option<hollow_proxy::ProxyTestReport>, ApiError> {
        let conn = self.conn.lock().await;
        let row = hollow_store::get_proxy_probe(&conn, id).map_err(ApiError::from)?;
        Ok(row.and_then(|r| serde_json::from_str(&r.report_json).ok()))
    }

    pub async fn list_proxy_probes(
        &self,
    ) -> Result<std::collections::HashMap<String, hollow_proxy::ProxyTestReport>, ApiError> {
        let conn = self.conn.lock().await;
        let rows = hollow_store::list_proxy_probes(&conn).map_err(ApiError::from)?;
        let mut out = std::collections::HashMap::with_capacity(rows.len());
        for r in rows {
            if let Ok(report) =
                serde_json::from_str::<hollow_proxy::ProxyTestReport>(&r.report_json)
            {
                out.insert(r.proxy_id.to_string(), report);
            }
        }
        Ok(out)
    }

    pub async fn record_matrix_run(
        &self,
        profile_id: &ProfileId,
        report: &hollow_validator::coherence::CoherenceReport,
    ) -> Result<(), ApiError> {
        let band = serde_json::to_value(report.band)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "caution".into());
        let report_json = serde_json::to_string(report)
            .map_err(|e| ApiError::Internal(format!("serialize matrix run: {e}")))?;
        let row = hollow_store::MatrixRunRow {
            id: format!("mtx_{}", uuid::Uuid::new_v4().simple()),
            profile_id: *profile_id,
            created_at: hollow_store::now_rfc3339(),
            mode: if report.live_cdp_included {
                "live".into()
            } else {
                "offline".into()
            },
            score: report.score,
            band,
            l1: report.pillars.ip_network,
            l2: report.pillars.transport_wire,
            l3: report.pillars.browser_hardware,
            l4: report.pillars.storage_maturity,
            gate_multiplier: report.gate_product,
            card_term: report.card_term,
            short_report: report.short_report.clone(),
            report_json,
        };
        let conn = self.conn.lock().await;
        hollow_store::record_matrix_run(&conn, &row).map_err(ApiError::from)
    }

    pub async fn list_matrix_runs(
        &self,
        profile_id: &ProfileId,
        limit: usize,
    ) -> Result<Vec<hollow_store::MatrixRunRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::get_profile(&conn, profile_id)?;
        hollow_store::list_matrix_runs(&conn, profile_id, limit).map_err(ApiError::from)
    }

    pub async fn record_velocity_event(
        &self,
        profile_id: &ProfileId,
        kind: &str,
        outcome: &str,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::record_velocity_event(&conn, profile_id, kind, outcome)
            .map_err(ApiError::from)
    }

    pub async fn summarize_profile_velocity(
        &self,
        profile_id: &ProfileId,
    ) -> Result<hollow_store::ProfileVelocitySummary, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::summarize_profile_velocity(&conn, profile_id).map_err(ApiError::from)
    }

    pub async fn clear_profile_velocity(&self, profile_id: &ProfileId) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::clear_profile_velocity_events(&conn, profile_id).map_err(ApiError::from)
    }

    pub async fn set_profile_lifecycle(
        &self,
        id: &ProfileId,
        state: hollow_core::ProfileLifecycleState,
        cooldown_minutes: Option<u64>,
    ) -> Result<Profile, ApiError> {
        let conn = self.conn.lock().await;
        let mut profile = hollow_store::get_profile(&conn, id)?;
        profile.lifecycle_state = state;
        profile.cooldown_until = match state {
            hollow_core::ProfileLifecycleState::Cooldown => {
                let mins = cooldown_minutes.unwrap_or(30).clamp(1, 10_080) as i64;
                let until = hollow_store::now() + time::Duration::minutes(mins);
                until
                    .format(&time::format_description::well_known::Rfc3339)
                    .ok()
            }
            _ => None,
        };
        if matches!(
            state,
            hollow_core::ProfileLifecycleState::Ready | hollow_core::ProfileLifecycleState::Warming
        ) {
            let _ = hollow_store::clear_profile_velocity_events(&conn, id);
        }
        profile.updated_at = hollow_store::now();
        hollow_store::upsert_profile(&conn, &profile)?;
        Ok(profile)
    }

    pub async fn set_profile_lifecycle_state(
        &self,
        id: &ProfileId,
        state: hollow_core::ProfileLifecycleState,
    ) -> Result<Profile, ApiError> {
        self.set_profile_lifecycle(id, state, None).await
    }

    /// Refuses launches when a profile is `Burned` or in an active `Cooldown` window.
    pub fn enforce_launch_lifecycle_gate(&self, profile: &Profile) -> Result<(), ApiError> {
        match profile.lifecycle_state {
            hollow_core::ProfileLifecycleState::Burned => Err(ApiError::Conflict {
                message: format!(
                    "launch blocked: profile '{}' is marked Burned; retire or replace it rather than launching",
                    profile.name
                ),
                detail: None,
            }),
            hollow_core::ProfileLifecycleState::Cooldown => {
                let active_cooldown = profile
                    .cooldown_until
                    .as_deref()
                    .and_then(|s| {
                        time::OffsetDateTime::parse(
                            s,
                            &time::format_description::well_known::Rfc3339,
                        )
                        .ok()
                    })
                    .is_none_or(|until| until > time::OffsetDateTime::now_utc());
                if active_cooldown {
                    let suffix = profile
                        .cooldown_until
                        .as_deref()
                        .map(|u| format!(" until {u}"))
                        .unwrap_or_default();
                    return Err(ApiError::Conflict {
                        message: format!(
                            "launch blocked: profile '{}' is in velocity cooldown{suffix}; wait for expiry or run Coherence Autofix",
                            profile.name
                        ),
                        detail: None,
                    });
                }
                Ok(())
            }
            _ => Ok(()),
        }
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
        if let Some(tags) = &spec.tags {
            profile.tags = hollow_core::normalize_tags(tags)?;
        }
        if let Some(folder) = &spec.folder {
            profile.folder = match folder {
                Some(name) => hollow_core::normalize_folder(name)?,
                None => None,
            };
        }
        if let Some(engine) = spec.engine {
            profile.engine = engine;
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
        let probe_egress = hollow_store::get_proxy_probe(conn, &proxy_id)
            .ok()
            .flatten()
            .and_then(|r| {
                serde_json::from_str::<hollow_proxy::ProxyTestReport>(&r.report_json).ok()
            })
            .and_then(|rep| rep.egress);
        let hint = hollow_core::ProxyGeoHint {
            country: probe_egress
                .as_ref()
                .and_then(|e| e.country.as_deref())
                .or(summary.expected_country.as_deref()),
            timezone: probe_egress.as_ref().and_then(|e| e.timezone.as_deref()),
            region: probe_egress.as_ref().and_then(|e| e.region.as_deref()),
            city: probe_egress.as_ref().and_then(|e| e.city.as_deref()),
        };
        hollow_core::apply_proxy_geo_hint_to_settings(&mut profile.settings, hint);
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

    /// The one-time startup cleanup of history written before outputs were
    /// scrubbed at the source. Guarded by a `store_meta` flag so it runs once
    /// per database; returns `None` when it already ran.
    pub async fn scrub_task_history_once(
        &self,
    ) -> Result<Option<hollow_store::HistoryScrubReport>, ApiError> {
        const FLAG: &str = "task_history_scrubbed_v1";
        {
            let conn = self.conn.lock().await;
            let done: Option<String> = rusqlite::OptionalExtension::optional(conn.query_row(
                "SELECT value FROM store_meta WHERE key = ?1",
                [FLAG],
                |r| r.get(0),
            ))
            .map_err(|e| ApiError::from(hollow_store::StoreError::from(e)))?;
            if done.is_some() {
                return Ok(None);
            }
        }
        let report = self.scrub_task_history(false).await?;
        let conn = self.conn.lock().await;
        conn.execute(
            "INSERT INTO store_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![FLAG, hollow_store::now_rfc3339()],
        )
        .map_err(|e| ApiError::from(hollow_store::StoreError::from(e)))?;
        Ok(Some(report))
    }

    /// Every secret value held in the vault (passwords, API tokens and TOTP
    /// seeds; usernames are identifiers, not secrets). Only ever used to scrub
    /// outputs and history - never returned to a caller.
    pub(crate) async fn vault_secret_values(&self) -> Result<Vec<String>, ApiError> {
        let conn = self.conn.lock().await;
        let store = hollow_store::VaultStore::new(&conn, &self.secrets);
        let mut out = Vec::new();
        for rec in store.list().map_err(ApiError::from)? {
            // A row sealed under another key is skipped rather than failing
            // every task read.
            if let Ok((_, mat)) = store.get_by_id(&rec.id) {
                out.extend(
                    [
                        mat.password.clone(),
                        mat.api_token.clone(),
                        mat.totp_secret.clone(),
                    ]
                    .into_iter()
                    .flatten()
                    .filter(|v| !v.is_empty()),
                );
            }
        }
        Ok(out)
    }

    /// Scrubs every vault secret value from stored task history (task text,
    /// spec, result, error, step actions, outcomes and URLs). With `dry_run`
    /// nothing is written; the counts say what would change.
    pub async fn scrub_task_history(
        &self,
        dry_run: bool,
    ) -> Result<hollow_store::HistoryScrubReport, ApiError> {
        let values = self.vault_secret_values().await?;
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .scrub_history(
                &values,
                crate::redact::REDACTED,
                hollow_cdp::MIN_SCRUB_LEN,
                dry_run,
            )
            .map_err(ApiError::from)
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

    // ---- encrypted autofill presets (cards, personal, entity, document) & receipts ----

    pub async fn list_autofill_presets(
        &self,
        kind: Option<hollow_store::AutofillPresetKind>,
    ) -> Result<Vec<crate::autofill::AutofillPresetView>, ApiError> {
        let conn = self.conn.lock().await;
        let rows = hollow_store::AutofillStore::new(&conn, &self.secrets)
            .list()
            .map_err(ApiError::from)?;
        Ok(rows
            .into_iter()
            .filter(|r| kind.is_none_or(|k| r.kind == k))
            .map(crate::autofill::AutofillPresetView::from)
            .collect())
    }

    pub async fn get_autofill_preset(
        &self,
        id: &str,
    ) -> Result<crate::autofill::AutofillPresetView, ApiError> {
        let conn = self.conn.lock().await;
        let rec = hollow_store::AutofillStore::new(&conn, &self.secrets)
            .get_by_id(id)
            .map_err(ApiError::from)?;
        Ok(crate::autofill::AutofillPresetView::from(rec))
    }

    pub(crate) async fn get_autofill_preset_record(
        &self,
        id: &str,
    ) -> Result<hollow_store::AutofillPresetRecord, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AutofillStore::new(&conn, &self.secrets)
            .get_by_id(id)
            .map_err(ApiError::from)
    }

    pub async fn get_autofill_preset_by_alias(
        &self,
        alias: &str,
    ) -> Result<hollow_store::AutofillPresetRecord, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AutofillStore::new(&conn, &self.secrets)
            .get_by_alias(alias)
            .map_err(ApiError::from)
    }

    pub(crate) async fn open_autofill_payload(
        &self,
        id: &str,
    ) -> Result<hollow_store::SealedAutofillPayload, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AutofillStore::new(&conn, &self.secrets)
            .open_payload(id)
            .map_err(ApiError::from)
    }

    pub async fn create_autofill_preset(
        &self,
        input: crate::autofill::AutofillPresetInput,
    ) -> Result<crate::autofill::AutofillPresetView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let (kind, tier, meta, payload) = crate::autofill::build_sealed_preset(&input, None)?;
        let conn = self.conn.lock().await;
        let store = hollow_store::AutofillStore::new(&conn, &self.secrets);
        if store.get_by_alias(&input.alias).is_ok() {
            return Err(ApiError::Conflict {
                message: format!(
                    "autofill preset with alias {:?} already exists",
                    input.alias
                ),
                detail: None,
            });
        }
        let rec = store
            .create(
                kind,
                &input.alias,
                &input.label,
                tier,
                input.profile_id,
                input.country_code,
                &meta,
                &payload,
            )
            .map_err(ApiError::from)?;
        Ok(crate::autofill::AutofillPresetView::from(rec))
    }

    pub async fn update_autofill_preset(
        &self,
        id: &str,
        input: crate::autofill::AutofillPresetInput,
    ) -> Result<crate::autofill::AutofillPresetView, ApiError> {
        if let Some(pid) = input.profile_id {
            let _ = self.get_profile(&pid).await?;
        }
        let conn = self.conn.lock().await;
        let store = hollow_store::AutofillStore::new(&conn, &self.secrets);
        let prev_rec = store.get_by_id(id).map_err(ApiError::from)?;
        let prev_payload = store.open_payload(id).map_err(ApiError::from)?;
        let (_, tier, meta, payload) =
            crate::autofill::build_sealed_preset(&input, Some((&prev_rec, &prev_payload)))?;
        let rec = store
            .update(
                id,
                &input.alias,
                &input.label,
                tier,
                input.profile_id,
                input.country_code,
                &meta,
                Some(&payload),
            )
            .map_err(ApiError::from)?;
        Ok(crate::autofill::AutofillPresetView::from(rec))
    }

    pub async fn delete_autofill_preset(&self, id: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AutofillStore::new(&conn, &self.secrets)
            .delete(id)
            .map_err(ApiError::from)
    }

    pub async fn record_autofill_receipt(
        &self,
        receipt: &hollow_store::AutofillReceiptRecord,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AutofillStore::new(&conn, &self.secrets)
            .record_receipt(receipt)
            .map_err(ApiError::from)
    }

    pub async fn list_autofill_receipts(
        &self,
        limit: usize,
    ) -> Result<Vec<hollow_store::AutofillReceiptRecord>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AutofillStore::new(&conn, &self.secrets)
            .list_receipts(limit)
            .map_err(ApiError::from)
    }

    // ---- scoped automation tokens (Pillar 7) ----

    pub async fn mint_scoped_token(
        &self,
        input: crate::vault::ScopedTokenInput,
    ) -> Result<crate::vault::MintedScopedToken, ApiError> {
        // `0` used to mean "never expires", the opposite of what it says.
        // Omit ttl_seconds for a token that does not expire.
        if input.ttl_seconds == Some(0) {
            return Err(ApiError::BadRequest(
                "ttl_seconds must be at least 1; omit it for a token that never expires".into(),
            ));
        }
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

    pub async fn mint_companion_device_token(
        &self,
        device_id: &str,
        device_name: &str,
        input: crate::vault::ScopedTokenInput,
    ) -> Result<crate::vault::MintedScopedToken, ApiError> {
        let minted = self.mint_scoped_token(input).await?;
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .register_device(device_id, &minted.record.id, device_name)
            .map_err(ApiError::from)?;
        Ok(minted)
    }

    pub async fn get_active_scoped_token_by_id(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::ScopedTokenRecord>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ScopedTokenStore::new(&conn)
            .get_active_by_id(id)
            .map_err(ApiError::from)
    }

    pub async fn list_companion_devices(
        &self,
    ) -> Result<Vec<hollow_store::CompanionDeviceRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .list_devices()
            .map_err(ApiError::from)
    }

    pub async fn get_mailbox_cursor(&self, device_id: &str) -> Result<Option<i64>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .get_cursor(device_id)
            .map_err(ApiError::from)
    }

    pub async fn set_mailbox_cursor(&self, device_id: &str, cursor: i64) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .set_cursor(device_id, cursor)
            .map_err(ApiError::from)
    }

    pub async fn lookup_mailbox_done(&self, action_id: &str) -> Result<Option<u16>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .lookup_done(action_id)
            .map_err(ApiError::from)
    }

    pub async fn record_mailbox_done(
        &self,
        action_id: &str,
        device_id: &str,
        http_status: u16,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .record_done(action_id, device_id, http_status)
            .map_err(ApiError::from)
    }

    pub async fn prune_mailbox_done_older_than(&self, cutoff_rfc3339: &str) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CompanionMailboxStore::new(&conn)
            .prune_done_older_than(cutoff_rfc3339)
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

    pub async fn reconcile_tasks_cold_wake_after(
        &self,
        stale_after: std::time::Duration,
    ) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .reconcile_cold_wake_after(stale_after)
            .map_err(ApiError::from)
    }

    pub async fn heartbeat_tasks(&self, ids: &[String]) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .heartbeat_tasks(ids)
            .map_err(ApiError::from)
    }

    pub async fn complete_task_step_meta(
        &self,
        task_id: &str,
        step_index: u32,
        label: Option<&str>,
        screenshot: Option<&str>,
        elapsed_ms: Option<i64>,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskJournalStore::new(&conn)
            .complete_step_meta(task_id, step_index, label, screenshot, elapsed_ms)
            .map_err(ApiError::from)
    }

    pub async fn list_recipes(&self) -> Result<Vec<hollow_store::StoredRecipe>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::RecipeStore::new(&conn)
            .list()
            .map_err(ApiError::from)
    }

    pub async fn upsert_recipe(&self, row: &hollow_store::StoredRecipe) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::RecipeStore::new(&conn)
            .upsert(row)
            .map_err(ApiError::from)
    }

    pub async fn get_recipe(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredRecipe>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::RecipeStore::new(&conn)
            .get(id)
            .map_err(ApiError::from)
    }

    pub async fn delete_recipe(&self, id: &str) -> Result<bool, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::RecipeStore::new(&conn)
            .delete(id)
            .map_err(ApiError::from)
    }

    pub async fn log_activity(&self, row: &hollow_store::StoredActivity) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ActivityStore::new(&conn)
            .insert(row)
            .map_err(ApiError::from)
    }

    pub async fn list_activity(
        &self,
        limit: usize,
        source: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<Vec<hollow_store::StoredActivity>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ActivityStore::new(&conn)
            .list(limit, source, profile_id)
            .map_err(ApiError::from)
    }

    pub async fn enqueue_task_command(
        &self,
        task_id: &str,
        command: &str,
        payload_json: Option<&str>,
    ) -> Result<hollow_store::StoredTaskCommand, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskCommandStore::new(&conn)
            .enqueue(task_id, command, payload_json)
            .map_err(ApiError::from)
    }

    pub async fn take_task_commands(
        &self,
        task_id: &str,
    ) -> Result<Vec<hollow_store::StoredTaskCommand>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskCommandStore::new(&conn)
            .take_pending(task_id)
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
        // An id that names no pending heal is a caller mistake (a typo, or a
        // heal already promoted or discarded); refuse it rather than report
        // success having changed nothing.
        let unknown: Vec<&str> = heal_ids
            .iter()
            .filter(|h| !heals.iter().any(|p| &p.heal_id == *h))
            .map(String::as_str)
            .collect();
        if heal_ids.is_empty() || !unknown.is_empty() {
            return Err(ApiError::BadRequest(if heal_ids.is_empty() {
                "name at least one heal id to promote".into()
            } else {
                format!("playbook {id} has no pending heal {}", unknown.join(", "))
            }));
        }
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

    // ---- typed task workspaces & graduated per-origin trust (Schema v11) ----

    pub async fn upsert_task_workspace(
        &self,
        row: &hollow_store::StoredTaskWorkspaceRow,
    ) -> Result<hollow_store::StoredTaskWorkspaceRow, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskWorkspaceStore::new(&conn)
            .upsert(row)
            .map_err(ApiError::from)
    }

    pub async fn get_task_workspace(
        &self,
        task_id: &str,
    ) -> Result<Option<hollow_store::StoredTaskWorkspaceRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskWorkspaceStore::new(&conn)
            .get(task_id)
            .map_err(ApiError::from)
    }

    pub async fn latest_profile_workspace(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Option<hollow_store::StoredTaskWorkspaceRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::TaskWorkspaceStore::new(&conn)
            .latest_for_profile(profile_id)
            .map_err(ApiError::from)
    }

    pub async fn get_origin_trust(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
    ) -> Result<Option<hollow_store::ProfileOriginTrustRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .get(profile_id, origin_or_url)
            .map_err(ApiError::from)
    }

    pub async fn list_profile_origin_trust(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Vec<hollow_store::ProfileOriginTrustRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .list_for_profile(profile_id)
            .map_err(ApiError::from)
    }

    pub async fn record_origin_clean_run(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
    ) -> Result<Option<hollow_store::ProfileOriginTrustRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .record_clean_run(profile_id, origin_or_url)
            .map_err(ApiError::from)
    }

    pub async fn record_origin_friction_decay(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
    ) -> Result<Option<hollow_store::ProfileOriginTrustRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .record_friction_decay(profile_id, origin_or_url)
            .map_err(ApiError::from)
    }

    pub async fn mute_origin_ambient_trigger(
        &self,
        profile_id: &ProfileId,
        origin_or_url: &str,
        trigger_kind: &str,
    ) -> Result<Option<hollow_store::ProfileOriginTrustRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .mute_trigger(profile_id, origin_or_url, trigger_kind)
            .map_err(ApiError::from)
    }

    pub async fn delete_profile_origin_trust_entry(
        &self,
        profile_id: &ProfileId,
        origin: &str,
    ) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .delete_origin(profile_id, origin)
            .map_err(ApiError::from)
    }

    pub async fn reset_profile_origin_trust(
        &self,
        profile_id: &ProfileId,
    ) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OriginTrustStore::new(&conn)
            .reset_for_profile(profile_id)
            .map_err(ApiError::from)
    }

    fn active_memory_account_id(&self) -> String {
        let mut raw_acct = hollow_store::DEFAULT_MEMORY_ACCOUNT_ID.to_string();
        if let Some(acct) = self
            .appearance
            .path()
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .and_then(|root| std::fs::read_to_string(root.join("memory_env.json")).ok())
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|val| {
                val.get("account_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
        {
            raw_acct = acct;
        }
        if let Ok(env_acct) = std::env::var("HOLLOW_MEMORY_ACCOUNT_ID") {
            let t = env_acct.trim();
            if !t.is_empty() {
                raw_acct = t.to_string();
            }
        }
        crate::agent_memory::AgentMemoryCoordinator::sanitize_account_id(&raw_acct)
    }

    // ---- Zero-Knowledge Cloud Vault helpers ----

    pub fn seal_local_secret(&self, aad: &str, plaintext: &str) -> Result<String, ApiError> {
        self.secrets
            .seal(aad, plaintext)
            .map_err(|e| ApiError::Internal(format!("local seal failed: {e}")))
    }

    pub fn open_local_secret(&self, aad: &str, sealed: &str) -> Result<String, ApiError> {
        self.secrets
            .open(aad, sealed)
            .map_err(|e| ApiError::Internal(format!("local open failed: {e}")))
    }

    pub async fn export_cloud_vault_bundle(
        &self,
        scopes: &crate::cloud_sync::CloudSyncScopes,
    ) -> Result<crate::cloud_sync::CloudVaultPayload, ApiError> {
        let conn = self.conn.lock().await;

        let (identities, proxies, profiles) = if scopes.profiles_and_routes {
            let ids = IdentityStore::new(&conn).list().map_err(ApiError::from)?;
            let p_store = ProxyStore::new(&conn, &self.secrets);
            let summaries = p_store
                .list_with_credential_flags()
                .map_err(ApiError::from)?;
            let mut full_proxies = Vec::with_capacity(summaries.len());
            for (sum, _) in summaries {
                let stored = p_store
                    .get_with_credentials(&sum.id)
                    .map_err(ApiError::from)?;
                full_proxies.push(stored.config);
            }
            let profs = hollow_store::list_profiles(&conn).map_err(ApiError::from)?;
            (ids, full_proxies, profs)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };

        let vault_secrets = if scopes.vault_secrets {
            let v_store = hollow_store::VaultStore::new(&conn, &self.secrets);
            let listed = v_store.list().map_err(ApiError::from)?;
            let mut entries = Vec::with_capacity(listed.len());
            for rec in listed {
                let (record, material) = v_store.get_by_id(&rec.id).map_err(ApiError::from)?;
                entries.push(crate::cloud_sync::SyncedVaultEntry { record, material });
            }
            entries
        } else {
            Vec::new()
        };

        let playbooks = if scopes.playbooks {
            hollow_store::PlaybookStore::new(&conn)
                .list()
                .map_err(ApiError::from)?
        } else {
            Vec::new()
        };

        let (workspaces, origin_trust) = if scopes.workspaces_and_trust {
            let ws = hollow_store::TaskWorkspaceStore::new(&conn)
                .list_all(500)
                .map_err(ApiError::from)?;
            let tr = hollow_store::OriginTrustStore::new(&conn)
                .list_all()
                .map_err(ApiError::from)?;
            (ws, tr)
        } else {
            (Vec::new(), Vec::new())
        };

        let schedules = if scopes.schedules {
            hollow_store::ScheduleStore::new(&conn)
                .list(500, false)
                .map_err(ApiError::from)?
        } else {
            Vec::new()
        };

        let staged_cookies = if scopes.clean_cookies {
            let all_profs = hollow_store::list_profiles(&conn).map_err(ApiError::from)?;
            let c_store = CookieStagingStore::with_secrets(&conn, &self.secrets);
            let mut map = Vec::new();
            for p in all_profs {
                let batches = c_store.peek_with_ids(&p.id).map_err(ApiError::from)?;
                let mut clean: Vec<Cookie> = Vec::new();
                for (_, batch) in batches {
                    for c in batch.cookies {
                        if !crate::cloud_sync::is_stale_waf_cookie_name(&c.name) {
                            clean.push(c);
                        }
                    }
                }
                if !clean.is_empty() {
                    map.push(crate::cloud_sync::SyncedCookieJar {
                        profile_id: p.id,
                        cookies: clean,
                    });
                }
            }
            map
        } else {
            Vec::new()
        };

        let agent_memories = if scopes.agent_memories {
            let m_store = hollow_store::AgentMemoryStore::new(&conn);
            let active_acct = self.active_memory_account_id();
            let mut out = m_store
                .export_for_account(&active_acct)
                .map_err(ApiError::from)?;
            let mut seen_ids: std::collections::HashSet<String> =
                out.iter().map(|r| r.id.clone()).collect();
            for fallback in [hollow_store::DEFAULT_MEMORY_ACCOUNT_ID, "default"] {
                if active_acct != fallback {
                    let extra = m_store
                        .export_for_account(fallback)
                        .map_err(ApiError::from)?;
                    for row in extra {
                        if seen_ids.insert(row.id.clone()) {
                            out.push(row);
                        }
                    }
                }
            }
            out
        } else {
            Vec::new()
        };

        Ok(crate::cloud_sync::CloudVaultPayload {
            schema_version: 2,
            exported_at: hollow_store::now_rfc3339(),
            identities,
            proxies,
            profiles,
            vault_secrets,
            playbooks,
            workspaces,
            origin_trust,
            schedules,
            agent_memories,
            staged_cookies,
        })
    }

    pub async fn import_cloud_vault_bundle(
        &self,
        bundle: crate::cloud_sync::CloudVaultPayload,
        scopes: &crate::cloud_sync::CloudSyncScopes,
    ) -> Result<crate::cloud_sync::CloudSyncCounts, ApiError> {
        let conn = self.conn.lock().await;
        let mut counts = crate::cloud_sync::CloudSyncCounts::default();

        if scopes.profiles_and_routes {
            let i_store = IdentityStore::new(&conn);
            for ident in &bundle.identities {
                i_store.upsert(ident).map_err(ApiError::from)?;
                counts.identities += 1;
            }
            let p_store = ProxyStore::new(&conn, &self.secrets);
            for proxy in &bundle.proxies {
                p_store.upsert(proxy).map_err(ApiError::from)?;
                counts.proxies += 1;
            }
            for prof in &bundle.profiles {
                hollow_store::upsert_profile(&conn, prof).map_err(ApiError::from)?;
                counts.profiles += 1;
            }
        }

        if scopes.vault_secrets {
            let v_store = hollow_store::VaultStore::new(&conn, &self.secrets);
            for entry in &bundle.vault_secrets {
                v_store
                    .upsert(
                        &entry.record.id,
                        &entry.record.alias,
                        &entry.record.primary_origin,
                        &entry.record.allowed_origins,
                        entry.record.profile_id,
                        entry.record.allow_non_password_input,
                        &entry.material,
                    )
                    .map_err(ApiError::from)?;
                counts.vault_secrets += 1;
            }
        }

        if scopes.playbooks {
            let pb_store = hollow_store::PlaybookStore::new(&conn);
            for pb in &bundle.playbooks {
                pb_store.upsert_exact(pb).map_err(ApiError::from)?;
                counts.playbooks += 1;
            }
        }

        if scopes.workspaces_and_trust {
            let ws_store = hollow_store::TaskWorkspaceStore::new(&conn);
            for ws in &bundle.workspaces {
                if hollow_store::get_profile(&conn, &ws.profile_id).is_ok() {
                    ws_store.upsert(ws).map_err(ApiError::from)?;
                    counts.workspaces += 1;
                }
            }
            let tr_store = hollow_store::OriginTrustStore::new(&conn);
            for tr in &bundle.origin_trust {
                if hollow_store::get_profile(&conn, &tr.profile_id).is_ok() {
                    tr_store.upsert_row(tr).map_err(ApiError::from)?;
                    counts.origin_trust += 1;
                }
            }
        }

        if scopes.schedules {
            let sc_store = hollow_store::ScheduleStore::new(&conn);
            for sc in &bundle.schedules {
                if hollow_store::get_profile(&conn, &sc.profile_id).is_ok() {
                    sc_store.upsert(sc).map_err(ApiError::from)?;
                    counts.schedules += 1;
                }
            }
        }

        if scopes.agent_memories && !bundle.agent_memories.is_empty() {
            let m_store = hollow_store::AgentMemoryStore::new(&conn);
            let fallback_acct = self.active_memory_account_id();
            let mut by_account: std::collections::BTreeMap<
                String,
                Vec<hollow_store::StoredAgentMemoryRow>,
            > = std::collections::BTreeMap::new();
            for row in &bundle.agent_memories {
                let acct = {
                    let t = row.account_id.trim();
                    if t.is_empty() {
                        fallback_acct.clone()
                    } else {
                        crate::agent_memory::AgentMemoryCoordinator::sanitize_account_id(t)
                    }
                };
                by_account.entry(acct).or_default().push(row.clone());
            }
            let mut total_merged = 0usize;
            for (acct, rows) in by_account {
                total_merged += m_store.merge_remote(&acct, &rows).map_err(ApiError::from)?;
            }
            counts.agent_memories = total_merged;
        }

        if scopes.clean_cookies {
            let c_store = CookieStagingStore::with_secrets(&conn, &self.secrets);
            for jar in bundle.staged_cookies {
                if hollow_store::get_profile(&conn, &jar.profile_id).is_ok() {
                    let filtered: Vec<Cookie> = jar
                        .cookies
                        .into_iter()
                        .filter(|c| !crate::cloud_sync::is_stale_waf_cookie_name(&c.name))
                        .collect();
                    if !filtered.is_empty() {
                        c_store
                            .stage(&jar.profile_id, filtered, Vec::new())
                            .map_err(ApiError::from)?;
                        counts.cookie_jars += 1;
                    }
                }
            }
        }

        Ok(counts)
    }

    // ---- continuous-learning agent memory store ----

    pub async fn upsert_agent_memory(
        &self,
        row: &hollow_store::StoredAgentMemoryRow,
    ) -> Result<hollow_store::StoredAgentMemoryRow, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .upsert(row)
            .map_err(ApiError::from)
    }

    pub async fn list_agent_memories(
        &self,
        account_id: &str,
        profile_id: Option<&ProfileId>,
        origin: Option<&str>,
        kind: Option<hollow_store::AgentMemoryKind>,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredAgentMemoryRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .list(account_id, profile_id, origin, kind, query, limit)
            .map_err(ApiError::from)
    }

    pub async fn recall_agent_memories_for_step(
        &self,
        account_id: &str,
        profile_id: &ProfileId,
        current_origin: Option<&str>,
        task_text: &str,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredAgentMemoryRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .recall_for_step(account_id, profile_id, current_origin, task_text, limit)
            .map_err(ApiError::from)
    }

    pub async fn mark_agent_memories_recalled(&self, ids: &[String]) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .mark_recalled(ids)
            .map_err(ApiError::from)
    }

    pub async fn record_agent_memory_outcome(
        &self,
        ids: &[String],
        succeeded: bool,
        steps_taken: u32,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .record_outcome_for_recalled(ids, succeeded, steps_taken)
            .map_err(ApiError::from)
    }

    pub async fn agent_memory_stats(
        &self,
        account_id: &str,
    ) -> Result<hollow_store::AgentMemoryStats, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .stats(account_id)
            .map_err(ApiError::from)
    }

    pub async fn delete_agent_memory(&self, account_id: &str, id: &str) -> Result<bool, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .delete(account_id, id)
            .map_err(ApiError::from)
    }

    pub async fn clear_agent_memories(
        &self,
        account_id: &str,
        origin: Option<&str>,
    ) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .clear(account_id, origin)
            .map_err(ApiError::from)
    }

    pub async fn export_agent_memories_for_account(
        &self,
        account_id: &str,
    ) -> Result<Vec<hollow_store::StoredAgentMemoryRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .export_for_account(account_id)
            .map_err(ApiError::from)
    }

    pub async fn merge_remote_agent_memories(
        &self,
        account_id: &str,
        rows: &[hollow_store::StoredAgentMemoryRow],
    ) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::AgentMemoryStore::new(&conn)
            .merge_remote(account_id, rows)
            .map_err(ApiError::from)
    }

    // ---- v17 cognitive, autonomy, proactive, checkpoint & orchestration stores ----

    pub async fn record_episodic_log(
        &self,
        input: &hollow_store::EpisodicLogInput,
    ) -> Result<hollow_store::StoredEpisodicLog, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::EpisodicMemoryStore::new(&conn)
            .record(input)
            .map_err(ApiError::from)
    }

    pub async fn list_episodic_logs(
        &self,
        account_id: &str,
        unconsolidated_only: bool,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredEpisodicLog>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::EpisodicMemoryStore::new(&conn)
            .list(account_id, unconsolidated_only, limit)
            .map_err(ApiError::from)
    }

    pub async fn three_tier_memory_stats(
        &self,
        account_id: &str,
    ) -> Result<hollow_store::ThreeTierMemoryStats, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::EpisodicMemoryStore::new(&conn)
            .tier_stats(account_id)
            .map_err(ApiError::from)
    }

    pub async fn consolidate_memory_sleep(
        &self,
        account_id: &str,
        retention_limit: usize,
    ) -> Result<hollow_store::SleepConsolidationReport, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::EpisodicMemoryStore::new(&conn)
            .consolidate_sleep(account_id, retention_limit)
            .map_err(ApiError::from)
    }

    pub async fn upsert_agent_skill(
        &self,
        input: &hollow_store::SkillInput,
    ) -> Result<hollow_store::StoredSkill, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .upsert(input)
            .map_err(ApiError::from)
    }

    pub async fn get_agent_skill(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredSkill>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .get(id)
            .map_err(ApiError::from)
    }

    pub async fn list_agent_skills(&self) -> Result<Vec<hollow_store::StoredSkill>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .list()
            .map_err(ApiError::from)
    }

    pub async fn delete_agent_skill(&self, id: &str) -> Result<bool, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .delete(id)
            .map_err(ApiError::from)
    }

    pub async fn match_agent_skills(
        &self,
        origin: Option<&str>,
        goal: &str,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredSkill>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .match_for_task(origin, goal, limit)
            .map_err(ApiError::from)
    }

    pub async fn record_agent_skill_outcome(
        &self,
        id: &str,
        succeeded: bool,
    ) -> Result<Option<hollow_store::StoredSkill>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .record_outcome(id, succeeded)
            .map_err(ApiError::from)
    }

    pub async fn prune_decayed_agent_skills(&self, threshold: f64) -> Result<usize, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::SkillStore::new(&conn)
            .prune_decayed(threshold)
            .map_err(ApiError::from)
    }

    pub async fn upsert_task_checkpoint(
        &self,
        cp: &hollow_store::StoredTaskCheckpoint,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CheckpointStore::new(&conn)
            .upsert(cp)
            .map_err(ApiError::from)
    }

    pub async fn get_task_checkpoint(
        &self,
        task_id: &str,
    ) -> Result<Option<hollow_store::StoredTaskCheckpoint>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CheckpointStore::new(&conn)
            .get(task_id)
            .map_err(ApiError::from)
    }

    pub async fn list_resumable_task_checkpoints(
        &self,
        profile_id: Option<&ProfileId>,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredTaskCheckpoint>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::CheckpointStore::new(&conn)
            .list_resumable(profile_id, limit)
            .map_err(ApiError::from)
    }

    pub async fn upsert_proactive_trigger(
        &self,
        input: &hollow_store::EventTriggerInput,
    ) -> Result<hollow_store::StoredEventTrigger, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .upsert_trigger(input)
            .map_err(ApiError::from)
    }

    pub async fn get_proactive_trigger(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredEventTrigger>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .get_trigger(id)
            .map_err(ApiError::from)
    }

    pub async fn list_proactive_triggers(
        &self,
        enabled_only: bool,
    ) -> Result<Vec<hollow_store::StoredEventTrigger>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .list_triggers(enabled_only)
            .map_err(ApiError::from)
    }

    pub async fn delete_proactive_trigger(&self, id: &str) -> Result<bool, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .delete_trigger(id)
            .map_err(ApiError::from)
    }

    pub async fn record_proactive_trigger_observation(
        &self,
        id: &str,
        observed_hash: &str,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .record_trigger_observation(id, observed_hash)
            .map_err(ApiError::from)
    }

    pub async fn record_proactive_trigger_fired(
        &self,
        id: &str,
        observed_hash: Option<&str>,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .record_trigger_fired(id, observed_hash)
            .map_err(ApiError::from)
    }

    pub async fn get_initiative_budget(
        &self,
        date_utc: &str,
    ) -> Result<hollow_store::InitiativeBudgetSnapshot, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .get_daily_budget(date_utc)
            .map_err(ApiError::from)
    }

    pub async fn set_daily_initiative_cap(
        &self,
        date_utc: &str,
        cap: u32,
    ) -> Result<hollow_store::InitiativeBudgetSnapshot, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .set_daily_cap(date_utc, cap)
            .map_err(ApiError::from)
    }

    pub async fn try_acquire_initiative(
        &self,
        date_utc: &str,
    ) -> Result<hollow_store::InitiativeAcquireOutcome, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::ProactiveStore::new(&conn)
            .try_acquire_initiative(date_utc)
            .map_err(ApiError::from)
    }

    pub async fn upsert_orchestration_run(
        &self,
        run: &hollow_store::StoredOrchestrationRun,
    ) -> Result<(), ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .upsert_run(run)
            .map_err(ApiError::from)
    }

    pub async fn get_orchestration_run(
        &self,
        id: &str,
    ) -> Result<Option<hollow_store::StoredOrchestrationRun>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .get_run(id)
            .map_err(ApiError::from)
    }

    pub async fn list_orchestration_runs(
        &self,
        limit: usize,
    ) -> Result<Vec<hollow_store::StoredOrchestrationRun>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .list_runs(limit)
            .map_err(ApiError::from)
    }

    pub async fn delete_orchestration_run(&self, id: &str) -> Result<bool, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .delete_run(id)
            .map_err(ApiError::from)
    }

    pub async fn put_orchestration_blackboard(
        &self,
        run_id: &str,
        key: &str,
        value: serde_json::Value,
        author_role: hollow_store::WorkerRole,
        confidence: f64,
        expected_fencing_token: Option<u64>,
    ) -> Result<hollow_store::BlackboardWriteOutcome, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .put_blackboard(
                run_id,
                key,
                value,
                author_role,
                confidence,
                expected_fencing_token,
            )
            .map_err(ApiError::from)
    }

    pub async fn list_orchestration_blackboard(
        &self,
        run_id: &str,
    ) -> Result<Vec<hollow_store::BlackboardEntry>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .list_blackboard(run_id)
            .map_err(ApiError::from)
    }

    pub async fn append_orchestration_message(
        &self,
        run_id: &str,
        from_role: hollow_store::WorkerRole,
        to_role: hollow_store::WorkerRole,
        subtask_id: Option<&str>,
        artifact: &hollow_store::TypedWorkerArtifact,
    ) -> Result<hollow_store::WorkerMessageRow, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .append_message(run_id, from_role, to_role, subtask_id, artifact)
            .map_err(ApiError::from)
    }

    pub async fn list_orchestration_messages(
        &self,
        run_id: &str,
    ) -> Result<Vec<hollow_store::WorkerMessageRow>, ApiError> {
        let conn = self.conn.lock().await;
        hollow_store::OrchestrationStore::new(&conn)
            .list_messages(run_id)
            .map_err(ApiError::from)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod slice2_tests {
    use super::*;

    #[tokio::test]
    async fn single_origin_trust_delete_lifecycle_gate_and_cloud_memory_accounts_work() {
        let dir = std::env::temp_dir().join(format!("hollow-svc-slice2-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = Arc::new(SecretBox::new(&hollow_store::MasterKey::from_bytes(
            [11u8; 32],
        )));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let app = Arc::new(Appearance::load(&dir));
        let svc = Service::new(conn, secrets.clone(), app);

        let prof = svc.create_profile("trust-test".into()).await.unwrap();
        // Quarantined is allowed to launch unless require_coherence_ready is set.
        assert!(svc.enforce_launch_lifecycle_gate(&prof).is_ok());

        let cooled = svc
            .set_profile_lifecycle(
                &prof.id,
                hollow_core::ProfileLifecycleState::Cooldown,
                Some(15),
            )
            .await
            .unwrap();
        assert_eq!(
            svc.enforce_launch_lifecycle_gate(&cooled)
                .unwrap_err()
                .status(),
            409
        );

        let burned = svc
            .set_profile_lifecycle(&prof.id, hollow_core::ProfileLifecycleState::Burned, None)
            .await
            .unwrap();
        assert_eq!(
            svc.enforce_launch_lifecycle_gate(&burned)
                .unwrap_err()
                .status(),
            409
        );

        // Single-origin trust deletion removes only the specified origin.
        svc.record_origin_clean_run(&prof.id, "https://alpha.example/login")
            .await
            .unwrap();
        svc.record_origin_clean_run(&prof.id, "https://beta.example/dashboard")
            .await
            .unwrap();
        assert_eq!(
            svc.list_profile_origin_trust(&prof.id).await.unwrap().len(),
            2
        );

        let removed = svc
            .delete_profile_origin_trust_entry(&prof.id, "https://alpha.example")
            .await
            .unwrap();
        assert_eq!(removed, 1);
        let remaining = svc.list_profile_origin_trust(&prof.id).await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].origin, "https://beta.example");

        // Cloud Vault export/import preserves non-default memory_env.json account_id.
        std::fs::write(
            dir.join("memory_env.json"),
            r#"{"account_id":"team-alpha","endpoint_url":"https://memory.hollowbrowser.com"}"#,
        )
        .unwrap();
        svc.upsert_agent_memory(&hollow_store::StoredAgentMemoryRow {
            id: String::new(),
            account_id: "team-alpha".into(),
            profile_id: None,
            origin: "https://beta.example".into(),
            kind: hollow_store::AgentMemoryKind::FastPath,
            trigger_keywords: "dashboard".into(),
            title: "Fast-path dashboard".into(),
            content: "Click Metrics tab".into(),
            confidence: 0.9,
            recall_count: 1,
            success_count: 1,
            fail_count: 0,
            avg_steps_to_complete: Some(2.0),
            source_task_id: None,
            created_at: String::new(),
            updated_at: String::new(),
            last_recalled_at: None,
        })
        .await
        .unwrap();

        let scopes = crate::cloud_sync::CloudSyncScopes::default();
        let exported = svc.export_cloud_vault_bundle(&scopes).await.unwrap();
        assert_eq!(exported.agent_memories.len(), 1);
        assert_eq!(exported.agent_memories[0].account_id, "team-alpha");

        let dir2 =
            std::env::temp_dir().join(format!("hollow-svc2-slice2-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir2).unwrap();
        let conn2 = hollow_store::open_in_memory(&secrets).unwrap();
        let svc2 = Service::new(conn2, secrets, Arc::new(Appearance::load(&dir2)));
        let counts = svc2
            .import_cloud_vault_bundle(exported, &scopes)
            .await
            .unwrap();
        assert_eq!(counts.agent_memories, 1);
        let imported_rows = svc2
            .list_agent_memories("team-alpha", None, None, None, None, 50)
            .await
            .unwrap();
        assert_eq!(imported_rows.len(), 1);
        assert_eq!(imported_rows[0].account_id, "team-alpha");

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }
}
