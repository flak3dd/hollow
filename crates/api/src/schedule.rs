//! Automation schedules, budget observability, and the overlay-run bridge.
//!
//! # Schedules
//!
//! A [`ScheduleSpec`] is a task the system should start itself: a cron-ish
//! interval or a repeat window, an optional launch window, a priority, and the
//! observations a run should make. Rows live in the `automation_schedules`
//! table (Schema v9) behind [`hollow_store::ScheduleStore`]; activation is a
//! column, not a field inside the JSON blob, because activation is the one
//! thing a dedicated endpoint toggles and the only field the scheduler filters
//! on.
//!
//! Firing is deliberately *not* an in-process timer for every row. One ticker
//! wakes each tick, reads the active rows once, and starts what is due; a
//! hundred timers would be a hundred things to cancel on shutdown. A tick that
//! finds nothing due costs one indexed query.
//!
//! # Budget
//!
//! [`BudgetSnapshot`] is the read model for "what is this machine committed
//! to": live tasks against the concurrency cap, open sessions against the
//! session cap, and what each session has left. It reads state the other
//! modules already track, so it cannot drift from them.
//!
//! # Overlay
//!
//! The in-page bar's `__hollowRun` binding forwards
//! `{"task": ..., "url": ...}` to the runner. `POST /agent/overlay-run`
//! accepts the same body over authenticated HTTP, so a client (or a test)
//! exercises exactly what the bar exercises, minus the browser.

use std::collections::HashMap;
use std::sync::Arc;

use hollow_core::ProfileId;
use hollow_store::{now_rfc3339, StoredScheduleRow};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::harness::HarnessCoordinator;
use crate::launch::Launcher;
use crate::service::{ApiError, Service};

/// Longest schedule name, in bytes.
pub const MAX_SCHEDULE_NAME_BYTES: usize = 128;

/// Most per-run observation specs one schedule may carry.
pub const MAX_OBSERVES: usize = 8;

/// Most start positions one schedule may list.
pub const MAX_POSITIONS: usize = 16;

/// Longest single rule (cron-ish expression or URL), in bytes.
pub const MAX_RULE_BYTES: usize = 512;

/// Default seconds between scheduler ticks when a schedule has no cadence.
pub const DEFAULT_TICK_SECS: u64 = 60;

/// One observation a scheduled run should make before or after its task.
///
/// `kind` selects what to record (`page_text`, `url`, `title`, `selector`);
/// `at` is `before` or `after`; `selector` only applies to the `selector`
/// kind. Results land in the run row's `observes_json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ObserveSpec {
    /// `before` or `after`.
    pub at: String,
    /// `page_text` | `url` | `title` | `selector`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
}

impl ObserveSpec {
    fn validate(&self) -> Result<(), ScheduleError> {
        if self.at != "before" && self.at != "after" {
            return Err(ScheduleError::BadRequest(format!(
                "observe.at must be `before` or `after`, got {:?}",
                self.at
            )));
        }
        if self.kind.len() > 64 {
            return Err(ScheduleError::BadRequest("observe.kind is too long".into()));
        }
        if let Some(sel) = &self.selector {
            if sel.is_empty() || sel.len() > MAX_RULE_BYTES {
                return Err(ScheduleError::BadRequest(
                    "observe.selector must be 1..=512 bytes".into(),
                ));
            }
        }
        Ok(())
    }
}

/// A start position: a URL, optionally titled, the run may open first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PositionSpec {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl PositionSpec {
    fn validate(&self) -> Result<(), ScheduleError> {
        if self.url.is_empty() || self.url.len() > MAX_RULE_BYTES {
            return Err(ScheduleError::BadRequest(
                "position.url must be 1..=512 bytes".into(),
            ));
        }
        Ok(())
    }
}

/// The recurring-task body of `POST /agent/schedule`.
///
/// Exactly one of `cronish` / `repeat_window_secs` must be present. Both are
/// kept as strings/numbers in the stored JSON rather than flattened into
/// columns: the store filters on `active`, nothing else, and a new cadence
/// kind should not be a migration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScheduleSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub profile_id: ProfileId,
    pub task: String,
    /// Cron-ish expression, e.g. `"*/15 * * * *"`. Validated for shape, not
    /// for a full cron grammar: five whitespace-separated fields of digits,
    /// `*`, `/`, `,`, `-`, or a named shorthand (`hourly`, `daily`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cronish: Option<String>,
    /// Or: run every N seconds inside the launch window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_window_secs: Option<u64>,
    /// Optional randomizable firing jitter window (`0..=3600` seconds) added on
    /// top of the cadence so recurring tasks do not fire on rigid second
    /// boundaries.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub jitter_secs: u64,
    /// Optional `{start, end}` RFC-3339 bounds the schedule may fire in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_window: Option<LaunchWindow>,
    /// Lower runs first. Schedules with the same priority keep insertion order.
    #[serde(default)]
    pub priority: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observes: Vec<ObserveSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub positions: Vec<PositionSpec>,
    /// Reconnect a dropped browser mid-run instead of failing the run.
    #[serde(default)]
    pub job_reconnect: bool,
    /// Optional per-schedule step limit (`1..=200`); falls back to the profile's default step limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// RFC-3339 bounds a schedule may fire in. `end` exclusive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LaunchWindow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
}

impl ScheduleSpec {
    /// Validates the parts the store cannot. Called on create and update so
    /// an invalid row can never be persisted, whichever endpoint wrote it.
    pub fn validate(&self) -> Result<(), ScheduleError> {
        let name = self.name.trim();
        if name.is_empty() || name.len() > MAX_SCHEDULE_NAME_BYTES {
            return Err(ScheduleError::BadRequest(format!(
                "schedule name must be 1..={MAX_SCHEDULE_NAME_BYTES} bytes"
            )));
        }
        let task = self.task.trim();
        if task.is_empty() {
            return Err(ScheduleError::BadRequest("the task is empty".into()));
        }
        if task.len() > crate::agent::MAX_TASK_BYTES {
            return Err(ScheduleError::BadRequest(format!(
                "the task is {} bytes, over the {} byte limit",
                task.len(),
                crate::agent::MAX_TASK_BYTES
            )));
        }
        let has_cron = self
            .cronish
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty());
        let has_window = self.repeat_window_secs.is_some_and(|s| s > 0);
        if has_cron == has_window {
            return Err(ScheduleError::BadRequest(
                "exactly one of `cronish` or `repeat_window_secs` is required".into(),
            ));
        }
        if let Some(cron) = &self.cronish {
            let c = cron.trim();
            if c.len() > MAX_RULE_BYTES {
                return Err(ScheduleError::BadRequest("cronish is too long".into()));
            }
            if !matches!(c, "hourly" | "daily" | "weekly" | "minutely") && !is_cronish(c) {
                return Err(ScheduleError::BadRequest(format!(
                    "cronish {c:?} is not five cron fields or a named shorthand"
                )));
            }
        }
        if let Some(w) = &self.launch_window {
            for ts in [&w.start, &w.end].into_iter().flatten() {
                if time::OffsetDateTime::parse(ts, &time::format_description::well_known::Rfc3339)
                    .is_err()
                {
                    return Err(ScheduleError::BadRequest(format!(
                        "launch_window bound {ts:?} is not RFC 3339"
                    )));
                }
            }
        }
        if self.observes.len() > MAX_OBSERVES {
            return Err(ScheduleError::BadRequest(format!(
                "at most {MAX_OBSERVES} observes are allowed"
            )));
        }
        for o in &self.observes {
            o.validate()?;
        }
        if self.positions.len() > MAX_POSITIONS {
            return Err(ScheduleError::BadRequest(format!(
                "at most {MAX_POSITIONS} positions are allowed"
            )));
        }
        for p in &self.positions {
            p.validate()?;
        }
        if self.jitter_secs > 3_600 {
            return Err(ScheduleError::BadRequest(
                "jitter_secs must be at most 3600 seconds".into(),
            ));
        }
        if let Some(steps) = self.max_steps {
            if steps == 0 || steps > crate::agent::MAX_STEPS_CAP {
                return Err(ScheduleError::BadRequest(format!(
                    "max_steps must be between 1 and {} (got {steps})",
                    crate::agent::MAX_STEPS_CAP
                )));
            }
        }
        if let Some(k) = &self.idempotency_key {
            if k.trim().len() > 128 {
                return Err(ScheduleError::BadRequest(
                    "idempotency_key must be at most 128 bytes".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Accepts five whitespace-separated cron fields (`* / , -` digits) or a
/// shorthand. Shape only: an over-specific grammar here would reject a valid
/// `crontab` dialect this crate does not need to model yet.
fn is_cronish(expr: &str) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    fields.iter().all(|f| {
        !f.is_empty()
            && f.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'*' | b'/' | b',' | b'-'))
    })
}

/// One record of the scheduler starting (or trying to start) a task.
///
/// Appended by the coordinator on every fire and readable through
/// `GET /agent/schedule/{id}/runs`, so "did this actually run" has an answer
/// that outlives a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleRunRow {
    pub schedule_id: String,
    /// Task journal id when the start was accepted, `None` when refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// `started` | `refused`
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub fired_at: String,
}

/// The schedule as a client sees it: spec fields plus store-managed state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScheduleView {
    pub id: String,
    pub name: String,
    pub profile_id: ProfileId,
    pub active: bool,
    pub spec: ScheduleSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl ScheduleView {
    fn from_row(row: StoredScheduleRow) -> Option<Self> {
        let spec: ScheduleSpec = serde_json::from_str(&row.spec_json).ok()?;
        Some(Self {
            id: row.id,
            name: row.name,
            profile_id: row.profile_id,
            active: row.active,
            spec,
            idempotency_key: row.idempotency_key,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

/// Why a schedule operation failed. Mirrors [`crate::service::ApiError`]'s
/// status mapping so the HTTP layer has nothing to re-decide.
#[derive(Debug, thiserror::Error)]
pub enum ScheduleError {
    #[error("{0}")]
    BadRequest(String),

    #[error("no such schedule")]
    NoSuchSchedule,

    #[error("store error: {0}")]
    Store(String),
}

impl From<hollow_store::StoreError> for ScheduleError {
    fn from(e: hollow_store::StoreError) -> Self {
        match e {
            hollow_store::StoreError::RowNotFound(what) => {
                ScheduleError::BadRequest(format!("{what} not found"))
            }
            hollow_store::StoreError::NotFound(p) => {
                ScheduleError::BadRequest(format!("profile {p} not found"))
            }
            other => ScheduleError::Store(other.to_string()),
        }
    }
}

impl From<ApiError> for ScheduleError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::BadRequest(m) => ScheduleError::BadRequest(m),
            ApiError::NotFound(what) => ScheduleError::BadRequest(format!("{what} not found")),
            other => ScheduleError::Store(other.to_string()),
        }
    }
}

impl From<ScheduleError> for ApiError {
    fn from(e: ScheduleError) -> Self {
        match e {
            ScheduleError::BadRequest(m) => ApiError::BadRequest(m),
            ScheduleError::NoSuchSchedule => ApiError::NotFound("schedule".into()),
            ScheduleError::Store(m) => ApiError::Internal(m),
        }
    }
}

/// Owns schedules: CRUD through [`hollow_store::ScheduleStore`], the firing
/// tick, and the recent-run log.
///
/// One coordinator per process, shared by HTTP and MCP, so a schedule created
/// over either front end is the schedule the tick fires.
pub struct ScheduleCoordinator {
    service: Arc<Service>,
    harness: Arc<HarnessCoordinator>,
    /// Firing log, newest last, capped. In memory because a run that has
    /// already been answered (started or refused) is diagnostic history, not
    /// durable state; the task journal is the durable half.
    runs: tokio::sync::Mutex<Vec<ScheduleRunRow>>,
    /// Per-schedule cadence phase tracker: schedule id -> (spec json, last fired unix timestamp).
    last_fired: tokio::sync::Mutex<HashMap<String, (String, i64)>>,
}

/// How many recent fires are kept for `GET /agent/schedules/{id}/runs`.
const MAX_KEPT_RUNS: usize = 500;

impl ScheduleCoordinator {
    pub fn new(service: Arc<Service>, harness: Arc<HarnessCoordinator>) -> Self {
        Self {
            service,
            harness,
            runs: tokio::sync::Mutex::new(Vec::new()),
            last_fired: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    // ---- CRUD ----

    /// Creates or updates a schedule. A body with an `id` that already exists
    /// is an update; without one, a fresh id is minted. An `idempotency_key`
    /// that already names a schedule returns that schedule untouched.
    pub async fn upsert(&self, spec: ScheduleSpec) -> Result<ScheduleView, ScheduleError> {
        spec.validate()?;

        if let Some(key) = spec
            .idempotency_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            if let Some(existing) = self.service.get_schedule_by_idempotency(key).await? {
                return ScheduleView::from_row(existing).ok_or_else(|| {
                    ScheduleError::Store("stored schedule spec no longer parses".into())
                });
            }
        }

        let id = match spec.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit) => {
                // An explicit id that names a schedule for another profile is
                // refused rather than overwritten: ids are client-visible
                // handles, and a silent takeover would be a rename by surprise.
                if let Some(existing) = self.service.get_schedule(explicit).await? {
                    if existing.profile_id != spec.profile_id {
                        return Err(ScheduleError::BadRequest(format!(
                            "schedule {explicit} already belongs to another profile"
                        )));
                    }
                }
                explicit.to_string()
            }
            None => format!("sch_{}", uuid::Uuid::new_v4().simple()),
        };

        self.service.assert_profile_exists(&spec.profile_id).await?;

        let row = StoredScheduleRow {
            id: id.clone(),
            name: spec.name.trim().to_string(),
            profile_id: spec.profile_id,
            active: false,
            idempotency_key: spec
                .idempotency_key
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .map(str::to_string),
            spec_json: serde_json::to_string(&spec)
                .map_err(|e| ScheduleError::Store(e.to_string()))?,
            created_at: now_rfc3339(),
            updated_at: now_rfc3339(),
        };
        let stored = self.service.upsert_schedule(&row).await?;
        self.last_fired.lock().await.remove(&id);
        ScheduleView::from_row(stored)
            .ok_or_else(|| ScheduleError::Store("stored schedule spec no longer parses".into()))
    }

    pub async fn get(&self, id: &str) -> Result<ScheduleView, ScheduleError> {
        let row = self
            .service
            .get_schedule(id)
            .await?
            .ok_or(ScheduleError::NoSuchSchedule)?;
        ScheduleView::from_row(row)
            .ok_or_else(|| ScheduleError::Store("stored schedule spec no longer parses".into()))
    }

    pub async fn list(&self, active_only: bool) -> Result<Vec<ScheduleView>, ScheduleError> {
        let rows = self.service.list_schedules(500, active_only).await?;
        Ok(rows
            .into_iter()
            .filter_map(ScheduleView::from_row)
            .collect())
    }

    pub async fn delete(&self, id: &str) -> Result<(), ScheduleError> {
        self.service.delete_schedule(id).await?;
        self.last_fired.lock().await.remove(id);
        Ok(())
    }

    pub async fn set_active(&self, id: &str, active: bool) -> Result<ScheduleView, ScheduleError> {
        self.service.set_schedule_active(id, active).await?;
        self.get(id).await
    }

    /// Recent fires for one schedule, newest first.
    pub async fn runs(&self, schedule_id: &str) -> Vec<ScheduleRunRow> {
        let runs = self.runs.lock().await;
        runs.iter()
            .rev()
            .filter(|r| r.schedule_id == schedule_id)
            .cloned()
            .collect()
    }

    async fn record_run(&self, row: ScheduleRunRow) {
        let mut runs = self.runs.lock().await;
        runs.push(row);
        let excess = runs.len().saturating_sub(MAX_KEPT_RUNS);
        runs.drain(0..excess);
    }

    // ---- firing ----

    /// Starts the tick loop. One ticker for every active schedule; a tick that
    /// finds nothing due costs one indexed query.
    pub fn spawn_ticker(self: &Arc<Self>, every_secs: u64) {
        let (_tx, rx) = tokio::sync::watch::channel(false);
        self.spawn_ticker_with_shutdown(every_secs, rx);
    }

    /// Starts the tick loop and exits cleanly when `shutdown` signals `true`
    /// or its sender is dropped.
    pub fn spawn_ticker_with_shutdown(
        self: &Arc<Self>,
        every_secs: u64,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) {
        let coordinator = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(std::time::Duration::from_secs(every_secs.max(1)));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Skip immediate boot tick so existing schedules do not stampede at startup.
            interval.tick().await;
            loop {
                tokio::select! {
                    _ = interval.tick() => {
                        coordinator.tick().await;
                    }
                    changed = shutdown.changed() => {
                        if changed.is_err() || *shutdown.borrow() {
                            break;
                        }
                    }
                }
            }
        });
    }

    /// One scheduler pass: read active schedules, fire what is due.
    ///
    /// A fire is "due" when its cadence (`repeat_window_secs` or `cronish`)
    /// permits firing at `now` relative to `last_fired` and, when set, the
    /// launch window contains `now`. A schedule whose start is refused is logged
    /// as `refused` and left active: a busy profile is a condition, not a
    /// reason to disable a recurring job.
    async fn tick(&self) {
        let Ok(schedules) = self.list(true).await else {
            return;
        };
        let now = time::OffsetDateTime::now_utc();
        let now_unix = now.unix_timestamp();
        for schedule in schedules {
            let spec_fp = serde_json::to_string(&schedule.spec).unwrap_or_default();
            let last_unix = {
                let guard = self.last_fired.lock().await;
                guard
                    .get(&schedule.id)
                    .filter(|(fp, _)| fp == &spec_fp)
                    .map(|(_, ts)| *ts)
            };
            if !due_now_with_id(&schedule.id, &schedule.spec, now, last_unix) {
                continue;
            }
            self.last_fired
                .lock()
                .await
                .insert(schedule.id.clone(), (spec_fp, now_unix));
            let profile_id = schedule.profile_id;
            let outcome = self
                .harness
                .start(
                    profile_id,
                    crate::agent::TaskSpec {
                        task: schedule.spec.task.clone(),
                        url: schedule.spec.positions.first().map(|p| p.url.clone()),
                        max_steps: schedule.spec.max_steps,
                        headless: schedule.spec.headless,
                        idempotency_key: Some(format!("sched:{}:{}", schedule.id, now_unix)),
                        ..Default::default()
                    },
                )
                .await;
            let page_url = schedule.spec.positions.first().map(|p| p.url.clone());
            let row = match outcome {
                Ok(view) => {
                    tracing::info!(
                        schedule_id = %schedule.id,
                        name = %schedule.name,
                        profile_id = %profile_id,
                        task_id = %view.id,
                        "schedule_fired"
                    );
                    let _ = self
                        .service
                        .log_activity(&hollow_store::StoredActivity {
                            id: uuid::Uuid::new_v4().to_string(),
                            source: "schedule".into(),
                            profile_id: Some(profile_id.to_string()),
                            task_id: Some(view.id.to_string()),
                            action: "schedule_fired".into(),
                            page: page_url.clone(),
                            detail: Some(format!("[{}] {}", schedule.id, schedule.name)),
                            created_at: now_rfc3339(),
                        })
                        .await;
                    ScheduleRunRow {
                        schedule_id: schedule.id.clone(),
                        task_id: Some(view.id.to_string()),
                        state: "started".into(),
                        detail: None,
                        fired_at: now_rfc3339(),
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        schedule_id = %schedule.id,
                        name = %schedule.name,
                        profile_id = %profile_id,
                        error = %e,
                        "schedule_refused"
                    );
                    let _ = self
                        .service
                        .log_activity(&hollow_store::StoredActivity {
                            id: uuid::Uuid::new_v4().to_string(),
                            source: "schedule".into(),
                            profile_id: Some(profile_id.to_string()),
                            task_id: None,
                            action: "schedule_refused".into(),
                            page: page_url,
                            detail: Some(format!("[{}] {}: {e}", schedule.id, schedule.name)),
                            created_at: now_rfc3339(),
                        })
                        .await;
                    ScheduleRunRow {
                        schedule_id: schedule.id.clone(),
                        task_id: None,
                        state: "refused".into(),
                        detail: Some(e.to_string()),
                        fired_at: now_rfc3339(),
                    }
                }
            };
            self.record_run(row).await;
        }
    }
}

/// Deterministic per-cycle jitter offset in `0..=spec.jitter_secs` seeded from
/// the schedule id and the previous fire timestamp so jitter stays stable across
/// polling ticks within a single cycle while varying across cycles and schedules.
fn cycle_jitter_secs(schedule_id: &str, jitter_secs: u64, cycle_seed: i64) -> i64 {
    if jitter_secs == 0 {
        return 0;
    }
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (cycle_seed as u64);
    for b in schedule_id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h % (jitter_secs + 1)) as i64
}

fn due_now_with_id(
    schedule_id: &str,
    spec: &ScheduleSpec,
    now: time::OffsetDateTime,
    last_fired_unix: Option<i64>,
) -> bool {
    if spec.jitter_secs > 0 {
        if let Some(last) = last_fired_unix {
            let jitter = cycle_jitter_secs(schedule_id, spec.jitter_secs, last);
            let shifted = now - time::Duration::seconds(jitter);
            return due_now(spec, shifted, Some(last));
        }
    }
    due_now(spec, now, last_fired_unix)
}

/// Whether `spec`'s launch window and cadence (`repeat_window_secs` or
/// `cronish`) permit firing at `now`, given the previous fire timestamp (if any).
fn due_now(spec: &ScheduleSpec, now: time::OffsetDateTime, last_fired_unix: Option<i64>) -> bool {
    if let Some(window) = &spec.launch_window {
        let in_window = match (&window.start, &window.end) {
            (Some(s), Some(e)) => {
                let (Ok(s), Ok(e)) = (
                    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339),
                    time::OffsetDateTime::parse(e, &time::format_description::well_known::Rfc3339),
                ) else {
                    return false;
                };
                now >= s && now < e
            }
            (Some(s), None) => matches!(
                time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339),
                Ok(s) if now >= s
            ),
            (None, Some(e)) => matches!(
                time::OffsetDateTime::parse(e, &time::format_description::well_known::Rfc3339),
                Ok(e) if now < e
            ),
            (None, None) => true,
        };
        if !in_window {
            return false;
        }
    }

    let now_unix = now.unix_timestamp();
    if let Some(secs) = spec.repeat_window_secs {
        let interval = secs.max(1) as i64;
        return match last_fired_unix {
            None => true,
            Some(last) => now_unix.saturating_sub(last) >= interval,
        };
    }

    if let Some(expr) = spec.cronish.as_deref().map(str::trim) {
        if expr == "hourly" {
            return match last_fired_unix {
                None => true,
                Some(last) => now_unix.saturating_sub(last) >= 3600,
            };
        }
        if expr == "daily" {
            return match last_fired_unix {
                None => true,
                Some(last) => now_unix.saturating_sub(last) >= 86_400,
            };
        }
        // Standard 5-field cron: deduplicate within the same UTC minute.
        if let Some(last) = last_fired_unix {
            if last.div_euclid(60) == now_unix.div_euclid(60) {
                return false;
            }
        }
        return cron_matches_utc(expr, now);
    }

    false
}

fn cron_matches_utc(expr: &str, now: time::OffsetDateTime) -> bool {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    let minute = now.minute() as u32;
    let hour = now.hour() as u32;
    let dom = now.day() as u32;
    let month = now.month() as u32;
    let dow = now.weekday().number_days_from_sunday() as u32; // 0 = Sun .. 6 = Sat

    cron_field_matches(fields[0], minute, 0, 59)
        && cron_field_matches(fields[1], hour, 0, 23)
        && cron_field_matches(fields[2], dom, 1, 31)
        && cron_field_matches(fields[3], month, 1, 12)
        && (cron_field_matches(fields[4], dow, 0, 7)
            || (dow == 0 && cron_field_matches(fields[4], 7, 0, 7)))
}

fn cron_field_matches(field: &str, value: u32, min: u32, max: u32) -> bool {
    for part in field.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (range_part, step) = match part.split_once('/') {
            Some((lhs, rhs)) => {
                let Ok(s) = rhs.parse::<u32>() else {
                    continue;
                };
                if s == 0 {
                    continue;
                }
                (lhs, s)
            }
            None => (part, 1),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) else {
                continue;
            };
            (a, b)
        } else {
            let Ok(v) = range_part.parse::<u32>() else {
                continue;
            };
            if step == 1 {
                if v == value {
                    return true;
                }
                continue;
            }
            (v, max)
        };
        if value >= start && value <= end && (value - start).is_multiple_of(step) {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Budget snapshot
// ---------------------------------------------------------------------------

/// What one open session is committed to, as `GET /agent/budget` reports it.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct SessionBudgetView {
    pub id: String,
    pub profile_id: ProfileId,
    pub action_budget: u32,
    pub actions_remaining: u32,
    pub lease_expires_at: String,
}

/// The machine's live commitments, as `GET /agent/budget` reports them.
///
/// Read-only on purpose: this is the endpoint an orchestrator polls before
/// deciding to submit more work, so every number is one the corresponding
/// module already enforces.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct BudgetSnapshot {
    pub active_tasks: usize,
    pub max_concurrent_tasks: usize,
    pub open_sessions: usize,
    pub max_concurrent_sessions: usize,
    pub sessions: Vec<SessionBudgetView>,
    /// Batch slots in use right now (live partitions against the batch cap).
    pub batch_concurrency: usize,
    pub batch_concurrency_max: usize,
    /// Cumulative token & estimated USD spend across agent tasks in this process (`#6`).
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub total_tokens: u64,
    pub estimated_cost_usd: f64,
    pub completed_tasks: u64,
    pub failed_tasks: u64,
}

/// The session-side cap, mirrored from `hollow_gateway` so this module does
/// not have to reach into its session manager.
pub const MAX_CONCURRENT_SESSIONS: usize = hollow_gateway::MAX_CONCURRENT_SESSIONS;

/// Batch fan-out cap, mirrored from the batch coordinator's constants.
pub const MAX_BATCH_CONCURRENCY: usize = crate::batches::MAX_BATCH_CONCURRENCY;

/// Builds the snapshot from the runner and hub the router already holds.
pub async fn budget_snapshot(harness: &HarnessCoordinator) -> BudgetSnapshot {
    let sessions = harness.sessions().list().await;
    let session_views: Vec<SessionBudgetView> = sessions
        .iter()
        .map(|s| SessionBudgetView {
            id: s.id.clone(),
            profile_id: s.profile_id,
            action_budget: s.action_budget,
            actions_remaining: s.actions_remaining,
            lease_expires_at: s.lease_expires_at.clone(),
        })
        .collect();
    let totals = harness.usage_totals();
    BudgetSnapshot {
        active_tasks: harness.active_task_count(),
        max_concurrent_tasks: harness.max_concurrent_tasks(),
        open_sessions: session_views.len(),
        max_concurrent_sessions: MAX_CONCURRENT_SESSIONS,
        sessions: session_views,
        batch_concurrency: harness.batches().live_partition_count().await,
        batch_concurrency_max: MAX_BATCH_CONCURRENCY,
        total_prompt_tokens: totals.total_prompt_tokens,
        total_completion_tokens: totals.total_completion_tokens,
        total_tokens: totals.total_tokens,
        estimated_cost_usd: totals.estimated_cost_usd,
        completed_tasks: totals.completed_tasks,
        failed_tasks: totals.failed_tasks,
    }
}

// ---------------------------------------------------------------------------
// Overlay-run bridge
// ---------------------------------------------------------------------------

/// The body of `POST /agent/overlay-run`: the same
/// `{"task": ..., "url": ...}` the in-page bar forwards through the
/// `__hollowRun` binding.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct OverlayRunBody {
    pub task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// What one overlay-run submission produced.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct OverlayRunResult {
    pub ok: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

/// Longest starting URL the bar forwards, mirrored from the gateway.
pub const MAX_URL_BYTES: usize = 2048;

/// Validates and runs one overlay-style start on `profile`.
///
/// The same caps as the bar (`hollow_gateway::MAX_TASK_BYTES`) and the same
/// reply shape, so the bar's sentence and this endpoint's message cannot
/// drift: both come from the runner's own refusals.
pub async fn run_overlay(
    harness: &Arc<HarnessCoordinator>,
    profile: ProfileId,
    body: OverlayRunBody,
) -> OverlayRunResult {
    let task = body.task.trim().to_string();
    if task.is_empty() || task.len() > crate::agent::MAX_TASK_BYTES {
        return OverlayRunResult {
            ok: false,
            message: "That task was empty or too long.".into(),
            task_id: None,
        };
    }
    let url = body
        .url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty() && u.len() <= MAX_URL_BYTES)
        .map(str::to_string);

    let outcome = harness
        .start(
            profile,
            crate::agent::TaskSpec {
                task,
                url,
                ..Default::default()
            },
        )
        .await;
    match outcome {
        Ok(view) => OverlayRunResult {
            ok: true,
            message: "Started. The steps appear in Hollow, on the Agent tab.".into(),
            task_id: Some(view.id.to_string()),
        },
        Err(e) => OverlayRunResult {
            ok: false,
            message: crate::agent::overlay_refusal_message(&e),
            task_id: None,
        },
    }
}

/// The observe passthrough for scheduled runs: opens a session if needed and
/// reads one page snapshot, so an [`ObserveSpec`] can be evaluated without a
/// full task.
pub async fn observe_now(
    harness: &HarnessCoordinator,
    profile: ProfileId,
) -> Result<crate::sessions::SessionObservation, ScheduleError> {
    let hub = harness.sessions();
    // Reuse the profile's session when one is open; the schedule should not
    // fight the imperative plane for the one-session-per-profile slot.
    let existing = hub
        .list()
        .await
        .into_iter()
        .find(|s| s.profile_id == profile);
    let id = match existing {
        Some(s) => s.id,
        None => {
            let view = hub
                .open(profile, crate::sessions::SessionOpenSpec::default())
                .await
                .map_err(|e| ScheduleError::Store(e.to_string()))?;
            view.id
        }
    };
    hub.observe(&id, crate::sessions::SessionObserveRequest::default())
        .await
        .map_err(|e| ScheduleError::Store(e.to_string()))
}

/// Wires the launcher's overlay channel to the runner and starts serving it.
///
/// Called once at startup, from `hollow-api`'s `main`: the sender lives in the
/// launcher (so a launch can build a tap from it) and the receiver is drained
/// here (so a bar's Run button starts a task). A second call would orphan the
/// first receiver, which is why it takes `&mut Option` and no-ops once wired.
pub async fn wire_overlay(
    launcher: &Launcher,
    _harness: &Arc<HarnessCoordinator>,
    wired: &mut Option<mpsc::UnboundedReceiver<hollow_gateway::OverlayRun>>,
) {
    if wired.is_some() {
        return;
    }
    let (tx, rx) = mpsc::unbounded_channel::<hollow_gateway::OverlayRun>();
    launcher.set_overlay_runs(tx).await;
    let _ = wired.insert(rx);
}

/// Starts draining a previously-wired overlay receiver.
pub fn serve_overlay(
    harness: &Arc<HarnessCoordinator>,
    rx: mpsc::UnboundedReceiver<hollow_gateway::OverlayRun>,
) {
    Arc::clone(harness).serve_overlay_runs(rx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> ScheduleSpec {
        ScheduleSpec {
            name: "Morning sweep".into(),
            profile_id: ProfileId::new(),
            task: "check the dashboard".into(),
            cronish: Some("*/15 * * * *".into()),
            ..Default::default()
        }
    }

    #[test]
    fn a_valid_spec_passes_validation() {
        assert!(spec().validate().is_ok());
    }

    #[test]
    fn too_long_name_fails() {
        let mut spec = spec();
        spec.name = "x".repeat(MAX_SCHEDULE_NAME_BYTES + 1);
        assert!(spec.validate().is_err());
    }

    #[test]
    fn exactly_one_cadence_is_required() {
        let mut no_cadence = spec();
        no_cadence.cronish = None;
        no_cadence.repeat_window_secs = None;
        assert!(no_cadence.validate().is_err());

        let mut two_cadences = spec();
        two_cadences.repeat_window_secs = Some(60);
        assert!(two_cadences.validate().is_err());
    }

    #[test]
    fn malformed_cronish_is_rejected() {
        let mut spec = spec();
        spec.cronish = Some("every hour on the half hour".into());
        assert!(spec.validate().is_err());
    }

    #[test]
    fn a_named_shorthand_is_accepted() {
        let mut spec = spec();
        spec.cronish = Some("hourly".into());
        assert!(spec.validate().is_ok());
    }

    #[test]
    fn due_now_enforces_repeat_window_and_cron_cadence() {
        let t0 = time::OffsetDateTime::parse(
            "2026-11-24T10:15:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        let t_plus_60 = t0 + time::Duration::seconds(60);
        let t_plus_300 = t0 + time::Duration::seconds(300);

        // Repeat window: fires first time, waits until interval elapses.
        let mut rep = spec();
        rep.cronish = None;
        rep.repeat_window_secs = Some(300);
        assert!(due_now(&rep, t0, None));
        assert!(!due_now(&rep, t_plus_60, Some(t0.unix_timestamp())));
        assert!(due_now(&rep, t_plus_300, Some(t0.unix_timestamp())));

        // 5-field cron: */15 * * * * matches :15, skips :16, deduplicates within :15.
        let cron = spec();
        assert!(due_now(&cron, t0, None));
        assert!(!due_now(
            &cron,
            t0 + time::Duration::seconds(30),
            Some(t0.unix_timestamp())
        ));
        assert!(!due_now(&cron, t_plus_60, None));
        assert!(due_now(
            &cron,
            t0 + time::Duration::minutes(15),
            Some(t0.unix_timestamp())
        ));

        // Named shorthands: hourly / daily enforce 3600s / 86400s.
        let mut daily = spec();
        daily.cronish = Some("daily".into());
        assert!(due_now(&daily, t0, None));
        assert!(!due_now(
            &daily,
            t0 + time::Duration::hours(2),
            Some(t0.unix_timestamp())
        ));
        assert!(due_now(
            &daily,
            t0 + time::Duration::hours(24),
            Some(t0.unix_timestamp())
        ));
    }

    #[test]
    fn jitter_secs_validates_bounds_and_offsets_repeat_cadence() {
        let mut bad = spec();
        bad.jitter_secs = 3_601;
        assert!(bad.validate().is_err());

        let mut jittered = spec();
        jittered.cronish = None;
        jittered.repeat_window_secs = Some(300);
        jittered.jitter_secs = 120;
        assert!(jittered.validate().is_ok());

        let t0 = time::OffsetDateTime::parse(
            "2026-11-24T10:15:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
        // First fire has no prior timestamp, so it is due immediately.
        assert!(due_now_with_id("sch_alpha", &jittered, t0, None));
        // Well before base window: never due.
        assert!(!due_now_with_id(
            "sch_alpha",
            &jittered,
            t0 + time::Duration::seconds(120),
            Some(t0.unix_timestamp()),
        ));
        // Once base window + max jitter has elapsed, guaranteed due.
        assert!(due_now_with_id(
            "sch_alpha",
            &jittered,
            t0 + time::Duration::seconds(421),
            Some(t0.unix_timestamp()),
        ));
    }
}
