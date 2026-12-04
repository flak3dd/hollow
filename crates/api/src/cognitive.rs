//! Cognitive & Autonomy runtime services (`Pillars 1–7`):
//! - **Pillar 1**: Episodic logging + background/manual "sleep" consolidation into Semantic & Procedural tiers
//! - **Pillar 2 & 7**: Live subtask DAG decomposition, `plan_delta` replanning (`retry | reroute | ask | abort`), Task Ledger, and durable checkpoints
//! - **Pillar 3**: Lightweight + second-pass Stakes-Gated Self-Critique helpers
//! - **Pillar 4**: Procedural Skill Library matching before reasoning from scratch + automatic post-run extraction & decay pruning
//! - **Pillar 5**: Graduated Autonomy permission ladder with Confidence-Gated Escalation
//! - **Pillar 6**: Proactive Event Subscriptions (`file_changed`, `url_threshold`, `standing_goal`, `webhook_event`) gated by a strict Daily Initiative Budget

use crate::agent::decision::{Decision, DecisionMeta};
use crate::agent::registry::StepRecord;
use crate::agent::risk::SinkRiskTier;
use crate::agent::{AgentRunner, TaskSpec, TaskState};
use crate::service::{ApiError, Service};
use hollow_core::ProfileId;
use hollow_store::{
    build_initial_plan_dag, compute_plan_delta, now_rfc3339, sha256_hex, sync_ledger_from_dag,
    today_utc_date_key, EpisodicLogInput, InitiativeAcquireOutcome, InitiativeBudgetSnapshot,
    OriginAutonomyTier, PlanDeltaAction, PlanDeltaRecord, PlanSubtaskNode, ProactiveTriggerKind,
    SkillInput, SkillParameterSpec, SleepConsolidationReport, StoredEventTrigger, StoredSkill,
    StoredTaskCheckpoint, SubtaskStatus, TaskLedger, ThreeTierMemoryStats,
    DEFAULT_MEMORY_ACCOUNT_ID,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Unified snapshot returned by `GET /agent/cognitive/overview` for the UI and diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CognitiveOverviewView {
    pub memory_tiers: ThreeTierMemoryStats,
    pub initiative_budget: InitiativeBudgetSnapshot,
    pub active_triggers_count: usize,
    pub resumable_checkpoints_count: usize,
    pub recent_orchestrations_count: usize,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SleepConsolidateRequest {
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub retention_limit: Option<usize>,
    #[serde(default)]
    pub prune_decayed_skills: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepConsolidateResponse {
    pub consolidation: SleepConsolidationReport,
    pub decayed_skills_pruned: usize,
    pub memory_tiers: ThreeTierMemoryStats,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateInitiativeBudgetInput {
    pub daily_cap: u32,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProactiveEventPayload {
    /// Optional specific trigger ID to fire; otherwise matches enabled `webhook_event` / `standing_goal` triggers.
    #[serde(default)]
    pub trigger_id: Option<String>,
    #[serde(default)]
    pub event_name: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProactiveEventFireResult {
    pub fired_task_ids: Vec<String>,
    pub blocked_by_budget: bool,
    pub budget: InitiativeBudgetSnapshot,
    pub message: String,
}

/// Formats matched Procedural Skills (`Pillar 4`) into a concise prompt banner
/// so the agent checks proven parameterized skills before reasoning from scratch.
pub fn format_matched_skills_banner(skills: &[StoredSkill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "SKILL LIBRARY MATCH (reuse proven procedural recipe before reasoning from scratch):\n",
    );
    for s in skills.iter().take(3) {
        let steps = if s.recipe_steps.is_empty() {
            String::new()
        } else {
            format!(" | steps=[{}]", s.recipe_steps.join(" -> "))
        };
        out.push_str(&format!(
            "  - {} (v{}, ok={} fail={}): {} | use_when={:?}{} | guide: {}\n",
            s.name,
            s.version,
            s.success_count,
            s.fail_count,
            s.description,
            s.use_when,
            steps,
            s.guidance_prompt
        ));
    }
    out
}

/// Formats the live Subtask DAG + Task Ledger + latest `PlanDelta` (`Pillars 2 & 7`)
/// into a lean step banner so the agent stays anchored on multi-step horizons.
pub fn format_dag_and_ledger_banner(
    dag: &[PlanSubtaskNode],
    ledger: &TaskLedger,
    last_delta: Option<&PlanDeltaRecord>,
) -> String {
    if dag.is_empty() {
        return String::new();
    }
    let mut out = String::from("LIVE TASK DAG & LEDGER:\n");
    if !ledger.done.is_empty() {
        out.push_str(&format!("  Done: {}\n", ledger.done.join(" | ")));
    }
    if !ledger.blocked.is_empty() {
        out.push_str(&format!("  Blocked: {}\n", ledger.blocked.join(" | ")));
    }
    if !ledger.next.is_empty() {
        out.push_str(&format!("  Next: {}\n", ledger.next.join(" -> ")));
    }
    if let Some(d) = last_delta {
        out.push_str(&format!(
            "  ACTIVE PLAN DELTA [{}]: {} (surprise: {})\n",
            d.action.as_str().to_ascii_uppercase(),
            d.rationale,
            d.surprise
        ));
    }
    out
}

/// Advances the live subtask DAG after a productive step or applies a `PlanDelta` on surprise.
pub fn update_plan_dag_for_step(
    dag: &mut Vec<PlanSubtaskNode>,
    step_index: u32,
    decision: &Decision,
    outcome: &str,
    failed_or_stalled: bool,
    delta: Option<&PlanDeltaRecord>,
) {
    if let Some(d) = delta {
        if let Some(running_idx) = dag
            .iter()
            .position(|n| matches!(n.status, SubtaskStatus::Running | SubtaskStatus::Ready))
        {
            dag[running_idx].attempts = dag[running_idx].attempts.saturating_add(1);
            match d.action {
                PlanDeltaAction::Retry => {
                    dag[running_idx].status = SubtaskStatus::Running;
                }
                PlanDeltaAction::Reroute => {
                    let prev_title = dag[running_idx].title.clone();
                    let reroute_id = format!("reroute_{step_index}");
                    dag[running_idx].status = SubtaskStatus::Skipped;
                    let deps = dag[running_idx].depends_on.clone();
                    // Rewire downstream dependents to the reroute node
                    let old_id = dag[running_idx].id.clone();
                    for n in dag.iter_mut() {
                        for dep in &mut n.depends_on {
                            if *dep == old_id {
                                *dep = reroute_id.clone();
                            }
                        }
                    }
                    dag.insert(
                        running_idx + 1,
                        PlanSubtaskNode {
                            id: reroute_id,
                            title: format!("Rerouted approach for: {prev_title}"),
                            depends_on: deps,
                            status: SubtaskStatus::Running,
                            assigned_role: Some("operator".into()),
                            attempts: 0,
                            evidence: Some(d.rationale.clone()),
                        },
                    );
                }
                PlanDeltaAction::Ask => {
                    dag[running_idx].status = SubtaskStatus::Blocked;
                    dag[running_idx].evidence = Some(d.rationale.clone());
                }
                PlanDeltaAction::Abort => {
                    dag[running_idx].status = SubtaskStatus::Failed;
                    dag[running_idx].evidence = Some(d.rationale.clone());
                }
            }
        }
        return;
    }

    if failed_or_stalled {
        return;
    }

    // Advance the first subtask once navigation/initial observation succeeds, or on milestone updates / Done
    let should_advance = matches!(decision, Decision::Done { .. })
        || (step_index == 1 && !matches!(decision, Decision::Wait { .. }))
        || matches!(decision, Decision::UpdateWorkspace { .. });

    if should_advance {
        if matches!(decision, Decision::Done { .. }) {
            for node in dag.iter_mut() {
                if !matches!(node.status, SubtaskStatus::Skipped) {
                    node.status = SubtaskStatus::Done;
                }
            }
            return;
        }
        if let Some(cur_idx) = dag
            .iter()
            .position(|n| matches!(n.status, SubtaskStatus::Running))
        {
            // Keep the penultimate execution node running until Done unless there are >=3 pending nodes
            let remaining_after = dag
                .iter()
                .skip(cur_idx + 1)
                .filter(|n| matches!(n.status, SubtaskStatus::Pending | SubtaskStatus::Ready))
                .count();
            if remaining_after >= 2 || cur_idx == 0 {
                dag[cur_idx].status = SubtaskStatus::Done;
                dag[cur_idx].evidence = Some(outcome.chars().take(160).collect());
                let done_ids: Vec<String> = dag
                    .iter()
                    .filter(|n| matches!(n.status, SubtaskStatus::Done | SubtaskStatus::Skipped))
                    .map(|n| n.id.clone())
                    .collect();
                if let Some(next_node) = dag.iter_mut().find(|n| {
                    matches!(n.status, SubtaskStatus::Pending | SubtaskStatus::Ready)
                        && n.depends_on.iter().all(|d| done_ids.contains(d))
                }) {
                    next_node.status = SubtaskStatus::Running;
                }
            }
        }
    }
}

/// Evaluates Pillar 5's Graduated Autonomy permission ladder + model self-reported confidence:
/// 1. `ReadSilent` -> always allowed (`None`)
/// 2. `LocalReversible` -> allowed with logging UNLESS model reports very low confidence (`< 0.35`)
/// 3. `HighStakesCommit` -> requires human confirmation unless `origin_trust == Autonomous`,
///    `!taint_active`, `!require_action_approval`, AND self-reported confidence `>= 0.85`.
pub fn evaluate_confidence_escalation(
    decision: &Decision,
    sink_risk: SinkRiskTier,
    meta: Option<&DecisionMeta>,
    origin_trust: OriginAutonomyTier,
    taint_active: bool,
    require_action_approval: bool,
) -> Option<(String, String)> {
    let conf = meta.and_then(|m| m.confidence);
    let uncertainty = meta
        .and_then(|m| m.uncertainty.as_deref())
        .filter(|s| !s.trim().is_empty());

    match sink_risk {
        SinkRiskTier::ReadSilent => None,
        SinkRiskTier::LocalReversible => {
            if let Some(c) = conf {
                if c < 0.35 {
                    let unc_note = uncertainty
                        .map(|u| format!(" (uncertainty: {u})"))
                        .unwrap_or_default();
                    return Some((
                        "confidence_escalation".into(),
                        format!(
                            "Agent reported low confidence ({:.0}%) before `{}`{unc_note}. Confirm before proceeding.",
                            c * 100.0,
                            decision.brief_label()
                        ),
                    ));
                }
            }
            None
        }
        SinkRiskTier::HighStakesCommit => {
            // High-impact irreversible action: only bypasses human confirmation when
            // origin trust is explicitly Autonomous, no secret taint is active,
            // operator didn't mandate per-action approval, AND confidence >= 0.85.
            let autonomous_high_conf = origin_trust == OriginAutonomyTier::AutoReversible
                && !taint_active
                && !require_action_approval
                && conf.unwrap_or(0.0) >= 0.85;
            if autonomous_high_conf {
                return None;
            }
            if let Some(c) = conf {
                if c < 0.75 {
                    let unc_note = uncertainty
                        .map(|u| format!(" — Uncertainty: {u}"))
                        .unwrap_or_default();
                    return Some((
                        "confidence_escalation".into(),
                        format!(
                            "Low confidence ({:.0}%) on high-impact action `{}`{unc_note}. Please review and confirm.",
                            c * 100.0,
                            decision.brief_label()
                        ),
                    ));
                }
            }
            if uncertainty.is_some() && !require_action_approval {
                return Some((
                    "confidence_escalation".into(),
                    format!(
                        "High-impact action `{}` flagged uncertainty ({}). Please confirm.",
                        decision.brief_label(),
                        uncertainty.unwrap_or_default()
                    ),
                ));
            }
            None
        }
    }
}

/// Lightweight deterministic self-check (`Pillar 3` low-stakes gate) on a `Decision::Done` result.
/// Returns `Some(rejection_reason)` if the result is empty, an unparsed placeholder, or invalid JSON when JSON output was requested.
pub fn lightweight_done_self_check(result: &str, expect_json: bool) -> Option<String> {
    let trimmed = result.trim();
    if trimmed.is_empty() {
        return Some(
            "self-critique failed: `done` result was empty; provide a concrete answer satisfying the goal."
                .into(),
        );
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "todo" | "tbd" | "n/a" | "null" | "undefined" | "..."
    ) {
        return Some(format!(
            "self-critique failed: `done` result {trimmed:?} is a placeholder rather than verified evidence."
        ));
    }
    if expect_json && serde_json::from_str::<serde_json::Value>(trimmed).is_err() {
        return Some(
            "self-critique failed: task requires valid JSON in `done.result`, but result could not be parsed as JSON."
                .into(),
        );
    }
    None
}

/// Checks whether a `done` verdict actually answers an informational/analytical task
/// rather than emitting a bare acknowledgement such as `"done"` or `"completed"`.
/// Kept separate from `lightweight_done_self_check` so simple navigation/action tasks stay unaffected.
pub fn check_done_answer_quality(task: &str, result: &str, expect_json: bool) -> Option<String> {
    if let Some(reason) = lightweight_done_self_check(result, expect_json) {
        return Some(reason);
    }
    if expect_json {
        return None;
    }
    let trimmed = result.trim();
    let lower_result = trimmed.to_ascii_lowercase();
    let lower_result_clean = lower_result
        .trim_end_matches(['.', '!', ' '])
        .to_string();

    let is_bare_ack = matches!(
        lower_result_clean.as_str(),
        "done"
            | "completed"
            | "complete"
            | "task complete"
            | "task completed"
            | "finished"
            | "ok"
            | "success"
            | "succeeded"
            | "all done"
    );

    if !is_bare_ack {
        return None;
    }

    let lower_task = task.to_ascii_lowercase();
    let informational_intent = lower_task.contains('?')
        || [
            "what ",
            "which ",
            "who ",
            "when ",
            "where ",
            "how much",
            "how many",
            "find ",
            "list ",
            "compare",
            "extract",
            "summarize",
            "summarise",
            "report",
            "price",
            "cost",
            "score",
            "status",
            "details",
            "check ",
            "verify ",
            "analyze",
            "analyse",
            "search ",
            "look up",
        ]
        .iter()
        .any(|kw| lower_task.contains(kw));

    if informational_intent {
        return Some(
            "self-critique failed: `done` result was a bare acknowledgement (`done`/`completed`) for an informational or analytical task; return a coherent answer containing the actual extracted data, findings, and outcome."
                .into(),
        );
    }
    None
}

/// Formats and enriches a non-JSON `done` verdict for clarity without mutating JSON payloads:
/// - Strips redundant outer markdown code fences around prose/markdown responses
/// - Normalizes excessive blank lines and trailing whitespace
/// - Appends any unmentioned verified workspace findings and a `Source:` reference if helpful
pub fn polish_and_enrich_task_result(
    raw: &str,
    expect_json: bool,
    workspace: Option<&crate::agent::TaskWorkspaceView>,
    current_url: Option<&str>,
) -> String {
    let mut text = raw.trim().replace("\r\n", "\n");
    if expect_json
        || ((text.starts_with('{') || text.starts_with('['))
            && serde_json::from_str::<serde_json::Value>(&text).is_ok())
    {
        return text;
    }

    // Unwrap accidental fenced markdown/text blocks when the model wraps its prose answer in ```markdown ... ```
    for fence in ["```markdown\n", "```md\n", "```text\n", "```\n"] {
        if text.starts_with(fence) && text.ends_with("\n```") {
            let inner = &text[fence.len()..text.len() - 4];
            if !inner.trim().is_empty() {
                text = inner.trim().to_string();
            }
            break;
        }
    }

    // Collapse runs of 3+ newlines into at most two newlines for clean readability.
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }

    let lower_body = text.to_ascii_lowercase();
    if let Some(ws) = workspace {
        let mut missing_entities: Vec<String> = Vec::new();
        for ent in &ws.entities {
            let k = ent.key.trim();
            let v = ent.value.trim();
            if k.is_empty() || v.is_empty() {
                continue;
            }
            let val_present = lower_body.contains(&v.to_ascii_lowercase());
            if !val_present {
                let badge = if ent.verified { "" } else { " (unverified)" };
                let src_url = if !ent.source_url.trim().is_empty() {
                    ent.source_url.trim()
                } else {
                    current_url
                        .map(str::trim)
                        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
                        .unwrap_or("")
                };
                if !src_url.is_empty() && !lower_body.contains(&src_url.to_ascii_lowercase()) {
                    missing_entities.push(format!("- **{k}**: {v}{badge} ({src_url})"));
                } else {
                    missing_entities.push(format!("- **{k}**: {v}{badge}"));
                }
            }
        }
        if !missing_entities.is_empty() {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str("### Related Findings\n");
            text.push_str(&missing_entities.join("\n"));
        }
    }

    text
}

/// Builds a readable partial-findings report when the single-agent step budget expires.
pub fn synthesize_budget_exhausted_summary(
    max_steps: u32,
    task: &str,
    current_url: Option<&str>,
    workspace: Option<&crate::agent::TaskWorkspaceView>,
    step_outcomes: &[String],
) -> String {
    let mut sections = vec![
        format!("### Partial Summary (Step Budget Exhausted: {max_steps}/{max_steps})"),
        format!("**Goal**: {}", task.trim()),
    ];
    if let Some(url) = current_url.map(str::trim).filter(|u| !u.is_empty() && *u != "about:blank") {
        sections.push(format!("**Last Observed Page**: {url}"));
    }
    if let Some(ws) = workspace {
        if !ws.entities.is_empty() {
            let mut lines = vec!["### Collected Findings".to_string()];
            for ent in ws.entities.iter().take(12) {
                if ent.source_url.trim().is_empty() {
                    lines.push(format!("- **{}**: {}", ent.key.trim(), ent.value.trim()));
                } else {
                    lines.push(format!(
                        "- **{}**: {} ({})",
                        ent.key.trim(),
                        ent.value.trim(),
                        ent.source_url.trim()
                    ));
                }
            }
            sections.push(lines.join("\n"));
        }
    }
    let recent: Vec<&String> = step_outcomes.iter().rev().take(4).collect();
    if !recent.is_empty() {
        let mut lines = vec!["### Recent Actions".to_string()];
        for item in recent.into_iter().rev() {
            lines.push(format!("- {}", item.trim()));
        }
        sections.push(lines.join("\n"));
    }
    sections.join("\n\n")
}

/// Records an episodic log row (`Pillar 1`) at the end of a task run and triggers
/// automatic sleep consolidation whenever unconsolidated episodes reach threshold (`>= 8`),
/// plus extracts a reusable Procedural Skill (`Pillar 4`) when a nontrivial task succeeds!
#[allow(clippy::too_many_arguments)]
pub async fn post_run_cognitive_learning(
    service: &Service,
    account_id: &str,
    profile_id: ProfileId,
    task_id: &str,
    goal: &str,
    origin: Option<&str>,
    steps: &[StepRecord],
    matched_skill_ids: &[String],
    state: TaskState,
    result_text: Option<&str>,
    error_text: Option<&str>,
) {
    let succeeded = state == TaskState::Done;
    for skill_id in matched_skill_ids {
        let _ = service
            .record_agent_skill_outcome(skill_id, succeeded)
            .await;
    }

    let trace_labels: Vec<String> = steps
        .iter()
        .take(16)
        .map(|s| s.label.clone().unwrap_or_else(|| s.action.brief_label()))
        .collect();
    let raw_trace_json = serde_json::to_string(&trace_labels).unwrap_or_else(|_| "[]".into());
    let summary = if succeeded {
        result_text
            .unwrap_or("completed")
            .chars()
            .take(600)
            .collect::<String>()
    } else {
        error_text
            .unwrap_or("interrupted")
            .chars()
            .take(600)
            .collect::<String>()
    };
    let noise_score = if steps.is_empty() && state == TaskState::Cancelled {
        0.95
    } else if steps.len() <= 1 && !succeeded {
        0.65
    } else {
        0.10
    };

    let _ = service
        .record_episodic_log(&EpisodicLogInput {
            account_id: account_id.to_string(),
            profile_id: Some(profile_id),
            task_id: task_id.to_string(),
            origin: origin.unwrap_or("*").to_string(),
            goal: goal.to_string(),
            outcome_state: state.as_str().to_string(),
            step_count: steps.len() as u32,
            summary: summary.clone(),
            raw_trace_json,
            noise_score,
        })
        .await;

    // Pillar 4: Extract a named, parameterized Procedural Skill when a nontrivial task (>= 3 steps) succeeds cleanly!
    if succeeded && steps.len() >= 3 {
        if let Some(skill_input) =
            synthesize_skill_from_successful_trace(task_id, goal, origin, steps)
        {
            let _ = service.upsert_agent_skill(&skill_input).await;
        }
    }

    // Pillar 1: Auto-"sleep" consolidation when >= 8 unconsolidated episodes accumulate.
    if let Ok(stats) = service.three_tier_memory_stats(account_id).await {
        if stats.episodic_unconsolidated >= 8 {
            let _ = service.consolidate_memory_sleep(account_id, 200).await;
            let _ = service.prune_decayed_agent_skills(0.75).await;
        }
    }
}

fn synthesize_skill_from_successful_trace(
    task_id: &str,
    goal: &str,
    origin: Option<&str>,
    steps: &[StepRecord],
) -> Option<SkillInput> {
    let kws = hollow_store::extract_intent_keywords(goal, 6);
    if kws.len() < 2 {
        return None;
    }
    let host_slug = origin
        .and_then(|o| o.split("://").nth(1).or(Some(o)))
        .map(|h| {
            h.trim_start_matches("www.")
                .split(['/', ':', '.'])
                .next()
                .unwrap_or("web")
        })
        .filter(|s| !s.is_empty() && *s != "*")
        .unwrap_or("web");
    let skill_name = format!(
        "{}_{}",
        host_slug.to_ascii_lowercase(),
        kws.iter().take(3).cloned().collect::<Vec<_>>().join("_")
    );

    // Scrub any handle or literal fill value into parameterized placeholders
    let mut parameters = Vec::new();
    let mut recipe_steps = Vec::new();
    for s in steps.iter().take(12) {
        match &s.action {
            Decision::Done { .. } | Decision::Fail { .. } => {}
            Decision::Fill { reference, .. } => {
                if parameters.is_empty() {
                    parameters.push(SkillParameterSpec {
                        name: "query_or_input".into(),
                        description: "Input text or vault handle for form fill".into(),
                        default_value: None,
                    });
                }
                recipe_steps.push(format!("fill {reference} with {{{{query_or_input}}}}"));
            }
            other => recipe_steps.push(other.brief_label()),
        }
    }
    if recipe_steps.len() < 2 {
        return None;
    }
    let guidance = format!(
        "Proven {}-step workflow for {:?}: {}",
        recipe_steps.len(),
        goal.chars().take(100).collect::<String>(),
        recipe_steps.join(" -> ")
    );
    Some(SkillInput {
        name: skill_name,
        description: format!(
            "Learned procedural workflow for {}",
            goal.chars().take(110).collect::<String>()
        ),
        use_when: kws.join(" "),
        dont_use_when: String::new(),
        origin_pattern: origin.unwrap_or("*").to_string(),
        parameters,
        recipe_steps,
        guidance_prompt: guidance,
        source_task_id: Some(task_id.to_string()),
    })
}

/// Builds a fresh initial `StoredTaskCheckpoint` (`Pillars 2 & 7`) or restores an existing one.
pub async fn load_or_init_checkpoint(
    service: &Service,
    task_id: &str,
    profile_id: ProfileId,
    goal: &str,
    start_url: Option<&str>,
    model_id: Option<&str>,
    matched_skill_ids: Vec<String>,
) -> StoredTaskCheckpoint {
    if let Ok(Some(existing)) = service.get_task_checkpoint(task_id).await {
        return existing;
    }
    let plan_dag = build_initial_plan_dag(goal);
    let ledger = sync_ledger_from_dag(&plan_dag, &[], None);
    let cp = StoredTaskCheckpoint {
        task_id: task_id.to_string(),
        profile_id,
        goal: goal.to_string(),
        current_url: start_url.map(str::to_string),
        step_cursor: 0,
        model_id: model_id.map(str::to_string),
        plan_dag,
        plan_deltas: Vec::new(),
        ledger,
        matched_skill_ids,
        resumable: true,
        updated_at: now_rfc3339(),
    };
    let _ = service.upsert_task_checkpoint(&cp).await;
    cp
}

/// Computes `compute_plan_delta` and appends it to the checkpoint when a surprise occurs.
pub fn apply_surprise_plan_delta(
    cp: &mut StoredTaskCheckpoint,
    step_index: u32,
    surprise: &str,
    remaining_budget: u32,
    high_stakes: bool,
    decision: &Decision,
    outcome: &str,
) -> PlanDeltaRecord {
    let attempts = cp
        .plan_dag
        .iter()
        .find(|n| matches!(n.status, SubtaskStatus::Running | SubtaskStatus::Ready))
        .map(|n| n.attempts)
        .unwrap_or(0);
    let delta = compute_plan_delta(
        step_index,
        surprise,
        attempts,
        remaining_budget,
        high_stakes,
    );
    update_plan_dag_for_step(
        &mut cp.plan_dag,
        step_index,
        decision,
        outcome,
        true,
        Some(&delta),
    );
    cp.plan_deltas.push(delta.clone());
    if cp.plan_deltas.len() > 16 {
        cp.plan_deltas.remove(0);
    }
    delta
}

// ============================================================================
// Pillar 6: Proactive & Event-Driven Coordinator + Initiative Budget Gate
// ============================================================================

pub struct ProactiveCoordinator {
    service: Arc<Service>,
    agents: Arc<AgentRunner>,
}

impl ProactiveCoordinator {
    pub fn new(service: Arc<Service>, agents: Arc<AgentRunner>) -> Arc<Self> {
        let coord = Arc::new(Self { service, agents });
        Self::spawn_background_loop(Arc::downgrade(&coord));
        coord
    }

    fn spawn_background_loop(weak: std::sync::Weak<Self>) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        tokio::spawn(async move {
            let mut ticks: u64 = 0;
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let Some(coord) = weak.upgrade() else {
                    break;
                };
                ticks = ticks.wrapping_add(1);
                coord.evaluate_watch_triggers().await;
                // Every ~30 minutes (60 ticks), run background "sleep" consolidation & skill decay pruning.
                if ticks.is_multiple_of(60) {
                    let _ = coord
                        .service
                        .consolidate_memory_sleep(DEFAULT_MEMORY_ACCOUNT_ID, 200)
                        .await;
                    let _ = coord.service.prune_decayed_agent_skills(0.75).await;
                }
            }
        });
    }

    pub async fn overview(&self, account_id: &str) -> Result<CognitiveOverviewView, ApiError> {
        let memory_tiers = self.service.three_tier_memory_stats(account_id).await?;
        let initiative_budget = self
            .service
            .get_initiative_budget(&today_utc_date_key())
            .await?;
        let active_triggers_count = self.service.list_proactive_triggers(true).await?.len();
        let resumable_checkpoints_count = self
            .service
            .list_resumable_task_checkpoints(None, 50)
            .await?
            .len();
        let recent_orchestrations_count = self.service.list_orchestration_runs(25).await?.len();
        Ok(CognitiveOverviewView {
            memory_tiers,
            initiative_budget,
            active_triggers_count,
            resumable_checkpoints_count,
            recent_orchestrations_count,
        })
    }

    pub async fn consolidate_now(
        &self,
        req: SleepConsolidateRequest,
    ) -> Result<SleepConsolidateResponse, ApiError> {
        let acct = req
            .account_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_MEMORY_ACCOUNT_ID);
        let retention = req.retention_limit.unwrap_or(200);
        let consolidation = self
            .service
            .consolidate_memory_sleep(acct, retention)
            .await?;
        let decayed_skills_pruned = if req.prune_decayed_skills.unwrap_or(true) {
            self.service.prune_decayed_agent_skills(0.75).await?
        } else {
            0
        };
        let memory_tiers = self.service.three_tier_memory_stats(acct).await?;
        Ok(SleepConsolidateResponse {
            consolidation,
            decayed_skills_pruned,
            memory_tiers,
        })
    }

    /// Evaluates enabled `file_changed` and `standing_goal` triggers on background heartbeat.
    pub async fn evaluate_watch_triggers(&self) {
        let Ok(triggers) = self.service.list_proactive_triggers(true).await else {
            return;
        };
        for trig in triggers {
            if !cooldown_elapsed(&trig) {
                continue;
            }
            match trig.kind {
                ProactiveTriggerKind::FileChanged => {
                    let Some(path_str) = trig
                        .condition
                        .get("path")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    else {
                        continue;
                    };
                    let Some(cur_hash) = hash_watched_path(Path::new(path_str)) else {
                        continue;
                    };
                    match trig.last_observed_hash.as_deref() {
                        None => {
                            // Seed baseline hash on first observation without firing unprompted
                            let _ = self
                                .service
                                .record_proactive_trigger_observation(&trig.id, &cur_hash)
                                .await;
                            let hash_preview = &cur_hash[..12.min(cur_hash.len())];
                            tracing::info!(
                                trigger_id = %trig.id,
                                name = %trig.name,
                                path = %path_str,
                                hash = %hash_preview,
                                "proactive_watcher_seeded"
                            );
                            let _ = self
                                .service
                                .log_activity(&hollow_store::StoredActivity {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    source: "proactive".into(),
                                    profile_id: Some(trig.profile_id.to_string()),
                                    task_id: None,
                                    action: "proactive_watcher_seeded".into(),
                                    page: None,
                                    detail: Some(format!(
                                        "[{}] {} — seeded baseline hash {} for {}",
                                        trig.id, trig.name, hash_preview, path_str
                                    )),
                                    created_at: now_rfc3339(),
                                })
                                .await;
                        }
                        Some(prev) if prev != cur_hash => {
                            let goal = format!(
                                "{}\n\nPROACTIVE EVENT: Watched file {:?} changed.",
                                trig.goal_template, path_str
                            );
                            let _ = self
                                .dispatch_budget_gated_trigger(&trig, &goal, None, Some(&cur_hash))
                                .await;
                        }
                        _ => {}
                    }
                }
                ProactiveTriggerKind::StandingGoal => {
                    let target_url = trig
                        .condition
                        .get("url")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let goal = format!(
                        "STANDING GOAL MONITOR: {}\nCheck whether actionable state changed; if nothing requires action, finish cleanly with `done`.",
                        trig.goal_template
                    );
                    let _ = self
                        .dispatch_budget_gated_trigger(&trig, &goal, target_url, None)
                        .await;
                }
                _ => {}
            }
        }
    }

    /// Fires matching `webhook_event` / `url_threshold` / explicit `trigger_id` subscriptions,
    /// strictly enforcing the daily unprompted initiative budget (`Pillar 6`).
    pub async fn fire_event(
        &self,
        payload: ProactiveEventPayload,
    ) -> Result<ProactiveEventFireResult, ApiError> {
        let triggers = if let Some(ref tid) = payload.trigger_id {
            match self.service.get_proactive_trigger(tid).await? {
                Some(t) if t.enabled => vec![t],
                Some(_) => {
                    let budget = self
                        .service
                        .get_initiative_budget(&today_utc_date_key())
                        .await?;
                    return Ok(ProactiveEventFireResult {
                        fired_task_ids: vec![],
                        blocked_by_budget: false,
                        budget,
                        message: "trigger is disabled".into(),
                    });
                }
                None => return Err(ApiError::NotFound(format!("trigger {tid} not found"))),
            }
        } else {
            let want_event = payload
                .event_name
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase();
            self.service
                .list_proactive_triggers(true)
                .await?
                .into_iter()
                .filter(|t| {
                    matches!(
                        t.kind,
                        ProactiveTriggerKind::WebhookEvent | ProactiveTriggerKind::UrlThreshold
                    ) && (want_event.is_empty()
                        || t.condition
                            .get("event")
                            .and_then(|v| v.as_str())
                            .is_none_or(|ev| ev.eq_ignore_ascii_case(&want_event)))
                })
                .collect()
        };

        let mut fired_task_ids = Vec::new();
        let mut blocked_by_budget = false;

        for trig in triggers {
            let mut goal = trig.goal_template.clone();
            if let Some(ref ctx) = payload.context {
                if !ctx.trim().is_empty() {
                    goal.push_str("\n\nEVENT PAYLOAD CONTEXT:\n");
                    goal.push_str(ctx.trim());
                }
            }
            let url = payload.url.clone().or_else(|| {
                trig.condition
                    .get("url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            });
            match self
                .dispatch_budget_gated_trigger(&trig, &goal, url, None)
                .await
            {
                Ok(Some(tid)) => fired_task_ids.push(tid),
                Ok(None) => blocked_by_budget = true,
                Err(_) => {}
            }
        }

        let budget = self
            .service
            .get_initiative_budget(&today_utc_date_key())
            .await?;
        let message = if blocked_by_budget {
            format!(
                "Daily proactive initiative cap reached ({}/{}); unprompted action blocked.",
                budget.actions_used, budget.daily_cap
            )
        } else {
            format!("Dispatched {} proactive task(s).", fired_task_ids.len())
        };
        Ok(ProactiveEventFireResult {
            fired_task_ids,
            blocked_by_budget,
            budget,
            message,
        })
    }

    async fn dispatch_budget_gated_trigger(
        &self,
        trig: &StoredEventTrigger,
        goal: &str,
        url: Option<String>,
        observed_hash: Option<&str>,
    ) -> Result<Option<String>, ApiError> {
        let today = today_utc_date_key();
        match self.service.try_acquire_initiative(&today).await? {
            InitiativeAcquireOutcome::Exhausted { used, cap } => {
                tracing::warn!(
                    trigger_id = %trig.id,
                    name = %trig.name,
                    used,
                    cap,
                    "proactive_initiative_budget_blocked"
                );
                let _ = self
                    .service
                    .log_activity(&hollow_store::StoredActivity {
                        id: uuid::Uuid::new_v4().to_string(),
                        source: "proactive".into(),
                        profile_id: Some(trig.profile_id.to_string()),
                        task_id: None,
                        action: "initiative_budget_blocked".into(),
                        page: None,
                        detail: Some(format!(
                            "[{}] Blocked proactive trigger {:?} ({used}/{cap} daily cap reached)",
                            trig.id, trig.name
                        )),
                        created_at: now_rfc3339(),
                    })
                    .await;
                Ok(None)
            }
            InitiativeAcquireOutcome::Allowed { used, cap, .. } => {
                let spec = TaskSpec {
                    task: goal.to_string(),
                    url,
                    max_steps: Some(16),
                    ..Default::default()
                };
                match self.agents.start(trig.profile_id, spec).await {
                    Ok(view) => {
                        let _ = self
                            .service
                            .record_proactive_trigger_fired(&trig.id, observed_hash)
                            .await;
                        tracing::info!(
                            trigger_id = %trig.id,
                            name = %trig.name,
                            kind = trig.kind.as_str(),
                            task_id = %view.id,
                            used,
                            cap,
                            "proactive_trigger_fired"
                        );
                        let _ = self
                            .service
                            .log_activity(&hollow_store::StoredActivity {
                                id: uuid::Uuid::new_v4().to_string(),
                                source: "proactive".into(),
                                profile_id: Some(trig.profile_id.to_string()),
                                task_id: Some(view.id.to_string()),
                                action: "proactive_trigger_fired".into(),
                                page: None,
                                detail: Some(format!(
                                    "[{}] {} (kind={}, budget={}/{})",
                                    trig.id,
                                    trig.name,
                                    trig.kind.as_str(),
                                    used,
                                    cap
                                )),
                                created_at: now_rfc3339(),
                            })
                            .await;
                        Ok(Some(view.id.to_string()))
                    }
                    Err(e) => {
                        tracing::warn!(
                            trigger_id = %trig.id,
                            name = %trig.name,
                            error = %e,
                            "proactive_trigger_error"
                        );
                        let _ = self
                            .service
                            .log_activity(&hollow_store::StoredActivity {
                                id: uuid::Uuid::new_v4().to_string(),
                                source: "proactive".into(),
                                profile_id: Some(trig.profile_id.to_string()),
                                task_id: None,
                                action: "proactive_trigger_error".into(),
                                page: None,
                                detail: Some(format!("[{}] {}: {e}", trig.id, trig.name)),
                                created_at: now_rfc3339(),
                            })
                            .await;
                        Ok(None)
                    }
                }
            }
        }
    }
}

fn cooldown_elapsed(trig: &StoredEventTrigger) -> bool {
    let Some(ref last) = trig.last_fired_at else {
        return true;
    };
    let fmt = &time::format_description::well_known::Rfc3339;
    let Ok(parsed) = time::OffsetDateTime::parse(last, fmt) else {
        return true;
    };
    let elapsed = time::OffsetDateTime::now_utc() - parsed;
    elapsed >= time::Duration::seconds(trig.cooldown_secs as i64)
}

fn hash_watched_path(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_file() && meta.len() <= 2 * 1024 * 1024 {
        let bytes = std::fs::read(path).ok()?;
        Some(sha256_hex(&bytes))
    } else {
        let modified = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some(sha256_hex(
            format!("{}:{}", meta.len(), modified).as_bytes(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graduated_autonomy_confidence_ladder_escalates_low_confidence_high_stakes() {
        let click = Decision::Click {
            reference: "e9".into(),
            thought: Some("submit".into()),
        };

        // 1. ReadSilent never escalates even with low confidence
        assert!(evaluate_confidence_escalation(
            &Decision::Read {
                reference: Some("e1".into()),
                from: None,
                thought: None,
            },
            SinkRiskTier::ReadSilent,
            Some(&DecisionMeta {
                confidence: Some(0.20),
                uncertainty: Some("unsure".into()),
            }),
            OriginAutonomyTier::Confirm,
            false,
            false,
        )
        .is_none());

        // 2. HighStakesCommit with low confidence (0.45) escalates with crisp reason + uncertainty
        let esc = evaluate_confidence_escalation(
            &click,
            SinkRiskTier::HighStakesCommit,
            Some(&DecisionMeta {
                confidence: Some(0.45),
                uncertainty: Some("button might finalize wire transfer".into()),
            }),
            OriginAutonomyTier::Stage,
            false,
            false,
        )
        .expect("should escalate");
        assert_eq!(esc.0, "confidence_escalation");
        assert!(esc.1.contains("45%"), "{}", esc.1);
        assert!(esc.1.contains("wire transfer"), "{}", esc.1);

        // 3. Autonomous origin + high confidence (0.92) + untainted passes without escalation
        assert!(evaluate_confidence_escalation(
            &click,
            SinkRiskTier::HighStakesCommit,
            Some(&DecisionMeta {
                confidence: Some(0.92),
                uncertainty: None,
            }),
            OriginAutonomyTier::AutoReversible,
            false,
            false,
        )
        .is_none());
    }

    #[test]
    fn lightweight_self_check_catches_empty_and_non_json_done() {
        assert!(lightweight_done_self_check("", false).is_some());
        assert!(lightweight_done_self_check("TODO", false).is_some());
        assert!(lightweight_done_self_check("plain text", true).is_some());
        assert!(lightweight_done_self_check(r#"{"price":12900}"#, true).is_none());
    }

    #[test]
    fn done_answer_quality_rejects_bare_acks_for_informational_tasks_only() {
        assert!(check_done_answer_quality("Find the price of MacBook Air", "done", false).is_some());
        assert!(check_done_answer_quality("What is the current status?", "Completed.", false).is_some());
        assert!(check_done_answer_quality("Click the login button", "done", false).is_none());
        assert!(check_done_answer_quality("Find the price of MacBook Air", "MacBook Air costs $999 USD.", false).is_none());
    }

    #[test]
    fn polish_and_enrich_appends_missing_workspace_entities_and_preserves_json() {
        let ws = crate::agent::TaskWorkspaceView {
            task_id: "t1".into(),
            profile_id: hollow_core::ProfileId::new(),
            goal: "Compare price".into(),
            milestones: vec![],
            entities: vec![crate::agent::WorkspaceEntityView {
                key: "Total".into(),
                value: "$149.00".into(),
                source_url: "https://example.com/cart".into(),
                raw_quote: "$149.00".into(),
                verified: true,
            }],
            updated_at: String::new(),
        };
        let polished = polish_and_enrich_task_result(
            "```markdown\nCheckout summary ready.\n```",
            false,
            Some(&ws),
            Some("https://example.com/cart"),
        );
        assert!(polished.contains("Checkout summary ready."));
        assert!(polished.contains("### Related Findings"));
        assert!(polished.contains("**Total**: $149.00"));

        let raw_json = r#"{"total":149}"#;
        assert_eq!(polish_and_enrich_task_result(raw_json, true, Some(&ws), Some("https://example.com/cart")), raw_json);
    }

    #[tokio::test]
    async fn proactive_watcher_baseline_seed_logs_activity_with_trigger_id() {
        let dir = std::env::temp_dir().join(format!("hollow-cog-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let watched = dir.join("watch.txt");
        std::fs::write(&watched, b"v1").unwrap();

        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([8u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let launcher = Arc::new(crate::launch::Launcher::new(&dir));
        let agents = Arc::new(AgentRunner::new(launcher, service.clone(), &dir));
        let coord = ProactiveCoordinator::new(service.clone(), agents);

        let prof = service.create_profile("watch-prof".into()).await.unwrap();
        let trig = service
            .upsert_proactive_trigger(&hollow_store::EventTriggerInput {
                id: None,
                name: "Watched CSV".into(),
                profile_id: prof.id,
                kind: ProactiveTriggerKind::FileChanged,
                condition: serde_json::json!({ "path": watched.to_string_lossy() }),
                goal_template: "Inspect updated CSV".into(),
                enabled: true,
                cooldown_secs: 60,
            })
            .await
            .unwrap();

        coord.evaluate_watch_triggers().await;
        let logs = service
            .list_activity(20, Some("proactive"), None)
            .await
            .unwrap();
        let tag = format!("[{}]", trig.id);
        assert!(
            logs.iter()
                .any(|row| row.action == "proactive_watcher_seeded"
                    && row.detail.as_deref().is_some_and(|d| d.contains(&tag))),
            "expected proactive_watcher_seeded activity row with {tag}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
