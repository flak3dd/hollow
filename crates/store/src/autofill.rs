//! Encrypted Autofill Presets (`card`, `personal`, `entity`, `document`) and
//! immutable metadata-only Fill Audit Receipts.
//!
//! Sensitive payloads (PAN, CVV, home address, phone, tax ID, IBAN, and
//! uploaded document bytes) are sealed with [`SecretBox`] (`XChaCha20-Poly1305`)
//! bound via AAD to `autofill:{id}`. Non-sensitive display metadata (label,
//! last4, brand, masked email, policy limits) lives in `metadata_json` so lists
//! and agent prompts can inspect available handles without ever decrypting raw
//! secrets.

use hollow_core::ProfileId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{now_rfc3339, validate_vault_alias, SecretBox, StoreError};

/// Category of encrypted autofill preset stored in `autofill_presets`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutofillPresetKind {
    Card,
    Personal,
    Entity,
    Document,
}

impl AutofillPresetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Card => "card",
            Self::Personal => "personal",
            Self::Entity => "entity",
            Self::Document => "document",
        }
    }

    pub fn from_str_strict(raw: &str) -> Result<Self, StoreError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "card" => Ok(Self::Card),
            "personal" => Ok(Self::Personal),
            "entity" => Ok(Self::Entity),
            "document" => Ok(Self::Document),
            other => Err(StoreError::Validation(format!(
                "unsupported autofill preset kind {other:?}"
            ))),
        }
    }

    pub fn default_tier(self) -> u8 {
        match self {
            Self::Card | Self::Document => 2,
            Self::Personal | Self::Entity => 1,
        }
    }
}

/// Decrypted sensitive material sealed inside `autofill_presets.sealed_payload`.
/// Never serialized into list endpoints, LLM prompts, or fill receipts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SealedAutofillPayload {
    Card {
        number: String,
        #[serde(default)]
        cvv: Option<String>,
        exp_month: u8,
        exp_year: u16,
        cardholder_name: String,
        #[serde(default)]
        billing_postal_code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing_address_line1: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing_city: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing_region: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing_country: Option<String>,
    },
    Personal {
        #[serde(default)]
        full_name: Option<String>,
        #[serde(default)]
        first_name: Option<String>,
        #[serde(default)]
        last_name: Option<String>,
        #[serde(default)]
        email: Option<String>,
        #[serde(default)]
        phone: Option<String>,
        #[serde(default)]
        address_line1: Option<String>,
        #[serde(default)]
        address_line2: Option<String>,
        #[serde(default)]
        city: Option<String>,
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        postal_code: Option<String>,
        #[serde(default)]
        country: Option<String>,
        #[serde(default)]
        date_of_birth: Option<String>,
        #[serde(default)]
        gov_id_number: Option<String>,
        #[serde(default)]
        shipping_notes: Option<String>,
    },
    Entity {
        legal_name: String,
        #[serde(default)]
        trade_name: Option<String>,
        #[serde(default)]
        tax_id: Option<String>,
        #[serde(default)]
        billing_email: Option<String>,
        #[serde(default)]
        billing_phone: Option<String>,
        #[serde(default)]
        address_line1: Option<String>,
        #[serde(default)]
        address_line2: Option<String>,
        #[serde(default)]
        city: Option<String>,
        #[serde(default)]
        state: Option<String>,
        #[serde(default)]
        postal_code: Option<String>,
        #[serde(default)]
        country: Option<String>,
        #[serde(default)]
        iban: Option<String>,
        #[serde(default)]
        bsb_account: Option<String>,
    },
    Document {
        filename: String,
        mime_type: String,
        doc_type: String,
        content_base64: String,
    },
}

/// Non-sensitive summary metadata stored in `metadata_json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillPresetMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last4: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exp_month: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exp_year: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_amount_cents: Option<u64>,
    #[serde(default)]
    pub allowed_currencies: Vec<String>,
    #[serde(default)]
    pub allowed_merchants: Vec<String>,
    #[serde(default)]
    pub require_known_psp_iframe: bool,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked_summary: Option<String>,
    #[serde(default)]
    pub available_fields: Vec<String>,
    #[serde(default)]
    pub has_gov_id: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    // --- Card-Layer G8..G10 & CardTerm Non-Secret Metadata ---
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
}

/// Public, non-sensitive record returned by list/get calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillPresetRecord {
    pub id: String,
    pub kind: AutofillPresetKind,
    pub alias: String,
    pub label: String,
    /// Sensitivity tier: 0 = logistics, 1 = contact PII, 2 = financial / gov-ID / doc.
    pub tier: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country_code: Option<String>,
    pub metadata: AutofillPresetMetadata,
    pub created_at: String,
    pub updated_at: String,
}

/// Immutable metadata-only audit entry persisted for every approved, rejected, or
/// mutation-aborted autofill attempt. Never stores raw PII, PAN, or CVV bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillReceiptRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    pub origin: String,
    pub preset_id: String,
    pub preset_alias: String,
    pub preset_kind: AutofillPresetKind,
    pub preset_label: String,
    pub fields_filled: Vec<String>,
    pub approval_source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_total: Option<String>,
    pub status: String,
    pub submitted_by_human: bool,
    pub created_at: String,
}

pub struct AutofillStore<'a> {
    conn: &'a Connection,
    secrets: &'a SecretBox,
}

impl<'a> AutofillStore<'a> {
    pub fn new(conn: &'a Connection, secrets: &'a SecretBox) -> Self {
        Self { conn, secrets }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create(
        &self,
        kind: AutofillPresetKind,
        alias: &str,
        label: &str,
        tier: u8,
        profile_id: Option<ProfileId>,
        country_code: Option<String>,
        metadata: &AutofillPresetMetadata,
        payload: &SealedAutofillPayload,
    ) -> Result<AutofillPresetRecord, StoreError> {
        let alias = validate_vault_alias(alias).map_err(StoreError::Validation)?;
        let label = label.trim();
        if label.is_empty() || label.len() > 96 {
            return Err(StoreError::Validation(
                "preset label must be 1..=96 characters".into(),
            ));
        }
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let meta_json = serde_json::to_string(metadata)
            .map_err(|e| StoreError::Validation(format!("serialize metadata: {e}")))?;
        let payload_json = serde_json::to_string(payload)
            .map_err(|e| StoreError::Validation(format!("serialize payload: {e}")))?;
        let sealed = self
            .secrets
            .seal(&format!("autofill:{id}"), &payload_json)?;
        let cc = country_code
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());

        self.conn.execute(
            "INSERT INTO autofill_presets (
                id, kind, alias, label, tier, profile_id, country_code,
                metadata_json, sealed_payload, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                kind.as_str(),
                alias,
                label,
                i64::from(tier.min(2)),
                profile_id.map(|p| p.to_string()),
                cc,
                meta_json,
                sealed,
                now,
                now,
            ],
        )?;

        Ok(AutofillPresetRecord {
            id,
            kind,
            alias,
            label: label.to_string(),
            tier: tier.min(2),
            profile_id,
            country_code: cc,
            metadata: metadata.clone(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &self,
        id: &str,
        alias: &str,
        label: &str,
        tier: u8,
        profile_id: Option<ProfileId>,
        country_code: Option<String>,
        metadata: &AutofillPresetMetadata,
        payload: Option<&SealedAutofillPayload>,
    ) -> Result<AutofillPresetRecord, StoreError> {
        let existing = self.get_by_id(id)?;
        let alias = validate_vault_alias(alias).map_err(StoreError::Validation)?;
        let label = label.trim();
        if label.is_empty() || label.len() > 96 {
            return Err(StoreError::Validation(
                "preset label must be 1..=96 characters".into(),
            ));
        }
        let now = now_rfc3339();
        let meta_json = serde_json::to_string(metadata)
            .map_err(|e| StoreError::Validation(format!("serialize metadata: {e}")))?;
        let cc = country_code
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());

        if let Some(new_payload) = payload {
            let payload_json = serde_json::to_string(new_payload)
                .map_err(|e| StoreError::Validation(format!("serialize payload: {e}")))?;
            let sealed = self
                .secrets
                .seal(&format!("autofill:{id}"), &payload_json)?;
            self.conn.execute(
                "UPDATE autofill_presets
                 SET alias = ?1, label = ?2, tier = ?3, profile_id = ?4, country_code = ?5,
                     metadata_json = ?6, sealed_payload = ?7, updated_at = ?8
                 WHERE id = ?9",
                params![
                    alias,
                    label,
                    i64::from(tier.min(2)),
                    profile_id.map(|p| p.to_string()),
                    cc,
                    meta_json,
                    sealed,
                    now,
                    id,
                ],
            )?;
        } else {
            self.conn.execute(
                "UPDATE autofill_presets
                 SET alias = ?1, label = ?2, tier = ?3, profile_id = ?4, country_code = ?5,
                     metadata_json = ?6, updated_at = ?7
                 WHERE id = ?8",
                params![
                    alias,
                    label,
                    i64::from(tier.min(2)),
                    profile_id.map(|p| p.to_string()),
                    cc,
                    meta_json,
                    now,
                    id,
                ],
            )?;
        }

        Ok(AutofillPresetRecord {
            id: existing.id,
            kind: existing.kind,
            alias,
            label: label.to_string(),
            tier: tier.min(2),
            profile_id,
            country_code: cc,
            metadata: metadata.clone(),
            created_at: existing.created_at,
            updated_at: now,
        })
    }

    pub fn update_metadata(
        &self,
        id: &str,
        country_code: Option<String>,
        metadata: &AutofillPresetMetadata,
    ) -> Result<AutofillPresetRecord, StoreError> {
        let existing = self.get_by_id(id)?;
        let now = now_rfc3339();
        let meta_json = serde_json::to_string(metadata)
            .map_err(|e| StoreError::Validation(format!("serialize metadata: {e}")))?;
        let cc = country_code
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty())
            .or(existing.country_code.clone());
        self.conn.execute(
            "UPDATE autofill_presets
             SET country_code = ?1, metadata_json = ?2, updated_at = ?3
             WHERE id = ?4",
            params![cc, meta_json, now, id],
        )?;
        Ok(AutofillPresetRecord {
            id: existing.id,
            kind: existing.kind,
            alias: existing.alias,
            label: existing.label,
            tier: existing.tier,
            profile_id: existing.profile_id,
            country_code: cc,
            metadata: metadata.clone(),
            created_at: existing.created_at,
            updated_at: now,
        })
    }

    pub fn list(&self) -> Result<Vec<AutofillPresetRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, alias, label, tier, profile_id, country_code,
                    metadata_json, created_at, updated_at
             FROM autofill_presets
             ORDER BY kind ASC, alias ASC",
        )?;
        let rows = stmt.query_map([], map_preset_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_by_id(&self, id: &str) -> Result<AutofillPresetRecord, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, alias, label, tier, profile_id, country_code,
                    metadata_json, created_at, updated_at
             FROM autofill_presets
             WHERE id = ?1",
        )?;
        stmt.query_row([id], map_preset_row)
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))
    }

    pub fn get_by_alias(&self, alias: &str) -> Result<AutofillPresetRecord, StoreError> {
        let normalized = alias.trim().to_ascii_lowercase();
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, alias, label, tier, profile_id, country_code,
                    metadata_json, created_at, updated_at
             FROM autofill_presets
             WHERE lower(alias) = ?1",
        )?;
        stmt.query_row([normalized], map_preset_row)
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(alias.to_string()))
    }

    /// Decrypts the sealed payload for explicit approved injection ONLY.
    pub fn open_payload(&self, id: &str) -> Result<SealedAutofillPayload, StoreError> {
        let sealed: String = self
            .conn
            .query_row(
                "SELECT sealed_payload FROM autofill_presets WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))?;
        let plain = self.secrets.open(&format!("autofill:{id}"), &sealed)?;
        serde_json::from_str(&plain).map_err(|e| StoreError::CorruptRow {
            id: id.to_string(),
            message: format!("decode autofill payload: {e}"),
        })
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let affected = self
            .conn
            .execute("DELETE FROM autofill_presets WHERE id = ?1", [id])?;
        if affected == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    pub fn record_receipt(&self, receipt: &AutofillReceiptRecord) -> Result<(), StoreError> {
        let fields_json =
            serde_json::to_string(&receipt.fields_filled).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO autofill_receipts (
                id, task_id, profile_id, origin, preset_id, preset_alias,
                preset_kind, preset_label, fields_filled_json, approval_source,
                visible_total, status, submitted_by_human, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                receipt.id,
                receipt.task_id,
                receipt.profile_id.map(|p| p.to_string()),
                receipt.origin,
                receipt.preset_id,
                receipt.preset_alias,
                receipt.preset_kind.as_str(),
                receipt.preset_label,
                fields_json,
                receipt.approval_source,
                receipt.visible_total,
                receipt.status,
                if receipt.submitted_by_human {
                    1i64
                } else {
                    0i64
                },
                receipt.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_receipts(&self, limit: usize) -> Result<Vec<AutofillReceiptRecord>, StoreError> {
        let cap = limit.clamp(1, 200) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, task_id, profile_id, origin, preset_id, preset_alias,
                    preset_kind, preset_label, fields_filled_json, approval_source,
                    visible_total, status, submitted_by_human, created_at
             FROM autofill_receipts
             ORDER BY created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([cap], map_receipt_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn map_preset_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AutofillPresetRecord> {
    let id: String = r.get(0)?;
    let kind_str: String = r.get(1)?;
    let kind =
        AutofillPresetKind::from_str_strict(&kind_str).unwrap_or(AutofillPresetKind::Personal);
    let alias: String = r.get(2)?;
    let label: String = r.get(3)?;
    let tier: i64 = r.get(4)?;
    let pid_opt: Option<String> = r.get(5)?;
    let profile_id = pid_opt
        .as_deref()
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(ProfileId::from_uuid);
    let country_code: Option<String> = r.get(6)?;
    let meta_raw: String = r.get(7)?;
    let metadata: AutofillPresetMetadata = serde_json::from_str(&meta_raw).unwrap_or_default();
    let created_at: String = r.get(8)?;
    let updated_at: String = r.get(9)?;
    Ok(AutofillPresetRecord {
        id,
        kind,
        alias,
        label,
        tier: tier.clamp(0, 2) as u8,
        profile_id,
        country_code,
        metadata,
        created_at,
        updated_at,
    })
}

fn map_receipt_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AutofillReceiptRecord> {
    let id: String = r.get(0)?;
    let task_id: Option<String> = r.get(1)?;
    let pid_opt: Option<String> = r.get(2)?;
    let profile_id = pid_opt
        .as_deref()
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(ProfileId::from_uuid);
    let origin: String = r.get(3)?;
    let preset_id: String = r.get(4)?;
    let preset_alias: String = r.get(5)?;
    let kind_str: String = r.get(6)?;
    let preset_kind =
        AutofillPresetKind::from_str_strict(&kind_str).unwrap_or(AutofillPresetKind::Personal);
    let preset_label: String = r.get(7)?;
    let fields_raw: String = r.get(8)?;
    let fields_filled: Vec<String> = serde_json::from_str(&fields_raw).unwrap_or_default();
    let approval_source: String = r.get(9)?;
    let visible_total: Option<String> = r.get(10)?;
    let status: String = r.get(11)?;
    let submitted: i64 = r.get(12)?;
    let created_at: String = r.get(13)?;
    Ok(AutofillReceiptRecord {
        id,
        task_id,
        profile_id,
        origin,
        preset_id,
        preset_alias,
        preset_kind,
        preset_label,
        fields_filled,
        approval_source,
        visible_total,
        status,
        submitted_by_human: submitted != 0,
        created_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_in_memory, test_secrets};

    #[test]
    fn seals_card_and_personal_presets_and_records_metadata_only_receipts() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let store = AutofillStore::new(&conn, &secrets);

        let card_meta = AutofillPresetMetadata {
            card_brand: Some("Visa".into()),
            last4: Some("4242".into()),
            exp_month: Some(12),
            exp_year: Some(2028),
            max_amount_cents: Some(25_000),
            allowed_currencies: vec!["USD".into(), "AUD".into()],
            allowed_merchants: vec!["shop.example".into()],
            require_known_psp_iframe: true,
            masked_summary: Some("Visa •••• 4242 (12/2028)".into()),
            available_fields: vec![
                "card_number".into(),
                "card_cvv".into(),
                "card_exp_month".into(),
                "card_exp_year".into(),
                "cardholder_name".into(),
            ],
            ..Default::default()
        };
        let card_payload = SealedAutofillPayload::Card {
            number: "4242424242424242".into(),
            cvv: Some("123".into()),
            exp_month: 12,
            exp_year: 2028,
            cardholder_name: "Alice Example".into(),
            billing_postal_code: Some("3000".into()),
            billing_address_line1: None,
            billing_city: Some("Melbourne".into()),
            billing_region: Some("VIC".into()),
            billing_country: Some("AU".into()),
        };

        let created = store
            .create(
                AutofillPresetKind::Card,
                "visa_biz",
                "Business Visa",
                2,
                None,
                Some("AU".into()),
                &card_meta,
                &card_payload,
            )
            .unwrap();

        // Raw DB column must never contain plaintext PAN or CVV.
        let raw_blob: String = conn
            .query_row(
                "SELECT sealed_payload FROM autofill_presets WHERE id = ?1",
                [&created.id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!raw_blob.contains("4242424242424242"));
        assert!(!raw_blob.contains("Alice Example"));

        let opened = store.open_payload(&created.id).unwrap();
        assert_eq!(opened, card_payload);

        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].metadata.last4.as_deref(), Some("4242"));

        let receipt = AutofillReceiptRecord {
            id: Uuid::new_v4().to_string(),
            task_id: Some("task-1".into()),
            profile_id: None,
            origin: "https://shop.example".into(),
            preset_id: created.id.clone(),
            preset_alias: "visa_biz".into(),
            preset_kind: AutofillPresetKind::Card,
            preset_label: "Business Visa".into(),
            fields_filled: vec!["card_number".into(), "card_exp_month".into()],
            approval_source: "ios_face_id".into(),
            visible_total: Some("USD 49.00".into()),
            status: "filled".into(),
            submitted_by_human: false,
            created_at: now_rfc3339(),
        };
        store.record_receipt(&receipt).unwrap();
        let receipts = store.list_receipts(10).unwrap();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].approval_source, "ios_face_id");
    }
}
