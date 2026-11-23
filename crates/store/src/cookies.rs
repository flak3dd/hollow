//! Cookie imports parked for a profile that is not running.
//!
//! Importing into a stopped browser used to be a conflict: there is no jar to
//! talk to, so the caller was told to launch first. Staging makes it a letter
//! box instead — the import is parsed once, at POST time, and the cookies that
//! survive validation are parked in this table. The next launch drains it over
//! CDP, so the browser comes up with those cookies already in its jar.
//!
//! Two properties are load-bearing and easy to lose:
//!
//! * Accepted cookies are stored as parsed [`Cookie`] values, not as raw text.
//!   Validation happens once, at import time, and the launch hook cannot
//!   disagree with the import response about what was accepted.
//! * Staging is bounded. A stopped profile holds at most
//!   [`MAX_STAGED_IMPORTS_PER_PROFILE`] imports and a newer import evicts the
//!   oldest, so "import while stopped" cannot quietly become a table of
//!   megabytes for profiles that never launch again.

use crate::{parse_ts, ts, SecretBox, StoreError};
use hollow_core::cookie::{Cookie, SkippedCookie};
use hollow_core::ProfileId;
use rusqlite::{params, Connection};
use time::OffsetDateTime;

const SEALED_COOKIE_PREFIX: &str = "sealed:v1:";

/// One parked import: the cookies that survived validation, the lines or
/// entries that did not, and when it was accepted.
#[derive(Debug, Clone)]
pub struct StagedCookieImport {
    /// Validated cookies to hand to the browser at the next launch.
    pub cookies: Vec<Cookie>,
    /// Refusals, so a drained import can be reported the same way a live one
    /// is.
    pub skipped: Vec<SkippedCookie>,
    /// When the import was staged. Informational: the cap makes arrival
    /// order, not age, the thing that decides what survives.
    pub staged_at: OffsetDateTime,
}

/// How many imports a single profile may have parked at once.
///
/// Deliberately small. Staging exists to cover "the profile is off while I
/// paste this jar"; more than a handful of parked imports means the caller
/// keeps importing without ever launching, and the oldest imports are exactly
/// the stalest ones.
pub const MAX_STAGED_IMPORTS_PER_PROFILE: usize = 5;

/// Reads and writes the `cookie_staging` table.
pub struct CookieStagingStore<'a> {
    conn: &'a Connection,
    secrets: Option<&'a SecretBox>,
}

impl<'a> CookieStagingStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            conn,
            secrets: None,
        }
    }

    /// Creates a store that seals cookie payloads at rest with `secrets`
    /// (XChaCha20-Poly1305) while still reading legacy plaintext rows.
    pub fn with_secrets(conn: &'a Connection, secrets: &'a SecretBox) -> Self {
        Self {
            conn,
            secrets: Some(secrets),
        }
    }

    fn cookie_aad(pid: &str) -> String {
        format!("cookie_staging:{pid}")
    }

    fn encode_cookies(&self, pid: &str, raw_json: &str) -> Result<String, StoreError> {
        if let Some(secrets) = self.secrets {
            let sealed = secrets.seal(&Self::cookie_aad(pid), raw_json)?;
            Ok(format!("{SEALED_COOKIE_PREFIX}{sealed}"))
        } else {
            Ok(raw_json.to_string())
        }
    }

    fn decode_cookies(&self, pid: &str, stored: &str) -> Result<Vec<Cookie>, StoreError> {
        let json = if let Some(cipher) = stored.strip_prefix(SEALED_COOKIE_PREFIX) {
            let secrets = self.secrets.ok_or_else(|| StoreError::CorruptRow {
                id: pid.to_string(),
                message: "staged cookies are sealed and require a master key".into(),
            })?;
            secrets.open(&Self::cookie_aad(pid), cipher)?
        } else {
            stored.to_string()
        };
        serde_json::from_str(&json).map_err(|e| StoreError::CorruptRow {
            id: pid.to_string(),
            message: format!("staged cookies is not decodable: {e}"),
        })
    }

    /// Parks one parsed import for a profile, returning its new row id.
    ///
    /// Enforces [`MAX_STAGED_IMPORTS_PER_PROFILE`] by deleting the oldest
    /// imports, so the newest import always survives and the table never grows
    /// past the cap. Staging for a profile the store does not know is a
    /// foreign-key violation that surfaces here, not as a confused read later.
    pub fn stage(
        &self,
        profile_id: &ProfileId,
        cookies: Vec<Cookie>,
        skipped: Vec<SkippedCookie>,
    ) -> Result<u64, StoreError> {
        let pid = profile_id.to_string();
        let cookies_json = serde_json::to_string(&cookies).expect("Cookie is always serialisable");
        let cookies = self.encode_cookies(&pid, &cookies_json)?;
        let skipped =
            serde_json::to_string(&skipped).expect("SkippedCookie is always serialisable");
        let staged_at = ts(OffsetDateTime::now_utc());

        // One transaction around the insert *and* the eviction the cap forces:
        // a crash between them would otherwise leave the profile either one
        // over the cap or short of the import it just accepted.
        self.conn.execute_batch("BEGIN")?;
        match self.stage_in_tx(&pid, &cookies, &skipped, &staged_at) {
            Ok(id) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(id)
            }
            Err(e) => {
                // Leave no transaction dangling behind a failed stage.
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// The insert and the cap eviction, inside the transaction [`Self::stage`]
    /// opened.
    fn stage_in_tx(
        &self,
        pid: &str,
        cookies: &str,
        skipped: &str,
        staged_at: &str,
    ) -> Result<u64, StoreError> {
        self.conn.execute(
            "INSERT INTO cookie_staging (profile_id, cookies, skipped, staged_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![pid, cookies, skipped, staged_at],
        )?;
        let id = self.conn.last_insert_rowid();

        let over: i64 = self.conn.query_row(
            "SELECT COUNT(*) - ?1 FROM cookie_staging WHERE profile_id = ?2",
            params![MAX_STAGED_IMPORTS_PER_PROFILE as i64, pid],
            |r| r.get(0),
        )?;
        if over > 0 {
            self.conn.execute(
                "DELETE FROM cookie_staging WHERE profile_id = ?1 AND id IN (
                     SELECT id FROM cookie_staging WHERE profile_id = ?1
                     ORDER BY id LIMIT ?2
                 )",
                params![pid, over],
            )?;
        }
        Ok(id as u64)
    }

    /// Reads every staged import alongside its row id without deleting it,
    /// allowing callers to acknowledge rows only after CDP injection succeeds.
    pub fn peek_with_ids(
        &self,
        profile_id: &ProfileId,
    ) -> Result<Vec<(i64, StagedCookieImport)>, StoreError> {
        let pid = profile_id.to_string();
        let mut stmt = self.conn.prepare(
            "SELECT id, cookies, skipped, staged_at
             FROM cookie_staging WHERE profile_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([&pid], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let mut staged = Vec::new();
        for row in rows {
            let (id, cookies, skipped, staged_at) = row?;
            let decoded_cookies = self.decode_cookies(&pid, &cookies)?;
            let decoded_skipped =
                serde_json::from_str(&skipped).map_err(|e| StoreError::CorruptRow {
                    id: pid.clone(),
                    message: format!("staged skips is not decodable: {e}"),
                })?;
            staged.push((
                id,
                StagedCookieImport {
                    cookies: decoded_cookies,
                    skipped: decoded_skipped,
                    staged_at: parse_ts(&staged_at),
                },
            ));
        }
        Ok(staged)
    }

    /// Deletes acknowledged staged import row ids for `profile_id`.
    pub fn delete_ids(&self, profile_id: &ProfileId, ids: &[i64]) -> Result<(), StoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        let pid = profile_id.to_string();
        self.conn.execute_batch("BEGIN")?;
        let res = (|| -> Result<(), StoreError> {
            for id in ids {
                self.conn.execute(
                    "DELETE FROM cookie_staging WHERE profile_id = ?1 AND id = ?2",
                    params![&pid, id],
                )?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(())
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Drains every staged import for a profile, oldest first, and forgets
    /// them.
    pub fn take(&self, profile_id: &ProfileId) -> Result<Vec<StagedCookieImport>, StoreError> {
        let pid = profile_id.to_string();
        self.conn.execute_batch("BEGIN")?;
        match self.drain(&pid) {
            Ok(staged) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(staged)
            }
            Err(e) => {
                // Leave no transaction dangling behind a failed take.
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// How many imports are parked for a profile.
    pub fn count(&self, profile_id: &ProfileId) -> Result<u64, StoreError> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cookie_staging
             WHERE profile_id = ?1",
            [profile_id.to_string()],
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    /// The read-and-delete half of [`CookieStagingStore::take`], called inside
    /// that transaction.
    fn drain(&self, pid: &str) -> Result<Vec<StagedCookieImport>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT cookies, skipped, staged_at
             FROM cookie_staging WHERE profile_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([pid], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut staged = Vec::new();
        for row in rows {
            let (cookies, skipped, staged_at) = row?;
            let decoded_cookies = self.decode_cookies(pid, &cookies)?;
            let decoded_skipped =
                serde_json::from_str(&skipped).map_err(|e| StoreError::CorruptRow {
                    id: pid.to_string(),
                    message: format!("staged skips is not decodable: {e}"),
                })?;
            staged.push(StagedCookieImport {
                cookies: decoded_cookies,
                skipped: decoded_skipped,
                staged_at: parse_ts(&staged_at),
            });
        }
        self.conn
            .execute("DELETE FROM cookie_staging WHERE profile_id = ?1", [pid])?;
        Ok(staged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_in_memory, test_secrets, upsert_profile};
    use hollow_core::cookie::SameSite;
    use hollow_core::Profile;

    fn conn() -> Connection {
        open_in_memory(&test_secrets()).unwrap()
    }

    fn a_profile(conn: &Connection) -> ProfileId {
        let p = Profile::new("staging".into()).unwrap();
        upsert_profile(conn, &p).unwrap();
        p.id
    }

    fn cookie(name: &str) -> Cookie {
        Cookie {
            name: name.into(),
            value: "v".into(),
            domain: "example.com".into(),
            path: "/".into(),
            expiration_date: Some(1_735_689_600),
            session: false,
            host_only: true,
            http_only: false,
            secure: false,
            same_site: SameSite::Unspecified,
        }
    }

    /// An import taken from the table must come back exactly as it went in,
    /// oldest first, and the take must consume it.
    #[test]
    fn a_staged_import_round_trips_and_take_consumes_it() {
        let conn = conn();
        let id = a_profile(&conn);
        let store = CookieStagingStore::new(&conn);

        store.stage(&id, vec![cookie("first")], vec![]).unwrap();
        let skipped = vec![SkippedCookie {
            line: Some(4),
            name: Some("broken".into()),
            reason: "empty domain".into(),
        }];
        store
            .stage(&id, vec![cookie("second"), cookie("third")], skipped)
            .unwrap();

        let drained = store.take(&id).unwrap();
        assert_eq!(drained.len(), 2, "both imports should come back");
        assert_eq!(
            drained[0]
                .cookies
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["first"],
            "imports are drained oldest first"
        );
        assert_eq!(
            drained[1]
                .cookies
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["second", "third"]
        );
        assert_eq!(
            drained[1].skipped[0].reason, "empty domain",
            "refusals ride along with the import"
        );
        assert!(drained[0].staged_at <= drained[1].staged_at);

        assert_eq!(store.count(&id).unwrap(), 0, "take must consume");
        assert!(store.take(&id).unwrap().is_empty());
    }

    /// More than the cap parks the newest and evicts the oldest.
    #[test]
    fn staging_past_the_cap_evicts_the_oldest() {
        let conn = conn();
        let id = a_profile(&conn);
        let store = CookieStagingStore::new(&conn);

        for i in 0..(MAX_STAGED_IMPORTS_PER_PROFILE + 1) {
            store
                .stage(&id, vec![cookie(&format!("c{i}"))], vec![])
                .unwrap();
        }

        assert_eq!(
            store.count(&id).unwrap() as usize,
            MAX_STAGED_IMPORTS_PER_PROFILE,
            "the cap must hold"
        );
        let names: Vec<String> = store
            .take(&id)
            .unwrap()
            .into_iter()
            .flat_map(|s| s.cookies.into_iter().map(|c| c.name))
            .collect();
        assert_eq!(
            names.first().map(String::as_str),
            Some("c1"),
            "the oldest import was evicted"
        );
        assert_eq!(
            names.last().map(String::as_str),
            Some("c5"),
            "the newest import survived"
        );
    }

    /// Deleting a profile takes its staged imports with it: a letter box for a
    /// profile that no longer exists is exactly the dangling-reference bug
    /// foreign keys exist to prevent.
    #[test]
    fn deleting_the_profile_takes_its_staged_imports_with_it() {
        let conn = conn();
        let id = a_profile(&conn);
        let store = CookieStagingStore::new(&conn);
        store
            .stage(&id, vec![cookie("kept-for-now")], vec![])
            .unwrap();

        conn.execute("DELETE FROM profiles WHERE id = ?1", [id.to_string()])
            .unwrap();
        assert_eq!(store.count(&id).unwrap(), 0);
    }

    /// A payload this version cannot decode must surface as a named
    /// corrupt-row error, not a panic or a silent empty read.
    #[test]
    fn an_undecodable_payload_is_a_corrupt_row() {
        let conn = conn();
        let id = a_profile(&conn);
        let store = CookieStagingStore::new(&conn);
        store
            .stage(&id, vec![cookie("kept-for-now")], vec![])
            .unwrap();
        conn.execute(
            "UPDATE cookie_staging SET cookies = 'not json' WHERE profile_id = ?1",
            [id.to_string()],
        )
        .unwrap();

        assert!(matches!(
            store.take(&id).unwrap_err(),
            StoreError::CorruptRow { .. }
        ));
    }
}
