use crate::DomainError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use uuid::Uuid;

/// Identifier for a persona.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PersonaId(Uuid);

impl PersonaId {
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

impl Default for PersonaId {
    fn default() -> Self {
        Self::new()
    }
}

impl JsonSchema for PersonaId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PersonaId".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <String as JsonSchema>::json_schema(generator)
    }
}

impl fmt::Display for PersonaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A persona: the synthetic PII surface presented to sites.
///
/// Field values are stored in a [`BTreeMap`] rather than as struct fields
/// because the set of fields is expected to grow and varies by use case.
/// `BTreeMap` gives deterministic serialisation, which matters for archive
/// round-trips and diffing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Persona {
    pub id: PersonaId,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

impl Persona {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_field(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.fields.insert(key.into(), value.into());
        self
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.fields.insert(key.into(), value.into());
    }

    /// Validates well-known fields.
    ///
    /// Only structural checks: email shape, phone plausibility, date range.
    /// Semantic cross-field checks (does the postcode match the address?)
    /// belong to the validator, not here.
    pub fn validate(&self) -> Result<(), DomainError> {
        if let Some(email) = self.fields.get("email") {
            if !looks_like_email(email) {
                return Err(DomainError::InvalidPersonaField {
                    field: "email".into(),
                    reason: "missing @ or empty local/domain part".into(),
                });
            }
        }
        if let Some(phone) = self.fields.get("phone") {
            let digits = phone.chars().filter(|c| c.is_ascii_digit()).count();
            if !(7..=15).contains(&digits) {
                return Err(DomainError::InvalidPersonaField {
                    field: "phone".into(),
                    reason: format!("{digits} digits, expected 7-15"),
                });
            }
        }
        if let Some(dob) = self.fields.get("birth_date") {
            if dob.len() != 10 || dob.as_bytes()[4] != b'-' || dob.as_bytes()[7] != b'-' {
                return Err(DomainError::InvalidPersonaField {
                    field: "birth_date".into(),
                    reason: "expected YYYY-MM-DD".into(),
                });
            }
        }
        Ok(())
    }
}

fn looks_like_email(s: &str) -> bool {
    match s.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        }
        None => false,
    }
}

/// Convenience alias for a single persona field.
pub type PersonaField = BTreeMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_shape_is_checked() {
        let p = Persona::new().with_field("email", "not-an-email");
        assert!(p.validate().is_err());
    }

    #[test]
    fn dotless_domain_is_rejected() {
        let p = Persona::new().with_field("email", "a@b");
        assert!(p.validate().is_err());
    }

    #[test]
    fn leading_dot_domain_is_rejected() {
        let p = Persona::new().with_field("email", "a@.b.com");
        assert!(p.validate().is_err());
    }

    #[test]
    fn valid_persona_passes() {
        let p = Persona::new()
            .with_field("email", "noah@example.com")
            .with_field("phone", "+61 400 000 000")
            .with_field("birth_date", "2000-03-07");
        assert!(p.validate().is_ok());
    }

    #[test]
    fn too_few_phone_digits_is_rejected() {
        let p = Persona::new().with_field("phone", "+12");
        assert!(p.validate().is_err());
    }

    #[test]
    fn malformed_birth_date_is_rejected() {
        let p = Persona::new().with_field("birth_date", "07/03/2000");
        assert!(p.validate().is_err());
    }

    #[test]
    fn field_order_does_not_affect_serialisation() {
        let mut a = Persona::new();
        a.set("zebra", "1");
        a.set("alpha", "2");
        let mut b = Persona::new();
        b.set("alpha", "2");
        b.set("zebra", "1");
        b.id = a.id;
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
    }
}
