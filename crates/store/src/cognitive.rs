//! Persistent storage for Hollow's Cognitive, Autonomy, and Collaboration layers (v17):
//! - **Pillar 1**: Three-tier memory (`episodic`, `semantic`, `procedural`) + sleep consolidation
//! - **Pillar 2 & 7**: Live subtask DAG, `plan_delta` replanning records, Task Ledger, and resumable checkpoints
//! - **Pillar 4**: Versioned, parameterized Procedural Skill Library with decay pruning
//! - **Pillar 6**: Proactive event subscriptions / standing goals + daily initiative budget cap
//! - **Pillar 8**: Multi-agent orchestration runs, lease-fenced shared blackboard, and typed worker messages

use crate::automation::now_rfc3339;
use crate::memory::{
    extract_intent_keywords, AgentMemoryKind, AgentMemoryStore, StoredAgentMemoryRow,
    DEFAULT_MEMORY_ACCOUNT_ID,
};
use crate::StoreError;
use hollow_core::ProfileId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const V17_COGNITIVE_AUTONOMY_COLLABORATION: &str = r#"
CREATE TABLE IF NOT EXISTS agent_episodic_logs (
    id              TEXT PRIMARY KEY NOT NULL,
    account_id      TEXT NOT NULL DEFAULT 'local-default',
    profile_id      TEXT,
    task_id         TEXT NOT NULL,
    origin          TEXT NOT NULL DEFAULT '*',
    goal            TEXT NOT NULL,
    outcome_state   TEXT NOT NULL,
    step_count      INTEGER NOT NULL DEFAULT 0,
    summary         TEXT NOT NULL,
    raw_trace_json  TEXT NOT NULL DEFAULT '[]',
    consolidated    INTEGER NOT NULL DEFAULT 0,
    noise_score     REAL NOT NULL DEFAULT 0.0,
    created_at      TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_episodic_logs_unconsolidated
    ON agent_episodic_logs(account_id, consolidated, created_at DESC);

CREATE TABLE IF NOT EXISTS agent_skills (
    id                TEXT PRIMARY KEY NOT NULL,
    name              TEXT NOT NULL UNIQUE,
    version           INTEGER NOT NULL DEFAULT 1,
    description       TEXT NOT NULL,
    use_when          TEXT NOT NULL,
    dont_use_when     TEXT NOT NULL DEFAULT '',
    origin_pattern    TEXT NOT NULL DEFAULT '*',
    parameters_json   TEXT NOT NULL DEFAULT '[]',
    recipe_steps_json TEXT NOT NULL DEFAULT '[]',
    guidance_prompt   TEXT NOT NULL,
    source_task_id    TEXT,
    success_count     INTEGER NOT NULL DEFAULT 1,
    fail_count        INTEGER NOT NULL DEFAULT 0,
    decay_score       REAL NOT NULL DEFAULT 0.0,
    last_used_at      TEXT,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_skills_origin
    ON agent_skills(origin_pattern, decay_score ASC, success_count DESC);

CREATE TABLE IF NOT EXISTS agent_task_checkpoints (
    task_id                TEXT PRIMARY KEY NOT NULL,
    profile_id             TEXT NOT NULL,
    goal                   TEXT NOT NULL,
    current_url            TEXT,
    step_cursor            INTEGER NOT NULL DEFAULT 0,
    model_id               TEXT,
    plan_dag_json          TEXT NOT NULL DEFAULT '[]',
    plan_deltas_json       TEXT NOT NULL DEFAULT '[]',
    ledger_json            TEXT NOT NULL DEFAULT '{}',
    matched_skill_ids_json TEXT NOT NULL DEFAULT '[]',
    resumable              INTEGER NOT NULL DEFAULT 1,
    updated_at             TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_task_checkpoints_profile
    ON agent_task_checkpoints(profile_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS agent_event_triggers (
    id                  TEXT PRIMARY KEY NOT NULL,
    name                TEXT NOT NULL,
    profile_id          TEXT NOT NULL,
    kind                TEXT NOT NULL,
    condition_json      TEXT NOT NULL DEFAULT '{}',
    goal_template       TEXT NOT NULL,
    enabled             INTEGER NOT NULL DEFAULT 1,
    cooldown_secs       INTEGER NOT NULL DEFAULT 300,
    last_observed_hash  TEXT,
    last_fired_at       TEXT,
    fire_count          INTEGER NOT NULL DEFAULT 0,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_event_triggers_enabled
    ON agent_event_triggers(enabled, kind);

CREATE TABLE IF NOT EXISTS agent_initiative_budget (
    date_utc            TEXT PRIMARY KEY NOT NULL,
    actions_used        INTEGER NOT NULL DEFAULT 0,
    daily_cap           INTEGER NOT NULL DEFAULT 15,
    blocked_count       INTEGER NOT NULL DEFAULT 0,
    updated_at          TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_orchestration_runs (
    id                  TEXT PRIMARY KEY NOT NULL,
    profile_id          TEXT,
    goal                TEXT NOT NULL,
    done_criteria       TEXT NOT NULL,
    state               TEXT NOT NULL,
    max_iterations      INTEGER NOT NULL DEFAULT 6,
    iterations_used     INTEGER NOT NULL DEFAULT 0,
    max_tokens          INTEGER NOT NULL DEFAULT 32000,
    tokens_used         INTEGER NOT NULL DEFAULT 0,
    plan_dag_json       TEXT NOT NULL DEFAULT '[]',
    artifacts_json      TEXT NOT NULL DEFAULT '[]',
    arbiter_notes_json  TEXT NOT NULL DEFAULT '[]',
    final_result        TEXT,
    error               TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_orchestration_runs_created
    ON agent_orchestration_runs(created_at DESC);

CREATE TABLE IF NOT EXISTS agent_blackboard_entries (
    run_id              TEXT NOT NULL,
    key                 TEXT NOT NULL,
    value_json          TEXT NOT NULL,
    author_role         TEXT NOT NULL,
    confidence          REAL NOT NULL DEFAULT 0.8,
    fencing_token       INTEGER NOT NULL DEFAULT 1,
    lease_owner         TEXT,
    lease_expires_at    TEXT,
    updated_at          TEXT NOT NULL,
    PRIMARY KEY (run_id, key),
    FOREIGN KEY (run_id) REFERENCES agent_orchestration_runs(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS agent_worker_messages (
    id                  TEXT PRIMARY KEY NOT NULL,
    run_id              TEXT NOT NULL,
    seq                 INTEGER NOT NULL,
    from_role           TEXT NOT NULL,
    to_role             TEXT NOT NULL,
    subtask_id          TEXT,
    artifact_json       TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES agent_orchestration_runs(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_worker_messages_run_seq
    ON agent_worker_messages(run_id, seq ASC);
"#;

// ============================================================================
// 1. Three-Tier Persistent Memory & Sleep Consolidation (Pillar 1)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryTier {
    Episodic,
    Semantic,
    Procedural,
}

impl MemoryTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Episodic => "episodic",
            Self::Semantic => "semantic",
            Self::Procedural => "procedural",
        }
    }

    pub fn from_kind(kind: AgentMemoryKind) -> Self {
        match kind {
            AgentMemoryKind::FastPath | AgentMemoryKind::PitfallAvoidance => Self::Procedural,
            AgentMemoryKind::SelectorHint
            | AgentMemoryKind::DomainFact
            | AgentMemoryKind::OperatorRule => Self::Semantic,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EpisodicLogInput {
    pub account_id: String,
    pub profile_id: Option<ProfileId>,
    pub task_id: String,
    pub origin: String,
    pub goal: String,
    pub outcome_state: String,
    pub step_count: u32,
    pub summary: String,
    pub raw_trace_json: String,
    pub noise_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StoredEpisodicLog {
    pub id: String,
    pub account_id: String,
    pub profile_id: Option<ProfileId>,
    pub task_id: String,
    pub origin: String,
    pub goal: String,
    pub outcome_state: String,
    pub step_count: u32,
    pub summary: String,
    pub raw_trace_json: String,
    pub consolidated: bool,
    pub noise_score: f64,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ThreeTierMemoryStats {
    pub episodic_raw: u64,
    pub episodic_unconsolidated: u64,
    pub semantic_facts: u64,
    pub procedural_recipes: u64,
    pub skills_active: u64,
    pub last_consolidated_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SleepConsolidationReport {
    pub episodes_scanned: usize,
    pub semantic_distilled: usize,
    pub procedural_distilled: usize,
    pub noise_discarded: usize,
    pub old_episodes_pruned: usize,
    pub consolidated_at: String,
}

pub struct EpisodicMemoryStore<'a> {
    conn: &'a Connection,
}

impl<'a> EpisodicMemoryStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn record(&self, input: &EpisodicLogInput) -> Result<StoredEpisodicLog, StoreError> {
        let id = Uuid::new_v4().to_string();
        let account_id = if input.account_id.trim().is_empty() {
            DEFAULT_MEMORY_ACCOUNT_ID.to_string()
        } else {
            input.account_id.trim().to_string()
        };
        let origin = AgentMemoryStore::normalize_origin(&input.origin);
        let now = now_rfc3339();
        let goal: String = input.goal.trim().chars().take(480).collect();
        let summary: String = input.summary.trim().chars().take(1_200).collect();
        let noise = input.noise_score.clamp(0.0, 1.0);
        let pid_str = input.profile_id.map(|p| p.to_string());

        self.conn.execute(
            "INSERT INTO agent_episodic_logs (
                id, account_id, profile_id, task_id, origin, goal, outcome_state,
                step_count, summary, raw_trace_json, consolidated, noise_score, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11, ?12)",
            params![
                id,
                account_id,
                pid_str,
                input.task_id,
                origin,
                goal,
                input.outcome_state,
                input.step_count as i64,
                summary,
                input.raw_trace_json,
                noise,
                now,
            ],
        )?;

        Ok(StoredEpisodicLog {
            id,
            account_id,
            profile_id: input.profile_id,
            task_id: input.task_id.clone(),
            origin,
            goal,
            outcome_state: input.outcome_state.clone(),
            step_count: input.step_count,
            summary,
            raw_trace_json: input.raw_trace_json.clone(),
            consolidated: false,
            noise_score: noise,
            created_at: now,
        })
    }

    pub fn list(
        &self,
        account_id: &str,
        unconsolidated_only: bool,
        limit: usize,
    ) -> Result<Vec<StoredEpisodicLog>, StoreError> {
        let acct = if account_id.trim().is_empty() {
            DEFAULT_MEMORY_ACCOUNT_ID
        } else {
            account_id.trim()
        };
        let cap = limit.clamp(1, 500) as i64;
        let sql = if unconsolidated_only {
            "SELECT id, account_id, profile_id, task_id, origin, goal, outcome_state,
                    step_count, summary, raw_trace_json, consolidated, noise_score, created_at
             FROM agent_episodic_logs
             WHERE account_id = ?1 AND consolidated = 0
             ORDER BY created_at DESC LIMIT ?2"
        } else {
            "SELECT id, account_id, profile_id, task_id, origin, goal, outcome_state,
                    step_count, summary, raw_trace_json, consolidated, noise_score, created_at
             FROM agent_episodic_logs
             WHERE account_id = ?1
             ORDER BY created_at DESC LIMIT ?2"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![acct, cap], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn tier_stats(&self, account_id: &str) -> Result<ThreeTierMemoryStats, StoreError> {
        let acct = if account_id.trim().is_empty() {
            DEFAULT_MEMORY_ACCOUNT_ID
        } else {
            account_id.trim()
        };
        let episodic_raw: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM agent_episodic_logs WHERE account_id = ?1",
            params![acct],
            |r| r.get(0),
        )?;
        let episodic_unconsolidated: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM agent_episodic_logs WHERE account_id = ?1 AND consolidated = 0",
            params![acct],
            |r| r.get(0),
        )?;
        let semantic_facts: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM agent_memories
             WHERE account_id = ?1 AND kind IN ('domain_fact', 'operator_rule', 'selector_hint')",
            params![acct],
            |r| r.get(0),
        )?;
        let procedural_recipes: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM agent_memories
             WHERE account_id = ?1 AND kind IN ('fast_path', 'pitfall_avoidance')",
            params![acct],
            |r| r.get(0),
        )?;
        let skills_active: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM agent_skills WHERE decay_score < 0.75",
            [],
            |r| r.get(0),
        )?;
        let last_consolidated_at: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM store_meta WHERE key = 'last_sleep_consolidation_at'",
                [],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .and_then(|bytes| String::from_utf8(bytes).ok());

        Ok(ThreeTierMemoryStats {
            episodic_raw: episodic_raw.max(0) as u64,
            episodic_unconsolidated: episodic_unconsolidated.max(0) as u64,
            semantic_facts: semantic_facts.max(0) as u64,
            procedural_recipes: procedural_recipes.max(0) as u64,
            skills_active: skills_active.max(0) as u64,
            last_consolidated_at,
        })
    }

    /// Periodic "sleep" consolidation pass: compresses raw unconsolidated episodic
    /// interaction logs into deduplicated semantic domain facts & procedural patterns,
    /// discards pure noise, and prunes old consolidated episodic rows past `retention_limit`.
    pub fn consolidate_sleep(
        &self,
        account_id: &str,
        retention_limit: usize,
    ) -> Result<SleepConsolidationReport, StoreError> {
        let acct = if account_id.trim().is_empty() {
            DEFAULT_MEMORY_ACCOUNT_ID
        } else {
            account_id.trim()
        };
        let unconsolidated = self.list(acct, true, 250)?;
        let mem_store = AgentMemoryStore::new(self.conn);
        let now = now_rfc3339();

        let mut semantic_distilled = 0usize;
        let mut procedural_distilled = 0usize;
        let mut noise_discarded = 0usize;

        for ep in &unconsolidated {
            // Discard zero-step cancellations or high-noise transient aborts
            let is_noise = ep.noise_score >= 0.80
                || (ep.step_count == 0 && ep.outcome_state != "done")
                || ep.summary.trim().len() < 8;
            if is_noise {
                self.conn.execute(
                    "DELETE FROM agent_episodic_logs WHERE id = ?1",
                    params![ep.id],
                )?;
                noise_discarded += 1;
                continue;
            }

            let kws = extract_intent_keywords(&format!("{} {}", ep.goal, ep.summary), 14).join(" ");
            if ep.outcome_state == "done" {
                let sem_title = format!(
                    "Verified outcome on {}: {}",
                    ep.origin,
                    ep.goal.chars().take(72).collect::<String>()
                );
                let _ = mem_store.upsert(&StoredAgentMemoryRow {
                    id: String::new(),
                    account_id: acct.to_string(),
                    profile_id: ep.profile_id,
                    origin: ep.origin.clone(),
                    kind: AgentMemoryKind::DomainFact,
                    trigger_keywords: kws.clone(),
                    title: sem_title,
                    content: ep.summary.clone(),
                    confidence: 0.82,
                    recall_count: 0,
                    success_count: 1,
                    fail_count: 0,
                    avg_steps_to_complete: Some(ep.step_count as f64),
                    source_task_id: Some(ep.task_id.clone()),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                    last_recalled_at: None,
                })?;
                semantic_distilled += 1;

                if ep.step_count >= 2 && !ep.raw_trace_json.is_empty() && ep.raw_trace_json != "[]"
                {
                    let proc_title = format!(
                        "Consolidated recipe: {}",
                        ep.goal.chars().take(72).collect::<String>()
                    );
                    let proc_body = format!(
                        "Completed in {} steps on {}. Trace digest: {}",
                        ep.step_count,
                        ep.origin,
                        ep.raw_trace_json.chars().take(700).collect::<String>()
                    );
                    let _ = mem_store.upsert(&StoredAgentMemoryRow {
                        id: String::new(),
                        account_id: acct.to_string(),
                        profile_id: ep.profile_id,
                        origin: ep.origin.clone(),
                        kind: AgentMemoryKind::FastPath,
                        trigger_keywords: kws,
                        title: proc_title,
                        content: proc_body,
                        confidence: 0.80,
                        recall_count: 0,
                        success_count: 1,
                        fail_count: 0,
                        avg_steps_to_complete: Some(ep.step_count as f64),
                        source_task_id: Some(ep.task_id.clone()),
                        created_at: now.clone(),
                        updated_at: now.clone(),
                        last_recalled_at: None,
                    })?;
                    procedural_distilled += 1;
                }
            } else if ep.outcome_state == "failed" && ep.step_count >= 2 {
                let pitfall_title = format!(
                    "Avoid failure on {}: {}",
                    ep.origin,
                    ep.goal.chars().take(64).collect::<String>()
                );
                let _ = mem_store.upsert(&StoredAgentMemoryRow {
                    id: String::new(),
                    account_id: acct.to_string(),
                    profile_id: ep.profile_id,
                    origin: ep.origin.clone(),
                    kind: AgentMemoryKind::PitfallAvoidance,
                    trigger_keywords: kws,
                    title: pitfall_title,
                    content: ep.summary.clone(),
                    confidence: 0.74,
                    recall_count: 0,
                    success_count: 0,
                    fail_count: 1,
                    avg_steps_to_complete: None,
                    source_task_id: Some(ep.task_id.clone()),
                    created_at: now.clone(),
                    updated_at: now.clone(),
                    last_recalled_at: None,
                })?;
                procedural_distilled += 1;
            }

            self.conn.execute(
                "UPDATE agent_episodic_logs SET consolidated = 1 WHERE id = ?1",
                params![ep.id],
            )?;
        }

        let keep = retention_limit.clamp(20, 2_000) as i64;
        let old_episodes_pruned = self.conn.execute(
            "DELETE FROM agent_episodic_logs
             WHERE account_id = ?1 AND consolidated = 1
               AND id NOT IN (
                   SELECT id FROM agent_episodic_logs
                   WHERE account_id = ?1 AND consolidated = 1
                   ORDER BY created_at DESC
                   LIMIT ?2
               )",
            params![acct, keep],
        )?;

        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES ('last_sleep_consolidation_at', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![now.as_bytes()],
        )?;

        Ok(SleepConsolidationReport {
            episodes_scanned: unconsolidated.len(),
            semantic_distilled,
            procedural_distilled,
            noise_discarded,
            old_episodes_pruned,
            consolidated_at: now,
        })
    }

    fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEpisodicLog> {
        let pid_opt: Option<String> = row.get(2)?;
        let profile_id = pid_opt
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok())
            .map(ProfileId::from_uuid);
        Ok(StoredEpisodicLog {
            id: row.get(0)?,
            account_id: row.get(1)?,
            profile_id,
            task_id: row.get(3)?,
            origin: row.get(4)?,
            goal: row.get(5)?,
            outcome_state: row.get(6)?,
            step_count: row.get::<_, i64>(7)?.max(0) as u32,
            summary: row.get(8)?,
            raw_trace_json: row.get(9)?,
            consolidated: row.get::<_, i64>(10)? != 0,
            noise_score: row.get(11)?,
            created_at: row.get(12)?,
        })
    }
}

// ============================================================================
// 2. Procedural Skill Library (Pillar 4)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SkillParameterSpec {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SkillInput {
    pub name: String,
    pub description: String,
    pub use_when: String,
    #[serde(default)]
    pub dont_use_when: String,
    #[serde(default)]
    pub origin_pattern: String,
    #[serde(default)]
    pub parameters: Vec<SkillParameterSpec>,
    #[serde(default)]
    pub recipe_steps: Vec<String>,
    pub guidance_prompt: String,
    #[serde(default)]
    pub source_task_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StoredSkill {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub description: String,
    pub use_when: String,
    pub dont_use_when: String,
    pub origin_pattern: String,
    pub parameters: Vec<SkillParameterSpec>,
    pub recipe_steps: Vec<String>,
    pub guidance_prompt: String,
    pub source_task_id: Option<String>,
    pub success_count: u32,
    pub fail_count: u32,
    pub decay_score: f64,
    pub last_used_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub struct SkillStore<'a> {
    conn: &'a Connection,
}

impl<'a> SkillStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(&self, input: &SkillInput) -> Result<StoredSkill, StoreError> {
        let name: String = input.name.trim().chars().take(120).collect();
        let description: String = input.description.trim().chars().take(400).collect();
        let use_when: String = input.use_when.trim().chars().take(400).collect();
        let guidance: String = input.guidance_prompt.trim().chars().take(2_400).collect();
        if name.is_empty() || description.is_empty() || guidance.is_empty() {
            return Err(StoreError::Validation(
                "skill name, description, and guidance_prompt are required".into(),
            ));
        }
        let dont_use_when: String = input.dont_use_when.trim().chars().take(400).collect();
        let origin_pattern = if input.origin_pattern.trim().is_empty() {
            "*".to_string()
        } else {
            AgentMemoryStore::normalize_origin(&input.origin_pattern)
        };
        let params_json =
            serde_json::to_string(&input.parameters).unwrap_or_else(|_| "[]".to_string());
        let steps_json =
            serde_json::to_string(&input.recipe_steps).unwrap_or_else(|_| "[]".to_string());
        let now = now_rfc3339();

        let existing: Option<StoredSkill> = self
            .conn
            .query_row(
                "SELECT id, name, version, description, use_when, dont_use_when, origin_pattern,
                        parameters_json, recipe_steps_json, guidance_prompt, source_task_id,
                        success_count, fail_count, decay_score, last_used_at, created_at, updated_at
                 FROM agent_skills WHERE lower(name) = lower(?1) LIMIT 1",
                params![name],
                Self::map_row,
            )
            .optional()?;

        if let Some(prev) = existing {
            let changed =
                prev.guidance_prompt != guidance || prev.recipe_steps != input.recipe_steps;
            let next_version = if changed {
                prev.version.saturating_add(1)
            } else {
                prev.version
            };
            let next_decay = (prev.decay_score * 0.7).max(0.0);
            let next_success = prev.success_count.saturating_add(1);
            self.conn.execute(
                "UPDATE agent_skills
                 SET version = ?1, description = ?2, use_when = ?3, dont_use_when = ?4,
                     origin_pattern = ?5, parameters_json = ?6, recipe_steps_json = ?7,
                     guidance_prompt = ?8, source_task_id = COALESCE(?9, source_task_id),
                     success_count = ?10, decay_score = ?11, updated_at = ?12
                 WHERE id = ?13",
                params![
                    next_version as i64,
                    description,
                    use_when,
                    dont_use_when,
                    origin_pattern,
                    params_json,
                    steps_json,
                    guidance,
                    input.source_task_id,
                    next_success as i64,
                    next_decay,
                    now,
                    prev.id,
                ],
            )?;
            return self
                .get(&prev.id)?
                .ok_or_else(|| StoreError::RowNotFound(prev.id));
        }

        let id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO agent_skills (
                id, name, version, description, use_when, dont_use_when, origin_pattern,
                parameters_json, recipe_steps_json, guidance_prompt, source_task_id,
                success_count, fail_count, decay_score, last_used_at, created_at, updated_at
             ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, 0, 0.0, NULL, ?11, ?12)",
            params![
                id,
                name,
                description,
                use_when,
                dont_use_when,
                origin_pattern,
                params_json,
                steps_json,
                guidance,
                input.source_task_id,
                now,
                now,
            ],
        )?;
        self.get(&id)?.ok_or(StoreError::RowNotFound(id))
    }

    pub fn get(&self, id: &str) -> Result<Option<StoredSkill>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, version, description, use_when, dont_use_when, origin_pattern,
                        parameters_json, recipe_steps_json, guidance_prompt, source_task_id,
                        success_count, fail_count, decay_score, last_used_at, created_at, updated_at
                 FROM agent_skills WHERE id = ?1",
                params![id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<StoredSkill>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, version, description, use_when, dont_use_when, origin_pattern,
                    parameters_json, recipe_steps_json, guidance_prompt, source_task_id,
                    success_count, fail_count, decay_score, last_used_at, created_at, updated_at
             FROM agent_skills
             ORDER BY decay_score ASC, success_count DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM agent_skills WHERE id = ?1", params![id])?;
        Ok(deleted > 0)
    }

    /// Dual-predicate skill matcher: checks `origin_pattern`, scores positive overlap
    /// against `name` + `description` + `use_when`, rejects `dont_use_when` matches,
    /// and ignores decayed skills (`decay_score >= 0.75`).
    pub fn match_for_task(
        &self,
        origin: Option<&str>,
        goal: &str,
        limit: usize,
    ) -> Result<Vec<StoredSkill>, StoreError> {
        let norm_origin = origin.map(AgentMemoryStore::normalize_origin);
        let goal_kws = extract_intent_keywords(goal, 18);
        let goal_lower = goal.to_ascii_lowercase();
        let all = self.list()?;

        let mut scored: Vec<(f64, StoredSkill)> = Vec::new();
        for skill in all {
            if skill.decay_score >= 0.75 {
                continue;
            }
            let origin_bonus = if skill.origin_pattern == "*" {
                0.2
            } else if norm_origin.as_deref() == Some(skill.origin_pattern.as_str()) {
                1.5
            } else {
                continue;
            };

            if !skill.dont_use_when.trim().is_empty() {
                let neg_kws = extract_intent_keywords(&skill.dont_use_when, 10);
                let neg_hit = !neg_kws.is_empty()
                    && neg_kws
                        .iter()
                        .filter(|k| k.len() >= 4 && goal_lower.contains(k.as_str()))
                        .count()
                        >= 2;
                if neg_hit {
                    continue;
                }
            }

            let haystack = format!("{} {} {}", skill.name, skill.description, skill.use_when)
                .to_ascii_lowercase();
            let overlap = goal_kws
                .iter()
                .filter(|kw| haystack.contains(kw.as_str()))
                .count();
            if overlap == 0 && origin_bonus < 1.0 {
                continue;
            }
            let reliability = f64::from(skill.success_count)
                / f64::from(skill.success_count.saturating_add(skill.fail_count).max(1));
            let score = origin_bonus + (overlap as f64 * 0.65) + reliability - skill.decay_score;
            if score >= 0.75 {
                scored.push((score, skill));
            }
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored
            .into_iter()
            .take(limit.clamp(1, 8))
            .map(|(_, s)| s)
            .collect())
    }

    pub fn record_outcome(
        &self,
        id: &str,
        succeeded: bool,
    ) -> Result<Option<StoredSkill>, StoreError> {
        let Some(prev) = self.get(id)? else {
            return Ok(None);
        };
        let now = now_rfc3339();
        let (succ, fail, decay) = if succeeded {
            (
                prev.success_count.saturating_add(1),
                prev.fail_count,
                (prev.decay_score * 0.6).max(0.0),
            )
        } else {
            (
                prev.success_count,
                prev.fail_count.saturating_add(1),
                (prev.decay_score + 0.28).min(1.0),
            )
        };
        self.conn.execute(
            "UPDATE agent_skills
             SET success_count = ?1, fail_count = ?2, decay_score = ?3,
                 last_used_at = ?4, updated_at = ?4
             WHERE id = ?5",
            params![succ as i64, fail as i64, decay, now, id],
        )?;
        self.get(id)
    }

    /// Prunes skills whose `decay_score >= threshold` and `fail_count >= success_count`.
    pub fn prune_decayed(&self, threshold: f64) -> Result<usize, StoreError> {
        let cutoff = threshold.clamp(0.3, 1.0);
        let removed = self.conn.execute(
            "DELETE FROM agent_skills WHERE decay_score >= ?1 AND fail_count >= success_count",
            params![cutoff],
        )?;
        Ok(removed)
    }

    fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredSkill> {
        let params_raw: String = row.get(7)?;
        let steps_raw: String = row.get(8)?;
        let parameters: Vec<SkillParameterSpec> =
            serde_json::from_str(&params_raw).unwrap_or_default();
        let recipe_steps: Vec<String> = serde_json::from_str(&steps_raw).unwrap_or_default();
        Ok(StoredSkill {
            id: row.get(0)?,
            name: row.get(1)?,
            version: row.get::<_, i64>(2)?.max(1) as u32,
            description: row.get(3)?,
            use_when: row.get(4)?,
            dont_use_when: row.get(5)?,
            origin_pattern: row.get(6)?,
            parameters,
            recipe_steps,
            guidance_prompt: row.get(9)?,
            source_task_id: row.get(10)?,
            success_count: row.get::<_, i64>(11)?.max(0) as u32,
            fail_count: row.get::<_, i64>(12)?.max(0) as u32,
            decay_score: row.get(13)?,
            last_used_at: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
        })
    }
}

// ============================================================================
// 3. Dynamic Task DAG, PlanDelta, Task Ledger & Checkpoints (Pillars 2 & 7)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubtaskStatus {
    Pending,
    Ready,
    Running,
    Done,
    Blocked,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlanSubtaskNode {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub status: SubtaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_role: Option<String>,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlanDeltaAction {
    Retry,
    Reroute,
    Ask,
    Abort,
}

impl PlanDeltaAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::Reroute => "reroute",
            Self::Ask => "ask",
            Self::Abort => "abort",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlanDeltaRecord {
    pub at_step: u32,
    pub surprise: String,
    pub action: PlanDeltaAction,
    pub rationale: String,
    #[serde(default)]
    pub updated_nodes: Vec<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskLedger {
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub blocked: Vec<String>,
    #[serde(default)]
    pub next: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub intermediate_findings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StoredTaskCheckpoint {
    pub task_id: String,
    pub profile_id: ProfileId,
    pub goal: String,
    pub current_url: Option<String>,
    pub step_cursor: u32,
    pub model_id: Option<String>,
    pub plan_dag: Vec<PlanSubtaskNode>,
    pub plan_deltas: Vec<PlanDeltaRecord>,
    pub ledger: TaskLedger,
    pub matched_skill_ids: Vec<String>,
    pub resumable: bool,
    pub updated_at: String,
}

/// Decomposes a natural-language goal into a live dependency DAG of subtasks.
pub fn build_initial_plan_dag(goal: &str) -> Vec<PlanSubtaskNode> {
    let normalized = goal.replace(" then ", " -> ").replace('\n', "; ");
    let segments: Vec<String> = normalized
        .split([';', '→'])
        .flat_map(|part| part.split(" -> "))
        .map(str::trim)
        .filter(|s| s.len() >= 4)
        .take(6)
        .map(str::to_string)
        .collect();

    if segments.len() >= 2 {
        let mut nodes = Vec::with_capacity(segments.len() + 1);
        for (i, seg) in segments.into_iter().enumerate() {
            let id = format!("subtask_{}", i + 1);
            let deps = if i == 0 {
                Vec::new()
            } else {
                vec![format!("subtask_{i}")]
            };
            nodes.push(PlanSubtaskNode {
                id,
                title: seg.chars().take(140).collect(),
                depends_on: deps,
                status: if i == 0 {
                    SubtaskStatus::Running
                } else {
                    SubtaskStatus::Pending
                },
                assigned_role: Some("operator".into()),
                attempts: 0,
                evidence: None,
            });
        }
        let last_id = format!("subtask_{}", nodes.len());
        nodes.push(PlanSubtaskNode {
            id: format!("subtask_{}", nodes.len() + 1),
            title: "Verify result satisfies goal & proofs".into(),
            depends_on: vec![last_id],
            status: SubtaskStatus::Pending,
            assigned_role: Some("critic".into()),
            attempts: 0,
            evidence: None,
        });
        return nodes;
    }

    vec![
        PlanSubtaskNode {
            id: "subtask_1".into(),
            title: "Navigate & observe target state".into(),
            depends_on: vec![],
            status: SubtaskStatus::Running,
            assigned_role: Some("researcher".into()),
            attempts: 0,
            evidence: None,
        },
        PlanSubtaskNode {
            id: "subtask_2".into(),
            title: format!(
                "Execute goal: {}",
                goal.trim().chars().take(110).collect::<String>()
            ),
            depends_on: vec!["subtask_1".into()],
            status: SubtaskStatus::Pending,
            assigned_role: Some("operator".into()),
            attempts: 0,
            evidence: None,
        },
        PlanSubtaskNode {
            id: "subtask_3".into(),
            title: "Self-critique & verify final output".into(),
            depends_on: vec!["subtask_2".into()],
            status: SubtaskStatus::Pending,
            assigned_role: Some("critic".into()),
            attempts: 0,
            evidence: None,
        },
    ]
}

/// Computes a structured `plan_delta` decision (`retry | reroute | ask | abort`)
/// whenever reality diverges during execution (failed step, stall, challenge, or constraint shift).
pub fn compute_plan_delta(
    at_step: u32,
    surprise: &str,
    attempts_on_current: u32,
    remaining_step_budget: u32,
    high_stakes: bool,
) -> PlanDeltaRecord {
    let lower = surprise.to_ascii_lowercase();
    let (action, rationale) = if remaining_step_budget == 0 {
        (
            PlanDeltaAction::Abort,
            "No step budget remaining to recover safely; aborting instead of grinding.".to_string(),
        )
    } else if lower.contains("captcha")
        || lower.contains("two_factor")
        || lower.contains("2fa")
        || lower.contains("login")
        || lower.contains("sign in")
        || lower.contains("permission")
        || (high_stakes && attempts_on_current >= 1)
    {
        (
            PlanDeltaAction::Ask,
            "Surprise involves authentication, verification, or high-stakes ambiguity; escalating to human.".to_string(),
        )
    } else if attempts_on_current == 0 && !lower.contains("stall") && !lower.contains("cycle") {
        (
            PlanDeltaAction::Retry,
            "First transient failure on current subtask; retrying after fresh DOM observation."
                .to_string(),
        )
    } else if attempts_on_current <= 2 && remaining_step_budget >= 2 {
        (
            PlanDeltaAction::Reroute,
            "Direct approach stalled or failed; rerouting DAG via alternate navigation/extraction path.".to_string(),
        )
    } else {
        (
            PlanDeltaAction::Ask,
            "Multiple recovery attempts exhausted without convergence; asking operator before continuing.".to_string(),
        )
    };

    PlanDeltaRecord {
        at_step,
        surprise: surprise.chars().take(280).collect(),
        action,
        rationale,
        updated_nodes: Vec::new(),
        timestamp: now_rfc3339(),
    }
}

/// Derives a crisp `TaskLedger` (`done`, `blocked`, `next`, `open_questions`) from the DAG and recent trace.
pub fn sync_ledger_from_dag(
    dag: &[PlanSubtaskNode],
    recent_step_summaries: &[String],
    open_question: Option<&str>,
) -> TaskLedger {
    let mut ledger = TaskLedger::default();
    for node in dag {
        match node.status {
            SubtaskStatus::Done => ledger.done.push(node.title.clone()),
            SubtaskStatus::Blocked | SubtaskStatus::Failed => {
                ledger.blocked.push(node.title.clone());
            }
            SubtaskStatus::Running | SubtaskStatus::Ready | SubtaskStatus::Pending => {
                ledger.next.push(node.title.clone());
            }
            SubtaskStatus::Skipped => {}
        }
    }
    if let Some(q) = open_question.map(str::trim).filter(|s| !s.is_empty()) {
        ledger.open_questions.push(q.to_string());
    }
    for item in recent_step_summaries.iter().rev().take(4).rev() {
        ledger.intermediate_findings.push(item.clone());
    }
    ledger
}

pub struct CheckpointStore<'a> {
    conn: &'a Connection,
}

impl<'a> CheckpointStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(&self, cp: &StoredTaskCheckpoint) -> Result<(), StoreError> {
        let dag_json = serde_json::to_string(&cp.plan_dag).unwrap_or_else(|_| "[]".into());
        let deltas_json = serde_json::to_string(&cp.plan_deltas).unwrap_or_else(|_| "[]".into());
        let ledger_json = serde_json::to_string(&cp.ledger).unwrap_or_else(|_| "{}".into());
        let skills_json =
            serde_json::to_string(&cp.matched_skill_ids).unwrap_or_else(|_| "[]".into());
        let now = now_rfc3339();

        self.conn.execute(
            "INSERT INTO agent_task_checkpoints (
                task_id, profile_id, goal, current_url, step_cursor, model_id,
                plan_dag_json, plan_deltas_json, ledger_json, matched_skill_ids_json,
                resumable, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(task_id) DO UPDATE SET
                current_url = excluded.current_url,
                step_cursor = excluded.step_cursor,
                model_id = COALESCE(excluded.model_id, agent_task_checkpoints.model_id),
                plan_dag_json = excluded.plan_dag_json,
                plan_deltas_json = excluded.plan_deltas_json,
                ledger_json = excluded.ledger_json,
                matched_skill_ids_json = excluded.matched_skill_ids_json,
                resumable = excluded.resumable,
                updated_at = excluded.updated_at",
            params![
                cp.task_id,
                cp.profile_id.to_string(),
                cp.goal,
                cp.current_url,
                cp.step_cursor as i64,
                cp.model_id,
                dag_json,
                deltas_json,
                ledger_json,
                skills_json,
                i64::from(cp.resumable),
                now,
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, task_id: &str) -> Result<Option<StoredTaskCheckpoint>, StoreError> {
        self.conn
            .query_row(
                "SELECT task_id, profile_id, goal, current_url, step_cursor, model_id,
                        plan_dag_json, plan_deltas_json, ledger_json, matched_skill_ids_json,
                        resumable, updated_at
                 FROM agent_task_checkpoints WHERE task_id = ?1",
                params![task_id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_resumable(
        &self,
        profile_id: Option<&ProfileId>,
        limit: usize,
    ) -> Result<Vec<StoredTaskCheckpoint>, StoreError> {
        let cap = limit.clamp(1, 100) as i64;
        let mut out = Vec::new();
        if let Some(pid) = profile_id {
            let mut stmt = self.conn.prepare(
                "SELECT task_id, profile_id, goal, current_url, step_cursor, model_id,
                        plan_dag_json, plan_deltas_json, ledger_json, matched_skill_ids_json,
                        resumable, updated_at
                 FROM agent_task_checkpoints
                 WHERE profile_id = ?1 AND resumable = 1
                 ORDER BY updated_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![pid.to_string(), cap], Self::map_row)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT task_id, profile_id, goal, current_url, step_cursor, model_id,
                        plan_dag_json, plan_deltas_json, ledger_json, matched_skill_ids_json,
                        resumable, updated_at
                 FROM agent_task_checkpoints
                 WHERE resumable = 1
                 ORDER BY updated_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![cap], Self::map_row)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredTaskCheckpoint> {
        let pid_str: String = row.get(1)?;
        let profile_id = Uuid::parse_str(&pid_str)
            .map(ProfileId::from_uuid)
            .map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, e.into())
            })?;
        let dag_raw: String = row.get(6)?;
        let deltas_raw: String = row.get(7)?;
        let ledger_raw: String = row.get(8)?;
        let skills_raw: String = row.get(9)?;
        Ok(StoredTaskCheckpoint {
            task_id: row.get(0)?,
            profile_id,
            goal: row.get(2)?,
            current_url: row.get(3)?,
            step_cursor: row.get::<_, i64>(4)?.max(0) as u32,
            model_id: row.get(5)?,
            plan_dag: serde_json::from_str(&dag_raw).unwrap_or_default(),
            plan_deltas: serde_json::from_str(&deltas_raw).unwrap_or_default(),
            ledger: serde_json::from_str(&ledger_raw).unwrap_or_default(),
            matched_skill_ids: serde_json::from_str(&skills_raw).unwrap_or_default(),
            resumable: row.get::<_, i64>(10)? != 0,
            updated_at: row.get(11)?,
        })
    }
}

// ============================================================================
// 4. Proactive Event Subscriptions & Daily Initiative Budget (Pillar 6)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProactiveTriggerKind {
    FileChanged,
    UrlThreshold,
    StandingGoal,
    WebhookEvent,
    ScheduleWakeup,
}

impl ProactiveTriggerKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::FileChanged => "file_changed",
            Self::UrlThreshold => "url_threshold",
            Self::StandingGoal => "standing_goal",
            Self::WebhookEvent => "webhook_event",
            Self::ScheduleWakeup => "schedule_wakeup",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, StoreError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "file_changed" => Ok(Self::FileChanged),
            "url_threshold" => Ok(Self::UrlThreshold),
            "standing_goal" => Ok(Self::StandingGoal),
            "webhook_event" => Ok(Self::WebhookEvent),
            "schedule_wakeup" => Ok(Self::ScheduleWakeup),
            other => Err(StoreError::Validation(format!(
                "unknown proactive trigger kind: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EventTriggerInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub profile_id: ProfileId,
    pub kind: ProactiveTriggerKind,
    #[serde(default)]
    pub condition: serde_json::Value,
    pub goal_template: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_cooldown_secs")]
    pub cooldown_secs: u64,
}

fn default_true() -> bool {
    true
}

fn default_cooldown_secs() -> u64 {
    300
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StoredEventTrigger {
    pub id: String,
    pub name: String,
    pub profile_id: ProfileId,
    pub kind: ProactiveTriggerKind,
    pub condition: serde_json::Value,
    pub goal_template: String,
    pub enabled: bool,
    pub cooldown_secs: u64,
    pub last_observed_hash: Option<String>,
    pub last_fired_at: Option<String>,
    pub fire_count: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct InitiativeBudgetSnapshot {
    pub date_utc: String,
    pub actions_used: u32,
    pub daily_cap: u32,
    pub remaining: u32,
    pub blocked_count: u32,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InitiativeAcquireOutcome {
    Allowed { used: u32, cap: u32, remaining: u32 },
    Exhausted { used: u32, cap: u32 },
}

pub const DEFAULT_DAILY_INITIATIVE_CAP: u32 = 15;

pub fn today_utc_date_key() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        now.month() as u8,
        now.day()
    )
}

pub struct ProactiveStore<'a> {
    conn: &'a Connection,
}

impl<'a> ProactiveStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert_trigger(
        &self,
        input: &EventTriggerInput,
    ) -> Result<StoredEventTrigger, StoreError> {
        let name: String = input.name.trim().chars().take(120).collect();
        let goal_template: String = input.goal_template.trim().chars().take(2_000).collect();
        if name.is_empty() || goal_template.is_empty() {
            return Err(StoreError::Validation(
                "trigger name and goal_template must not be empty".into(),
            ));
        }
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let cond_json =
            serde_json::to_string(&input.condition).unwrap_or_else(|_| "{}".to_string());
        let cooldown = input.cooldown_secs.clamp(10, 86_400);
        let now = now_rfc3339();

        self.conn.execute(
            "INSERT INTO agent_event_triggers (
                id, name, profile_id, kind, condition_json, goal_template,
                enabled, cooldown_secs, last_observed_hash, last_fired_at,
                fire_count, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, NULL, 0, ?9, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                profile_id = excluded.profile_id,
                kind = excluded.kind,
                condition_json = excluded.condition_json,
                goal_template = excluded.goal_template,
                enabled = excluded.enabled,
                cooldown_secs = excluded.cooldown_secs,
                updated_at = excluded.updated_at",
            params![
                id,
                name,
                input.profile_id.to_string(),
                input.kind.as_str(),
                cond_json,
                goal_template,
                i64::from(input.enabled),
                cooldown as i64,
                now,
            ],
        )?;
        self.get_trigger(&id)?.ok_or(StoreError::RowNotFound(id))
    }

    pub fn get_trigger(&self, id: &str) -> Result<Option<StoredEventTrigger>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, profile_id, kind, condition_json, goal_template,
                        enabled, cooldown_secs, last_observed_hash, last_fired_at,
                        fire_count, created_at, updated_at
                 FROM agent_event_triggers WHERE id = ?1",
                params![id],
                Self::map_trigger_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_triggers(&self, enabled_only: bool) -> Result<Vec<StoredEventTrigger>, StoreError> {
        let sql = if enabled_only {
            "SELECT id, name, profile_id, kind, condition_json, goal_template,
                    enabled, cooldown_secs, last_observed_hash, last_fired_at,
                    fire_count, created_at, updated_at
             FROM agent_event_triggers WHERE enabled = 1 ORDER BY created_at DESC"
        } else {
            "SELECT id, name, profile_id, kind, condition_json, goal_template,
                    enabled, cooldown_secs, last_observed_hash, last_fired_at,
                    fire_count, created_at, updated_at
             FROM agent_event_triggers ORDER BY created_at DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], Self::map_trigger_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_trigger(&self, id: &str) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "DELETE FROM agent_event_triggers WHERE id = ?1",
            params![id],
        )?;
        Ok(n > 0)
    }

    pub fn record_trigger_observation(
        &self,
        id: &str,
        observed_hash: &str,
    ) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE agent_event_triggers SET last_observed_hash = ?1, updated_at = ?2 WHERE id = ?3",
            params![observed_hash, now, id],
        )?;
        Ok(())
    }

    pub fn record_trigger_fired(
        &self,
        id: &str,
        observed_hash: Option<&str>,
    ) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE agent_event_triggers
             SET last_fired_at = ?1,
                 last_observed_hash = COALESCE(?2, last_observed_hash),
                 fire_count = fire_count + 1,
                 updated_at = ?1
             WHERE id = ?3",
            params![now, observed_hash, id],
        )?;
        Ok(())
    }

    pub fn configured_default_cap(&self) -> Result<u32, StoreError> {
        let cap = self
            .conn
            .query_row(
                "SELECT value FROM store_meta WHERE key = 'daily_initiative_cap'",
                [],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(DEFAULT_DAILY_INITIATIVE_CAP);
        Ok(cap.clamp(0, 500))
    }

    pub fn set_daily_cap(
        &self,
        date_utc: &str,
        cap: u32,
    ) -> Result<InitiativeBudgetSnapshot, StoreError> {
        let clamped = cap.clamp(0, 500);
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO store_meta (key, value) VALUES ('daily_initiative_cap', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![clamped.to_string().as_bytes()],
        )?;
        self.conn.execute(
            "INSERT INTO agent_initiative_budget (date_utc, actions_used, daily_cap, blocked_count, updated_at)
             VALUES (?1, 0, ?2, 0, ?3)
             ON CONFLICT(date_utc) DO UPDATE SET daily_cap = excluded.daily_cap, updated_at = excluded.updated_at",
            params![date_utc, clamped as i64, now],
        )?;
        self.get_daily_budget(date_utc)
    }

    pub fn get_daily_budget(&self, date_utc: &str) -> Result<InitiativeBudgetSnapshot, StoreError> {
        let default_cap = self.configured_default_cap()?;
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO agent_initiative_budget (date_utc, actions_used, daily_cap, blocked_count, updated_at)
             VALUES (?1, 0, ?2, 0, ?3)
             ON CONFLICT(date_utc) DO NOTHING",
            params![date_utc, default_cap as i64, now],
        )?;
        self.conn
            .query_row(
                "SELECT date_utc, actions_used, daily_cap, blocked_count, updated_at
                 FROM agent_initiative_budget WHERE date_utc = ?1",
                params![date_utc],
                |r| {
                    let used = r.get::<_, i64>(1)?.max(0) as u32;
                    let cap = r.get::<_, i64>(2)?.max(0) as u32;
                    let blocked = r.get::<_, i64>(3)?.max(0) as u32;
                    Ok(InitiativeBudgetSnapshot {
                        date_utc: r.get(0)?,
                        actions_used: used,
                        daily_cap: cap,
                        remaining: cap.saturating_sub(used),
                        blocked_count: blocked,
                        updated_at: r.get(4)?,
                    })
                },
            )
            .map_err(StoreError::from)
    }

    /// Atomically checks and consumes 1 unprompted proactive initiative unit for `date_utc`.
    pub fn try_acquire_initiative(
        &self,
        date_utc: &str,
    ) -> Result<InitiativeAcquireOutcome, StoreError> {
        let snap = self.get_daily_budget(date_utc)?;
        let now = now_rfc3339();
        if snap.actions_used >= snap.daily_cap {
            self.conn.execute(
                "UPDATE agent_initiative_budget
                 SET blocked_count = blocked_count + 1, updated_at = ?1
                 WHERE date_utc = ?2",
                params![now, date_utc],
            )?;
            return Ok(InitiativeAcquireOutcome::Exhausted {
                used: snap.actions_used,
                cap: snap.daily_cap,
            });
        }
        let next_used = snap.actions_used + 1;
        self.conn.execute(
            "UPDATE agent_initiative_budget
             SET actions_used = ?1, updated_at = ?2
             WHERE date_utc = ?3",
            params![next_used as i64, now, date_utc],
        )?;
        Ok(InitiativeAcquireOutcome::Allowed {
            used: next_used,
            cap: snap.daily_cap,
            remaining: snap.daily_cap.saturating_sub(next_used),
        })
    }

    fn map_trigger_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEventTrigger> {
        let pid_str: String = row.get(2)?;
        let profile_id = Uuid::parse_str(&pid_str)
            .map(ProfileId::from_uuid)
            .map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, e.into())
            })?;
        let kind_str: String = row.get(3)?;
        let kind =
            ProactiveTriggerKind::parse(&kind_str).unwrap_or(ProactiveTriggerKind::StandingGoal);
        let cond_raw: String = row.get(4)?;
        let condition = serde_json::from_str(&cond_raw).unwrap_or_else(|_| serde_json::json!({}));
        Ok(StoredEventTrigger {
            id: row.get(0)?,
            name: row.get(1)?,
            profile_id,
            kind,
            condition,
            goal_template: row.get(5)?,
            enabled: row.get::<_, i64>(6)? != 0,
            cooldown_secs: row.get::<_, i64>(7)?.max(10) as u64,
            last_observed_hash: row.get(8)?,
            last_fired_at: row.get(9)?,
            fire_count: row.get::<_, i64>(10)?.max(0) as u64,
            created_at: row.get(11)?,
            updated_at: row.get(12)?,
        })
    }
}

// ============================================================================
// 5. Multi-Agent Orchestration, Role Specialization & Blackboard (Pillar 8)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkerRole {
    Coordinator,
    Researcher,
    Builder,
    Critic,
    Operator,
    Arbiter,
}

impl WorkerRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Coordinator => "coordinator",
            Self::Researcher => "researcher",
            Self::Builder => "builder",
            Self::Critic => "critic",
            Self::Operator => "operator",
            Self::Arbiter => "arbiter",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "coordinator" => Self::Coordinator,
            "researcher" => Self::Researcher,
            "builder" => Self::Builder,
            "critic" => Self::Critic,
            "arbiter" => Self::Arbiter,
            _ => Self::Operator,
        }
    }
}

/// Strictly typed worker output contract (`O(N)` bounded communication, never free-form chat).
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TypedWorkerArtifact {
    pub role: WorkerRole,
    pub subtask_id: String,
    pub status: String,
    pub summary: String,
    #[serde(default)]
    pub claims: Vec<serde_json::Value>,
    #[serde(default)]
    pub proposed_actions: Vec<serde_json::Value>,
    #[serde(default)]
    pub evidence_urls: Vec<String>,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub blockers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BlackboardEntry {
    pub run_id: String,
    pub key: String,
    pub value: serde_json::Value,
    pub author_role: WorkerRole,
    pub confidence: f64,
    pub fencing_token: u64,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BlackboardWriteOutcome {
    pub entry: BlackboardEntry,
    pub conflict_with_role: Option<WorkerRole>,
    pub previous_value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ArbiterResolution {
    pub key: String,
    pub contending_roles: Vec<WorkerRole>,
    pub chosen_value: serde_json::Value,
    pub rationale: String,
    pub resolved_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkerMessageRow {
    pub id: String,
    pub run_id: String,
    pub seq: u32,
    pub from_role: WorkerRole,
    pub to_role: WorkerRole,
    pub subtask_id: Option<String>,
    pub artifact: TypedWorkerArtifact,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StoredOrchestrationRun {
    pub id: String,
    pub profile_id: Option<ProfileId>,
    pub goal: String,
    pub done_criteria: String,
    pub state: String,
    pub max_iterations: u32,
    pub iterations_used: u32,
    pub max_tokens: u32,
    pub tokens_used: u32,
    pub plan_dag: Vec<PlanSubtaskNode>,
    pub artifacts: Vec<TypedWorkerArtifact>,
    pub arbiter_notes: Vec<ArbiterResolution>,
    pub final_result: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub struct OrchestrationStore<'a> {
    conn: &'a Connection,
}

impl<'a> OrchestrationStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert_run(&self, run: &StoredOrchestrationRun) -> Result<(), StoreError> {
        let dag_json = serde_json::to_string(&run.plan_dag).unwrap_or_else(|_| "[]".into());
        let art_json = serde_json::to_string(&run.artifacts).unwrap_or_else(|_| "[]".into());
        let arb_json = serde_json::to_string(&run.arbiter_notes).unwrap_or_else(|_| "[]".into());
        let pid_str = run.profile_id.map(|p| p.to_string());
        let now = now_rfc3339();
        let created = if run.created_at.trim().is_empty() {
            now.clone()
        } else {
            run.created_at.clone()
        };

        self.conn.execute(
            "INSERT INTO agent_orchestration_runs (
                id, profile_id, goal, done_criteria, state,
                max_iterations, iterations_used, max_tokens, tokens_used,
                plan_dag_json, artifacts_json, arbiter_notes_json,
                final_result, error, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                state = excluded.state,
                iterations_used = excluded.iterations_used,
                tokens_used = excluded.tokens_used,
                plan_dag_json = excluded.plan_dag_json,
                artifacts_json = excluded.artifacts_json,
                arbiter_notes_json = excluded.arbiter_notes_json,
                final_result = excluded.final_result,
                error = excluded.error,
                updated_at = excluded.updated_at",
            params![
                run.id,
                pid_str,
                run.goal,
                run.done_criteria,
                run.state,
                run.max_iterations as i64,
                run.iterations_used as i64,
                run.max_tokens as i64,
                run.tokens_used as i64,
                dag_json,
                art_json,
                arb_json,
                run.final_result,
                run.error,
                created,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn get_run(&self, id: &str) -> Result<Option<StoredOrchestrationRun>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, profile_id, goal, done_criteria, state,
                        max_iterations, iterations_used, max_tokens, tokens_used,
                        plan_dag_json, artifacts_json, arbiter_notes_json,
                        final_result, error, created_at, updated_at
                 FROM agent_orchestration_runs WHERE id = ?1",
                params![id],
                Self::map_run_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_runs(&self, limit: usize) -> Result<Vec<StoredOrchestrationRun>, StoreError> {
        let cap = limit.clamp(1, 100) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, profile_id, goal, done_criteria, state,
                    max_iterations, iterations_used, max_tokens, tokens_used,
                    plan_dag_json, artifacts_json, arbiter_notes_json,
                    final_result, error, created_at, updated_at
             FROM agent_orchestration_runs ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![cap], Self::map_run_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Deletes an orchestration run and its associated blackboard & worker messages.
    pub fn delete_run(&self, id: &str) -> Result<bool, StoreError> {
        self.conn.execute(
            "DELETE FROM agent_blackboard_entries WHERE run_id = ?1",
            params![id],
        )?;
        self.conn.execute(
            "DELETE FROM agent_worker_messages WHERE run_id = ?1",
            params![id],
        )?;
        let affected = self.conn.execute(
            "DELETE FROM agent_orchestration_runs WHERE id = ?1",
            params![id],
        )?;
        Ok(affected > 0)
    }

    /// Writes a typed entry to the shared blackboard, incrementing the monotonic
    /// `fencing_token` and flagging cross-role conflicts for the `Arbiter` when two
    /// distinct workers write incompatible values to the same key.
    pub fn put_blackboard(
        &self,
        run_id: &str,
        key: &str,
        value: serde_json::Value,
        author_role: WorkerRole,
        confidence: f64,
        expected_fencing_token: Option<u64>,
    ) -> Result<BlackboardWriteOutcome, StoreError> {
        let existing: Option<BlackboardEntry> = self
            .conn
            .query_row(
                "SELECT run_id, key, value_json, author_role, confidence,
                        fencing_token, lease_owner, lease_expires_at, updated_at
                 FROM agent_blackboard_entries WHERE run_id = ?1 AND key = ?2",
                params![run_id, key],
                Self::map_bb_row,
            )
            .optional()?;

        if let (Some(exp), Some(prev)) = (expected_fencing_token, existing.as_ref()) {
            if prev.fencing_token != exp {
                return Err(StoreError::Validation(format!(
                    "stale blackboard fencing token on key {key}: expected {exp}, actual {}",
                    prev.fencing_token
                )));
            }
        }

        let (next_token, conflict_with_role, previous_value) = match existing {
            Some(prev) => {
                let conflict = if prev.author_role != author_role
                    && author_role != WorkerRole::Arbiter
                    && prev.value != value
                {
                    Some(prev.author_role)
                } else {
                    None
                };
                (
                    prev.fencing_token.saturating_add(1),
                    conflict,
                    Some(prev.value),
                )
            }
            None => (1, None, None),
        };

        let val_json = serde_json::to_string(&value).unwrap_or_else(|_| "null".into());
        let conf = confidence.clamp(0.0, 1.0);
        let now = now_rfc3339();
        self.conn.execute(
            "INSERT INTO agent_blackboard_entries (
                run_id, key, value_json, author_role, confidence,
                fencing_token, lease_owner, lease_expires_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?4, NULL, ?7)
             ON CONFLICT(run_id, key) DO UPDATE SET
                value_json = excluded.value_json,
                author_role = excluded.author_role,
                confidence = excluded.confidence,
                fencing_token = excluded.fencing_token,
                lease_owner = excluded.lease_owner,
                updated_at = excluded.updated_at",
            params![
                run_id,
                key,
                val_json,
                author_role.as_str(),
                conf,
                next_token as i64,
                now,
            ],
        )?;

        let entry = BlackboardEntry {
            run_id: run_id.to_string(),
            key: key.to_string(),
            value,
            author_role,
            confidence: conf,
            fencing_token: next_token,
            lease_owner: Some(author_role.as_str().to_string()),
            lease_expires_at: None,
            updated_at: now,
        };
        Ok(BlackboardWriteOutcome {
            entry,
            conflict_with_role,
            previous_value,
        })
    }

    pub fn list_blackboard(&self, run_id: &str) -> Result<Vec<BlackboardEntry>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT run_id, key, value_json, author_role, confidence,
                    fencing_token, lease_owner, lease_expires_at, updated_at
             FROM agent_blackboard_entries WHERE run_id = ?1 ORDER BY key ASC",
        )?;
        let rows = stmt.query_map(params![run_id], Self::map_bb_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn append_message(
        &self,
        run_id: &str,
        from_role: WorkerRole,
        to_role: WorkerRole,
        subtask_id: Option<&str>,
        artifact: &TypedWorkerArtifact,
    ) -> Result<WorkerMessageRow, StoreError> {
        let next_seq: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM agent_worker_messages WHERE run_id = ?1",
            params![run_id],
            |r| r.get(0),
        )?;
        let id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let art_json = serde_json::to_string(artifact).unwrap_or_else(|_| "{}".into());
        self.conn.execute(
            "INSERT INTO agent_worker_messages (
                id, run_id, seq, from_role, to_role, subtask_id, artifact_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                run_id,
                next_seq,
                from_role.as_str(),
                to_role.as_str(),
                subtask_id,
                art_json,
                now,
            ],
        )?;
        Ok(WorkerMessageRow {
            id,
            run_id: run_id.to_string(),
            seq: next_seq as u32,
            from_role,
            to_role,
            subtask_id: subtask_id.map(str::to_string),
            artifact: artifact.clone(),
            created_at: now,
        })
    }

    pub fn list_messages(&self, run_id: &str) -> Result<Vec<WorkerMessageRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run_id, seq, from_role, to_role, subtask_id, artifact_json, created_at
             FROM agent_worker_messages WHERE run_id = ?1 ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![run_id], |row| {
            let art_raw: String = row.get(6)?;
            let artifact: TypedWorkerArtifact = serde_json::from_str(&art_raw).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, e.into())
            })?;
            Ok(WorkerMessageRow {
                id: row.get(0)?,
                run_id: row.get(1)?,
                seq: row.get::<_, i64>(2)?.max(0) as u32,
                from_role: WorkerRole::parse(&row.get::<_, String>(3)?),
                to_role: WorkerRole::parse(&row.get::<_, String>(4)?),
                subtask_id: row.get(5)?,
                artifact,
                created_at: row.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn map_bb_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BlackboardEntry> {
        let val_raw: String = row.get(2)?;
        let value = serde_json::from_str(&val_raw).unwrap_or(serde_json::Value::Null);
        Ok(BlackboardEntry {
            run_id: row.get(0)?,
            key: row.get(1)?,
            value,
            author_role: WorkerRole::parse(&row.get::<_, String>(3)?),
            confidence: row.get(4)?,
            fencing_token: row.get::<_, i64>(5)?.max(1) as u64,
            lease_owner: row.get(6)?,
            lease_expires_at: row.get(7)?,
            updated_at: row.get(8)?,
        })
    }

    fn map_run_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredOrchestrationRun> {
        let pid_opt: Option<String> = row.get(1)?;
        let profile_id = pid_opt
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok())
            .map(ProfileId::from_uuid);
        let dag_raw: String = row.get(9)?;
        let art_raw: String = row.get(10)?;
        let arb_raw: String = row.get(11)?;
        Ok(StoredOrchestrationRun {
            id: row.get(0)?,
            profile_id,
            goal: row.get(2)?,
            done_criteria: row.get(3)?,
            state: row.get(4)?,
            max_iterations: row.get::<_, i64>(5)?.max(1) as u32,
            iterations_used: row.get::<_, i64>(6)?.max(0) as u32,
            max_tokens: row.get::<_, i64>(7)?.max(1) as u32,
            tokens_used: row.get::<_, i64>(8)?.max(0) as u32,
            plan_dag: serde_json::from_str(&dag_raw).unwrap_or_default(),
            artifacts: serde_json::from_str(&art_raw).unwrap_or_default(),
            arbiter_notes: serde_json::from_str(&arb_raw).unwrap_or_default(),
            final_result: row.get(12)?,
            error: row.get(13)?,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_in_memory, upsert_profile, MasterKey, SecretBox};
    use hollow_core::Profile;

    fn test_conn() -> Connection {
        let secrets = SecretBox::new(&MasterKey::from_bytes([9u8; 32]));
        open_in_memory(&secrets).unwrap()
    }

    #[test]
    fn three_tier_sleep_consolidation_distills_facts_and_discards_noise() {
        let conn = test_conn();
        let store = EpisodicMemoryStore::new(&conn);

        // 1. Noise episode (0 steps, cancelled) -> should be discarded
        store
            .record(&EpisodicLogInput {
                account_id: "acct-1".into(),
                profile_id: None,
                task_id: "t-noise".into(),
                origin: "https://shop.example.com".into(),
                goal: "check cart".into(),
                outcome_state: "cancelled".into(),
                step_count: 0,
                summary: "cancelled".into(),
                raw_trace_json: "[]".into(),
                noise_score: 0.95,
            })
            .unwrap();

        // 2. Clean multi-step episode -> should distill semantic + procedural
        store
            .record(&EpisodicLogInput {
                account_id: "acct-1".into(),
                profile_id: None,
                task_id: "t-good".into(),
                origin: "https://shop.example.com".into(),
                goal: "extract Stark Varg EX pricing".into(),
                outcome_state: "done".into(),
                step_count: 4,
                summary: "Stark Varg EX starts at $12,900 USD with 80hp option.".into(),
                raw_trace_json: r#"["navigate","click specs","read price","done"]"#.into(),
                noise_score: 0.1,
            })
            .unwrap();

        let report = store.consolidate_sleep("acct-1", 50).unwrap();
        assert_eq!(report.episodes_scanned, 2);
        assert_eq!(report.noise_discarded, 1);
        assert_eq!(report.semantic_distilled, 1);
        assert_eq!(report.procedural_distilled, 1);

        let stats = store.tier_stats("acct-1").unwrap();
        assert_eq!(stats.episodic_unconsolidated, 0);
        assert_eq!(stats.semantic_facts, 1);
        assert_eq!(stats.procedural_recipes, 1);
        assert!(stats.last_consolidated_at.is_some());
    }

    #[test]
    fn skill_library_versions_matches_and_prunes_decayed_skills() {
        let conn = test_conn();
        let store = SkillStore::new(&conn);

        let s1 = store
            .upsert(&SkillInput {
                name: "extract_product_pricing".into(),
                description: "Extract structured pricing tiers from e-commerce configurators"
                    .into(),
                use_when: "extract product price configurator specs".into(),
                dont_use_when: "account deletion or password reset".into(),
                origin_pattern: "https://starkfuture.com".into(),
                parameters: vec![SkillParameterSpec {
                    name: "currency".into(),
                    description: "Target currency".into(),
                    default_value: Some("USD".into()),
                }],
                recipe_steps: vec!["open configurator".into(), "read price block".into()],
                guidance_prompt: "Prefer read on the price summary container before done.".into(),
                source_task_id: Some("task-1".into()),
            })
            .unwrap();
        assert_eq!(s1.version, 1);

        // Updating guidance bumps version to 2
        let s2 = store
            .upsert(&SkillInput {
                name: "extract_product_pricing".into(),
                description: "Extract structured pricing tiers from e-commerce configurators"
                    .into(),
                use_when: "extract product price configurator specs".into(),
                dont_use_when: "account deletion or password reset".into(),
                origin_pattern: "https://starkfuture.com".into(),
                parameters: vec![],
                recipe_steps: vec![
                    "open configurator".into(),
                    "select trim".into(),
                    "read price block".into(),
                ],
                guidance_prompt: "Select trim first, then read price block.".into(),
                source_task_id: Some("task-2".into()),
            })
            .unwrap();
        assert_eq!(s2.version, 2);

        let matched = store
            .match_for_task(
                Some("https://starkfuture.com/varg"),
                "extract configurator product price",
                3,
            )
            .unwrap();
        assert_eq!(matched.len(), 1);

        // Repeated failures decay and prune the skill
        for _ in 0..4 {
            store.record_outcome(&s2.id, false).unwrap();
        }
        let pruned = store.prune_decayed(0.75).unwrap();
        assert_eq!(pruned, 1);
    }

    #[test]
    fn dag_plan_delta_and_checkpoint_roundtrip() {
        let conn = test_conn();
        let pid = ProfileId::new();
        let dag =
            build_initial_plan_dag("Open pricing page -> Compare Pro vs Max -> Summarize table");
        assert!(dag.len() >= 3);

        let delta = compute_plan_delta(3, "STALL RECOVERY: click had no effect", 2, 10, false);
        assert_eq!(delta.action, PlanDeltaAction::Reroute);

        let ledger = sync_ledger_from_dag(&dag, &["Observed pricing header".into()], None);
        assert!(!ledger.next.is_empty());

        let cp_store = CheckpointStore::new(&conn);
        cp_store
            .upsert(&StoredTaskCheckpoint {
                task_id: "task-cp-1".into(),
                profile_id: pid,
                goal: "Compare tiers".into(),
                current_url: Some("https://example.com/pricing".into()),
                step_cursor: 3,
                model_id: Some("qwen2.5vl:32b".into()),
                plan_dag: dag,
                plan_deltas: vec![delta],
                ledger,
                matched_skill_ids: vec![],
                resumable: true,
                updated_at: now_rfc3339(),
            })
            .unwrap();

        let loaded = cp_store.get("task-cp-1").unwrap().unwrap();
        assert_eq!(loaded.step_cursor, 3);
        assert_eq!(loaded.plan_deltas[0].action, PlanDeltaAction::Reroute);
    }

    #[test]
    fn proactive_daily_initiative_budget_enforces_cap() {
        let conn = test_conn();
        let p = Profile::new("watcher".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();

        let store = ProactiveStore::new(&conn);
        store.set_daily_cap("2026-12-03", 2).unwrap();

        let t = store
            .upsert_trigger(&EventTriggerInput {
                id: None,
                name: "Watch price drop".into(),
                profile_id: p.id,
                kind: ProactiveTriggerKind::StandingGoal,
                condition: serde_json::json!({"interval_mins": 30}),
                goal_template: "Check if price dropped below $999".into(),
                enabled: true,
                cooldown_secs: 300,
            })
            .unwrap();
        assert!(t.enabled);

        assert!(matches!(
            store.try_acquire_initiative("2026-12-03").unwrap(),
            InitiativeAcquireOutcome::Allowed { remaining: 1, .. }
        ));
        assert!(matches!(
            store.try_acquire_initiative("2026-12-03").unwrap(),
            InitiativeAcquireOutcome::Allowed { remaining: 0, .. }
        ));
        assert!(matches!(
            store.try_acquire_initiative("2026-12-03").unwrap(),
            InitiativeAcquireOutcome::Exhausted { used: 2, cap: 2 }
        ));
    }

    #[test]
    fn orchestration_blackboard_fences_tokens_and_detects_worker_conflicts() {
        let conn = test_conn();
        let store = OrchestrationStore::new(&conn);

        store
            .upsert_run(&StoredOrchestrationRun {
                id: "run-1".into(),
                profile_id: None,
                goal: "Audit checkout flow".into(),
                done_criteria: "Verified price and shipping total".into(),
                state: "running".into(),
                max_iterations: 4,
                iterations_used: 1,
                max_tokens: 16_000,
                tokens_used: 900,
                plan_dag: vec![],
                artifacts: vec![],
                arbiter_notes: vec![],
                final_result: None,
                error: None,
                created_at: now_rfc3339(),
                updated_at: now_rfc3339(),
            })
            .unwrap();

        let w1 = store
            .put_blackboard(
                "run-1",
                "shipping_total",
                serde_json::json!("$15.00"),
                WorkerRole::Researcher,
                0.85,
                None,
            )
            .unwrap();
        assert_eq!(w1.entry.fencing_token, 1);
        assert!(w1.conflict_with_role.is_none());

        // Stale fencing token is rejected
        assert!(store
            .put_blackboard(
                "run-1",
                "shipping_total",
                serde_json::json!("$0.00"),
                WorkerRole::Operator,
                0.80,
                Some(99),
            )
            .is_err());

        // Contending write from Operator with valid token increments fencing_token and flags conflict!
        let w2 = store
            .put_blackboard(
                "run-1",
                "shipping_total",
                serde_json::json!("$0.00"),
                WorkerRole::Operator,
                0.88,
                Some(1),
            )
            .unwrap();
        assert_eq!(w2.entry.fencing_token, 2);
        assert_eq!(w2.conflict_with_role, Some(WorkerRole::Researcher));
    }
}
