use crate::DomainError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// Identifier for a stored proxy configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProxyId(Uuid);

impl ProxyId {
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

impl Default for ProxyId {
    fn default() -> Self {
        Self::new()
    }
}

/// Serialises as a plain string, matching the `serde(transparent)` above.
///
/// Written out rather than derived because `uuid` 1.26 ships no schemars
/// integration, and a hand-written schema is the only place the two
/// representations can drift apart - hence the test below.
impl JsonSchema for ProxyId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ProxyId".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <String as JsonSchema>::json_schema(generator)
    }
}

impl fmt::Display for ProxyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum ProxyKind {
    /// Plain HTTP CONNECT proxy.
    Http,
    /// SOCKS5, with optional remote DNS resolution.
    Socks5,
    /// WireGuard tunnel managed in-process.
    WireGuard,
}

impl ProxyKind {
    /// Whether traffic is tunnelled at layer 3 (all traffic) or proxied
    /// per-connection at layer 5/7 (only what the browser sends).
    pub fn is_tunnelled(&self) -> bool {
        matches!(self, ProxyKind::WireGuard)
    }
}

/// Credentials for an upstream proxy.
///
/// `Debug` is redacted so these never reach a log line via derived formatting.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyCredentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for ProxyCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyCredentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// A proxy upstream, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxyConfig {
    pub id: ProxyId,
    pub name: String,
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub credentials: Option<ProxyCredentials>,
    /// SOCKS5 only: resolve DNS at the upstream rather than locally. Leaving
    /// this off leaks DNS lookups of the real network to the resolver.
    pub socks_remote_dns: bool,
    /// Expected egress country, used as a cheap precondition check before a
    /// profile is allowed to launch.
    pub expected_country: Option<String>,
    /// Expected egress IP, when the provider guarantees a fixed address.
    pub expected_ip: Option<String>,
}

impl ProxyConfig {
    pub fn new(
        name: impl Into<String>,
        kind: ProxyKind,
        host: impl Into<String>,
        port: u16,
    ) -> Self {
        Self {
            id: ProxyId::new(),
            name: name.into(),
            kind,
            host: host.into(),
            port,
            credentials: None,
            socks_remote_dns: kind == ProxyKind::Socks5,
            expected_country: None,
            expected_ip: None,
        }
    }

    pub fn with_credentials(
        mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        self.credentials = Some(ProxyCredentials {
            username: username.into(),
            password: password.into(),
        });
        self
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        if self.host.trim().is_empty() {
            return Err(DomainError::InvalidProxy {
                id: self.id,
                reason: "host is empty".into(),
            });
        }
        if self
            .host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(DomainError::InvalidProxy {
                id: self.id,
                reason: "host must not contain whitespace or control characters".into(),
            });
        }
        if self.port == 0 {
            return Err(DomainError::InvalidProxy {
                id: self.id,
                reason: "port must be non-zero".into(),
            });
        }
        if self.kind == ProxyKind::WireGuard && self.credentials.is_some() {
            return Err(DomainError::InvalidProxy {
                id: self.id,
                reason: "wireguard does not use username/password".into(),
            });
        }
        if self.kind != ProxyKind::Socks5 && self.socks_remote_dns {
            return Err(DomainError::InvalidProxy {
                id: self.id,
                reason: "socks_remote_dns only applies to socks5".into(),
            });
        }
        Ok(())
    }

    /// Host:port, for logging and display.
    pub fn endpoint(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hand-written schema has to keep agreeing with `serde(transparent)`,
    /// or an MCP client would be told to send an object where a string is wanted.
    #[test]
    fn the_id_schema_matches_how_it_actually_serialises() {
        let id = ProxyId::new();
        let value = serde_json::to_value(id).unwrap();
        assert!(value.is_string(), "expected a bare string, got {value}");

        let schema = schemars::schema_for!(ProxyId);
        let json = serde_json::to_value(&schema).unwrap();
        assert_eq!(
            json["type"], "string",
            "schema says {json}, but the value is a bare string"
        );
    }

    #[test]
    fn empty_host_is_rejected() {
        let p = ProxyConfig::new("x", ProxyKind::Http, "  ", 8080);
        assert!(p.validate().is_err());
    }

    #[test]
    fn zero_port_is_rejected() {
        let p = ProxyConfig::new("x", ProxyKind::Http, "host.example", 0);
        assert!(p.validate().is_err());
    }

    #[test]
    fn socks_remote_dns_only_valid_for_socks() {
        let mut p = ProxyConfig::new("x", ProxyKind::Http, "host.example", 8080);
        p.socks_remote_dns = true;
        assert!(p.validate().is_err());

        p.kind = ProxyKind::Socks5;
        assert!(p.validate().is_ok());
    }

    #[test]
    fn wireguard_rejects_credentials() {
        let p = ProxyConfig::new("wg", ProxyKind::WireGuard, "10.0.0.1", 51820)
            .with_credentials("u", "p");
        assert!(p.validate().is_err());
    }

    #[test]
    fn credentials_are_redacted_in_debug() {
        let p = ProxyConfig::new("x", ProxyKind::Http, "h", 1).with_credentials("user", "hunter2");
        let rendered = format!("{p:?}");
        assert!(!rendered.contains("hunter2"), "password leaked: {rendered}");
        assert!(rendered.contains("redacted"));
    }

    #[test]
    fn only_wireguard_is_tunnelled() {
        assert!(ProxyKind::WireGuard.is_tunnelled());
        assert!(!ProxyKind::Socks5.is_tunnelled());
        assert!(!ProxyKind::Http.is_tunnelled());
    }

    #[test]
    fn socks5_defaults_remote_dns_on_and_host_rejects_crlf() {
        let socks = ProxyConfig::new("s", ProxyKind::Socks5, "proxy.example", 1080);
        assert!(socks.socks_remote_dns);
        assert!(socks.validate().is_ok());

        let bad = ProxyConfig::new("s", ProxyKind::Http, "proxy.example\r\nX: 1", 8080);
        assert!(bad.validate().is_err());
    }
}
