//! Persistent diagnostic history (`matrix_runs`, `proxy_probes`) and per-profile
//! session/attempt velocity ledger (`profile_velocity_events`) introduced in
//! Schema v10.

use hollow_core::{ProfileId, ProxyId};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use time::{Duration as TimeDuration, OffsetDateTime};
use uuid::Uuid;

use crate::{now, ts, StoreError};

/// One persisted Coherence / Aggregate Trust Matrix evaluation for a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatrixRunRow {
    pub id: String,
    pub profile_id: ProfileId,
    pub created_at: String,
    pub mode: String,
    pub score: f64,
    pub band: String,
    pub l1: f64,
    pub l2: f64,
    pub l3: f64,
    pub l4: f64,
    pub gate_multiplier: f64,
    pub card_term: f64,
    pub short_report: String,
    pub report_json: String,
}

/// Latest persisted multi-stage probe result for a saved proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredProxyProbeRow {
    pub proxy_id: ProxyId,
    pub tested_at: String,
    pub ok: bool,
    pub stage: String,
    pub tcp_ms: Option<u64>,
    pub total_ms: u64,
    pub egress_ip: Option<String>,
    pub egress_country: Option<String>,
    pub egress_city: Option<String>,
    pub egress_asn: Option<String>,
    pub ip_class: Option<String>,
    pub message: String,
    pub report_json: String,
}

/// Summary of recent launch/session/task velocity for a profile (`G9` input).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProfileVelocitySummary {
    pub total_events_1h: u32,
    pub failed_events_1h: u32,
    /// Count of consecutive `"failed"` events in the past hour since the most
    /// recent `"ok"` event (resets to `0` as soon as a clean launch/run succeeds).
    #[serde(default)]
    pub consecutive_failed_events_1h: u32,
    pub total_events_24h: u32,
}

const MAX_MATRIX_RUNS_PER_PROFILE: i64 = 100;

/// Records a matrix evaluation and trims history beyond [`MAX_MATRIX_RUNS_PER_PROFILE`].
pub fn record_matrix_run(conn: &Connection, row: &MatrixRunRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO matrix_runs (
            id, profile_id, created_at, mode, score, band,
            l1, l2, l3, l4, gate_multiplier, card_term, short_report, report_json
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![
            row.id,
            row.profile_id.to_string(),
            row.created_at,
            row.mode,
            row.score,
            row.band,
            row.l1,
            row.l2,
            row.l3,
            row.l4,
            row.gate_multiplier,
            row.card_term,
            row.short_report,
            row.report_json,
        ],
    )?;
    conn.execute(
        "DELETE FROM matrix_runs
         WHERE profile_id = ?1
           AND id NOT IN (
               SELECT id FROM matrix_runs
               WHERE profile_id = ?1
               ORDER BY created_at DESC
               LIMIT ?2
           )",
        params![row.profile_id.to_string(), MAX_MATRIX_RUNS_PER_PROFILE],
    )?;
    Ok(())
}

/// Lists persisted matrix evaluations for `profile_id`, newest first.
pub fn list_matrix_runs(
    conn: &Connection,
    profile_id: &ProfileId,
    limit: usize,
) -> Result<Vec<MatrixRunRow>, StoreError> {
    let capped = limit.clamp(1, MAX_MATRIX_RUNS_PER_PROFILE as usize) as i64;
    let mut stmt = conn.prepare(
        "SELECT id, profile_id, created_at, mode, score, band,
                l1, l2, l3, l4, gate_multiplier, card_term, short_report, report_json
         FROM matrix_runs
         WHERE profile_id = ?1
         ORDER BY created_at DESC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![profile_id.to_string(), capped], |r| {
        let pid_str: String = r.get(1)?;
        let pid = ProfileId::parse(&pid_str).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, e.into())
        })?;
        Ok(MatrixRunRow {
            id: r.get(0)?,
            profile_id: pid,
            created_at: r.get(2)?,
            mode: r.get(3)?,
            score: r.get(4)?,
            band: r.get(5)?,
            l1: r.get(6)?,
            l2: r.get(7)?,
            l3: r.get(8)?,
            l4: r.get(9)?,
            gate_multiplier: r.get(10)?,
            card_term: r.get(11)?,
            short_report: r.get(12)?,
            report_json: r.get(13)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// Upserts the latest probe report for a saved proxy.
pub fn upsert_proxy_probe(conn: &Connection, row: &StoredProxyProbeRow) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO proxy_probes (
            proxy_id, tested_at, ok, stage, tcp_ms, total_ms,
            egress_ip, egress_country, egress_city, egress_asn, ip_class,
            message, report_json
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
         ON CONFLICT(proxy_id) DO UPDATE SET
            tested_at=excluded.tested_at,
            ok=excluded.ok,
            stage=excluded.stage,
            tcp_ms=excluded.tcp_ms,
            total_ms=excluded.total_ms,
            egress_ip=excluded.egress_ip,
            egress_country=excluded.egress_country,
            egress_city=excluded.egress_city,
            egress_asn=excluded.egress_asn,
            ip_class=excluded.ip_class,
            message=excluded.message,
            report_json=excluded.report_json",
        params![
            row.proxy_id.to_string(),
            row.tested_at,
            i64::from(row.ok),
            row.stage,
            row.tcp_ms.map(|v| v as i64),
            row.total_ms as i64,
            row.egress_ip,
            row.egress_country,
            row.egress_city,
            row.egress_asn,
            row.ip_class,
            row.message,
            row.report_json,
        ],
    )?;
    Ok(())
}

/// Fetches the latest persisted probe for `proxy_id`, if any.
pub fn get_proxy_probe(
    conn: &Connection,
    proxy_id: &ProxyId,
) -> Result<Option<StoredProxyProbeRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT proxy_id, tested_at, ok, stage, tcp_ms, total_ms,
                egress_ip, egress_country, egress_city, egress_asn, ip_class,
                message, report_json
         FROM proxy_probes
         WHERE proxy_id = ?1",
    )?;
    stmt.query_row([proxy_id.to_string()], map_probe_row)
        .optional()
        .map_err(StoreError::from)
}

/// Lists all persisted proxy probe records across saved proxies.
pub fn list_proxy_probes(conn: &Connection) -> Result<Vec<StoredProxyProbeRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT proxy_id, tested_at, ok, stage, tcp_ms, total_ms,
                egress_ip, egress_country, egress_city, egress_asn, ip_class,
                message, report_json
         FROM proxy_probes
         ORDER BY tested_at DESC",
    )?;
    let rows = stmt.query_map([], map_probe_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn map_probe_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredProxyProbeRow> {
    let pid_str: String = r.get(0)?;
    let pid = uuid::Uuid::parse_str(&pid_str)
        .map(ProxyId::from_uuid)
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
        })?;
    Ok(StoredProxyProbeRow {
        proxy_id: pid,
        tested_at: r.get(1)?,
        ok: r.get::<_, i64>(2)? != 0,
        stage: r.get(3)?,
        tcp_ms: r.get::<_, Option<i64>>(4)?.map(|v| v.max(0) as u64),
        total_ms: r.get::<_, i64>(5)?.max(0) as u64,
        egress_ip: r.get(6)?,
        egress_country: r.get(7)?,
        egress_city: r.get(8)?,
        egress_asn: r.get(9)?,
        ip_class: r.get(10)?,
        message: r.get(11)?,
        report_json: r.get(12)?,
    })
}

/// Appends one launch/session/task velocity event (`outcome`: `"ok"` or `"failed"`).
pub fn record_velocity_event(
    conn: &Connection,
    profile_id: &ProfileId,
    kind: &str,
    outcome: &str,
) -> Result<(), StoreError> {
    let id = format!("vel_{}", Uuid::new_v4().simple());
    let created_at = ts(now());
    conn.execute(
        "INSERT INTO profile_velocity_events (id, profile_id, kind, outcome, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, profile_id.to_string(), kind, outcome, created_at],
    )?;
    // Prune entries older than 7 days to keep the table bounded.
    let cutoff = ts(OffsetDateTime::now_utc() - TimeDuration::days(7));
    let _ = conn.execute(
        "DELETE FROM profile_velocity_events WHERE profile_id = ?1 AND created_at < ?2",
        params![profile_id.to_string(), cutoff],
    );
    Ok(())
}

/// Summarizes 1-hour and 24-hour velocity & failure counts for `profile_id` (`G9` input).
pub fn summarize_profile_velocity(
    conn: &Connection,
    profile_id: &ProfileId,
) -> Result<ProfileVelocitySummary, StoreError> {
    let now_utc = OffsetDateTime::now_utc();
    let cutoff_1h = ts(now_utc - TimeDuration::hours(1));
    let cutoff_24h = ts(now_utc - TimeDuration::hours(24));
    let pid = profile_id.to_string();

    let total_1h: i64 = conn.query_row(
        "SELECT COUNT(*) FROM profile_velocity_events WHERE profile_id = ?1 AND created_at >= ?2",
        params![&pid, &cutoff_1h],
        |r| r.get(0),
    )?;
    let failed_1h: i64 = conn.query_row(
        "SELECT COUNT(*) FROM profile_velocity_events
         WHERE profile_id = ?1 AND created_at >= ?2 AND outcome = 'failed'",
        params![&pid, &cutoff_1h],
        |r| r.get(0),
    )?;
    let total_24h: i64 = conn.query_row(
        "SELECT COUNT(*) FROM profile_velocity_events WHERE profile_id = ?1 AND created_at >= ?2",
        params![&pid, &cutoff_24h],
        |r| r.get(0),
    )?;

    let mut consecutive_failed_1h = 0u32;
    {
        let mut stmt = conn.prepare(
            "SELECT outcome FROM profile_velocity_events
             WHERE profile_id = ?1 AND created_at >= ?2
             ORDER BY created_at DESC, rowid DESC
             LIMIT 32",
        )?;
        let rows = stmt.query_map(params![&pid, &cutoff_1h], |r| r.get::<_, String>(0))?;
        for outcome in rows.flatten() {
            if outcome == "failed" {
                consecutive_failed_1h += 1;
            } else if outcome == "ok" {
                break;
            }
        }
    }

    Ok(ProfileVelocitySummary {
        total_events_1h: total_1h.max(0) as u32,
        failed_events_1h: failed_1h.max(0) as u32,
        consecutive_failed_events_1h: consecutive_failed_1h,
        total_events_24h: total_24h.max(0) as u32,
    })
}

/// Clears recorded velocity/failure events for `profile_id` (used when an operator
/// runs Coherence Auto-Fix or explicitly resets the profile lifecycle to `Ready`).
pub fn clear_profile_velocity_events(
    conn: &Connection,
    profile_id: &ProfileId,
) -> Result<usize, StoreError> {
    let deleted = conn.execute(
        "DELETE FROM profile_velocity_events WHERE profile_id = ?1",
        params![profile_id.to_string()],
    )?;
    Ok(deleted)
}
