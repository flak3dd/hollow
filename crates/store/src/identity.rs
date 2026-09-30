//! Identity and persona persistence.
//!
//! Schema tables already exist (`identities`, `personas`); this module owns the
//! CRUD. Profiles reference both by id, so deletes refuse while a profile still
//! points at the row — the same rule as proxies, for the same reason: a dangling
//! id would silently drop geo/persona state at launch.

use crate::StoreError;
use hollow_core::{
    ClaimedOs, GeoIdentity, IdentityId, Persona, PersonaId, ProfileId,
};
use rusqlite::{params, Connection};
use serde_json::Value as JsonValue;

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

pub struct PersonaStore<'a> {
    conn: &'a Connection,
}

impl<'a> PersonaStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(&self, persona: &Persona) -> Result<(), StoreError> {
        persona.validate()?;
        let fields = serde_json::to_string(&persona.fields).map_err(|e| StoreError::CorruptRow {
            id: persona.id.to_string(),
            message: format!("could not serialise persona fields: {e}"),
        })?;
        self.conn.execute(
            "INSERT INTO personas (id, fields) VALUES (?1,?2)
             ON CONFLICT(id) DO UPDATE SET fields=excluded.fields",
            params![persona.id.to_string(), fields],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &PersonaId) -> Result<Persona, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, fields FROM personas WHERE id = ?1")?;
        let mut rows = stmt.query([id.to_string()])?;
        let Some(row) = rows.next()? else {
            return Err(StoreError::RowNotFound(id.to_string()));
        };
        Ok(row_to_persona(row)?)
    }

    pub fn list(&self) -> Result<Vec<Persona>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, fields FROM personas ORDER BY id")?;
        let rows = stmt.query_map([], row_to_persona)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Deletes a persona. Refuses while any profile still references it.
    pub fn delete(&self, id: &PersonaId) -> Result<(), StoreError> {
        let refs = self.referencing_profiles(id)?;
        if !refs.is_empty() {
            return Err(StoreError::StillReferenced {
                kind: "persona",
                id: id.to_string(),
                count: refs.len(),
            });
        }
        let gone = self
            .conn
            .execute("DELETE FROM personas WHERE id = ?1", [id.to_string()])?;
        if gone == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    pub fn referencing_profiles(&self, id: &PersonaId) -> Result<Vec<ProfileId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM profiles WHERE persona_id = ?1")?;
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

fn row_to_persona(row: &rusqlite::Row<'_>) -> Result<Persona, rusqlite::Error> {
    let id_str: String = row.get(0)?;
    let id = PersonaId::from_uuid(parse_id_uuid(&id_str, 0)?);
    let fields_raw: String = row.get(1)?;
    let fields: std::collections::BTreeMap<String, String> =
        match serde_json::from_str::<JsonValue>(&fields_raw) {
            Ok(JsonValue::Object(map)) => map
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                .collect(),
            Ok(_) | Err(_) => std::collections::BTreeMap::new(),
        };
    Ok(Persona { id, fields })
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
        assert!(matches!(
            store.get(&id.id),
            Err(StoreError::RowNotFound(_))
        ));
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
    fn persona_round_trips() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = PersonaStore::new(&conn);
        let p = Persona::new()
            .with_field("email", "noah@example.com")
            .with_field("phone", "+61 400 000 000")
            .with_field("birth_date", "2000-03-07");
        store.upsert(&p).unwrap();
        let got = store.get(&p.id).unwrap();
        assert_eq!(got, p);
        assert_eq!(store.list().unwrap().len(), 1);
        store.delete(&p.id).unwrap();
        assert!(matches!(
            store.get(&p.id),
            Err(StoreError::RowNotFound(_))
        ));
    }

    #[test]
    fn invalid_persona_email_is_rejected() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = PersonaStore::new(&conn);
        let p = Persona::new().with_field("email", "not-an-email");
        assert!(store.upsert(&p).is_err());
    }

    #[test]
    fn profile_can_attach_identity_and_persona() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let identities = IdentityStore::new(&conn);
        let personas = PersonaStore::new(&conn);

        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8, 144.9);
        identities.upsert(&identity).unwrap();
        let persona = Persona::new().with_field("email", "a@b.co");
        personas.upsert(&persona).unwrap();

        let mut profile = Profile::new("attached".into()).unwrap();
        profile.identity_id = Some(identity.id);
        profile.persona_id = Some(persona.id);
        upsert_profile(&conn, &profile).unwrap();

        let back = crate::get_profile(&conn, &profile.id).unwrap();
        assert_eq!(back.identity_id, Some(identity.id));
        assert_eq!(back.persona_id, Some(persona.id));

        assert_eq!(
            identities.referencing_profiles(&identity.id).unwrap(),
            vec![profile.id]
        );
        assert_eq!(
            personas.referencing_profiles(&persona.id).unwrap(),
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
    fn delete_persona_refuses_while_profile_references() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let personas = PersonaStore::new(&conn);

        let persona = Persona::new().with_field("email", "a@b.co");
        personas.upsert(&persona).unwrap();

        let mut profile = Profile::new("uses-persona".into()).unwrap();
        profile.persona_id = Some(persona.id);
        upsert_profile(&conn, &profile).unwrap();

        let err = personas.delete(&persona.id).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::StillReferenced {
                    kind: "persona",
                    count: 1,
                    ..
                }
            ),
            "expected StillReferenced, got {err:?}"
        );
        assert_eq!(personas.get(&persona.id).unwrap(), persona);
    }

    #[test]
    fn delete_succeeds_after_profile_detaches() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let identities = IdentityStore::new(&conn);
        let personas = PersonaStore::new(&conn);

        let identity = GeoIdentity::new("UTC", "en", 0.0, 0.0);
        identities.upsert(&identity).unwrap();
        let persona = Persona::new().with_field("email", "x@y.z");
        personas.upsert(&persona).unwrap();

        let mut profile = Profile::new("detach-me".into()).unwrap();
        profile.identity_id = Some(identity.id);
        profile.persona_id = Some(persona.id);
        upsert_profile(&conn, &profile).unwrap();

        profile.identity_id = None;
        profile.persona_id = None;
        upsert_profile(&conn, &profile).unwrap();

        identities.delete(&identity.id).unwrap();
        personas.delete(&persona.id).unwrap();
        assert!(matches!(
            identities.get(&identity.id),
            Err(StoreError::RowNotFound(_))
        ));
        assert!(matches!(
            personas.get(&persona.id),
            Err(StoreError::RowNotFound(_))
        ));
    }
}
