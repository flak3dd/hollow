//! Proxy persistence.
//!
//! # Credentials
//!
//! Credentials are sealed before they reach SQLite and never stored in the
//! clear. They live in a single `credentials` column as a `v1:` blob, bound to
//! the proxy's id as associated data, so a sealed password cannot be moved to
//! another row.
//!
//! Two properties of the read paths are load-bearing and easy to lose:
//!
//! * Summary reads (`list`, `get_summary`) select columns that do not include
//!   `credentials`. They do not decrypt, and they do not merely strip the
//!   secret afterwards. A password that is loaded and then dropped has already
//!   been exposed to the process.
//! * Only `get_with_credentials` decrypts, and it says so in its name.
//!
//! Migrations to a key are impossible: a sealed row that cannot be opened is
//! lost, and there is no recovery short of re-entering every password. That is
//! why the key is supplied at open time and is not generated behind the
//! caller's back.

use crate::{SecretBox, StoreError};
use hollow_core::proxy::ProxyKind;
use hollow_core::{ProxyConfig, ProxyCredentials, ProxyId};
use rusqlite::{params, Connection};
use std::fmt;

/// Seals a credential pair for a specific proxy row.
pub(crate) fn seal_credentials(
    secrets: &SecretBox,
    id: &str,
    creds: &ProxyCredentials,
) -> Result<String, StoreError> {
    // JSON rather than a delimiter-joined string: a proxy username is allowed
    // to contain any character, so any separator scheme eventually mis-splits.
    let json = serde_json::to_string(creds).expect("ProxyCredentials is always serialisable");
    Ok(secrets.seal(id, &json)?)
}

/// Opens a sealed credential pair.
///
/// `id` must be the id of the row it was read from. A mismatch is a decrypt
/// failure, by design.
pub(crate) fn open_credentials(
    secrets: &SecretBox,
    id: &str,
    sealed: &str,
) -> Result<ProxyCredentials, StoreError> {
    let json = secrets.open(id, sealed)?;
    serde_json::from_str(&json).map_err(|e| StoreError::Proxy {
        id: id.to_string(),
        message: format!("sealed credential is not a valid credential: {e}"),
    })
}

/// A proxy plus whether credentials are present.
///
/// The credentials themselves live in [`StoredProxy::config`] so the type
/// cannot drift out of sync with the row it was read from. `Debug` is
/// redacted, so logging a `StoredProxy` never prints the password.
pub struct StoredProxy {
    pub config: ProxyConfig,
    /// `true` when the row had credentials, `false` when it did not (or when
    /// they were deliberately not loaded).
    pub has_credentials: bool,
}

impl fmt::Debug for StoredProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredProxy")
            .field("config", &self.config)
            .field("has_credentials", &self.has_credentials)
            .finish()
    }
}

/// A proxy read without its credentials.
pub type ProxySummary = ProxyConfig;

pub struct ProxyStore<'a> {
    conn: &'a Connection,
    secrets: &'a SecretBox,
}

impl<'a> ProxyStore<'a> {
    pub fn new(conn: &'a Connection, secrets: &'a SecretBox) -> Self {
        Self { conn, secrets }
    }

    pub fn upsert(&self, p: &ProxyConfig) -> Result<(), StoreError> {
        p.validate()?;
        let id = p.id.to_string();
        // Seal before opening the write, so a crypto failure cannot leave a row
        // updated with its credential silently dropped.
        let sealed = match &p.credentials {
            Some(c) => Some(seal_credentials(self.secrets, &id, c)?),
            None => None,
        };
        self.conn.execute(
            "INSERT INTO proxies (id, name, kind, host, port, credentials,
                                  socks_remote_dns, expected_country, expected_ip)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                 name=excluded.name, kind=excluded.kind, host=excluded.host,
                 port=excluded.port, credentials=excluded.credentials,
                 socks_remote_dns=excluded.socks_remote_dns,
                 expected_country=excluded.expected_country,
                 expected_ip=excluded.expected_ip",
            params![
                id,
                p.name,
                kind_str(p.kind),
                p.host,
                p.port,
                sealed,
                p.socks_remote_dns as i64,
                p.expected_country,
                p.expected_ip,
            ],
        )?;
        Ok(())
    }

    /// Loads a proxy including credentials. Call this only on the launch path.
    pub fn get_with_credentials(&self, id: &ProxyId) -> Result<StoredProxy, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, kind, host, port, credentials,
                    socks_remote_dns, expected_country, expected_ip
             FROM proxies WHERE id = ?1",
        )?;
        let mut rows = stmt.query([id.to_string()])?;
        let Some(row) = rows.next()? else {
            return Err(StoreError::RowNotFound(id.to_string()));
        };
        let id_str = row.get::<_, String>(0)?;
        let sealed = row.get::<_, Option<String>>(5)?;
        // Decrypt here and nowhere else. A failure means the wrong key, or a row
        // from another database, and it propagates rather than being reported
        // as "no credentials" - a proxy that silently lost its password is
        // indistinguishable from one that never had one.
        let credentials = match sealed {
            Some(s) => Some(open_credentials(self.secrets, &id_str, &s)?),
            None => None,
        };
        let has_credentials = credentials.is_some();
        Ok(StoredProxy {
            config: row_to_config(row, credentials)?,
            has_credentials,
        })
    }

    /// Loads a proxy without credentials, for list endpoints.
    ///
    /// Deliberately a separate query rather than a field-strip of
    /// `get_with_credentials`: the summary path must never pull the password
    /// out of the database at all.
    pub fn get_summary(&self, id: &ProxyId) -> Result<ProxySummary, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, kind, host, port,
                    socks_remote_dns, expected_country, expected_ip
             FROM proxies WHERE id = ?1",
        )?;
        let mut rows = stmt.query([id.to_string()])?;
        let Some(row) = rows.next()? else {
            return Err(StoreError::RowNotFound(id.to_string()));
        };
        Ok(row_to_summary(row)?)
    }

    pub fn list(&self) -> Result<Vec<ProxySummary>, StoreError> {
        // Note the absence of username/password: list is a summary path.
        let mut stmt = self.conn.prepare(
            "SELECT id, name, kind, host, port,
                    socks_remote_dns, expected_country, expected_ip
             FROM proxies ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], row_to_summary)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Summaries and whether each row has a stored credential, in one query.
    ///
    /// This selects `credentials IS NOT NULL` rather than the value, so the
    /// sealed blob never enters the calling process at all - not to be
    /// inspected, not to be dropped. A list that loaded each credential to
    /// decide there was nothing to redact would be one refactor away from
    /// leaking them.
    pub fn list_with_credential_flags(&self) -> Result<Vec<(ProxySummary, bool)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, kind, host, port,
                    socks_remote_dns, expected_country, expected_ip,
                    credentials IS NOT NULL
             FROM proxies ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row_to_summary(row)?, row.get::<_, i64>(8)? != 0))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Deletes a proxy, reporting a miss rather than succeeding on a row that
    /// was never there.
    pub fn delete(&self, id: &ProxyId) -> Result<(), StoreError> {
        let gone = self
            .conn
            .execute("DELETE FROM proxies WHERE id = ?1", [id.to_string()])?;
        if gone == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Profiles still referencing this proxy. Blocks deletion rather than
    /// silently leaving profiles with a dangling reference.
    pub fn referencing_profiles(
        &self,
        id: &ProxyId,
    ) -> Result<Vec<hollow_core::ProfileId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM profiles WHERE proxy_id = ?1")?;
        let rows = stmt.query_map([id.to_string()], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(hollow_core::ProfileId::from_uuid(
                uuid::Uuid::parse_str(&r?).expect("profile id in profiles.id is valid"),
            ));
        }
        Ok(out)
    }
}

fn kind_str(k: ProxyKind) -> &'static str {
    match k {
        ProxyKind::Http => "http",
        ProxyKind::Socks5 => "socks5",
        ProxyKind::WireGuard => "wireguard",
    }
}

fn parse_kind(s: &str) -> Result<ProxyKind, rusqlite::Error> {
    use rusqlite::types::Type;
    match s {
        "http" => Ok(ProxyKind::Http),
        "socks5" => Ok(ProxyKind::Socks5),
        "wireguard" => Ok(ProxyKind::WireGuard),
        other => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            Type::Text,
            format!("unknown proxy kind {other:?}").into(),
        )),
    }
}

/// Reads a summary row (no credential columns).
fn row_to_summary(row: &rusqlite::Row<'_>) -> Result<ProxyConfig, rusqlite::Error> {
    Ok(ProxyConfig {
        id: parse_id(&row.get::<_, String>(0)?, 0)?,
        name: row.get(1)?,
        kind: parse_kind(&row.get::<_, String>(2)?)?,
        host: row.get(3)?,
        port: row.get(4)?,
        credentials: None,
        socks_remote_dns: row.get::<_, i64>(5)? != 0,
        expected_country: row.get(6)?,
        expected_ip: row.get(7)?,
    })
}

fn parse_id(s: &str, col: usize) -> Result<ProxyId, rusqlite::Error> {
    uuid::Uuid::parse_str(s)
        .map(ProxyId::from_uuid)
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, e.into())
        })
}

fn row_to_config(
    row: &rusqlite::Row<'_>,
    credentials: Option<ProxyCredentials>,
) -> Result<ProxyConfig, rusqlite::Error> {
    Ok(ProxyConfig {
        id: parse_id(&row.get::<_, String>(0)?, 0)?,
        name: row.get(1)?,
        kind: parse_kind(&row.get::<_, String>(2)?)?,
        host: row.get(3)?,
        port: row.get(4)?,
        credentials,
        socks_remote_dns: row.get::<_, i64>(6)? != 0,
        expected_country: row.get(7)?,
        expected_ip: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_in_memory, test_secrets, CryptoError, MasterKey, SecretBox};
    use hollow_core::{ProxyConfig, ProxyCredentials};

    fn cfg() -> ProxyConfig {
        let mut p = ProxyConfig::new("residential", ProxyKind::Socks5, "proxy.example", 1080);
        p.socks_remote_dns = true;
        p.expected_country = Some("AU".into());
        p.expected_ip = Some("203.0.113.9".into());
        p.with_credentials("user", "hunter2")
    }

    #[test]
    fn round_trip_with_credentials() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = ProxyStore::new(&conn, &secrets);
        let p = cfg();
        store.upsert(&p).unwrap();
        let got = store.get_with_credentials(&p.id).unwrap();
        assert!(got.has_credentials);
        assert_eq!(got.config.credentials.unwrap().password, "hunter2");
        assert!(got.config.socks_remote_dns);
    }

    #[test]
    fn summary_omits_credentials() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = ProxyStore::new(&conn, &secrets);
        let p = cfg();
        store.upsert(&p).unwrap();

        assert!(store.get_summary(&p.id).unwrap().credentials.is_none());
        for listed in store.list().unwrap() {
            assert!(listed.credentials.is_none());
        }
        // Non-secret fields still come through.
        let summary = store.get_summary(&p.id).unwrap();
        assert_eq!(summary.host, "proxy.example");
        assert!(summary.socks_remote_dns);
        assert_eq!(summary.expected_country.as_deref(), Some("AU"));
    }

    #[test]
    fn invalid_proxy_is_rejected_before_write() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = ProxyStore::new(&conn, &secrets);
        let bad = ProxyConfig::new("x", ProxyKind::Http, "", 80);
        assert!(store.upsert(&bad).is_err());
    }

    #[test]
    fn reference_check_sees_profile() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let p = cfg();
        ProxyStore::new(&conn, &secrets).upsert(&p).unwrap();
        let mut profile = hollow_core::Profile::new("a".into()).unwrap();
        profile.proxy_id = Some(p.id);
        crate::upsert_profile(&conn, &profile).unwrap();

        let refs = ProxyStore::new(&conn, &secrets)
            .referencing_profiles(&p.id)
            .unwrap();
        assert_eq!(refs, vec![profile.id]);
    }

    /// Reading a database sealed under a different key must fail loudly.
    ///
    /// The dangerous alternative is reporting "no credentials", which produces a
    /// proxy that authenticates as nobody: the launch succeeds, the upstream
    /// rejects it, and the report blames the proxy rather than the key.
    #[test]
    fn the_wrong_key_is_an_error_not_a_missing_password() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let p = cfg();
        ProxyStore::new(&conn, &secrets).upsert(&p).unwrap();

        let other = SecretBox::new(&MasterKey::from_bytes([99u8; 32]));
        let err = ProxyStore::new(&conn, &other)
            .get_with_credentials(&p.id)
            .unwrap_err();
        assert!(
            matches!(err, StoreError::Crypto(CryptoError::Open)),
            "expected a decrypt failure, got {err:?}"
        );
    }

    /// Someone with write access to the file cannot alter a password without
    /// the key noticing.
    #[test]
    fn editing_the_stored_ciphertext_is_detected() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let p = cfg();
        ProxyStore::new(&conn, &secrets).upsert(&p).unwrap();

        let sealed: String = conn
            .query_row(
                "SELECT credentials FROM proxies WHERE id = ?1",
                [p.id.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        // Flip a hex digit in the middle of the ciphertext.
        let mut chars: Vec<char> = sealed.chars().collect();
        let i = chars.len() / 2;
        chars[i] = if chars[i] == 'a' { 'b' } else { 'a' };
        let edited: String = chars.into_iter().collect();
        conn.execute(
            "UPDATE proxies SET credentials = ?1 WHERE id = ?2",
            rusqlite::params![edited, p.id.to_string()],
        )
        .unwrap();

        let err = ProxyStore::new(&conn, &secrets)
            .get_with_credentials(&p.id)
            .unwrap_err();
        assert!(matches!(err, StoreError::Crypto(CryptoError::Open)));
    }

    /// A sealed value cannot be moved between rows: the proxy id is associated
    /// data, so a copy pasted onto another proxy refuses to open.
    #[test]
    fn a_sealed_password_cannot_be_copied_to_another_proxy() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let good = cfg();
        let mut other = cfg();
        other.id = hollow_core::ProxyId::new();
        other.name = "other".into();
        let store = ProxyStore::new(&conn, &secrets);
        store.upsert(&good).unwrap();
        store.upsert(&other).unwrap();

        let sealed: String = conn
            .query_row(
                "SELECT credentials FROM proxies WHERE id = ?1",
                [good.id.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "UPDATE proxies SET credentials = ?1 WHERE id = ?2",
            rusqlite::params![sealed, other.id.to_string()],
        )
        .unwrap();

        assert!(store.get_with_credentials(&good.id).is_ok());
        assert!(matches!(
            store.get_with_credentials(&other.id).unwrap_err(),
            StoreError::Crypto(CryptoError::Open)
        ));
    }

    /// Overwriting a proxy must re-seal, not merge into a stale blob.
    #[test]
    fn updating_replaces_the_credential() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let mut p = cfg();
        let store = ProxyStore::new(&conn, &secrets);
        store.upsert(&p).unwrap();

        p.credentials = Some(ProxyCredentials {
            username: "alice".into(),
            password: "rotated".into(),
        });
        store.upsert(&p).unwrap();

        let got = store.get_with_credentials(&p.id).unwrap();
        assert_eq!(got.config.credentials.unwrap().password, "rotated");
    }

    /// Clearing credentials must clear the stored blob, not leave the old one
    /// sitting in the row.
    #[test]
    fn clearing_credentials_removes_the_sealed_blob() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let mut p = cfg();
        let store = ProxyStore::new(&conn, &secrets);
        store.upsert(&p).unwrap();

        p.credentials = None;
        store.upsert(&p).unwrap();

        let blob: Option<String> = conn
            .query_row(
                "SELECT credentials FROM proxies WHERE id = ?1",
                [p.id.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert!(blob.is_none(), "the stale sealed blob was left behind");
        assert!(!store.get_with_credentials(&p.id).unwrap().has_credentials);
    }

    /// The flag must reflect the stored blob without the blob being readable
    /// through this path.
    #[test]
    fn list_flags_credentials_without_exposing_them() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = ProxyStore::new(&conn, &secrets);
        let with = cfg();
        store.upsert(&with).unwrap();

        let mut without = cfg();
        without.id = hollow_core::ProxyId::new();
        without.name = "no-creds".into();
        without.credentials = None;
        store.upsert(&without).unwrap();

        let listed = store.list_with_credential_flags().unwrap();
        assert_eq!(listed.len(), 2);
        let flags: Vec<bool> = listed.iter().map(|(_, f)| *f).collect();
        assert!(flags.contains(&true) && flags.contains(&false));
        // The summary itself has no credentials field to leak.
        assert!(listed.iter().all(|(s, _)| s.credentials.is_none()));
    }

    #[test]
    fn delete_removes_row() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = ProxyStore::new(&conn, &secrets);
        let p = cfg();
        store.upsert(&p).unwrap();
        store.delete(&p.id).unwrap();
        assert!(store.list().unwrap().is_empty());
    }
}
