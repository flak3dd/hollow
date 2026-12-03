//! Continuous-learning Agent Memory Store (`Schema v12`).
//!
//! Stores per-account episodic, procedural, and semantic memories distilled from
//! autonomous browser attempts (`fast_path`, `pitfall_avoidance`, `selector_hint`,
//! `domain_fact`, `operator_rule`). Frequently recalled, high-success memories
//! rank higher during hot-path step grounding so repeat and related tasks converge
//! in fewer steps with lower latency.

use hollow_core::ProfileId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

use crate::automation::now_rfc3339;
use crate::StoreError;

pub const DEFAULT_MEMORY_ACCOUNT_ID: &str = "local-default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMemoryKind {
    /// Compact winning navigation/action trajectory that completed a task cleanly.
    FastPath,
    /// Lesson distilled from a failed step, stale selector, modal trap, or proof failure.
    PitfallAvoidance,
    /// Verified element role/label/selector landmark on a specific origin.
    SelectorHint,
    /// Provenance-backed site or workflow fact extracted during prior runs.
    DomainFact,
    /// Explicit standing instruction pinned by the operator.
    OperatorRule,
}

impl AgentMemoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FastPath => "fast_path",
            Self::PitfallAvoidance => "pitfall_avoidance",
            Self::SelectorHint => "selector_hint",
            Self::DomainFact => "domain_fact",
            Self::OperatorRule => "operator_rule",
        }
    }

    pub fn prompt_tag(self) -> &'static str {
        match self {
            Self::FastPath => "FAST PATH",
            Self::PitfallAvoidance => "AVOID PITFALL",
            Self::SelectorHint => "SELECTOR HINT",
            Self::DomainFact => "DOMAIN FACT",
            Self::OperatorRule => "OPERATOR RULE",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fast_path" | "fastpath" => Self::FastPath,
            "pitfall_avoidance" | "pitfall" => Self::PitfallAvoidance,
            "selector_hint" | "selector" => Self::SelectorHint,
            "operator_rule" | "rule" => Self::OperatorRule,
            _ => Self::DomainFact,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredAgentMemoryRow {
    pub id: String,
    pub account_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    pub origin: String,
    pub kind: AgentMemoryKind,
    #[serde(default)]
    pub trigger_keywords: String,
    pub title: String,
    pub content: String,
    pub confidence: f64,
    pub recall_count: u64,
    pub success_count: u64,
    pub fail_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_steps_to_complete: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_task_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_recalled_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentMemoryStats {
    pub account_id: String,
    pub total_memories: usize,
    pub distinct_origins: usize,
    pub fast_paths_count: usize,
    pub pitfalls_count: usize,
    pub total_recalls: u64,
    pub total_successes: u64,
    pub avg_confidence: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_steps_learned: Option<f64>,
    pub estimated_speedup_pct: f64,
}

/// Tokenizes task or memory text into normalized lowercase intent keywords (`len >= 3`,
/// stopwords removed) for fast local BM25-like recall scoring.
pub fn extract_intent_keywords(text: &str, max_tokens: usize) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "your", "have", "are", "was",
        "were", "will", "can", "open", "page", "site", "web", "browser", "https", "http", "www",
        "com", "org", "net", "then", "please", "find", "get", "use", "using", "click", "fill",
        "task", "run",
    ];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tok in text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .map(|s| s.trim_matches(['-', '_']).to_ascii_lowercase())
    {
        if tok.len() < 3 || tok.len() > 36 {
            continue;
        }
        if STOP.contains(&tok.as_str()) {
            continue;
        }
        if seen.insert(tok.clone()) {
            out.push(tok);
            if out.len() >= max_tokens {
                break;
            }
        }
    }
    out
}

pub struct AgentMemoryStore<'a> {
    conn: &'a Connection,
}

impl<'a> AgentMemoryStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    fn normalize_account(account_id: &str) -> String {
        let t = account_id.trim();
        if t.is_empty() {
            DEFAULT_MEMORY_ACCOUNT_ID.to_string()
        } else {
            t.chars().take(96).collect()
        }
    }

    pub fn normalize_origin(origin: &str) -> String {
        let t = origin.trim();
        if t.is_empty() || t == "*" {
            return "*".to_string();
        }
        let lower = t.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("https://")
            .map(|r| ("https://", r))
            .or_else(|| lower.strip_prefix("http://").map(|r| ("http://", r)))
        {
            let host_port = rest.1.split(['/', '?', '#']).next().unwrap_or(rest.1);
            if !host_port.is_empty() {
                return format!("{}{}", rest.0, host_port);
            }
        }
        format!(
            "https://{}",
            lower.split(['/', '?', '#']).next().unwrap_or(&lower)
        )
    }

    /// Upserts or reinforces an agent memory row. If a memory with the same
    /// `(account_id, origin, kind, title)` already exists, reinforces its counts,
    /// confidence, and step-efficiency moving average instead of duplicating rows.
    pub fn upsert(&self, input: &StoredAgentMemoryRow) -> Result<StoredAgentMemoryRow, StoreError> {
        let account_id = Self::normalize_account(&input.account_id);
        let origin = Self::normalize_origin(&input.origin);
        let title: String = input.title.trim().chars().take(180).collect();
        let content: String = input.content.trim().chars().take(1_600).collect();
        if title.is_empty() || content.is_empty() {
            return Err(StoreError::Validation(
                "memory title and content must not be empty".into(),
            ));
        }
        let keywords = if input.trigger_keywords.trim().is_empty() {
            extract_intent_keywords(&format!("{title} {content}"), 16).join(" ")
        } else {
            input.trigger_keywords.trim().chars().take(256).collect()
        };
        let now = now_rfc3339();

        let existing: Option<StoredAgentMemoryRow> = self
            .conn
            .query_row(
                "SELECT id, account_id, profile_id, origin, kind, trigger_keywords, title, content,
                        confidence, recall_count, success_count, fail_count, avg_steps_to_complete,
                        source_task_id, created_at, updated_at, last_recalled_at
                 FROM agent_memories
                 WHERE account_id = ?1 AND origin = ?2 AND kind = ?3 AND lower(title) = lower(?4)
                 LIMIT 1",
                params![account_id, origin, input.kind.as_str(), title],
                Self::map_row,
            )
            .optional()?;

        if let Some(prev) = existing {
            let merged_conf = if input.kind == AgentMemoryKind::OperatorRule {
                1.0
            } else {
                ((prev.confidence * 0.65) + (input.confidence * 0.35) + 0.04).clamp(0.15, 0.99)
            };
            let merged_steps = match (prev.avg_steps_to_complete, input.avg_steps_to_complete) {
                (Some(a), Some(b)) => Some((a * 0.65) + (b * 0.35)),
                (None, Some(b)) => Some(b),
                (Some(a), None) => Some(a),
                (None, None) => None,
            };
            let updated = StoredAgentMemoryRow {
                id: prev.id,
                account_id,
                profile_id: input.profile_id.or(prev.profile_id),
                origin,
                kind: input.kind,
                trigger_keywords: keywords,
                title,
                content,
                confidence: merged_conf,
                recall_count: prev.recall_count.max(input.recall_count),
                success_count: prev
                    .success_count
                    .saturating_add(input.success_count.max(1)),
                fail_count: prev.fail_count.saturating_add(input.fail_count),
                avg_steps_to_complete: merged_steps,
                source_task_id: input.source_task_id.clone().or(prev.source_task_id),
                created_at: prev.created_at,
                updated_at: now,
                last_recalled_at: input.last_recalled_at.clone().or(prev.last_recalled_at),
            };
            self.write_row(&updated)?;
            return Ok(updated);
        }

        let id = if input.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            input.id.trim().to_string()
        };
        let row = StoredAgentMemoryRow {
            id,
            account_id,
            profile_id: input.profile_id,
            origin,
            kind: input.kind,
            trigger_keywords: keywords,
            title,
            content,
            confidence: if input.kind == AgentMemoryKind::OperatorRule {
                1.0
            } else {
                input.confidence.clamp(0.15, 0.99)
            },
            recall_count: input.recall_count,
            success_count: input.success_count,
            fail_count: input.fail_count,
            avg_steps_to_complete: input.avg_steps_to_complete,
            source_task_id: input.source_task_id.clone(),
            created_at: if input.created_at.trim().is_empty() {
                now.clone()
            } else {
                input.created_at.clone()
            },
            updated_at: now,
            last_recalled_at: input.last_recalled_at.clone(),
        };
        self.write_row(&row)?;
        Ok(row)
    }

    fn write_row(&self, row: &StoredAgentMemoryRow) -> Result<(), StoreError> {
        let pid_str = row.profile_id.map(|p| p.to_string());
        self.conn.execute(
            "INSERT INTO agent_memories (
                id, account_id, profile_id, origin, kind, trigger_keywords, title, content,
                confidence, recall_count, success_count, fail_count, avg_steps_to_complete,
                source_task_id, created_at, updated_at, last_recalled_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                profile_id = excluded.profile_id,
                origin = excluded.origin,
                kind = excluded.kind,
                trigger_keywords = excluded.trigger_keywords,
                title = excluded.title,
                content = excluded.content,
                confidence = excluded.confidence,
                recall_count = excluded.recall_count,
                success_count = excluded.success_count,
                fail_count = excluded.fail_count,
                avg_steps_to_complete = excluded.avg_steps_to_complete,
                source_task_id = excluded.source_task_id,
                updated_at = excluded.updated_at,
                last_recalled_at = excluded.last_recalled_at",
            params![
                row.id,
                row.account_id,
                pid_str,
                row.origin,
                row.kind.as_str(),
                row.trigger_keywords,
                row.title,
                row.content,
                row.confidence,
                row.recall_count as i64,
                row.success_count as i64,
                row.fail_count as i64,
                row.avg_steps_to_complete,
                row.source_task_id,
                row.created_at,
                row.updated_at,
                row.last_recalled_at,
            ],
        )?;
        Ok(())
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredAgentMemoryRow> {
        let pid_opt: Option<String> = r.get(2)?;
        let profile_id = pid_opt
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok())
            .map(ProfileId::from_uuid);
        let kind_str: String = r.get(4)?;
        let recall_i64: i64 = r.get(9)?;
        let succ_i64: i64 = r.get(10)?;
        let fail_i64: i64 = r.get(11)?;
        Ok(StoredAgentMemoryRow {
            id: r.get(0)?,
            account_id: r.get(1)?,
            profile_id,
            origin: r.get(3)?,
            kind: AgentMemoryKind::from_str_lossy(&kind_str),
            trigger_keywords: r.get(5)?,
            title: r.get(6)?,
            content: r.get(7)?,
            confidence: r.get(8)?,
            recall_count: recall_i64.max(0) as u64,
            success_count: succ_i64.max(0) as u64,
            fail_count: fail_i64.max(0) as u64,
            avg_steps_to_complete: r.get(12)?,
            source_task_id: r.get(13)?,
            created_at: r.get(14)?,
            updated_at: r.get(15)?,
            last_recalled_at: r.get(16)?,
        })
    }

    pub fn list(
        &self,
        account_id: &str,
        profile_id: Option<&ProfileId>,
        origin: Option<&str>,
        kind: Option<AgentMemoryKind>,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredAgentMemoryRow>, StoreError> {
        let acct = Self::normalize_account(account_id);
        let lim = limit.clamp(1, 500) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, profile_id, origin, kind, trigger_keywords, title, content,
                    confidence, recall_count, success_count, fail_count, avg_steps_to_complete,
                    source_task_id, created_at, updated_at, last_recalled_at
             FROM agent_memories
             WHERE account_id = ?1
             ORDER BY recall_count DESC, confidence DESC, updated_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![acct, lim], Self::map_row)?
            .collect::<Result<Vec<_>, _>>()?;

        let norm_origin = origin
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Self::normalize_origin);
        let q_lower = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase);

        Ok(rows
            .into_iter()
            .filter(|r| {
                if let Some(pid) = profile_id {
                    if r.profile_id.is_some() && r.profile_id.as_ref() != Some(pid) {
                        return false;
                    }
                }
                if let Some(ref orig) = norm_origin {
                    if r.origin != *orig && r.origin != "*" {
                        return false;
                    }
                }
                if let Some(k) = kind {
                    if r.kind != k {
                        return false;
                    }
                }
                if let Some(ref q) = q_lower {
                    let hay = format!(
                        "{} {} {} {}",
                        r.origin.to_ascii_lowercase(),
                        r.title.to_ascii_lowercase(),
                        r.content.to_ascii_lowercase(),
                        r.trigger_keywords.to_ascii_lowercase()
                    );
                    if !hay.contains(q) {
                        return false;
                    }
                }
                true
            })
            .collect())
    }

    /// Hot-path ranked memory retrieval called before LLM step decision.
    ///
    /// Ranks memories by **Origin Match + Intent Keyword Overlap + Confidence +
    /// Log-Frequency Boost (`ln(1 + recall_count + 2*success_count)`)** so the
    /// memories the agent calls on most frequently and succeeds with surface
    /// immediately on step 1.
    pub fn recall_for_step(
        &self,
        account_id: &str,
        profile_id: &ProfileId,
        current_origin: Option<&str>,
        task_text: &str,
        limit: usize,
    ) -> Result<Vec<StoredAgentMemoryRow>, StoreError> {
        let acct = Self::normalize_account(account_id);
        let norm_origin = current_origin
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Self::normalize_origin)
            .unwrap_or_else(|| "*".to_string());
        let pid_str = profile_id.to_string();

        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, profile_id, origin, kind, trigger_keywords, title, content,
                    confidence, recall_count, success_count, fail_count, avg_steps_to_complete,
                    source_task_id, created_at, updated_at, last_recalled_at
             FROM agent_memories
             WHERE account_id = ?1
               AND (profile_id IS NULL OR profile_id = ?2)
             ORDER BY confidence DESC, recall_count DESC
             LIMIT 160",
        )?;
        let candidates = stmt
            .query_map(params![acct, pid_str], Self::map_row)?
            .collect::<Result<Vec<_>, _>>()?;

        if candidates.is_empty() {
            return Ok(Vec::new());
        }

        let task_keywords = extract_intent_keywords(task_text, 20);
        let task_lower = task_text.to_ascii_lowercase();

        let mut scored: Vec<(f64, StoredAgentMemoryRow)> = Vec::new();
        for row in candidates {
            if row.kind != AgentMemoryKind::OperatorRule && row.confidence < 0.25 {
                continue;
            }
            let exact_origin = norm_origin != "*" && row.origin == norm_origin;
            let origin_host = row
                .origin
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            let task_mentions_origin =
                row.origin != "*" && !origin_host.is_empty() && task_lower.contains(origin_host);

            if !exact_origin && !task_mentions_origin && row.origin != "*" {
                continue;
            }

            let mut score = 0.0;
            if exact_origin {
                score += 4.5;
            } else if task_mentions_origin {
                score += 3.2;
            } else {
                score += 1.0;
            }
            if row.profile_id == Some(*profile_id) {
                score += 0.6;
            }
            if row.kind == AgentMemoryKind::OperatorRule {
                score += 3.0;
            }

            let hay = format!(
                "{} {} {}",
                row.trigger_keywords.to_ascii_lowercase(),
                row.title.to_ascii_lowercase(),
                row.content.to_ascii_lowercase()
            );
            let mut kw_hits = 0usize;
            for kw in &task_keywords {
                if hay.contains(kw.as_str()) {
                    kw_hits += 1;
                }
            }
            score += (kw_hits as f64) * 1.8;

            // Frequency & proven-success boost: memories called more often with high
            // completion rates rank ahead so repeat workflows execute at peak speed.
            let freq_term =
                (1.0 + (row.recall_count as f64) + (row.success_count as f64) * 2.0).ln() * 0.85;
            score += freq_term + row.confidence * 2.2;

            if exact_origin || row.kind == AgentMemoryKind::OperatorRule || kw_hits > 0 {
                scored.push((score, row));
            }
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored
            .into_iter()
            .take(limit.clamp(1, 12))
            .map(|(_, r)| r)
            .collect())
    }

    /// Increments `recall_count` once per task for each memory ID actually surfaced
    /// during the task.
    pub fn mark_recalled(&self, ids: &[String]) -> Result<(), StoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        let now = now_rfc3339();
        for id in ids {
            self.conn.execute(
                "UPDATE agent_memories
                 SET recall_count = recall_count + 1,
                     last_recalled_at = ?2
                 WHERE id = ?1",
                params![id, now],
            )?;
        }
        Ok(())
    }

    /// Reinforces or decays recalled memories when an automation attempt finishes.
    pub fn record_outcome_for_recalled(
        &self,
        ids: &[String],
        succeeded: bool,
        steps_taken: u32,
    ) -> Result<(), StoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        let now = now_rfc3339();
        let steps_f = (steps_taken.max(1)) as f64;
        for id in ids {
            if succeeded {
                self.conn.execute(
                    "UPDATE agent_memories
                     SET success_count = success_count + 1,
                         confidence = MIN(0.99, confidence + 0.06),
                         avg_steps_to_complete = CASE
                             WHEN avg_steps_to_complete IS NULL THEN ?2
                             ELSE (avg_steps_to_complete * 0.7) + (?2 * 0.3)
                         END,
                         updated_at = ?3
                     WHERE id = ?1",
                    params![id, steps_f, now],
                )?;
            } else {
                self.conn.execute(
                    "UPDATE agent_memories
                     SET fail_count = fail_count + 1,
                         confidence = CASE
                             WHEN kind = 'operator_rule' THEN 1.0
                             ELSE MAX(0.18, confidence * 0.88)
                         END,
                         updated_at = ?2
                     WHERE id = ?1",
                    params![id, now],
                )?;
            }
        }
        Ok(())
    }

    pub fn stats(&self, account_id: &str) -> Result<AgentMemoryStats, StoreError> {
        let acct = Self::normalize_account(account_id);
        let rows = self.list(&acct, None, None, None, None, 500)?;
        if rows.is_empty() {
            return Ok(AgentMemoryStats {
                account_id: acct,
                ..Default::default()
            });
        }
        let origins: HashSet<&str> = rows
            .iter()
            .map(|r| r.origin.as_str())
            .filter(|o| *o != "*")
            .collect();
        let fast_paths_count = rows
            .iter()
            .filter(|r| r.kind == AgentMemoryKind::FastPath)
            .count();
        let pitfalls_count = rows
            .iter()
            .filter(|r| r.kind == AgentMemoryKind::PitfallAvoidance)
            .count();
        let total_recalls: u64 = rows.iter().map(|r| r.recall_count).sum();
        let total_successes: u64 = rows.iter().map(|r| r.success_count).sum();
        let avg_confidence = rows.iter().map(|r| r.confidence).sum::<f64>() / (rows.len() as f64);

        let step_samples: Vec<f64> = rows
            .iter()
            .filter_map(|r| r.avg_steps_to_complete)
            .collect();
        let avg_steps_learned = if step_samples.is_empty() {
            None
        } else {
            Some(step_samples.iter().sum::<f64>() / (step_samples.len() as f64))
        };
        // Cold multi-page exploratory tasks average ~9.5 steps; compare against learned fast-path average.
        let estimated_speedup_pct = match avg_steps_learned {
            Some(avg) if avg < 9.5 => (((9.5 - avg) / 9.5) * 100.0).clamp(8.0, 86.0),
            _ if total_recalls > 0 => ((total_recalls as f64).ln_1p() * 12.0).clamp(5.0, 65.0),
            _ => 0.0,
        };

        Ok(AgentMemoryStats {
            account_id: acct,
            total_memories: rows.len(),
            distinct_origins: origins.len(),
            fast_paths_count,
            pitfalls_count,
            total_recalls,
            total_successes,
            avg_confidence: (avg_confidence * 100.0).round() / 100.0,
            avg_steps_learned: avg_steps_learned.map(|v| (v * 10.0).round() / 10.0),
            estimated_speedup_pct: (estimated_speedup_pct * 10.0).round() / 10.0,
        })
    }

    pub fn delete(&self, account_id: &str, id: &str) -> Result<bool, StoreError> {
        let acct = Self::normalize_account(account_id);
        let n = self.conn.execute(
            "DELETE FROM agent_memories WHERE account_id = ?1 AND id = ?2",
            params![acct, id],
        )?;
        Ok(n > 0)
    }

    pub fn clear(&self, account_id: &str, origin: Option<&str>) -> Result<usize, StoreError> {
        let acct = Self::normalize_account(account_id);
        let n = match origin.map(str::trim).filter(|s| !s.is_empty()) {
            Some(orig) => {
                let norm = Self::normalize_origin(orig);
                self.conn.execute(
                    "DELETE FROM agent_memories WHERE account_id = ?1 AND origin = ?2",
                    params![acct, norm],
                )?
            }
            None => self.conn.execute(
                "DELETE FROM agent_memories WHERE account_id = ?1",
                params![acct],
            )?,
        };
        Ok(n)
    }

    pub fn export_for_account(
        &self,
        account_id: &str,
    ) -> Result<Vec<StoredAgentMemoryRow>, StoreError> {
        self.list(account_id, None, None, None, None, 500)
    }

    /// Monotonic CRDT-style merge of decrypted cloud memories for `account_id`:
    /// preserves max counters (`recall_count`, `success_count`, `fail_count`) and
    /// latest `updated_at` content so multi-device learning compounds without loss.
    pub fn merge_remote(
        &self,
        account_id: &str,
        remote_rows: &[StoredAgentMemoryRow],
    ) -> Result<usize, StoreError> {
        let acct = Self::normalize_account(account_id);
        let mut merged = 0usize;
        for rem in remote_rows {
            let existing: Option<StoredAgentMemoryRow> = self
                .conn
                .query_row(
                    "SELECT id, account_id, profile_id, origin, kind, trigger_keywords, title, content,
                            confidence, recall_count, success_count, fail_count, avg_steps_to_complete,
                            source_task_id, created_at, updated_at, last_recalled_at
                     FROM agent_memories
                     WHERE id = ?1 OR (account_id = ?2 AND origin = ?3 AND kind = ?4 AND lower(title) = lower(?5))
                     LIMIT 1",
                    params![
                        rem.id,
                        acct,
                        Self::normalize_origin(&rem.origin),
                        rem.kind.as_str(),
                        rem.title.trim()
                    ],
                    Self::map_row,
                )
                .optional()?;

            // Profile IDs are only kept if that profile exists locally (otherwise NULL = account-wide).
            let local_profile_id = rem.profile_id.filter(|pid| {
                self.conn
                    .query_row(
                        "SELECT 1 FROM profiles WHERE id = ?1",
                        params![pid.to_string()],
                        |_| Ok(()),
                    )
                    .optional()
                    .ok()
                    .flatten()
                    .is_some()
            });

            let row = match existing {
                Some(loc) => {
                    let remote_newer = rem.updated_at >= loc.updated_at;
                    StoredAgentMemoryRow {
                        id: loc.id,
                        account_id: acct.clone(),
                        profile_id: local_profile_id.or(loc.profile_id),
                        origin: Self::normalize_origin(&rem.origin),
                        kind: rem.kind,
                        trigger_keywords: if remote_newer && !rem.trigger_keywords.is_empty() {
                            rem.trigger_keywords.clone()
                        } else {
                            loc.trigger_keywords
                        },
                        title: if remote_newer {
                            rem.title.clone()
                        } else {
                            loc.title
                        },
                        content: if remote_newer {
                            rem.content.clone()
                        } else {
                            loc.content
                        },
                        confidence: loc.confidence.max(rem.confidence),
                        recall_count: loc.recall_count.max(rem.recall_count),
                        success_count: loc.success_count.max(rem.success_count),
                        fail_count: loc.fail_count.max(rem.fail_count),
                        avg_steps_to_complete: match (
                            loc.avg_steps_to_complete,
                            rem.avg_steps_to_complete,
                        ) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (Some(a), None) => Some(a),
                            (None, Some(b)) => Some(b),
                            (None, None) => None,
                        },
                        source_task_id: rem.source_task_id.clone().or(loc.source_task_id),
                        created_at: loc.created_at,
                        updated_at: if remote_newer {
                            rem.updated_at.clone()
                        } else {
                            loc.updated_at
                        },
                        last_recalled_at: rem.last_recalled_at.clone().or(loc.last_recalled_at),
                    }
                }
                None => StoredAgentMemoryRow {
                    id: rem.id.clone(),
                    account_id: acct.clone(),
                    profile_id: local_profile_id,
                    origin: Self::normalize_origin(&rem.origin),
                    kind: rem.kind,
                    trigger_keywords: rem.trigger_keywords.clone(),
                    title: rem.title.clone(),
                    content: rem.content.clone(),
                    confidence: rem.confidence.clamp(0.15, 1.0),
                    recall_count: rem.recall_count,
                    success_count: rem.success_count,
                    fail_count: rem.fail_count,
                    avg_steps_to_complete: rem.avg_steps_to_complete,
                    source_task_id: rem.source_task_id.clone(),
                    created_at: rem.created_at.clone(),
                    updated_at: rem.updated_at.clone(),
                    last_recalled_at: rem.last_recalled_at.clone(),
                },
            };
            self.write_row(&row)?;
            merged += 1;
        }
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{MasterKey, SecretBox};

    #[test]
    fn memory_store_upserts_ranks_frequent_recalls_and_merges_remote_accounts() {
        let secrets = SecretBox::new(&MasterKey::from_bytes([11u8; 32]));
        let conn = crate::open_in_memory(&secrets).unwrap();
        let profile = hollow_core::Profile::new("MemProfile".into()).unwrap();
        crate::upsert_profile(&conn, &profile).unwrap();

        let store = AgentMemoryStore::new(&conn);
        let m1 = store
            .upsert(&StoredAgentMemoryRow {
                id: String::new(),
                account_id: "acct-alpha".into(),
                profile_id: Some(profile.id),
                origin: "https://whoer.net/ip".into(),
                kind: AgentMemoryKind::FastPath,
                trigger_keywords: "whoer disguise ip timezone check".into(),
                title: "Direct disguise scorecard extraction".into(),
                content: "Navigate directly to https://whoer.net/ and extract the disguise % and TIME card.".into(),
                confidence: 0.85,
                recall_count: 5,
                success_count: 4,
                fail_count: 0,
                avg_steps_to_complete: Some(2.0),
                source_task_id: Some("t1".into()),
                created_at: String::new(),
                updated_at: String::new(),
                last_recalled_at: None,
            })
            .unwrap();
        assert_eq!(m1.origin, "https://whoer.net");

        // Second memory on another account stays strictly isolated
        let _ = store
            .upsert(&StoredAgentMemoryRow {
                id: String::new(),
                account_id: "acct-beta".into(),
                profile_id: None,
                origin: "https://whoer.net".into(),
                kind: AgentMemoryKind::OperatorRule,
                trigger_keywords: "whoer".into(),
                title: "Beta-only rule".into(),
                content: "Only visible to acct-beta".into(),
                confidence: 1.0,
                recall_count: 20,
                success_count: 20,
                fail_count: 0,
                avg_steps_to_complete: Some(1.0),
                source_task_id: None,
                created_at: String::new(),
                updated_at: String::new(),
                last_recalled_at: None,
            })
            .unwrap();

        let recalled = store
            .recall_for_step(
                "acct-alpha",
                &profile.id,
                Some("https://whoer.net"),
                "Check disguise score and timezone on whoer.net",
                6,
            )
            .unwrap();
        assert_eq!(recalled.len(), 1);
        assert_eq!(recalled[0].title, "Direct disguise scorecard extraction");

        store.mark_recalled(std::slice::from_ref(&m1.id)).unwrap();
        store
            .record_outcome_for_recalled(std::slice::from_ref(&m1.id), true, 2)
            .unwrap();

        let stats = store.stats("acct-alpha").unwrap();
        assert_eq!(stats.total_memories, 1);
        assert_eq!(stats.total_recalls, 6);
        assert_eq!(stats.total_successes, 5);
        assert!(stats.estimated_speedup_pct > 50.0);
    }
}
