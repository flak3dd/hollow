//! Geo identity persistence.
//!
//! Schema table `identities` already exists; this module owns the CRUD.
//! Profiles reference identities by id, so deletes refuse while a profile
//! still points at the row — the same rule as proxies, for the same reason: a
//! dangling id would silently drop geo state at launch.

use crate::StoreError;
use hollow_core::{ClaimedOs, GeoIdentity, IdentityId, ProfileId};
use rusqlite::{params, Connection};

pub struct IdentityStore<'a> {
    conn: &'a Connection,
}

impl<'a> IdentityStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(&self, identity: &GeoIdentity) -> Result<(), StoreError> {
        identity.validate()?;
        let languages =
            serde_json::to_string(&identity.languages).map_err(|e| StoreError::CorruptRow {
                id: identity.id.to_string(),
                message: format!("could not serialise languages: {e}"),
            })?;
        self.conn.execute(
            "INSERT INTO identities (
                id, timezone, timezone_offset_minutes, language, languages,
                latitude, longitude, accuracy_metres, claimed_os
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                timezone=excluded.timezone,
                timezone_offset_minutes=excluded.timezone_offset_minutes,
                language=excluded.language,
                languages=excluded.languages,
                latitude=excluded.latitude,
                longitude=excluded.longitude,
                accuracy_metres=excluded.accuracy_metres,
                claimed_os=excluded.claimed_os",
            params![
                identity.id.to_string(),
                identity.timezone,
                identity.timezone_offset_minutes,
                identity.language,
                languages,
                identity.latitude,
                identity.longitude,
                identity.accuracy_metres as i64,
                claimed_os_str(identity.claimed_os),
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &IdentityId) -> Result<GeoIdentity, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, timezone, timezone_offset_minutes, language, languages,
                    latitude, longitude, accuracy_metres, claimed_os
             FROM identities WHERE id = ?1",
        )?;
        let mut rows = stmt.query([id.to_string()])?;
        let Some(row) = rows.next()? else {
            return Err(StoreError::RowNotFound(id.to_string()));
        };
        Ok(row_to_identity(row)?)
    }

    pub fn list(&self) -> Result<Vec<GeoIdentity>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, timezone, timezone_offset_minutes, language, languages,
                    latitude, longitude, accuracy_metres, claimed_os
             FROM identities ORDER BY timezone COLLATE NOCASE, language COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], row_to_identity)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Deletes an identity. Refuses while any profile still references it.
    pub fn delete(&self, id: &IdentityId) -> Result<(), StoreError> {
        let refs = self.referencing_profiles(id)?;
        if !refs.is_empty() {
            return Err(StoreError::StillReferenced {
                kind: "identity",
                id: id.to_string(),
                count: refs.len(),
            });
        }
        let gone = self
            .conn
            .execute("DELETE FROM identities WHERE id = ?1", [id.to_string()])?;
        if gone == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    pub fn referencing_profiles(&self, id: &IdentityId) -> Result<Vec<ProfileId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM profiles WHERE identity_id = ?1")?;
        let rows = stmt.query_map([id.to_string()], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(ProfileId::from_uuid(
                uuid::Uuid::parse_str(&r?).expect("profile id in profiles.id is valid"),
            ));
        }
        Ok(out)
    }
}

fn claimed_os_str(os: ClaimedOs) -> &'static str {
    match os {
        ClaimedOs::Macos => "macos",
        ClaimedOs::Windows => "windows",
        ClaimedOs::Linux => "linux",
    }
}

fn parse_claimed_os(s: &str) -> Result<ClaimedOs, rusqlite::Error> {
    match s {
        "macos" => Ok(ClaimedOs::Macos),
        "windows" => Ok(ClaimedOs::Windows),
        "linux" => Ok(ClaimedOs::Linux),
        other => Err(rusqlite::Error::FromSqlConversionFailure(
            8,
            rusqlite::types::Type::Text,
            format!("unknown claimed_os {other:?}").into(),
        )),
    }
}

fn parse_id_uuid(s: &str, col: usize) -> Result<uuid::Uuid, rusqlite::Error> {
    uuid::Uuid::parse_str(s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, e.into())
    })
}

fn row_to_identity(row: &rusqlite::Row<'_>) -> Result<GeoIdentity, rusqlite::Error> {
    let id_str: String = row.get(0)?;
    let id = IdentityId::from_uuid(parse_id_uuid(&id_str, 0)?);
    let languages_raw: String = row.get(4)?;
    let languages: Vec<String> = match serde_json::from_str(&languages_raw) {
        Ok(v) => v,
        Err(_) => {
            // Older or hand-edited rows may hold a bare language tag.
            if languages_raw.is_empty() {
                Vec::new()
            } else {
                vec![languages_raw]
            }
        }
    };
    let claimed = parse_claimed_os(&row.get::<_, String>(8)?)?;
    Ok(GeoIdentity {
        id,
        timezone: row.get(1)?,
        timezone_offset_minutes: row.get(2)?,
        language: row.get(3)?,
        languages,
        latitude: row.get(5)?,
        longitude: row.get(6)?,
        accuracy_metres: row.get::<_, i64>(7)? as u32,
        claimed_os: claimed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_in_memory, test_secrets, upsert_profile};
    use hollow_core::Profile;

    #[test]
    fn identity_round_trips() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = IdentityStore::new(&conn);
        let mut id = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8136, 144.9631);
        id.timezone_offset_minutes = 600;
        id.languages = vec!["en-AU".into(), "en".into()];
        id.accuracy_metres = 50;
        id.claimed_os = ClaimedOs::Macos;
        store.upsert(&id).unwrap();

        let got = store.get(&id.id).unwrap();
        assert_eq!(got, id);

        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0], id);

        store.delete(&id.id).unwrap();
        assert!(matches!(store.get(&id.id), Err(StoreError::RowNotFound(_))));
    }

    #[test]
    fn identity_upsert_updates_in_place() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = IdentityStore::new(&conn);
        let mut id = GeoIdentity::new("UTC", "en", 0.0, 0.0);
        store.upsert(&id).unwrap();
        id.timezone = "Europe/Berlin".into();
        id.language = "de-DE".into();
        id.languages = vec!["de-DE".into()];
        id.latitude = 52.52;
        id.longitude = 13.405;
        store.upsert(&id).unwrap();
        let got = store.get(&id.id).unwrap();
        assert_eq!(got.timezone, "Europe/Berlin");
        assert_eq!(got.language, "de-DE");
        assert!((got.latitude - 52.52).abs() < 1e-9);
    }

    #[test]
    fn blank_timezone_is_rejected_on_write() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = IdentityStore::new(&conn);
        let id = GeoIdentity {
            timezone: String::new(),
            ..Default::default()
        };
        assert!(store.upsert(&id).is_err());
    }

    #[test]
    fn profile_can_attach_identity() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let identities = IdentityStore::new(&conn);

        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8, 144.9);
        identities.upsert(&identity).unwrap();

        let mut profile = Profile::new("attached".into()).unwrap();
        profile.identity_id = Some(identity.id);
        upsert_profile(&conn, &profile).unwrap();

        let back = crate::get_profile(&conn, &profile.id).unwrap();
        assert_eq!(back.identity_id, Some(identity.id));

        assert_eq!(
            identities.referencing_profiles(&identity.id).unwrap(),
            vec![profile.id]
        );
    }

    #[test]
    fn delete_identity_refuses_while_profile_references() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let identities = IdentityStore::new(&conn);

        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8, 144.9);
        identities.upsert(&identity).unwrap();

        let mut profile = Profile::new("uses-identity".into()).unwrap();
        profile.identity_id = Some(identity.id);
        upsert_profile(&conn, &profile).unwrap();

        let err = identities.delete(&identity.id).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::StillReferenced {
                    kind: "identity",
                    count: 1,
                    ..
                }
            ),
            "expected StillReferenced, got {err:?}"
        );
        // Row must still be readable after the refused delete.
        assert_eq!(identities.get(&identity.id).unwrap(), identity);
    }

    #[test]
    fn delete_succeeds_after_profile_detaches() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let identities = IdentityStore::new(&conn);

        let identity = GeoIdentity::new("UTC", "en", 0.0, 0.0);
        identities.upsert(&identity).unwrap();

        let mut profile = Profile::new("detach-me".into()).unwrap();
        profile.identity_id = Some(identity.id);
        upsert_profile(&conn, &profile).unwrap();

        profile.identity_id = None;
        upsert_profile(&conn, &profile).unwrap();

        identities.delete(&identity.id).unwrap();
        assert!(matches!(
            identities.get(&identity.id),
            Err(StoreError::RowNotFound(_))
        ));
    }
}
