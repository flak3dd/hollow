//! Card-layer transaction & attempt velocity ledger (`card_transactions`, Schema v20)
//! powering Aggregate Trust Matrix gates `G8` (Billing–Egress Geo Alignment),
//! `G9` (Attempt Velocity / Cooldown), `G10` (3DS / Human Cadence), and `CardTerm`.
//!
//! Security invariant: `card_transactions` NEVER accepts or persists raw PAN,
//! CVV, full cardholder name, or street address.

use hollow_core::ProfileId;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use time::{format_description::well_known::Rfc3339, Duration as TimeDuration, OffsetDateTime};
use uuid::Uuid;

use crate::{now, now_rfc3339, ts, StoreError};

pub const MIN_HUMAN_CADENCE_MS: u64 = 1_500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardTransactionRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_preset_id: Option<String>,
    pub card_alias: String,
    pub card_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_last4: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
    pub merchant_origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_cents: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress_country: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress_region: Option<String>,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decline_code: Option<String>,
    #[serde(default = "default_three_ds_status")]
    pub three_ds_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_to_submit_ms: Option<u64>,
    #[serde(default)]
    pub submitted_by_human: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matrix_band: Option<String>,
    pub created_at: String,
}

fn default_three_ds_status() -> String {
    "none".into()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardVelocitySummary {
    pub total_transactions: u32,
    pub attempts_15m: u32,
    pub attempts_1h: u32,
    pub attempts_24h: u32,
    pub declines_1h: u32,
    pub declines_24h: u32,
    pub consecutive_declines: u32,
    pub hard_decline_seen: bool,
    pub in_cooldown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_decline_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_three_ds_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fill_to_submit_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_submitted_by_human: Option<bool>,
    pub recent_three_ds_failures_24h: u32,
    pub recent_machine_cadence_24h: u32,
}

impl CardVelocitySummary {
    pub fn effective_failed_attempts_for_g9(&self) -> u32 {
        if self.in_cooldown || self.consecutive_declines >= 3 || self.attempts_15m >= 4 {
            self.consecutive_declines.max(3)
        } else if self.consecutive_declines >= 1 || self.attempts_15m >= 2 || self.attempts_1h >= 5
        {
            self.consecutive_declines.max(1)
        } else {
            0
        }
    }

    pub fn evaluate_g10_cadence(&self) -> Option<bool> {
        if self.total_transactions == 0 {
            return None;
        }
        if self.last_outcome.as_deref() == Some("3ds_failed")
            || self.last_three_ds_status.as_deref() == Some("challenge_failed")
        {
            return Some(false);
        }
        if let Some(ms) = self.last_fill_to_submit_ms {
            if ms < MIN_HUMAN_CADENCE_MS {
                return Some(false);
            }
        }
        if self.recent_three_ds_failures_24h > 0
            && self.last_outcome.as_deref() != Some("approved")
            && self.last_outcome.as_deref() != Some("cooldown_reset")
        {
            return Some(false);
        }
        if self.recent_machine_cadence_24h > 0
            && self.last_outcome.as_deref() != Some("approved")
            && self.last_outcome.as_deref() != Some("cooldown_reset")
        {
            return Some(false);
        }
        let has_positive_signal = matches!(
            self.last_three_ds_status.as_deref(),
            Some("frictionless") | Some("challenge_passed")
        ) || self
            .last_fill_to_submit_ms
            .is_some_and(|ms| ms >= MIN_HUMAN_CADENCE_MS)
            || self.last_submitted_by_human == Some(true)
            || self.last_outcome.as_deref() == Some("approved");

        if has_positive_signal {
            Some(true)
        } else {
            None
        }
    }
}

pub fn is_hard_decline(outcome: &str, decline_code: Option<&str>) -> bool {
    if outcome.trim().eq_ignore_ascii_case("hard_decline") {
        return true;
    }
    let Some(code) = decline_code.map(|c| c.trim().to_ascii_lowercase()) else {
        return false;
    };
    matches!(
        code.as_str(),
        "stolen_card"
            | "lost_card"
            | "pickup_card"
            | "invalid_account"
            | "invalid_card_number"
            | "no_such_issuer"
            | "restricted_card"
            | "fraudulent"
            | "revocation_of_all_authorizations"
    )
}

pub fn is_decline_outcome(outcome: &str) -> bool {
    matches!(
        outcome.trim().to_ascii_lowercase().as_str(),
        "declined" | "soft_decline" | "hard_decline" | "3ds_failed"
    )
}

pub fn is_attempt_outcome(outcome: &str) -> bool {
    matches!(
        outcome.trim().to_ascii_lowercase().as_str(),
        "staged" | "approved" | "declined" | "soft_decline" | "hard_decline" | "3ds_failed"
    )
}

const MAX_TRANSACTIONS_RETAINED: i64 = 500;

pub fn record_card_transaction(
    conn: &Connection,
    tx: &CardTransactionRecord,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO card_transactions (
            id, card_preset_id, card_alias, card_label, card_last4,
            profile_id, task_id, receipt_id, merchant_origin,
            amount_cents, currency, billing_country, billing_region,
            egress_country, egress_region, outcome, decline_code,
            three_ds_status, fill_to_submit_ms, submitted_by_human,
            matrix_score, matrix_band, created_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5,
            ?6, ?7, ?8, ?9,
            ?10, ?11, ?12, ?13,
            ?14, ?15, ?16, ?17,
            ?18, ?19, ?20,
            ?21, ?22, ?23
         )",
        params![
            tx.id,
            tx.card_preset_id,
            tx.card_alias,
            tx.card_label,
            tx.card_last4,
            tx.profile_id.map(|p| p.to_string()),
            tx.task_id,
            tx.receipt_id,
            tx.merchant_origin,
            tx.amount_cents.map(|c| c as i64),
            tx.currency,
            tx.billing_country,
            tx.billing_region,
            tx.egress_country,
            tx.egress_region,
            tx.outcome,
            tx.decline_code,
            tx.three_ds_status,
            tx.fill_to_submit_ms.map(|m| m as i64),
            i64::from(tx.submitted_by_human),
            tx.matrix_score,
            tx.matrix_band,
            tx.created_at,
        ],
    )?;

    let _ = conn.execute(
        "DELETE FROM card_transactions
         WHERE id NOT IN (
             SELECT id FROM card_transactions
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?1
         )",
        params![MAX_TRANSACTIONS_RETAINED],
    );
    Ok(())
}

pub fn record_card_cooldown_reset(
    conn: &Connection,
    card_preset_id: &str,
    card_alias: &str,
    card_label: &str,
    card_last4: Option<String>,
    profile_id: Option<ProfileId>,
) -> Result<CardTransactionRecord, StoreError> {
    let rec = CardTransactionRecord {
        id: format!("tx_{}", Uuid::new_v4().simple()),
        card_preset_id: Some(card_preset_id.to_string()),
        card_alias: card_alias.to_string(),
        card_label: card_label.to_string(),
        card_last4,
        profile_id,
        task_id: None,
        receipt_id: None,
        merchant_origin: "hollow://cooldown-reset".into(),
        amount_cents: None,
        currency: None,
        billing_country: None,
        billing_region: None,
        egress_country: None,
        egress_region: None,
        outcome: "cooldown_reset".into(),
        decline_code: None,
        three_ds_status: "none".into(),
        fill_to_submit_ms: None,
        submitted_by_human: true,
        matrix_score: None,
        matrix_band: None,
        created_at: now_rfc3339(),
    };
    record_card_transaction(conn, &rec)?;
    Ok(rec)
}

pub fn list_card_transactions(
    conn: &Connection,
    profile_id: Option<&ProfileId>,
    card_preset_id: Option<&str>,
    limit: usize,
) -> Result<Vec<CardTransactionRecord>, StoreError> {
    let cap = limit.clamp(1, 200) as i64;
    let pid_str = profile_id.map(ToString::to_string);
    let cid_str = card_preset_id.map(str::trim).filter(|s| !s.is_empty());

    let mut stmt = conn.prepare(
        "SELECT id, card_preset_id, card_alias, card_label, card_last4,
                profile_id, task_id, receipt_id, merchant_origin,
                amount_cents, currency, billing_country, billing_region,
                egress_country, egress_region, outcome, decline_code,
                three_ds_status, fill_to_submit_ms, submitted_by_human,
                matrix_score, matrix_band, created_at
         FROM card_transactions
         WHERE (?1 IS NULL OR profile_id = ?1)
           AND (?2 IS NULL OR card_preset_id = ?2 OR card_alias = ?2)
         ORDER BY created_at DESC, rowid DESC
         LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![pid_str, cid_str, cap], map_tx_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn summarize_card_velocity(
    conn: &Connection,
    card_preset_id: Option<&str>,
    profile_id: Option<&ProfileId>,
    card_cooldown_until: Option<&str>,
) -> Result<CardVelocitySummary, StoreError> {
    if card_preset_id.is_none() && profile_id.is_none() {
        return Ok(CardVelocitySummary::default());
    }
    let now_utc = now();
    let cutoff_15m = ts(now_utc - TimeDuration::minutes(15));
    let cutoff_1h = ts(now_utc - TimeDuration::hours(1));
    let cutoff_24h = ts(now_utc - TimeDuration::hours(24));

    let in_cooldown = card_cooldown_until
        .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
        .is_some_and(|until| until > now_utc);

    let rows = list_card_transactions(conn, profile_id, card_preset_id, 200)?;
    let mut summary = CardVelocitySummary {
        total_transactions: rows
            .iter()
            .filter(|r| r.outcome != "cooldown_reset")
            .count() as u32,
        in_cooldown,
        cooldown_until: in_cooldown.then(|| card_cooldown_until.unwrap_or_default().to_string()),
        ..Default::default()
    };

    let mut streak_open = true;
    let mut recorded_latest = false;
    let mut reset_seen_in_window = false;

    for row in &rows {
        if row.outcome == "cooldown_reset" {
            streak_open = false;
            reset_seen_in_window = true;
            if !recorded_latest {
                summary.last_outcome = Some("cooldown_reset".into());
                recorded_latest = true;
            }
            continue;
        }

        if !recorded_latest {
            summary.last_outcome = Some(row.outcome.clone());
            summary.last_decline_code = row.decline_code.clone();
            summary.last_three_ds_status = Some(row.three_ds_status.clone());
            summary.last_fill_to_submit_ms = row.fill_to_submit_ms;
            summary.last_submitted_by_human = Some(row.submitted_by_human);
            recorded_latest = true;
        }

        if is_hard_decline(&row.outcome, row.decline_code.as_deref()) {
            summary.hard_decline_seen = true;
        }

        let is_decline = is_decline_outcome(&row.outcome);
        let is_attempt = is_attempt_outcome(&row.outcome);

        if streak_open {
            if is_decline {
                summary.consecutive_declines += 1;
            } else if row.outcome == "approved" {
                streak_open = false;
            }
        }

        if !reset_seen_in_window && row.created_at >= cutoff_15m && is_attempt {
            summary.attempts_15m += 1;
        }
        if !reset_seen_in_window && row.created_at >= cutoff_1h {
            if is_attempt {
                summary.attempts_1h += 1;
            }
            if is_decline {
                summary.declines_1h += 1;
            }
        }
        if row.created_at >= cutoff_24h {
            if is_attempt {
                summary.attempts_24h += 1;
            }
            if is_decline {
                summary.declines_24h += 1;
            }
            if !reset_seen_in_window
                && (row.outcome == "3ds_failed" || row.three_ds_status == "challenge_failed")
            {
                summary.recent_three_ds_failures_24h += 1;
            }
            if !reset_seen_in_window
                && row
                    .fill_to_submit_ms
                    .is_some_and(|ms| ms < MIN_HUMAN_CADENCE_MS)
            {
                summary.recent_machine_cadence_24h += 1;
            }
        }
    }

    Ok(summary)
}

fn map_tx_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CardTransactionRecord> {
    let pid_opt: Option<String> = r.get(5)?;
    let profile_id = pid_opt
        .as_deref()
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(ProfileId::from_uuid);
    Ok(CardTransactionRecord {
        id: r.get(0)?,
        card_preset_id: r.get(1)?,
        card_alias: r.get(2)?,
        card_label: r.get(3)?,
        card_last4: r.get(4)?,
        profile_id,
        task_id: r.get(6)?,
        receipt_id: r.get(7)?,
        merchant_origin: r.get(8)?,
        amount_cents: r.get::<_, Option<i64>>(9)?.map(|v| v.max(0) as u64),
        currency: r.get(10)?,
        billing_country: r.get(11)?,
        billing_region: r.get(12)?,
        egress_country: r.get(13)?,
        egress_region: r.get(14)?,
        outcome: r.get(15)?,
        decline_code: r.get(16)?,
        three_ds_status: r.get(17)?,
        fill_to_submit_ms: r.get::<_, Option<i64>>(18)?.map(|v| v.max(0) as u64),
        submitted_by_human: r.get::<_, i64>(19)? != 0,
        matrix_score: r.get(20)?,
        matrix_band: r.get(21)?,
        created_at: r.get(22)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_in_memory, test_secrets};

    fn sample_tx(
        card_id: &str,
        profile_id: ProfileId,
        outcome: &str,
        decline_code: Option<&str>,
        three_ds_status: &str,
        fill_to_submit_ms: Option<u64>,
    ) -> CardTransactionRecord {
        CardTransactionRecord {
            id: format!("tx_{}", Uuid::new_v4().simple()),
            card_preset_id: Some(card_id.to_string()),
            card_alias: "visa_au".into(),
            card_label: "AU Visa".into(),
            card_last4: Some("4242".into()),
            profile_id: Some(profile_id),
            task_id: None,
            receipt_id: None,
            merchant_origin: "https://shop.example".into(),
            amount_cents: Some(4_900),
            currency: Some("AUD".into()),
            billing_country: Some("AU".into()),
            billing_region: Some("VIC".into()),
            egress_country: Some("AU".into()),
            egress_region: Some("VIC".into()),
            outcome: outcome.into(),
            decline_code: decline_code.map(str::to_string),
            three_ds_status: three_ds_status.into(),
            fill_to_submit_ms,
            submitted_by_human: fill_to_submit_ms.is_none_or(|ms| ms >= MIN_HUMAN_CADENCE_MS),
            matrix_score: Some(88.5),
            matrix_band: Some("ready".into()),
            created_at: now_rfc3339(),
        }
    }

    #[test]
    fn summarizes_velocity_streaks_hard_declines_3ds_cadence_and_reset() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let prof = hollow_core::Profile::new("Card QA".into()).unwrap();
        let pid = prof.id;
        crate::upsert_profile(&conn, &prof).unwrap();

        let empty = summarize_card_velocity(&conn, Some("card-1"), Some(&pid), None).unwrap();
        assert_eq!(empty.effective_failed_attempts_for_g9(), 0);
        assert_eq!(empty.evaluate_g10_cadence(), None);

        record_card_transaction(
            &conn,
            &sample_tx(
                "card-1",
                pid,
                "soft_decline",
                Some("do_not_honor"),
                "none",
                Some(420),
            ),
        )
        .unwrap();
        let s1 = summarize_card_velocity(&conn, Some("card-1"), None, None).unwrap();
        assert_eq!(s1.consecutive_declines, 1);
        assert_eq!(s1.effective_failed_attempts_for_g9(), 1);
        assert_eq!(s1.evaluate_g10_cadence(), Some(false));

        record_card_transaction(
            &conn,
            &sample_tx(
                "card-1",
                pid,
                "3ds_failed",
                None,
                "challenge_failed",
                Some(3_200),
            ),
        )
        .unwrap();
        record_card_transaction(
            &conn,
            &sample_tx(
                "card-1",
                pid,
                "soft_decline",
                Some("insufficient_funds"),
                "none",
                Some(4_100),
            ),
        )
        .unwrap();
        let s3 = summarize_card_velocity(&conn, Some("card-1"), None, None).unwrap();
        assert_eq!(s3.consecutive_declines, 3);
        assert!(s3.effective_failed_attempts_for_g9() >= 3);
        assert_eq!(s3.evaluate_g10_cadence(), Some(false));

        record_card_cooldown_reset(
            &conn,
            "card-1",
            "visa_au",
            "AU Visa",
            Some("4242".into()),
            Some(pid),
        )
        .unwrap();
        let after_reset = summarize_card_velocity(&conn, Some("card-1"), None, None).unwrap();
        assert_eq!(after_reset.consecutive_declines, 0);
        assert_eq!(after_reset.effective_failed_attempts_for_g9(), 0);

        record_card_transaction(
            &conn,
            &sample_tx(
                "card-1",
                pid,
                "approved",
                None,
                "challenge_passed",
                Some(5_400),
            ),
        )
        .unwrap();
        let clean = summarize_card_velocity(&conn, Some("card-1"), None, None).unwrap();
        assert_eq!(clean.consecutive_declines, 0);
        assert_eq!(clean.evaluate_g10_cadence(), Some(true));
        assert!(!clean.hard_decline_seen);

        record_card_transaction(
            &conn,
            &sample_tx(
                "card-1",
                pid,
                "hard_decline",
                Some("stolen_card"),
                "none",
                Some(2_500),
            ),
        )
        .unwrap();
        let burned = summarize_card_velocity(&conn, Some("card-1"), None, None).unwrap();
        assert!(burned.hard_decline_seen);
    }
}
