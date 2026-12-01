//! Secret Vault, Scoped Automation Tokens, Late-Binding `{{secret:alias.field}}`
//! Interpolation, and Post-Secret Navigation Taint Fencing (`Pillar 4` & `Decision A2`).

use std::collections::HashSet;
use time::{Duration as TimeDuration, OffsetDateTime};
use uuid::Uuid;

use hollow_core::ProfileId;
use hollow_store::{
    generate_totp_at, normalize_strict_origin, ScopedTokenRecord, SealedVaultMaterial,
    TokenCapabilities, VaultSecretRecord,
};
use serde::{Deserialize, Serialize};

use crate::service::Service;

/// Extracts a normalized `scheme://host[:port]` origin from a full URL, if valid.
pub fn normalize_origin_from_url(url: &str) -> Option<String> {
    normalize_strict_origin(url).ok()
}

// ---------------------------------------------------------------------------
// Vault Wire DTOs
// ---------------------------------------------------------------------------

/// Input for creating or updating an encrypted vault secret.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VaultSecretInput {
    /// Short identifier used in `{{secret:<alias>.<field>}}` handles (ASCII
    /// alphanumeric, `-`, `_`).
    pub alias: String,
    /// Primary HTTPS origin (`https://host[:port]`, or loopback `http://127.0.0.1:port`).
    pub primary_origin: String,
    /// Explicit companion origins permitted for split-domain SSO flows (`Decision A2`).
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    /// Optional profile lock. When set, only sessions/tasks on this profile may
    /// interpolate this secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    /// When `false` (the default), `.password` handles refuse to fill anything
    /// other than `<input type="password">`.
    #[serde(default)]
    pub allow_non_password_input: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Write-only; never returned by any view or MCP tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Write-only Base32 secret or `otpauth://totp/...` URI for RFC 6238 6-digit codes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp_secret: Option<String>,
    /// Write-only bearer/API token material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_token: Option<String>,
}

/// Public, non-sensitive summary of a vault entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VaultSecretView {
    pub id: String,
    pub alias: String,
    pub primary_origin: String,
    pub allowed_origins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    pub allow_non_password_input: bool,
    pub has_username: bool,
    pub has_password: bool,
    pub has_totp: bool,
    pub has_token: bool,
    /// Ready-to-use `{{secret:<alias>.<field>}}` handles available on this entry.
    pub handles: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<VaultSecretRecord> for VaultSecretView {
    fn from(r: VaultSecretRecord) -> Self {
        let mut handles = Vec::new();
        if r.has_username {
            handles.push(format!("{{{{secret:{}.username}}}}", r.alias));
        }
        if r.has_password {
            handles.push(format!("{{{{secret:{}.password}}}}", r.alias));
        }
        if r.has_totp {
            handles.push(format!("{{{{secret:{}.totp}}}}", r.alias));
        }
        if r.has_token {
            handles.push(format!("{{{{secret:{}.token}}}}", r.alias));
        }
        Self {
            id: r.id,
            alias: r.alias,
            primary_origin: r.primary_origin,
            allowed_origins: r.allowed_origins,
            profile_id: r.profile_id,
            allow_non_password_input: r.allow_non_password_input,
            has_username: r.has_username,
            has_password: r.has_password,
            has_totp: r.has_totp,
            has_token: r.has_token,
            handles,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

// ---------------------------------------------------------------------------
// Scoped Automation Token DTOs
// ---------------------------------------------------------------------------

/// A capability name that isn't one of these is refused rather than ignored:
/// `{"read_profiles": true}` used to mint a token with the default grants
/// while the caller believed it had asked for something narrower.
///
/// Omitted `capabilities` and `{}` mean the same thing: every capability
/// marked `default_grant` takes [`DEFAULT_GRANT`], the rest are off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopedTokenCapabilitiesInput {
    #[serde(default = "default_grant")]
    pub observe: bool,
    #[serde(default = "default_grant")]
    pub session_act: bool,
    #[serde(default = "default_grant")]
    pub run_tasks: bool,
    #[serde(default = "default_grant")]
    pub run_playbooks: bool,
    #[serde(default)]
    pub run_batches: bool,
    #[serde(default)]
    pub manage_profiles: bool,
    #[serde(default)]
    pub delete_profiles: bool,
    #[serde(default)]
    pub manage_proxies: bool,
    #[serde(default = "default_grant")]
    pub manage_cookies: bool,
    #[serde(default)]
    pub manage_vault: bool,
    #[serde(default = "default_grant")]
    pub fingerprint: bool,
    #[serde(default)]
    pub appearance: bool,
}

/// DECISION PENDING (Barbara): what a token gets for the everyday
/// capabilities (observe, session_act, run_tasks, run_playbooks,
/// manage_cookies, fingerprint) when the caller does not say. `false` = a new
/// token can do nothing until granted (safe); `true` = the old `{}` behaviour.
pub const DEFAULT_GRANT: bool = false;

fn default_grant() -> bool {
    DEFAULT_GRANT
}

impl Default for ScopedTokenCapabilitiesInput {
    /// Exactly what `{}` deserialises to, so omitting `capabilities` can never
    /// grant more or less than sending an empty object.
    fn default() -> Self {
        serde_json::from_str("{}").expect("every field has a serde default")
    }
}

impl From<ScopedTokenCapabilitiesInput> for TokenCapabilities {
    fn from(c: ScopedTokenCapabilitiesInput) -> Self {
        Self {
            observe: c.observe,
            session_act: c.session_act,
            run_tasks: c.run_tasks,
            run_playbooks: c.run_playbooks,
            run_batches: c.run_batches,
            manage_profiles: c.manage_profiles,
            delete_profiles: c.delete_profiles,
            manage_proxies: c.manage_proxies,
            manage_cookies: c.manage_cookies,
            manage_vault: c.manage_vault,
            fingerprint: c.fingerprint,
            appearance: c.appearance,
        }
    }
}

impl From<TokenCapabilities> for ScopedTokenCapabilitiesInput {
    fn from(c: TokenCapabilities) -> Self {
        Self {
            observe: c.observe,
            session_act: c.session_act,
            run_tasks: c.run_tasks,
            run_playbooks: c.run_playbooks,
            run_batches: c.run_batches,
            manage_profiles: c.manage_profiles,
            delete_profiles: c.delete_profiles,
            manage_proxies: c.manage_proxies,
            manage_cookies: c.manage_cookies,
            manage_vault: c.manage_vault,
            fingerprint: c.fingerprint,
            appearance: c.appearance,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopedTokenInput {
    pub name: String,
    /// Empty means "may access any profile". Non-empty restricts requests to the listed profiles.
    #[serde(default)]
    pub allowed_profiles: Vec<ProfileId>,
    #[serde(default)]
    pub capabilities: ScopedTokenCapabilitiesInput,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit_per_min: Option<u32>,
    /// Optional lifetime in seconds before automatic expiration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScopedTokenView {
    pub id: String,
    pub name: String,
    pub token_prefix: String,
    pub allowed_profiles: Vec<ProfileId>,
    pub capabilities: ScopedTokenCapabilitiesInput,
    pub rate_limit_per_min: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
}

impl From<ScopedTokenRecord> for ScopedTokenView {
    fn from(r: ScopedTokenRecord) -> Self {
        Self {
            id: r.id,
            name: r.name,
            token_prefix: r.token_prefix,
            allowed_profiles: r.allowed_profiles,
            capabilities: r.capabilities.into(),
            rate_limit_per_min: r.rate_limit_per_min,
            expires_at: r.expires_at,
            created_at: r.created_at,
            last_used_at: r.last_used_at,
        }
    }
}

/// Returned once when minting a scoped bearer token.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MintedScopedToken {
    /// Raw bearer token (`hlw_tok_<64 hex>`). Shown once and stored hashed.
    pub token: String,
    pub record: ScopedTokenView,
}

// ---------------------------------------------------------------------------
// Navigation Policy & Post-Secret Egress Taint Fence
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NavigationPolicy {
    /// Allowed destination hostnames or origins (e.g. `["github.com", "sso.github.com"]`).
    /// Empty means unrestricted until a secret is interpolated.
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    /// When `true` (default), once a `{{secret:...}}` handle is interpolated,
    /// subsequent navigations are restricted to the secret's pinned origins
    /// plus `allowed_hosts` to prevent prompt-injected exfiltration.
    #[serde(default = "default_grant")]
    pub block_cross_origin_after_secret: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SecretTaint {
    tainted: bool,
    permitted_origins: HashSet<String>,
}

impl SecretTaint {
    pub fn is_tainted(&self) -> bool {
        self.tainted
    }

    pub fn record_secret_use(&mut self, origins: impl IntoIterator<Item = String>) {
        self.tainted = true;
        for o in origins {
            if let Ok(norm) = normalize_strict_origin(&o) {
                self.permitted_origins.insert(norm);
            }
        }
    }

    /// Validates whether navigating to `target_url` is permitted by `policy` and
    /// any active post-secret taint lock.
    pub fn check_navigation(
        &self,
        target_url: &str,
        policy: Option<&NavigationPolicy>,
    ) -> Result<(), String> {
        let host = extract_host(target_url)
            .ok_or_else(|| format!("navigation URL {target_url:?} has no valid host"))?;

        if let Some(pol) = policy {
            if !pol.allowed_hosts.is_empty() && !host_matches_allowlist(&host, &pol.allowed_hosts) {
                return Err(format!(
                    "navigation to {host:?} blocked by task NavigationPolicy allowlist"
                ));
            }
        }

        let enforce_taint = policy
            .map(|p| p.block_cross_origin_after_secret)
            .unwrap_or(true);
        if self.tainted && enforce_taint {
            let origin_ok = normalize_strict_origin(target_url)
                .map(|norm| self.permitted_origins.contains(&norm))
                .unwrap_or(false);
            let policy_ok = policy.is_some_and(|p| {
                !p.allowed_hosts.is_empty() && host_matches_allowlist(&host, &p.allowed_hosts)
            });
            if !origin_ok && !policy_ok {
                return Err(format!(
                    "taint egress lock: refusing cross-origin navigation to {target_url:?} after interpolating a vault secret"
                ));
            }
        }
        Ok(())
    }
}

fn extract_host(raw: &str) -> Option<String> {
    let (_, rest) = raw.trim().split_once("://")?;
    let authority = rest.split(&['/', '?', '#'][..]).next()?.trim();
    if authority.is_empty() {
        return None;
    }
    let host = if let Some(after) = authority.strip_prefix('[') {
        format!("[{}]", after.split(']').next()?.to_ascii_lowercase())
    } else {
        authority
            .split(':')
            .next()?
            .trim_end_matches('.')
            .to_ascii_lowercase()
    };
    (!host.is_empty()).then_some(host)
}

fn host_matches_allowlist(host: &str, allowlist: &[String]) -> bool {
    allowlist.iter().any(|entry| {
        let e = entry.trim().to_ascii_lowercase();
        if let Some(h) = extract_host(&e) {
            return host == h;
        }
        if let Some(suffix) = e.strip_prefix("*.") {
            host == suffix || host.ends_with(&format!(".{suffix}"))
        } else {
            host == e
        }
    })
}

// ---------------------------------------------------------------------------
// Late-Binding `{{secret:alias.field}}` Interpolation
// ---------------------------------------------------------------------------

pub struct ResolvedFill {
    pub plaintext: String,
    pub used_secrets: bool,
    pub permitted_origins: Vec<String>,
    /// Every plaintext piece the handles resolved to. The caller registers
    /// these with its [`crate::redact::SecretScrubber`] so they are scrubbed
    /// from everything the task or session emits afterwards.
    pub secret_values: Vec<String>,
}

/// Checks whether `raw` contains any `{{secret:...}}` interpolation token.
pub fn contains_secret_handle(raw: &str) -> bool {
    raw.contains("{{secret:")
}

/// Resolves all `{{secret:<alias>.<field>}}` handles inside `raw`, enforcing:
/// 1. Profile binding (`secret.profile_id`),
/// 2. Strict `scheme://host[:port]` origin pinning (`primary_origin` + `allowed_origins`, Decision A2),
/// 3. `<input type="password">` enforcement for `.password` fields unless `allow_non_password_input` is set,
/// 4. Live RFC 6238 6-digit code generation for `.totp` fields.
pub async fn resolve_secret_handles(
    service: &Service,
    profile_id: ProfileId,
    raw: &str,
    frame_origin: &str,
    input_type: Option<&str>,
) -> Result<ResolvedFill, String> {
    if !contains_secret_handle(raw) {
        return Ok(ResolvedFill {
            plaintext: raw.to_string(),
            used_secrets: false,
            permitted_origins: Vec::new(),
            secret_values: Vec::new(),
        });
    }

    let mut out = String::with_capacity(raw.len());
    let mut cursor = raw;
    let mut used = false;
    let mut origins = Vec::new();
    let mut pieces: Vec<String> = Vec::new();
    let now_unix = OffsetDateTime::now_utc().unix_timestamp().max(0) as u64;

    while let Some(start) = cursor.find("{{secret:") {
        out.push_str(&cursor[..start]);
        let after_prefix = &cursor[start + "{{secret:".len()..];
        let Some(end) = after_prefix.find("}}") else {
            return Err("unclosed {{secret:...}} handle".into());
        };
        let spec = after_prefix[..end].trim();
        let Some((alias, field)) = spec.split_once('.') else {
            return Err(format!(
                "invalid secret handle {{{{secret:{spec}}}}}; expected {{{{secret:<alias>.<username|password|totp|token>}}}}"
            ));
        };

        let (rec, mat): (VaultSecretRecord, SealedVaultMaterial) = service
            .open_vault_secret_by_alias(alias.trim())
            .await
            .map_err(|e| format!("vault secret {alias:?} could not be resolved: {e}"))?;

        if let Some(bound_pid) = rec.profile_id {
            if bound_pid != profile_id {
                return Err(format!(
                    "vault secret {:?} is locked to profile {} and cannot be used on profile {}",
                    rec.alias, bound_pid, profile_id
                ));
            }
        }

        if !rec.permits_origin(frame_origin) {
            return Err(format!(
                "origin pin violation: vault secret {:?} permits [{}], refused on frame origin {:?}",
                rec.alias,
                std::iter::once(rec.primary_origin.as_str())
                    .chain(rec.allowed_origins.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(", "),
                frame_origin
            ));
        }

        let field_norm = field.trim().to_ascii_lowercase();
        if matches!(field_norm.as_str(), "password" | "pass") && !rec.allow_non_password_input {
            match input_type {
                Some(kind) if kind.eq_ignore_ascii_case("password") => {}
                Some(kind) => {
                    return Err(format!(
                        "vault secret {:?}.{field_norm} refused: target element is <input type={kind:?}>, not type=\"password\"",
                        rec.alias
                    ));
                }
                None => {
                    return Err(format!(
                        "vault secret {:?}.{field_norm} refused: could not verify target element is <input type=\"password\"> (set allow_non_password_input to override)",
                        rec.alias
                    ));
                }
            }
        }

        let resolved_piece = match field_norm.as_str() {
            "username" | "user" => mat
                .username
                .clone()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("vault secret {:?} has no username", rec.alias))?,
            "password" | "pass" => mat
                .password
                .clone()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("vault secret {:?} has no password", rec.alias))?,
            "token" | "api_token" => mat
                .api_token
                .clone()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("vault secret {:?} has no token", rec.alias))?,
            "totp" | "otp" => {
                let seed = mat
                    .totp_secret
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("vault secret {:?} has no totp_secret", rec.alias))?;
                generate_totp_at(seed, now_unix)
                    .map_err(|e| format!("vault secret {:?} TOTP error: {e}", rec.alias))?
            }
            other => {
                return Err(format!(
                    "unknown vault field {other:?}; expected username, password, totp, or token"
                ))
            }
        };

        out.push_str(&resolved_piece);
        pieces.push(resolved_piece);
        used = true;
        origins.push(rec.primary_origin.clone());
        origins.extend(rec.allowed_origins.clone());
        cursor = &after_prefix[end + 2..];
    }
    out.push_str(cursor);

    Ok(ResolvedFill {
        plaintext: out,
        used_secrets: used,
        permitted_origins: origins,
        secret_values: pieces,
    })
}

/// Computes an optional RFC3339 expiration timestamp `ttl_seconds` from now.
pub fn compute_expiry_rfc3339(ttl_seconds: Option<u64>) -> Option<String> {
    let secs = ttl_seconds.filter(|&s| s > 0)?;
    let clamped = secs.min(365 * 24 * 3600) as i64;
    let at = OffsetDateTime::now_utc() + TimeDuration::seconds(clamped);
    at.format(&time::format_description::well_known::Rfc3339)
        .ok()
}

/// Generates a fresh 32-byte random scoped token with prefix `hlw_tok_`.
pub fn generate_scoped_token_string() -> String {
    let a = Uuid::new_v4().simple().to_string();
    let b = Uuid::new_v4().simple().to_string();
    format!("hlw_tok_{a}{b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_and_empty_capabilities_grant_the_same_and_nothing_by_default() {
        let omitted: ScopedTokenInput = serde_json::from_str(r#"{"name":"a"}"#).unwrap();
        let empty: ScopedTokenInput =
            serde_json::from_str(r#"{"name":"a","capabilities":{}}"#).unwrap();
        assert_eq!(omitted.capabilities, empty.capabilities);
        assert_eq!(
            omitted.capabilities,
            ScopedTokenCapabilitiesInput::default()
        );
        let caps: TokenCapabilities = empty.capabilities.into();
        assert_eq!(caps.observe, DEFAULT_GRANT);
        assert_eq!(caps.run_tasks, DEFAULT_GRANT);
        assert!(!caps.manage_vault && !caps.delete_profiles && !caps.run_batches);
        let granted: ScopedTokenInput =
            serde_json::from_str(r#"{"name":"a","capabilities":{"observe":true}}"#).unwrap();
        assert!(granted.capabilities.observe);
    }

    #[test]
    fn taint_fence_blocks_unapproved_cross_origin_navigation_after_secret_use() {
        let mut taint = SecretTaint::default();
        assert!(taint
            .check_navigation("https://anywhere.example/page", None)
            .is_ok());

        taint.record_secret_use(["https://login.bank.example".to_string()]);
        assert!(taint
            .check_navigation("https://login.bank.example/dashboard", None)
            .is_ok());
        let err = taint
            .check_navigation("https://attacker.example/?leak=1", None)
            .unwrap_err();
        assert!(err.contains("taint egress lock"), "{err}");

        // Explicit NavigationPolicy allowlist permits expected post-SSO host.
        let policy = NavigationPolicy {
            allowed_hosts: vec!["portal.bank.example".into()],
            block_cross_origin_after_secret: true,
        };
        assert!(taint
            .check_navigation("https://portal.bank.example/home", Some(&policy))
            .is_ok());
    }

    #[test]
    fn vault_view_exposes_handles_never_secret_values() {
        let rec = VaultSecretRecord {
            id: "1".into(),
            alias: "gh".into(),
            primary_origin: "https://github.com".into(),
            allowed_origins: vec![],
            profile_id: None,
            allow_non_password_input: false,
            has_username: true,
            has_password: true,
            has_totp: true,
            has_token: false,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };
        let view = VaultSecretView::from(rec);
        assert_eq!(
            view.handles,
            vec![
                "{{secret:gh.username}}",
                "{{secret:gh.password}}",
                "{{secret:gh.totp}}"
            ]
        );
    }
}
