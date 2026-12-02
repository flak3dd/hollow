//! Authentication and request admissibility for the local API.
//!
//! # What is actually being defended
//!
//! This API launches and navigates real browsers. Anything that can reach it can
//! drive a browser that may be logged into someone's accounts. The interesting
//! attacker is not a stranger on the network - the server is on loopback - it is
//! **a web page in the user's own browser**.
//!
//! A page at `evil.com` can arrange for `evil.com` to resolve to `127.0.0.1`
//! (DNS rebinding), and can then send a *simple* cross-origin request: a
//! `POST` with `Content-Type: text/plain` triggers no preflight, so the browser
//! sends it and the server acts on it. Same-origin policy stops the page from
//! *reading* the reply, which is no consolation when the effect of the request
//! was to navigate a logged-in browser to an attacker's page.
//!
//! Two independent checks close that, and both are required because either
//! alone has a gap:
//!
//! * **A bearer token** the page cannot obtain. It lives in an owner-only file,
//!   never in argv (visible in `ps`) and never in an environment variable
//!   (inherited by every child process). This is the check that actually stops
//!   the attack.
//! * **A `Host` header check.** A rebound request arrives with `Host: evil.com`,
//!   so it is rejected even before the token is considered. Cheap, and it turns
//!   a cross-origin attempt into a 403 in the log rather than a silent success.
//!
//! # What is not defended
//!
//! Malware already running as this user can read the token file. Nothing in
//! this design stops that, and pretending otherwise would be worse than saying
//! it: the token defends against *other* local processes and against the
//! browser, not against code that already has the user's privileges.
//!
//! # The one route that checks only the Host
//!
//! The control panel is served with the token already in its body, because a
//! panel that asked a user to paste a 64-character hex string before it could
//! do anything is a panel nobody opens. That route runs
//! [`Auth::authorize_host_headers`] rather than [`Auth::authorize_headers`] -
//! the `Host` check is not relaxed, only the token is, and the `Host` check is
//! the one that turns a rebound page into a `403`.

use std::path::{Path, PathBuf};

/// An error that never reveals whether the supplied token was merely wrong.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AuthError {
    #[error("missing or malformed Authorization header")]
    Missing,

    #[error("invalid token")]
    Invalid,

    #[error("unexpected Host header: {0:?}")]
    BadHost(String),

    /// A header this API authenticates on appeared more than once. Deliberately
    /// carries no detail: which header was ambiguous is not the caller's business.
    #[error("ambiguous headers")]
    Ambiguous,
}

/// A loaded token plus the origins the API answers on.
#[derive(Clone)]
pub struct Auth {
    token: String,
    /// The loopback `Host` values this server answers to, e.g. `127.0.0.1:8787`.
    allowed_hosts: Vec<String>,
    /// Explicit opt-in companion `Host` values (e.g. Cloudflare HTTPS Tunnel,
    /// Tailscale Serve/Funnel, or LAN TLS hostname) that may ONLY authenticate
    /// using least-privilege `hlw_tok_` scoped tokens — never the root
    /// `api.token` and never `/panel`. Stored behind a mutex so the runtime
    /// HTTPS tunnel coordinator can admit and revoke tunnel hosts dynamically.
    companion_hosts: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Single-use, short-lived bootstrap nonces minted by authenticated
    /// native clients (`POST /panel/bootstrap`) to unlock the web panel without
    /// embedding `api.token` in any HTTP response or URL history.
    bootstrap_nonces: std::sync::Arc<std::sync::Mutex<Vec<(String, std::time::Instant)>>>,
    /// Ephemeral in-memory panel session tokens returned by `POST /panel/exchange`.
    panel_sessions: std::sync::Arc<std::sync::Mutex<Vec<(String, std::time::Instant)>>>,
}

const BOOTSTRAP_NONCE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
const PANEL_SESSION_TTL: std::time::Duration = std::time::Duration::from_secs(12 * 3600);
const MAX_BOOTSTRAP_NONCES: usize = 16;
const MAX_PANEL_SESSIONS: usize = 32;

impl Auth {
    /// Builds an auth from a token and the port the server bound to.
    pub fn new(token: String, port: u16) -> Self {
        Self {
            token,
            // Only the two spellings of loopback the server can actually be
            // reached by. A rebinding attack can set any Host it likes, so this
            // list is deliberately not a pattern.
            allowed_hosts: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
            companion_hosts: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            bootstrap_nonces: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            panel_sessions: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    /// Registers explicit opt-in companion `Host` headers (for example a
    /// Cloudflare HTTPS tunnel, Tailscale MagicDNS hostname, or reverse-proxied
    /// LAN TLS host) that may present scoped `hlw_tok_` bearer tokens.
    /// Wildcards (`*`) and malformed entries are ignored.
    pub fn with_companion_hosts(self, hosts: impl IntoIterator<Item = String>) -> Self {
        for raw in hosts {
            let _ = self.add_companion_host(&raw);
        }
        self
    }

    /// Dynamically registers a companion/tunnel `Host` header for scoped
    /// `hlw_tok_` bearer tokens. Rejects wildcards, paths, whitespace, control
    /// characters, and loopback hostnames (which are already handled by
    /// `allowed_hosts`).
    pub fn add_companion_host(&self, raw: &str) -> Result<String, AuthError> {
        let normalized = sanitize_companion_host(raw)?;
        let host_only = strip_port_for_loopback_check(&normalized);
        if matches!(host_only, "localhost" | "127.0.0.1" | "0.0.0.0" | "::1") {
            return Err(AuthError::BadHost(normalized));
        }
        let mut guard = self
            .companion_hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !guard.iter().any(|h| h.eq_ignore_ascii_case(&normalized)) {
            guard.push(normalized.clone());
        }
        Ok(normalized)
    }

    /// Immediately revokes a dynamically registered companion/tunnel `Host`
    /// header so subsequent requests over that host return `403`.
    pub fn remove_companion_host(&self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        let mut guard = self
            .companion_hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|h| !companion_host_matches(h, trimmed));
        guard.len() < before
    }

    pub fn companion_hosts(&self) -> Vec<String> {
        self.companion_hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Mints a single-use, 30-second nonce for unlocking the web panel.
    pub fn issue_bootstrap_nonce(&self) -> String {
        let mut nonces = self
            .bootstrap_nonces
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        nonces.retain(|(_, t)| t.elapsed() <= BOOTSTRAP_NONCE_TTL);
        if nonces.len() >= MAX_BOOTSTRAP_NONCES {
            nonces.remove(0);
        }
        let nonce = generate_token();
        nonces.push((nonce.clone(), std::time::Instant::now()));
        nonce
    }

    /// Validates `Host`, `X-Hollow-Bootstrap: 1`, and same-origin `Origin` on
    /// `POST /panel/exchange` so cross-origin pages cannot submit nonces.
    pub fn authorize_panel_exchange_headers(
        &self,
        headers: &axum::http::HeaderMap,
    ) -> Result<(), AuthError> {
        self.authorize_host_headers(headers)?;
        let marker = headers
            .get("x-hollow-bootstrap")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if marker != "1" {
            return Err(AuthError::Missing);
        }
        if let Some(origin_val) = headers.get(axum::http::header::ORIGIN) {
            let origin = origin_val
                .to_str()
                .map_err(|_| AuthError::BadHost("<non-ascii-origin>".into()))?;
            let allowed = self
                .allowed_hosts
                .iter()
                .any(|h| origin.eq_ignore_ascii_case(&format!("http://{h}")));
            if !allowed {
                return Err(AuthError::BadHost(origin.to_string()));
            }
        }
        Ok(())
    }

    /// Consumes a single-use bootstrap nonce and mints an ephemeral in-memory
    /// panel session token (never equal to `api.token`).
    pub fn exchange_bootstrap_nonce(&self, nonce: &str) -> Result<String, AuthError> {
        let candidate = nonce.trim();
        if candidate.is_empty() {
            return Err(AuthError::Invalid);
        }
        {
            let mut nonces = self
                .bootstrap_nonces
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            nonces.retain(|(_, t)| t.elapsed() <= BOOTSTRAP_NONCE_TTL);
            let matched_idx = nonces
                .iter()
                .position(|(n, _)| constant_time_eq(n.as_bytes(), candidate.as_bytes()));
            let Some(idx) = matched_idx else {
                return Err(AuthError::Invalid);
            };
            nonces.remove(idx);
        }
        let mut sessions = self
            .panel_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        sessions.retain(|(_, t)| t.elapsed() <= PANEL_SESSION_TTL);
        if sessions.len() >= MAX_PANEL_SESSIONS {
            sessions.remove(0);
        }
        let mut session_token = generate_token();
        while constant_time_eq(session_token.as_bytes(), self.token.as_bytes()) {
            session_token = generate_token();
        }
        sessions.push((session_token.clone(), std::time::Instant::now()));
        Ok(session_token)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn allowed_hosts(&self) -> &[String] {
        &self.allowed_hosts
    }

    /// Checks a request's headers, requiring exactly one `Host` and at most one
    /// `Authorization`.
    ///
    /// Duplicate copies of either are refused rather than resolved. Picking the
    /// first, the last, or the comma-joined value would all be guesses about how
    /// whatever sits in front of this server will parse the same bytes, and a
    /// guess about header resolution is how request smuggling gets in.
    pub fn authorize_headers(&self, headers: &axum::http::HeaderMap) -> Result<(), AuthError> {
        let (host, authorization) = sole_headers(headers)?;
        self.authorize(host, authorization)
    }

    /// Checks only the `Host` header, without requiring a token.
    ///
    /// Exists for the control panel, which has to be reachable without a token
    /// in order to acquire one - it is served with the token already embedded, so
    /// a user can open the panel by typing a URL and nothing more.
    ///
    /// This is safe for exactly one route and the distinction matters: the `Host`
    /// check is what stops a rebound page, and a page that cannot pass it still
    /// gets a `403` before any of this is reachable. What the panel gives up is
    /// the token, and it gives it to a page that a browser has already decided is
    /// same-origin. See `panel.rs` for what that does and does not defend.
    pub fn authorize_host_headers(&self, headers: &axum::http::HeaderMap) -> Result<(), AuthError> {
        let (host, _authorization) = sole_headers(headers)?;
        self.authorize_host(host)
    }

    /// Validates `Host` (allowing loopback OR explicitly configured companion
    /// hosts) and extracts a `hlw_tok_...` scoped automation bearer token when
    /// present so `http::admit` can enforce SQLite token scopes and per-minute
    /// rate limits.
    pub fn presented_scoped_bearer<'h>(
        &self,
        headers: &'h axum::http::HeaderMap,
    ) -> Result<Option<&'h str>, AuthError> {
        let (host, authorization) = sole_headers(headers)?;
        self.authorize_scoped_host(host)?;
        let Some(raw) = authorization else {
            return Ok(None);
        };
        let presented = raw
            .strip_prefix("Bearer ")
            .or_else(|| raw.strip_prefix("bearer "))
            .ok_or(AuthError::Missing)?
            .trim();
        if presented.starts_with("hlw_tok_") {
            Ok(Some(presented))
        } else {
            Ok(None)
        }
    }

    /// Checks a request's `Host` and `Authorization`.
    ///
    /// `host` is checked first. A request that fails both checks should be
    /// reported as the cross-origin attempt it is, not as a bad password.
    pub fn authorize(
        &self,
        host: Option<&str>,
        authorization: Option<&str>,
    ) -> Result<(), AuthError> {
        self.authorize_host(host)?;
        self.authorize_token(authorization)
    }

    /// The loopback `Host` check on its own. See [`Auth::authorize_host_headers`].
    pub fn authorize_host(&self, host: Option<&str>) -> Result<(), AuthError> {
        let host = host.ok_or_else(|| AuthError::BadHost("<absent>".into()))?;
        if !self
            .allowed_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(host))
        {
            return Err(AuthError::BadHost(host.to_string()));
        }
        Ok(())
    }

    /// Checks `Host` against either loopback or explicitly allowlisted
    /// companion/tunnel hosts (for scoped `hlw_tok_` bearers only).
    pub fn authorize_scoped_host(&self, host: Option<&str>) -> Result<(), AuthError> {
        let host = host.ok_or_else(|| AuthError::BadHost("<absent>".into()))?;
        if self
            .allowed_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(host))
        {
            return Ok(());
        }
        let ok = self
            .companion_hosts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|h| companion_host_matches(h, host));
        if !ok {
            return Err(AuthError::BadHost(host.to_string()));
        }
        Ok(())
    }

    /// The bearer token check on its own (accepts `api.token` or a live
    /// ephemeral panel session token).
    fn authorize_token(&self, authorization: Option<&str>) -> Result<(), AuthError> {
        let raw = authorization.ok_or(AuthError::Missing)?;
        // "Bearer <token>", compared in constant time.
        let presented = raw
            .strip_prefix("Bearer ")
            .or_else(|| raw.strip_prefix("bearer "))
            .ok_or(AuthError::Missing)?
            .trim();
        if constant_time_eq(presented.as_bytes(), self.token.as_bytes()) {
            return Ok(());
        }
        let mut sessions = self
            .panel_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        sessions.retain(|(_, t)| t.elapsed() <= PANEL_SESSION_TTL);
        if sessions
            .iter()
            .any(|(s, _)| constant_time_eq(s.as_bytes(), presented.as_bytes()))
        {
            Ok(())
        } else {
            Err(AuthError::Invalid)
        }
    }
}

/// Normalizes and validates a companion/tunnel `Host` header value.
/// Rejects wildcards, slashes, whitespace, control characters, and empty values.
fn sanitize_companion_host(raw: &str) -> Result<String, AuthError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('*')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('@')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(AuthError::BadHost(trimmed.to_string()));
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn strip_port_for_loopback_check(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or(host)
    } else if let Some((h, _)) = host.rsplit_once(':') {
        h
    } else {
        host
    }
}

/// Matches a registered companion/tunnel host against an incoming HTTP `Host`
/// header, allowing standard HTTPS default-port equivalence (`host` <-> `host:443`)
/// without opening any other port.
fn companion_host_matches(registered: &str, incoming: &str) -> bool {
    if registered.eq_ignore_ascii_case(incoming) {
        return true;
    }
    let reg_bare = registered.strip_suffix(":443");
    let inc_bare = incoming.strip_suffix(":443");
    match (reg_bare, inc_bare) {
        (Some(rb), None) => !incoming.contains(':') && rb.eq_ignore_ascii_case(incoming),
        (None, Some(ib)) => !registered.contains(':') && registered.eq_ignore_ascii_case(ib),
        _ => false,
    }
}

/// Pulls the two headers this API reasons about, refusing a duplicated one.
fn sole_headers(
    headers: &axum::http::HeaderMap,
) -> Result<(Option<&str>, Option<&str>), AuthError> {
    use axum::http::HeaderName;

    // Two input references, so elision is ambiguous here: both outputs cannot
    // be inferred to be the `headers` borrow.
    fn sole<'h>(
        headers: &'h axum::http::HeaderMap,
        name: &HeaderName,
    ) -> Result<Option<&'h str>, AuthError> {
        let mut values = headers.get_all(name).iter();
        match (values.next(), values.next()) {
            (None, _) => Ok(None),
            (Some(v), None) => Ok(v.to_str().ok()),
            (Some(_), Some(_)) => Err(AuthError::Ambiguous),
        }
    }

    let host = sole(headers, &axum::http::header::HOST)?;
    let authorization = sole(headers, &axum::http::header::AUTHORIZATION)?;
    Ok((host, authorization))
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The token is the only thing in here worth stealing.
        f.debug_struct("Auth")
            .field("token", &"<redacted>")
            .field("allowed_hosts", &self.allowed_hosts)
            .finish()
    }
}

/// Length-independent byte comparison.
///
/// Length still leaks, which is why the token is a fixed 32 bytes and encodes to
/// a fixed-length string. That keeps this a token comparison rather than a
/// password one.
/// Compares two secrets without an early exit on the first differing byte.
///
/// Delegates to `subtle`, whose comparison is written to resist the optimiser
/// turning it back into a short-circuiting loop. Lengths are not secret here
/// (every token is fixed-width hex), and `subtle` returns false for unequal
/// lengths without inspecting the contents.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    a.ct_eq(b).into()
}

/// Where the API token lives inside the data root.
pub fn token_path(data_root: &Path) -> PathBuf {
    data_root.join("api.token")
}

/// Reads the token, creating it if absent.
///
/// Refuses to hand out a default token and refuses to run without one. A fixed
/// "dev" token would be a token every install shares, which is the same as no
/// token.
pub fn load_or_create_token(data_root: &Path) -> Result<String, std::io::Error> {
    let path = token_path(data_root);
    match std::fs::read_to_string(&path) {
        Ok(t) if !t.trim().is_empty() => return Ok(t.trim().to_string()),
        Ok(_) => {
            // Present but empty. Overwrite rather than fail: an empty token is
            // worse than useless, and leaving it would mean every request fails
            // for a reason nobody can see from the error.
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    std::fs::create_dir_all(data_root)?;
    let token = generate_token();
    write_token_private(&path, &token)?;
    Ok(token)
}

/// A 32-byte token as lowercase hex.
fn generate_token() -> String {
    hollow_store::MasterKey::generate().to_hex()
}

#[cfg(unix)]
fn write_token_private(path: &Path, token: &str) -> Result<(), std::io::Error> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(token.as_bytes())?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn write_token_private(path: &Path, token: &str) -> Result<(), std::io::Error> {
    std::fs::write(path, token)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn auth() -> Auth {
        Auth::new(TOKEN.to_string(), 8787)
    }

    fn ok(a: &Auth) -> Result<(), AuthError> {
        a.authorize(Some("127.0.0.1:8787"), Some(&format!("Bearer {TOKEN}")))
    }

    #[test]
    fn accepts_a_loopback_request_with_the_token() {
        assert_eq!(ok(&auth()), Ok(()));
    }

    #[test]
    fn accepts_localhost_as_an_alias() {
        assert_eq!(
            auth().authorize(Some("localhost:8787"), Some(&format!("Bearer {TOKEN}"))),
            Ok(())
        );
    }

    /// Two Host headers are ambiguous, and the ambiguity is resolved
    /// differently by different parsers. Refuse rather than guess.
    #[test]
    fn rejects_a_duplicate_host_header() {
        let mut headers = axum::http::HeaderMap::new();
        headers.append(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("127.0.0.1:8787"),
        );
        headers.append(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("evil.com"),
        );
        let err = auth().authorize_headers(&headers).unwrap_err();
        assert!(matches!(err, AuthError::Ambiguous), "got {err:?}");
    }

    #[test]
    fn rejects_a_duplicate_authorization_header() {
        let mut headers = axum::http::HeaderMap::new();
        headers.append(
            axum::http::header::HOST,
            axum::http::HeaderValue::from_static("127.0.0.1:8787"),
        );
        headers.append(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_static("Bearer wrong"),
        );
        headers.append(
            axum::http::header::AUTHORIZATION,
            axum::http::HeaderValue::from_str(&format!("Bearer {TOKEN}")).unwrap(),
        );
        let err = auth().authorize_headers(&headers).unwrap_err();
        assert!(matches!(err, AuthError::Ambiguous), "got {err:?}");
    }

    /// The core of the rebinding defence: the page controls this header.
    #[test]
    fn rejects_a_rebound_host_even_with_a_valid_token() {
        let err = auth()
            .authorize(Some("evil.com"), Some(&format!("Bearer {TOKEN}")))
            .unwrap_err();
        assert!(matches!(err, AuthError::BadHost(h) if h == "evil.com"));
    }

    #[test]
    fn rejects_a_host_that_merely_mentions_loopback() {
        for host in [
            "evil.com:8787",
            "127.0.0.1.evil.com:8787",
            "127.0.0.1:9999",
            "localhost:9999",
            "0.0.0.0:8787",
            "[::1]:8787",
        ] {
            assert!(
                auth()
                    .authorize(Some(host), Some(&format!("Bearer {TOKEN}")))
                    .is_err(),
                "{host} must be rejected"
            );
        }
    }

    #[test]
    fn rejects_a_missing_host() {
        assert!(matches!(
            auth().authorize(None, Some(&format!("Bearer {TOKEN}"))),
            Err(AuthError::BadHost(_))
        ));
    }

    #[test]
    fn rejects_a_wrong_or_missing_token() {
        let a = auth();
        assert!(matches!(
            a.authorize(Some("127.0.0.1:8787"), None),
            Err(AuthError::Missing)
        ));
        assert!(matches!(
            a.authorize(Some("127.0.0.1:8787"), Some("Bearer wrong")),
            Err(AuthError::Invalid)
        ));
        // A bare token with no scheme is not a bearer credential.
        assert!(matches!(
            a.authorize(Some("127.0.0.1:8787"), Some(TOKEN)),
            Err(AuthError::Missing)
        ));
    }

    /// A scheme-prefix trick must not be accepted as a different token.
    #[test]
    fn rejects_a_token_with_a_trailing_prefix() {
        assert!(auth()
            .authorize(Some("127.0.0.1:8787"), Some("Bearer Bearer x"))
            .is_err());
    }

    #[test]
    fn the_auth_never_prints_its_token() {
        let rendered = format!("{:?}", auth());
        assert!(
            !rendered.contains(TOKEN),
            "token leaked in Debug: {rendered}"
        );
    }

    #[test]
    fn tokens_are_fixed_length_and_persisted() {
        let dir = std::env::temp_dir().join(format!("hollow-tok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = load_or_create_token(&dir).unwrap();
        assert_eq!(first.len(), 64);
        let second = load_or_create_token(&dir).unwrap();
        assert_eq!(first, second, "a second call must not rotate the token");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_token_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hollow-tok-perm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        load_or_create_token(&dir).unwrap();
        let mode = std::fs::metadata(token_path(&dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn companion_hosts_admit_only_scoped_bearers_and_reject_wildcards() {
        let a = auth().with_companion_hosts([
            "mac-studio.tailnet.ts.net:8787".to_string(),
            "*".to_string(),
            "*.ts.net".to_string(),
            "bad host/path".to_string(),
        ]);
        assert_eq!(a.companion_hosts(), vec!["mac-studio.tailnet.ts.net:8787"]);

        // Root token and panel host-only checks stay strictly loopback-only.
        let mut root_hdrs = axum::http::HeaderMap::new();
        root_hdrs.insert(
            axum::http::header::HOST,
            "mac-studio.tailnet.ts.net:8787".parse().unwrap(),
        );
        root_hdrs.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {TOKEN}").parse().unwrap(),
        );
        assert!(matches!(
            a.authorize_headers(&root_hdrs),
            Err(AuthError::BadHost(_))
        ));
        assert!(matches!(
            a.authorize_host_headers(&root_hdrs),
            Err(AuthError::BadHost(_))
        ));

        // Scoped hlw_tok_ bearer succeeds on the explicitly allowed companion host.
        let mut scoped_hdrs = axum::http::HeaderMap::new();
        scoped_hdrs.insert(
            axum::http::header::HOST,
            "mac-studio.tailnet.ts.net:8787".parse().unwrap(),
        );
        scoped_hdrs.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer hlw_tok_companion_test".parse().unwrap(),
        );
        assert_eq!(
            a.presented_scoped_bearer(&scoped_hdrs).unwrap(),
            Some("hlw_tok_companion_test")
        );

        // Unlisted hosts remain rejected even with a scoped bearer.
        let mut evil_hdrs = axum::http::HeaderMap::new();
        evil_hdrs.insert(axum::http::header::HOST, "evil.com:8787".parse().unwrap());
        evil_hdrs.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer hlw_tok_companion_test".parse().unwrap(),
        );
        assert!(matches!(
            a.presented_scoped_bearer(&evil_hdrs),
            Err(AuthError::BadHost(_))
        ));
    }

    #[test]
    fn dynamic_tunnel_hosts_add_match_443_and_revoke_immediately() {
        let a = auth();
        let added = a
            .add_companion_host("Hollow-Edge-42.TryCloudflare.com")
            .unwrap();
        assert_eq!(added, "hollow-edge-42.trycloudflare.com");

        // Loopback spoofing and wildcards are rejected.
        assert!(a.add_companion_host("127.0.0.1:8787").is_err());
        assert!(a.add_companion_host("localhost").is_err());
        assert!(a.add_companion_host("*.trycloudflare.com").is_err());

        // Scoped host check accepts both bare HTTPS hostname and explicit :443,
        // while rejecting arbitrary ports like :80 or :8787.
        assert!(a
            .authorize_scoped_host(Some("hollow-edge-42.trycloudflare.com"))
            .is_ok());
        assert!(a
            .authorize_scoped_host(Some("hollow-edge-42.trycloudflare.com:443"))
            .is_ok());
        assert!(a
            .authorize_scoped_host(Some("hollow-edge-42.trycloudflare.com:8787"))
            .is_err());

        // Root loopback check STILL rejects the tunnel host.
        assert!(a
            .authorize_host(Some("hollow-edge-42.trycloudflare.com"))
            .is_err());

        // Revoking immediately blocks subsequent requests.
        assert!(a.remove_companion_host("hollow-edge-42.trycloudflare.com"));
        assert!(a
            .authorize_scoped_host(Some("hollow-edge-42.trycloudflare.com"))
            .is_err());
        assert!(a.companion_hosts().is_empty());
    }
}
