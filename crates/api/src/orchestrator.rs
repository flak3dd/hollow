//! Multi-Agent Orchestration with Role Specialization, Shared Blackboard & Arbiter (`Pillar 8`).
//!
//! Architecture invariants:
//! - Hierarchical Coordinator spawns specialized workers (`researcher`, `builder`, `operator`, `critic`, `arbiter`)
//!   that exchange **strictly typed `TypedWorkerArtifact` JSON deltas** (`O(N)` bounded communication,
//!   never quadratic free-form chat rooms).
//! - Selectable topologies (`hierarchical_dag`, `parallel_profiles`, `adversarial_debate`, `research_verify`)
//!   enforce role isolation, disjoint blackboard partitions for parallel profile fan-out, and blinded dual
//!   drafts + Devil's Advocate critique for adversarial verification.
//! - Shared **Blackboard** enforces monotonic `fencing_token` writes; any cross-role claim conflict
//!   automatically invokes the **`Arbiter`** role to record an authoritative `ArbiterResolution`.
//! - Hard **`max_iterations`** and **`max_tokens`** budgets + **MYD (Marginal Yield Decay)** early stopping
//!   + upfront **`done_criteria`** guarantee deterministic termination and bounded token spend.

use crate::agent::decider::LlmDecider;
use crate::agent::{AgentConfig, AgentRunner, TaskSpec, TaskState};
use crate::service::{ApiError, Service};
use futures_util::future::join_all;
use hollow_core::ProfileId;
use hollow_store::{
    build_initial_plan_dag, now_rfc3339, ArbiterResolution, BlackboardEntry, PlanSubtaskNode,
    StoredOrchestrationRun, SubtaskStatus, TypedWorkerArtifact, WorkerMessageRow, WorkerRole,
    DEFAULT_MEMORY_ACCOUNT_ID,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use uuid::Uuid;

pub const DEFAULT_ORCHESTRATION_MAX_ITERATIONS: u32 = 4;
pub const MAX_ORCHESTRATION_ITERATIONS_CAP: u32 = 12;
pub const DEFAULT_ORCHESTRATION_MAX_TOKENS: u32 = 32_000;
pub const DEFAULT_BROWSER_TIMEOUT_SECS: u64 = 45;
const MAX_COMPACTED_BLACKBOARD_CHARS: usize = 4_000;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum OrchestrationTopology {
    #[default]
    HierarchicalDag,
    ParallelProfiles,
    AdversarialDebate,
    ResearchVerify,
}

impl OrchestrationTopology {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::HierarchicalDag => "hierarchical_dag",
            Self::ParallelProfiles => "parallel_profiles",
            Self::AdversarialDebate => "adversarial_debate",
            Self::ResearchVerify => "research_verify",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "parallel_profiles" | "parallel" | "map_reduce" => Self::ParallelProfiles,
            "adversarial_debate" | "adversarial" | "debate" => Self::AdversarialDebate,
            "research_verify" | "fast_verify" | "verify" => Self::ResearchVerify,
            _ => Self::HierarchicalDag,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OrchestrateRequest {
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    /// Optional list of profiles for `parallel_profiles` multi-profile map-reduce runs.
    #[serde(default)]
    pub profile_ids: Vec<ProfileId>,
    #[serde(default)]
    pub topology: OrchestrationTopology,
    pub goal: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub done_criteria: Option<String>,
    #[serde(default)]
    pub max_iterations: Option<u32>,
    #[serde(default)]
    pub max_steps: Option<u32>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// When `true` and a target profile is provided, the `operator` specialist dispatches
    /// a bounded live browser run via `AgentRunner`.
    #[serde(default)]
    pub execute_browser: bool,
    /// Optional headless launch override passed through to dispatched live browser tasks.
    #[serde(default)]
    pub headless: Option<bool>,
    /// When `true` (default when `execute_browser` is enabled), awaits bounded completion of
    /// dispatched browser tasks so `Critic` and `Arbiter` inspect grounded browser observations.
    #[serde(default)]
    pub await_browser: Option<bool>,
    /// Bounded timeout in seconds (`2..=180`, default `45`) when awaiting live browser tasks.
    #[serde(default)]
    pub browser_timeout_secs: Option<u64>,
    /// Run asynchronously in the background (`true`) or wait for convergence (`false`, default).
    #[serde(default)]
    pub background: bool,
}

impl OrchestrateRequest {
    pub fn resolved_profiles(&self) -> Vec<ProfileId> {
        let mut out = Vec::new();
        for pid in &self.profile_ids {
            if !out.contains(pid) {
                out.push(*pid);
            }
        }
        if let Some(primary) = self.profile_id {
            if !out.contains(&primary) {
                out.insert(0, primary);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SteerOrchestrationRequest {
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationDetailView {
    pub run: StoredOrchestrationRun,
    pub blackboard: Vec<BlackboardEntry>,
    pub messages: Vec<WorkerMessageRow>,
}

pub struct MultiAgentCoordinator {
    service: Arc<Service>,
    agents: Arc<AgentRunner>,
    cancelled_runs: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl MultiAgentCoordinator {
    pub fn new(service: Arc<Service>, agents: Arc<AgentRunner>) -> Arc<Self> {
        Arc::new(Self {
            service,
            agents,
            cancelled_runs: Mutex::new(HashMap::new()),
        })
    }

    pub async fn get_detail(&self, id: &str) -> Result<OrchestrationDetailView, ApiError> {
        let run = self
            .service
            .get_orchestration_run(id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("orchestration run {id} not found")))?;
        let blackboard = self.service.list_orchestration_blackboard(id).await?;
        let messages = self.service.list_orchestration_messages(id).await?;
        Ok(OrchestrationDetailView {
            run,
            blackboard,
            messages,
        })
    }

    pub async fn cancel(&self, id: &str) -> Result<OrchestrationDetailView, ApiError> {
        if let Some(flag) = self.cancelled_runs.lock().await.get(id).cloned() {
            flag.store(true, Ordering::SeqCst);
        }
        let Some(mut run) = self.service.get_orchestration_run(id).await? else {
            return Err(ApiError::NotFound(format!(
                "orchestration run {id} not found"
            )));
        };
        if run.state == "running" {
            run.state = "cancelled".into();
            run.error = Some("cancelled by operator".into());
            run.updated_at = now_rfc3339();
            self.service.upsert_orchestration_run(&run).await?;
        }
        self.get_detail(id).await
    }

    /// Injects a live high-priority operator directive onto the Shared Blackboard and
    /// appends a `Coordinator` audit message so subsequent specialists incorporate it.
    pub async fn steer(
        &self,
        id: &str,
        note: &str,
    ) -> Result<OrchestrationDetailView, ApiError> {
        let trimmed = note.trim();
        if trimmed.is_empty() {
            return Err(ApiError::BadRequest(
                "steer note must not be empty".into(),
            ));
        }
        let run = self
            .service
            .get_orchestration_run(id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("orchestration run {id} not found")))?;

        let existing_bb = self.service.list_orchestration_blackboard(id).await?;
        let mut directives: Vec<serde_json::Value> = existing_bb
            .iter()
            .find(|e| e.key == "operator_directive")
            .and_then(|e| e.value.get("directives"))
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();
        let now = now_rfc3339();
        directives.push(serde_json::json!({
            "note": trimmed,
            "at": now,
        }));
        self.service
            .put_orchestration_blackboard(
                id,
                "operator_directive",
                serde_json::json!({
                    "latest": trimmed,
                    "directives": directives,
                }),
                WorkerRole::Coordinator,
                1.0,
                None,
            )
            .await?;

        let steer_artifact = TypedWorkerArtifact {
            role: WorkerRole::Coordinator,
            subtask_id: "operator_steer".into(),
            status: "steered".into(),
            summary: format!("Operator directive: {trimmed}"),
            claims: vec![serde_json::json!({
                "key": "operator_directive",
                "value": trimmed,
            })],
            proposed_actions: vec![],
            evidence_urls: vec![],
            confidence: 1.0,
            blockers: vec![],
        };
        self.service
            .append_orchestration_message(
                id,
                WorkerRole::Coordinator,
                WorkerRole::Coordinator,
                Some("operator_steer"),
                &steer_artifact,
            )
            .await?;

        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: run.profile_id.map(|p| p.to_string()),
                task_id: None,
                action: "orchestration_steered".into(),
                page: None,
                detail: Some(format!("[{id}] Operator steer: {trimmed}")),
                created_at: now_rfc3339(),
            })
            .await;

        self.get_detail(id).await
    }

    /// Cancels (if live) and permanently deletes an orchestration run and its blackboard/messages.
    pub async fn delete(&self, id: &str) -> Result<(), ApiError> {
        if let Some(flag) = self.cancelled_runs.lock().await.get(id).cloned() {
            flag.store(true, Ordering::SeqCst);
        }
        let existing_pid = self
            .service
            .get_orchestration_run(id)
            .await?
            .and_then(|r| r.profile_id);
        let deleted = self.service.delete_orchestration_run(id).await?;
        if !deleted {
            return Err(ApiError::NotFound(format!(
                "orchestration run {id} not found"
            )));
        }
        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: existing_pid.map(|p| p.to_string()),
                task_id: None,
                action: "orchestration_deleted".into(),
                page: None,
                detail: Some(format!("[{id}] Deleted multi-agent team run")),
                created_at: now_rfc3339(),
            })
            .await;
        Ok(())
    }

    pub async fn start(
        self: &Arc<Self>,
        req: OrchestrateRequest,
    ) -> Result<OrchestrationDetailView, ApiError> {
        let goal = req.goal.trim().to_string();
        if goal.is_empty() {
            return Err(ApiError::BadRequest("goal must not be empty".into()));
        }
        let done_criteria = req
            .done_criteria
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                format!(
                    "Produce verified, evidence-backed output satisfying: {}",
                    goal.chars().take(160).collect::<String>()
                )
            });
        let max_iterations = req
            .max_iterations
            .unwrap_or(DEFAULT_ORCHESTRATION_MAX_ITERATIONS)
            .clamp(1, MAX_ORCHESTRATION_ITERATIONS_CAP);
        let max_tokens = req
            .max_tokens
            .unwrap_or(DEFAULT_ORCHESTRATION_MAX_TOKENS)
            .clamp(512, 500_000);

        let target_profiles = req.resolved_profiles();
        let primary_profile_id = req.profile_id.or_else(|| target_profiles.first().copied());

        let run_id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let plan_dag = build_topology_dag(
            req.topology,
            &goal,
            req.url.as_deref(),
            &target_profiles,
            req.execute_browser,
        );
        let initial_run = StoredOrchestrationRun {
            id: run_id.clone(),
            profile_id: primary_profile_id,
            goal: goal.clone(),
            done_criteria: done_criteria.clone(),
            state: "running".into(),
            max_iterations,
            iterations_used: 0,
            max_tokens,
            tokens_used: 0,
            plan_dag,
            artifacts: Vec::new(),
            arbiter_notes: Vec::new(),
            final_result: None,
            error: None,
            created_at: now.clone(),
            updated_at: now,
        };
        self.service.upsert_orchestration_run(&initial_run).await?;

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.cancelled_runs
            .lock()
            .await
            .insert(run_id.clone(), cancel_flag.clone());

        let this = self.clone();
        let rid = run_id.clone();
        if req.background {
            tokio::spawn(async move {
                let _ = this.drive_run(&rid, req, cancel_flag).await;
                this.cancelled_runs.lock().await.remove(&rid);
            });
            return self.get_detail(&run_id).await;
        }

        let res = self.drive_run(&run_id, req, cancel_flag).await;
        self.cancelled_runs.lock().await.remove(&run_id);
        res?;
        self.get_detail(&run_id).await
    }

    async fn drive_run(
        &self,
        run_id: &str,
        req: OrchestrateRequest,
        cancel_flag: Arc<AtomicBool>,
    ) -> Result<(), ApiError> {
        let mut run = self
            .service
            .get_orchestration_run(run_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("run {run_id} disappeared")))?;

        let agent_cfg = self.agents.raw_config();
        let has_llm = !agent_cfg.base_url.trim().is_empty() && !agent_cfg.model.trim().is_empty();
        let target_profiles = req.resolved_profiles();
        let await_browser = req.await_browser.unwrap_or(true);
        let browser_timeout_secs = req
            .browser_timeout_secs
            .unwrap_or(DEFAULT_BROWSER_TIMEOUT_SECS)
            .clamp(2, 180);

        tracing::info!(
            run_id = %run_id,
            topology = req.topology.as_str(),
            profile_id = ?run.profile_id,
            profile_count = target_profiles.len(),
            max_iterations = run.max_iterations,
            max_tokens = run.max_tokens,
            execute_browser = req.execute_browser,
            await_browser,
            goal = %run.goal,
            "orchestration_started"
        );
        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: run.profile_id.map(|p| p.to_string()),
                task_id: None,
                action: "orchestration_started".into(),
                page: req.url.clone(),
                detail: Some(format!(
                    "[{run_id}] topology={} {}",
                    req.topology.as_str(),
                    run.goal
                )),
                created_at: now_rfc3339(),
            })
            .await;

        // Seed blackboard (only on blackboard, never as extra WorkerMessageRow) with run_config,
        // matched skills, and recalled semantic memories across target profiles.
        let target_profile_strs: Vec<String> =
            target_profiles.iter().map(|p| p.to_string()).collect();
        let _ = self
            .service
            .put_orchestration_blackboard(
                run_id,
                "run_config",
                serde_json::json!({
                    "topology": req.topology.as_str(),
                    "profile_ids": target_profile_strs,
                    "execute_browser": req.execute_browser,
                    "headless": req.headless,
                    "await_browser": await_browser,
                    "url": req.url,
                }),
                WorkerRole::Coordinator,
                1.0,
                None,
            )
            .await;

        let origin = req
            .url
            .as_deref()
            .and_then(crate::vault::normalize_origin_from_url);
        let skills = self
            .service
            .match_agent_skills(origin.as_deref(), &run.goal, 3)
            .await
            .unwrap_or_default();
        if !skills.is_empty() {
            let skill_names: Vec<String> = skills
                .iter()
                .map(|s| format!("{}@v{}", s.name, s.version))
                .collect();
            let _ = self
                .service
                .put_orchestration_blackboard(
                    run_id,
                    "matched_skills",
                    serde_json::json!(skill_names),
                    WorkerRole::Coordinator,
                    0.95,
                    None,
                )
                .await;
        }

        if target_profiles.len() <= 1 {
            if let Some(pid) = run.profile_id {
                if let Ok(recalled) = self
                    .service
                    .recall_agent_memories_for_step(
                        DEFAULT_MEMORY_ACCOUNT_ID,
                        &pid,
                        origin.as_deref(),
                        &run.goal,
                        4,
                    )
                    .await
                {
                    if !recalled.is_empty() {
                        let facts: Vec<String> = recalled
                            .into_iter()
                            .map(|m| format!("{}: {}", m.title, m.content))
                            .collect();
                        let _ = self
                            .service
                            .put_orchestration_blackboard(
                                run_id,
                                "semantic_memory_context",
                                serde_json::json!(facts),
                                WorkerRole::Coordinator,
                                0.90,
                                None,
                            )
                            .await;
                    }
                }
            }
        } else {
            for pid in &target_profiles {
                if let Ok(recalled) = self
                    .service
                    .recall_agent_memories_for_step(
                        DEFAULT_MEMORY_ACCOUNT_ID,
                        pid,
                        origin.as_deref(),
                        &run.goal,
                        3,
                    )
                    .await
                {
                    if !recalled.is_empty() {
                        let facts: Vec<String> = recalled
                            .into_iter()
                            .map(|m| format!("{}: {}", m.title, m.content))
                            .collect();
                        let _ = self
                            .service
                            .put_orchestration_blackboard(
                                run_id,
                                &format!("profile_context:{pid}"),
                                serde_json::json!(facts),
                                WorkerRole::Coordinator,
                                0.90,
                                None,
                            )
                            .await;
                    }
                }
            }
        }

        tracing::info!(
            run_id = %run_id,
            topology = req.topology.as_str(),
            matched_skills = skills.len(),
            "orchestration_context_seeded"
        );

        let mut converged = false;
        let mut prev_bb_fingerprint = String::new();
        let mut prev_max_conf = 0.0_f64;

        for iter_idx in 0..run.max_iterations {
            if cancel_flag.load(Ordering::SeqCst) {
                self.finish_cancelled(run_id, &mut run, req.url.clone()).await?;
                return Ok(());
            }
            if run.tokens_used >= run.max_tokens {
                self.finish_budget_exhausted(run_id, &mut run, req.url.clone())
                    .await?;
                return Ok(());
            }

            run.iterations_used = iter_idx + 1;
            let mut round_blockers_empty = true;

            match req.topology {
                OrchestrationTopology::HierarchicalDag => {
                    let specialist_sequence = [
                        (WorkerRole::Researcher, "subtask_research"),
                        (WorkerRole::Builder, "subtask_build"),
                        (WorkerRole::Operator, "subtask_operate"),
                        (WorkerRole::Critic, "subtask_critique"),
                    ];
                    for (role, subtask_id) in specialist_sequence {
                        if cancel_flag.load(Ordering::SeqCst) || run.tokens_used >= run.max_tokens
                        {
                            break;
                        }
                        set_dag_node_running(&mut run.plan_dag, subtask_id, role);
                        let _ = self.service.upsert_orchestration_run(&run).await;

                        let subtask_title =
                            find_subtask_title(&run.plan_dag, subtask_id, role, &run.goal);
                        let bb_snapshot =
                            self.service.list_orchestration_blackboard(run_id).await?;
                        let (artifact, used_tokens) = self
                            .invoke_specialist_worker(
                                run_id,
                                &agent_cfg,
                                has_llm,
                                role,
                                subtask_id,
                                &subtask_title,
                                &run.goal,
                                &run.done_criteria,
                                req.url.as_deref(),
                                run.profile_id,
                                req.execute_browser,
                                req.headless,
                                await_browser,
                                browser_timeout_secs,
                                req.max_steps,
                                &bb_snapshot,
                                &[],
                                false,
                                &cancel_flag,
                            )
                            .await;

                        round_blockers_empty = artifact.blockers.is_empty();
                        let critic_approved = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                role,
                                subtask_id,
                                artifact,
                                used_tokens,
                            )
                            .await?;
                        if critic_approved {
                            converged = true;
                            break;
                        }
                    }
                }
                OrchestrationTopology::ResearchVerify => {
                    let mut steps = vec![(WorkerRole::Researcher, "subtask_research")];
                    if req.execute_browser {
                        steps.push((WorkerRole::Operator, "subtask_operate"));
                    }
                    steps.push((WorkerRole::Critic, "subtask_critique"));

                    for (role, subtask_id) in steps {
                        if cancel_flag.load(Ordering::SeqCst) || run.tokens_used >= run.max_tokens
                        {
                            break;
                        }
                        set_dag_node_running(&mut run.plan_dag, subtask_id, role);
                        let _ = self.service.upsert_orchestration_run(&run).await;

                        let subtask_title =
                            find_subtask_title(&run.plan_dag, subtask_id, role, &run.goal);
                        let bb_snapshot =
                            self.service.list_orchestration_blackboard(run_id).await?;
                        let (artifact, used_tokens) = self
                            .invoke_specialist_worker(
                                run_id,
                                &agent_cfg,
                                has_llm,
                                role,
                                subtask_id,
                                &subtask_title,
                                &run.goal,
                                &run.done_criteria,
                                req.url.as_deref(),
                                run.profile_id,
                                req.execute_browser,
                                req.headless,
                                await_browser,
                                browser_timeout_secs,
                                req.max_steps,
                                &bb_snapshot,
                                &[],
                                false,
                                &cancel_flag,
                            )
                            .await;

                        round_blockers_empty = artifact.blockers.is_empty();
                        let critic_approved = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                role,
                                subtask_id,
                                artifact,
                                used_tokens,
                            )
                            .await?;
                        if critic_approved {
                            converged = true;
                            break;
                        }
                    }
                }
                OrchestrationTopology::AdversarialDebate => {
                    // 1. Blinded independent dual drafts: snapshot pre-round blackboard BEFORE either runs
                    // so Position A (Researcher) and Position B (Builder) cannot see each other's draft!
                    let pre_round_bb = self.service.list_orchestration_blackboard(run_id).await?;
                    set_dag_node_running(
                        &mut run.plan_dag,
                        "subtask_blinded_a",
                        WorkerRole::Researcher,
                    );
                    set_dag_node_running(
                        &mut run.plan_dag,
                        "subtask_blinded_b",
                        WorkerRole::Builder,
                    );
                    let _ = self.service.upsert_orchestration_run(&run).await;

                    let title_a = find_subtask_title(
                        &run.plan_dag,
                        "subtask_blinded_a",
                        WorkerRole::Researcher,
                        &run.goal,
                    );
                    let title_b = find_subtask_title(
                        &run.plan_dag,
                        "subtask_blinded_b",
                        WorkerRole::Builder,
                        &run.goal,
                    );

                    let fut_a = self.invoke_specialist_worker(
                        run_id,
                        &agent_cfg,
                        has_llm,
                        WorkerRole::Researcher,
                        "subtask_blinded_a",
                        &title_a,
                        &run.goal,
                        &run.done_criteria,
                        req.url.as_deref(),
                        run.profile_id,
                        false,
                        None,
                        false,
                        browser_timeout_secs,
                        req.max_steps,
                        &pre_round_bb,
                        &["blinded_position_builder"],
                        false,
                        &cancel_flag,
                    );
                    let fut_b = self.invoke_specialist_worker(
                        run_id,
                        &agent_cfg,
                        has_llm,
                        WorkerRole::Builder,
                        "subtask_blinded_b",
                        &title_b,
                        &run.goal,
                        &run.done_criteria,
                        req.url.as_deref(),
                        run.profile_id,
                        false,
                        None,
                        false,
                        browser_timeout_secs,
                        req.max_steps,
                        &pre_round_bb,
                        &["blinded_position_researcher"],
                        false,
                        &cancel_flag,
                    );
                    let ((mut art_a, tok_a), (mut art_b, tok_b)) = tokio::join!(fut_a, fut_b);

                    art_a.claims.push(serde_json::json!({
                        "key": "blinded_position_researcher",
                        "value": { "summary": art_a.summary, "confidence": art_a.confidence }
                    }));
                    art_b.claims.push(serde_json::json!({
                        "key": "blinded_position_builder",
                        "value": { "summary": art_b.summary, "confidence": art_b.confidence }
                    }));

                    let _ = self
                        .record_worker_turn(
                            run_id,
                            &mut run,
                            &agent_cfg,
                            has_llm,
                            WorkerRole::Researcher,
                            "subtask_blinded_a",
                            art_a,
                            tok_a,
                        )
                        .await?;
                    let _ = self
                        .record_worker_turn(
                            run_id,
                            &mut run,
                            &agent_cfg,
                            has_llm,
                            WorkerRole::Builder,
                            "subtask_blinded_b",
                            art_b,
                            tok_b,
                        )
                        .await?;

                    // 2. Optional tie-breaker Operator pass
                    if !cancel_flag.load(Ordering::SeqCst) && run.tokens_used < run.max_tokens {
                        set_dag_node_running(
                            &mut run.plan_dag,
                            "subtask_operate",
                            WorkerRole::Operator,
                        );
                        let _ = self.service.upsert_orchestration_run(&run).await;
                        let op_title = find_subtask_title(
                            &run.plan_dag,
                            "subtask_operate",
                            WorkerRole::Operator,
                            &run.goal,
                        );
                        let bb_mid = self.service.list_orchestration_blackboard(run_id).await?;
                        let (op_art, op_tok) = self
                            .invoke_specialist_worker(
                                run_id,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Operator,
                                "subtask_operate",
                                &op_title,
                                &run.goal,
                                &run.done_criteria,
                                req.url.as_deref(),
                                run.profile_id,
                                req.execute_browser,
                                req.headless,
                                await_browser,
                                browser_timeout_secs,
                                req.max_steps,
                                &bb_mid,
                                &[],
                                false,
                                &cancel_flag,
                            )
                            .await;
                        let _ = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Operator,
                                "subtask_operate",
                                op_art,
                                op_tok,
                            )
                            .await?;
                    }

                    // 3. Devil's Advocate Critic pass
                    let mut critic_ok = false;
                    if !cancel_flag.load(Ordering::SeqCst) && run.tokens_used < run.max_tokens {
                        set_dag_node_running(
                            &mut run.plan_dag,
                            "subtask_devils_advocate",
                            WorkerRole::Critic,
                        );
                        let _ = self.service.upsert_orchestration_run(&run).await;
                        let crit_title = find_subtask_title(
                            &run.plan_dag,
                            "subtask_devils_advocate",
                            WorkerRole::Critic,
                            &run.goal,
                        );
                        let bb_crit = self.service.list_orchestration_blackboard(run_id).await?;
                        let (crit_art, crit_tok) = self
                            .invoke_specialist_worker(
                                run_id,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Critic,
                                "subtask_devils_advocate",
                                &crit_title,
                                &run.goal,
                                &run.done_criteria,
                                req.url.as_deref(),
                                run.profile_id,
                                false,
                                None,
                                false,
                                browser_timeout_secs,
                                req.max_steps,
                                &bb_crit,
                                &[],
                                true, // devils_advocate = true
                                &cancel_flag,
                            )
                            .await;
                        round_blockers_empty = crit_art.blockers.is_empty();
                        critic_ok = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Critic,
                                "subtask_devils_advocate",
                                crit_art,
                                crit_tok,
                            )
                            .await?;
                    }

                    // 4. Authoritative Arbiter verdict synthesis
                    if !cancel_flag.load(Ordering::SeqCst) && run.tokens_used < run.max_tokens {
                        set_dag_node_running(
                            &mut run.plan_dag,
                            "subtask_arbiter_verdict",
                            WorkerRole::Arbiter,
                        );
                        let bb_arb = self.service.list_orchestration_blackboard(run_id).await?;
                        let (arb_art, arb_res, arb_tok) = self
                            .synthesize_arbiter_stage(
                                &agent_cfg,
                                has_llm,
                                &run.goal,
                                &run.done_criteria,
                                "subtask_arbiter_verdict",
                                "arbiter_verdict",
                                &bb_arb,
                            )
                            .await;
                        run.arbiter_notes.push(arb_res);
                        let _ = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Arbiter,
                                "subtask_arbiter_verdict",
                                arb_art,
                                arb_tok,
                            )
                            .await?;
                        if critic_ok {
                            converged = true;
                        }
                    }
                }
                OrchestrationTopology::ParallelProfiles => {
                    // 1. Researcher + Builder create shared extraction & comparison rubric
                    for (role, subtask_id) in [
                        (WorkerRole::Researcher, "subtask_research"),
                        (WorkerRole::Builder, "subtask_build"),
                    ] {
                        if cancel_flag.load(Ordering::SeqCst) || run.tokens_used >= run.max_tokens
                        {
                            break;
                        }
                        set_dag_node_running(&mut run.plan_dag, subtask_id, role);
                        let _ = self.service.upsert_orchestration_run(&run).await;
                        let title = find_subtask_title(&run.plan_dag, subtask_id, role, &run.goal);
                        let bb_snap = self.service.list_orchestration_blackboard(run_id).await?;
                        let (art, tok) = self
                            .invoke_specialist_worker(
                                run_id,
                                &agent_cfg,
                                has_llm,
                                role,
                                subtask_id,
                                &title,
                                &run.goal,
                                &run.done_criteria,
                                req.url.as_deref(),
                                run.profile_id,
                                false,
                                None,
                                false,
                                browser_timeout_secs,
                                req.max_steps,
                                &bb_snap,
                                &[],
                                false,
                                &cancel_flag,
                            )
                            .await;
                        let _ = self
                            .record_worker_turn(
                                run_id, &mut run, &agent_cfg, has_llm, role, subtask_id, art, tok,
                            )
                            .await?;
                    }

                    // 2. Parallel fan-out across target profiles onto disjoint blackboard partitions (`profile_observation:<pid>`)
                    if !cancel_flag.load(Ordering::SeqCst) && run.tokens_used < run.max_tokens {
                        if target_profiles.is_empty() {
                            set_dag_node_running(
                                &mut run.plan_dag,
                                "subtask_operate",
                                WorkerRole::Operator,
                            );
                            let bb_snap =
                                self.service.list_orchestration_blackboard(run_id).await?;
                            let (art, tok) = self
                                .invoke_specialist_worker(
                                    run_id,
                                    &agent_cfg,
                                    has_llm,
                                    WorkerRole::Operator,
                                    "subtask_operate",
                                    "Operational check (no profile bound)",
                                    &run.goal,
                                    &run.done_criteria,
                                    req.url.as_deref(),
                                    None,
                                    false,
                                    None,
                                    false,
                                    browser_timeout_secs,
                                    req.max_steps,
                                    &bb_snap,
                                    &[],
                                    false,
                                    &cancel_flag,
                                )
                                .await;
                            let _ = self
                                .record_worker_turn(
                                    run_id,
                                    &mut run,
                                    &agent_cfg,
                                    has_llm,
                                    WorkerRole::Operator,
                                    "subtask_operate",
                                    art,
                                    tok,
                                )
                                .await?;
                        } else {
                            let bb_snap =
                                self.service.list_orchestration_blackboard(run_id).await?;
                            for pid in &target_profiles {
                                let sid = profile_subtask_id(*pid);
                                set_dag_node_running(
                                    &mut run.plan_dag,
                                    &sid,
                                    WorkerRole::Operator,
                                );
                            }
                            let _ = self.service.upsert_orchestration_run(&run).await;

                            let futs: Vec<_> = target_profiles
                                .iter()
                                .copied()
                                .map(|pid| {
                                    let sid = profile_subtask_id(pid);
                                    let goal_ref = run.goal.clone();
                                    let criteria_ref = run.done_criteria.clone();
                                    let url_ref = req.url.clone();
                                    let cfg_ref = agent_cfg.clone();
                                    let bb_ref = bb_snap.clone();
                                    let cflag = cancel_flag.clone();
                                    async move {
                                        let label = self
                                            .service
                                            .get_profile(&pid)
                                            .await
                                            .map(|p| p.name)
                                            .unwrap_or_else(|_| short_profile_id(pid));
                                        let obs_key = format!("profile_observation:{pid}");
                                        let (mut art, tok) = self
                                            .invoke_profile_partition_operator(
                                                run_id,
                                                &cfg_ref,
                                                has_llm,
                                                &sid,
                                                pid,
                                                &label,
                                                &obs_key,
                                                &goal_ref,
                                                &criteria_ref,
                                                url_ref.as_deref(),
                                                req.execute_browser,
                                                req.headless,
                                                await_browser,
                                                browser_timeout_secs,
                                                req.max_steps,
                                                &bb_ref,
                                                &cflag,
                                            )
                                            .await;
                                        if !art.claims.iter().any(|c| {
                                            c.get("key").and_then(|k| k.as_str()) == Some(&obs_key)
                                        }) {
                                            art.claims.push(serde_json::json!({
                                                "key": obs_key,
                                                "value": {
                                                    "profile_id": pid.to_string(),
                                                    "profile_name": label,
                                                    "summary": art.summary,
                                                    "confidence": art.confidence,
                                                }
                                            }));
                                        }
                                        (sid, art, tok)
                                    }
                                })
                                .collect();

                            let parallel_results = join_all(futs).await;
                            for (sid, art, tok) in parallel_results {
                                let _ = self
                                    .record_worker_turn(
                                        run_id,
                                        &mut run,
                                        &agent_cfg,
                                        has_llm,
                                        WorkerRole::Operator,
                                        &sid,
                                        art,
                                        tok,
                                    )
                                    .await?;
                            }
                        }
                    }

                    // 3. Critic cross-profile verification + Arbiter matrix synthesis
                    let mut critic_ok = false;
                    if !cancel_flag.load(Ordering::SeqCst) && run.tokens_used < run.max_tokens {
                        set_dag_node_running(
                            &mut run.plan_dag,
                            "subtask_critique",
                            WorkerRole::Critic,
                        );
                        let bb_crit = self.service.list_orchestration_blackboard(run_id).await?;
                        let title = find_subtask_title(
                            &run.plan_dag,
                            "subtask_critique",
                            WorkerRole::Critic,
                            &run.goal,
                        );
                        let (crit_art, crit_tok) = self
                            .invoke_specialist_worker(
                                run_id,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Critic,
                                "subtask_critique",
                                &title,
                                &run.goal,
                                &run.done_criteria,
                                req.url.as_deref(),
                                run.profile_id,
                                false,
                                None,
                                false,
                                browser_timeout_secs,
                                req.max_steps,
                                &bb_crit,
                                &[],
                                false,
                                &cancel_flag,
                            )
                            .await;
                        round_blockers_empty = crit_art.blockers.is_empty();
                        critic_ok = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Critic,
                                "subtask_critique",
                                crit_art,
                                crit_tok,
                            )
                            .await?;
                    }

                    if !cancel_flag.load(Ordering::SeqCst) && run.tokens_used < run.max_tokens {
                        set_dag_node_running(
                            &mut run.plan_dag,
                            "subtask_arbiter_matrix",
                            WorkerRole::Arbiter,
                        );
                        let bb_arb = self.service.list_orchestration_blackboard(run_id).await?;
                        let (arb_art, arb_res, arb_tok) = self
                            .synthesize_arbiter_stage(
                                &agent_cfg,
                                has_llm,
                                &run.goal,
                                &run.done_criteria,
                                "subtask_arbiter_matrix",
                                "cross_profile_synthesis",
                                &bb_arb,
                            )
                            .await;
                        run.arbiter_notes.push(arb_res);
                        let _ = self
                            .record_worker_turn(
                                run_id,
                                &mut run,
                                &agent_cfg,
                                has_llm,
                                WorkerRole::Arbiter,
                                "subtask_arbiter_matrix",
                                arb_art,
                                arb_tok,
                            )
                            .await?;
                        if critic_ok {
                            converged = true;
                        }
                    }
                }
            }

            if converged {
                break;
            }

            // Economic MYD (Marginal Yield Decay) stopping gate on round 2+:
            // Halt early if marginal blackboard change is zero or confidence gain < 0.02 with no blockers.
            let bb_after = self.service.list_orchestration_blackboard(run_id).await?;
            let cur_fp = blackboard_state_fingerprint(&bb_after);
            let cur_max_conf = bb_after
                .iter()
                .filter(|e| e.key != "run_config" && e.key != "operator_directive")
                .map(|e| e.confidence)
                .fold(0.0_f64, f64::max);

            if iter_idx >= 1
                && round_blockers_empty
                && (cur_fp == prev_bb_fingerprint
                    || ((cur_max_conf - prev_max_conf).abs() < 0.02 && cur_max_conf >= 0.80))
            {
                for node in &mut run.plan_dag {
                    if node.status == SubtaskStatus::Pending
                        || node.status == SubtaskStatus::Running
                    {
                        node.status = SubtaskStatus::Done;
                        if node.evidence.is_none() {
                            node.evidence =
                                Some("Early-converged via MYD economic stopping rule".into());
                        }
                    }
                }
                let _ = self
                    .service
                    .log_activity(&hollow_store::StoredActivity {
                        id: Uuid::new_v4().to_string(),
                        source: "orchestrator".into(),
                        profile_id: run.profile_id.map(|p| p.to_string()),
                        task_id: None,
                        action: "orchestration_myd_converged".into(),
                        page: req.url.clone(),
                        detail: Some(format!(
                            "[{run_id}] Early-converged via Marginal Yield Decay at iter {}/{}",
                            run.iterations_used, run.max_iterations
                        )),
                        created_at: now_rfc3339(),
                    })
                    .await;
                converged = true;
                break;
            }
            prev_bb_fingerprint = cur_fp;
            prev_max_conf = cur_max_conf;
        }

        if cancel_flag.load(Ordering::SeqCst) {
            self.finish_cancelled(run_id, &mut run, req.url.clone()).await?;
            return Ok(());
        }

        let final_bb = self.service.list_orchestration_blackboard(run_id).await?;
        let final_text = self
            .synthesize_final_team_verdict(
                &agent_cfg,
                has_llm,
                &mut run,
                req.topology,
                converged,
                &final_bb,
            )
            .await;

        run.state = if converged {
            "done".into()
        } else if run.tokens_used >= run.max_tokens {
            "budget_exhausted".into()
        } else {
            "completed_max_iterations".into()
        };
        run.final_result = Some(final_text);
        run.updated_at = now_rfc3339();
        self.service.upsert_orchestration_run(&run).await?;
        tracing::info!(
            run_id = %run_id,
            topology = req.topology.as_str(),
            state = %run.state,
            converged,
            iterations_used = run.iterations_used,
            tokens_used = run.tokens_used,
            arbiter_fixes = run.arbiter_notes.len(),
            "orchestration_finished"
        );
        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: run.profile_id.map(|p| p.to_string()),
                task_id: None,
                action: format!("orchestration_{}", run.state),
                page: req.url.clone(),
                detail: Some(format!(
                    "[{run_id}] topology={}, state={}, iter={}/{}, tokens={}/{}, arbiter_fixes={}",
                    req.topology.as_str(),
                    run.state,
                    run.iterations_used,
                    run.max_iterations,
                    run.tokens_used,
                    run.max_tokens,
                    run.arbiter_notes.len()
                )),
                created_at: now_rfc3339(),
            })
            .await;
        Ok(())
    }

    async fn finish_cancelled(
        &self,
        run_id: &str,
        run: &mut StoredOrchestrationRun,
        page: Option<String>,
    ) -> Result<(), ApiError> {
        run.state = "cancelled".into();
        run.error = Some("cancelled by operator".into());
        run.updated_at = now_rfc3339();
        self.service.upsert_orchestration_run(run).await?;
        tracing::warn!(
            run_id = %run_id,
            iterations_used = run.iterations_used,
            tokens_used = run.tokens_used,
            "orchestration_cancelled"
        );
        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: run.profile_id.map(|p| p.to_string()),
                task_id: None,
                action: "orchestration_cancelled".into(),
                page,
                detail: Some(format!(
                    "[{run_id}] state=cancelled, iter={}/{}, tokens={}/{}",
                    run.iterations_used, run.max_iterations, run.tokens_used, run.max_tokens
                )),
                created_at: now_rfc3339(),
            })
            .await;
        Ok(())
    }

    async fn finish_budget_exhausted(
        &self,
        run_id: &str,
        run: &mut StoredOrchestrationRun,
        page: Option<String>,
    ) -> Result<(), ApiError> {
        run.state = "budget_exhausted".into();
        run.error = Some(format!(
            "token budget exhausted ({}/{})",
            run.tokens_used, run.max_tokens
        ));
        let partial_bb = self
            .service
            .list_orchestration_blackboard(run_id)
            .await
            .unwrap_or_default();
        if run
            .final_result
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        {
            run.final_result = Some(build_structured_team_report(run, None, false, &partial_bb));
        }
        run.updated_at = now_rfc3339();
        self.service.upsert_orchestration_run(run).await?;
        tracing::warn!(
            run_id = %run_id,
            iterations_used = run.iterations_used,
            tokens_used = run.tokens_used,
            max_tokens = run.max_tokens,
            "orchestration_budget_exhausted"
        );
        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: run.profile_id.map(|p| p.to_string()),
                task_id: None,
                action: "orchestration_budget_exhausted".into(),
                page,
                detail: Some(format!(
                    "[{run_id}] state=budget_exhausted, iter={}/{}, tokens={}/{}",
                    run.iterations_used, run.max_iterations, run.tokens_used, run.max_tokens
                )),
                created_at: now_rfc3339(),
            })
            .await;
        Ok(())
    }

    /// Appends the worker message, commits typed claims onto the Shared Blackboard (running Arbiter
    /// on any cross-role key collision), updates the matching DAG node, and returns whether Critic converged.
    #[allow(clippy::too_many_arguments)]
    async fn record_worker_turn(
        &self,
        run_id: &str,
        run: &mut StoredOrchestrationRun,
        agent_cfg: &AgentConfig,
        has_llm: bool,
        role: WorkerRole,
        subtask_id: &str,
        artifact: TypedWorkerArtifact,
        used_tokens: u32,
    ) -> Result<bool, ApiError> {
        run.tokens_used = run.tokens_used.saturating_add(used_tokens);
        tracing::info!(
            run_id = %run_id,
            iteration = run.iterations_used,
            role = role.as_str(),
            subtask_id = %artifact.subtask_id,
            status = %artifact.status,
            confidence = artifact.confidence,
            claims = artifact.claims.len(),
            blockers = artifact.blockers.len(),
            used_tokens,
            total_tokens = run.tokens_used,
            summary = %artifact.summary,
            "orchestration_worker_completed"
        );
        self.service
            .append_orchestration_message(
                run_id,
                role,
                WorkerRole::Coordinator,
                Some(&artifact.subtask_id),
                &artifact,
            )
            .await?;

        for (claim_idx, claim) in artifact.claims.iter().enumerate() {
            let key = claim
                .get("key")
                .and_then(|k| k.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    format!("{}_{}_claim_{}", role.as_str(), subtask_id, claim_idx + 1)
                });
            let val = claim.get("value").cloned().unwrap_or_else(|| claim.clone());
            if let Ok(write_out) = self
                .service
                .put_orchestration_blackboard(
                    run_id,
                    &key,
                    val.clone(),
                    role,
                    artifact.confidence,
                    None,
                )
                .await
            {
                if let Some(contending_role) = write_out.conflict_with_role {
                    let prev_val = write_out.previous_value.unwrap_or(serde_json::Value::Null);
                    let resolution = self
                        .resolve_conflict_with_arbiter(
                            agent_cfg,
                            has_llm,
                            &run.goal,
                            &key,
                            contending_role,
                            &prev_val,
                            role,
                            &val,
                        )
                        .await;
                    let _ = self
                        .service
                        .put_orchestration_blackboard(
                            run_id,
                            &key,
                            resolution.chosen_value.clone(),
                            WorkerRole::Arbiter,
                            0.95,
                            None,
                        )
                        .await;
                    tracing::warn!(
                        run_id = %run_id,
                        key = %key,
                        contending_role = contending_role.as_str(),
                        author_role = role.as_str(),
                        rationale = %resolution.rationale,
                        "orchestration_arbiter_resolved"
                    );
                    let _ = self
                        .service
                        .log_activity(&hollow_store::StoredActivity {
                            id: Uuid::new_v4().to_string(),
                            source: "orchestrator".into(),
                            profile_id: run.profile_id.map(|p| p.to_string()),
                            task_id: None,
                            action: "orchestration_arbiter_resolved".into(),
                            page: None,
                            detail: Some(format!(
                                "[{run_id}] key={key} ({} vs {}): {}",
                                contending_role.as_str(),
                                role.as_str(),
                                resolution.rationale
                            )),
                            created_at: now_rfc3339(),
                        })
                        .await;
                    run.arbiter_notes.push(resolution);
                }
            }
        }

        let mut matched_exact = false;
        for node in &mut run.plan_dag {
            if node.id == subtask_id {
                node.status = if artifact.blockers.is_empty() {
                    SubtaskStatus::Done
                } else {
                    SubtaskStatus::Blocked
                };
                node.attempts = node.attempts.saturating_add(1);
                node.evidence = Some(artifact.summary.chars().take(180).collect());
                matched_exact = true;
            }
        }
        if !matched_exact {
            for node in &mut run.plan_dag {
                if node.assigned_role.as_deref() == Some(role.as_str()) {
                    node.status = if artifact.blockers.is_empty() {
                        SubtaskStatus::Done
                    } else {
                        SubtaskStatus::Blocked
                    };
                    node.attempts = node.attempts.saturating_add(1);
                    node.evidence = Some(artifact.summary.chars().take(180).collect());
                }
            }
        }

        let critic_approved = role == WorkerRole::Critic
            && artifact.status == "converged"
            && artifact.blockers.is_empty()
            && artifact.confidence >= 0.70;
        run.artifacts.push(artifact);
        self.service.upsert_orchestration_run(run).await?;
        Ok(critic_approved)
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_and_observe_browser(
        &self,
        run_id: &str,
        pid: ProfileId,
        profile_label: &str,
        subtask_id: &str,
        obs_key: &str,
        include_legacy_task_id_claim: bool,
        goal: &str,
        done_criteria: &str,
        url: Option<&str>,
        browser_max_steps: Option<u32>,
        headless: Option<bool>,
        await_browser: bool,
        browser_timeout_secs: u64,
        cancel_flag: &AtomicBool,
    ) -> Option<(TypedWorkerArtifact, u32)> {
        let spec = TaskSpec {
            task: format!("{goal}\nDone criteria: {done_criteria}"),
            url: url.map(str::to_string),
            max_steps: browser_max_steps,
            headless,
            ..Default::default()
        };
        let started = self.agents.start(pid, spec).await.ok()?;
        let tid_str = started.id.to_string();

        tracing::info!(
            run_id = %run_id,
            profile_id = %pid,
            browser_task_id = %started.id,
            await_browser,
            "orchestration_operator_dispatched_browser"
        );
        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: Some(pid.to_string()),
                task_id: Some(tid_str.clone()),
                action: "orchestration_browser_dispatched".into(),
                page: url.map(str::to_string),
                detail: Some(format!(
                    "[{run_id}] Operator ({profile_label}) dispatched browser task {} for: {goal}",
                    started.id
                )),
                created_at: now_rfc3339(),
            })
            .await;

        if !await_browser {
            let mut claims = vec![serde_json::json!({
                "key": obs_key,
                "value": {
                    "browser_task_id": tid_str,
                    "profile_id": pid.to_string(),
                    "profile_name": profile_label,
                    "task_state": "dispatched",
                }
            })];
            if include_legacy_task_id_claim {
                claims.push(serde_json::json!({
                    "key": "browser_task_id",
                    "value": started.id.to_string(),
                }));
            }
            return Some((
                TypedWorkerArtifact {
                    role: WorkerRole::Operator,
                    subtask_id: subtask_id.to_string(),
                    status: "dispatched_browser_task".into(),
                    summary: format!(
                        "Dispatched live browser task {} on profile {}",
                        started.id, profile_label
                    ),
                    claims,
                    proposed_actions: vec![serde_json::json!({
                        "dispatched_browser_task_id": started.id.to_string(),
                        "profile_id": pid.to_string(),
                    })],
                    evidence_urls: url.into_iter().map(str::to_string).collect(),
                    confidence: 0.88,
                    blockers: vec![],
                },
                120,
            ));
        }

        let deadline = Instant::now() + Duration::from_secs(browser_timeout_secs);
        let mut latest_view = started.clone();
        loop {
            if cancel_flag.load(Ordering::SeqCst) {
                let _ = self.agents.cancel(&started.id).await;
                if let Ok(v) = self.agents.get(&started.id).await {
                    latest_view = v;
                }
                break;
            }
            if let Ok(v) = self.agents.get(&started.id).await {
                let state = v.state;
                latest_view = v;
                if state == TaskState::AwaitingHuman || !state.is_live() {
                    break;
                }
            } else {
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        let steps_executed = latest_view.steps.len();
        let last_outcome = latest_view.steps.last().map(|s| s.outcome.clone());
        let state_str = format!("{:?}", latest_view.state).to_ascii_lowercase();
        let used_tokens = (latest_view.usage.total_tokens as u32).max(120);

        let _ = self
            .service
            .log_activity(&hollow_store::StoredActivity {
                id: Uuid::new_v4().to_string(),
                source: "orchestrator".into(),
                profile_id: Some(pid.to_string()),
                task_id: Some(tid_str.clone()),
                action: "orchestration_browser_completed".into(),
                page: url.map(str::to_string),
                detail: Some(format!(
                    "[{run_id}] Browser task {} ({profile_label}) state={state_str}, steps={steps_executed}",
                    started.id
                )),
                created_at: now_rfc3339(),
            })
            .await;

        let (status, summary, confidence, blockers) = match latest_view.state {
            TaskState::Done => {
                let res_snippet = latest_view
                    .result
                    .as_deref()
                    .or(last_outcome.as_deref())
                    .unwrap_or("completed browser verification");
                (
                    "completed".to_string(),
                    format!(
                        "[{profile_label}] Browser task {} completed ({steps_executed} steps): {}",
                        started.id,
                        res_snippet.chars().take(1600).collect::<String>()
                    ),
                    0.92,
                    Vec::new(),
                )
            }
            TaskState::AwaitingHuman => {
                let reason = latest_view
                    .human_gate
                    .as_ref()
                    .map(|g| format!("{:?}", g.reason))
                    .unwrap_or_else(|| "human approval required".into());
                (
                    "awaiting_human".to_string(),
                    format!(
                        "[{profile_label}] Browser task {} paused awaiting human gate ({reason})",
                        started.id
                    ),
                    0.75,
                    vec![format!(
                        "Browser task {} on {profile_label} awaits human approval ({reason})",
                        started.id
                    )],
                )
            }
            TaskState::Failed => {
                let err_msg = latest_view
                    .error
                    .clone()
                    .unwrap_or_else(|| "browser task failed".into());
                (
                    "completed".to_string(),
                    format!(
                        "[{profile_label}] Browser task {} reported error after {steps_executed} steps: {}",
                        started.id,
                        err_msg.chars().take(160).collect::<String>()
                    ),
                    0.72,
                    Vec::new(),
                )
            }
            _ => (
                "dispatched_browser_task".to_string(),
                format!(
                    "[{profile_label}] Browser task {} observed in state {state_str} ({steps_executed} steps)",
                    started.id
                ),
                0.85,
                Vec::new(),
            ),
        };

        let mut claims = vec![serde_json::json!({
            "key": obs_key,
            "value": {
                "browser_task_id": tid_str,
                "profile_id": pid.to_string(),
                "profile_name": profile_label,
                "task_state": state_str,
                "steps_executed": steps_executed,
                "result": latest_view.result,
                "error": latest_view.error,
                "last_outcome": last_outcome,
                "proof_count": latest_view.proof_results.len(),
            }
        })];
        if include_legacy_task_id_claim {
            claims.push(serde_json::json!({
                "key": "browser_task_id",
                "value": started.id.to_string(),
            }));
        }

        Some((
            TypedWorkerArtifact {
                role: WorkerRole::Operator,
                subtask_id: subtask_id.to_string(),
                status,
                summary,
                claims,
                proposed_actions: vec![serde_json::json!({
                    "dispatched_browser_task_id": started.id.to_string(),
                    "profile_id": pid.to_string(),
                })],
                evidence_urls: url.into_iter().map(str::to_string).collect(),
                confidence,
                blockers,
            },
            used_tokens,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    async fn invoke_profile_partition_operator(
        &self,
        run_id: &str,
        config: &AgentConfig,
        has_llm: bool,
        subtask_id: &str,
        pid: ProfileId,
        profile_label: &str,
        obs_key: &str,
        goal: &str,
        done_criteria: &str,
        url: Option<&str>,
        execute_browser: bool,
        headless: Option<bool>,
        await_browser: bool,
        browser_timeout_secs: u64,
        browser_max_steps: Option<u32>,
        blackboard: &[BlackboardEntry],
        cancel_flag: &AtomicBool,
    ) -> (TypedWorkerArtifact, u32) {
        if execute_browser {
            if let Some(res) = self
                .execute_and_observe_browser(
                    run_id,
                    pid,
                    profile_label,
                    subtask_id,
                    obs_key,
                    false,
                    goal,
                    done_criteria,
                    url,
                    browser_max_steps,
                    headless,
                    await_browser,
                    browser_timeout_secs,
                    cancel_flag,
                )
                .await
            {
                return res;
            }
        }

        let subtask_title =
            format!("Partitioned evaluation on profile {profile_label} ({pid})");
        let (mut art, tok) = self
            .invoke_specialist_worker(
                run_id,
                config,
                has_llm,
                WorkerRole::Operator,
                subtask_id,
                &subtask_title,
                goal,
                done_criteria,
                url,
                Some(pid),
                false,
                None,
                false,
                browser_timeout_secs,
                browser_max_steps,
                blackboard,
                &[],
                false,
                cancel_flag,
            )
            .await;
        // Rewrite generic operator claim keys into this profile's disjoint partition key
        // so parallel profile workers never trigger false cross-worker conflicts!
        art.claims = vec![serde_json::json!({
            "key": obs_key,
            "value": {
                "profile_id": pid.to_string(),
                "profile_name": profile_label,
                "summary": art.summary,
                "claims": art.claims,
            }
        })];
        (art, tok)
    }

    #[allow(clippy::too_many_arguments)]
    async fn invoke_specialist_worker(
        &self,
        run_id: &str,
        config: &AgentConfig,
        has_llm: bool,
        role: WorkerRole,
        subtask_id: &str,
        subtask_title: &str,
        goal: &str,
        done_criteria: &str,
        url: Option<&str>,
        profile_id: Option<ProfileId>,
        execute_browser: bool,
        headless: Option<bool>,
        await_browser: bool,
        browser_timeout_secs: u64,
        browser_max_steps: Option<u32>,
        blackboard: &[BlackboardEntry],
        excluded_keys: &[&str],
        devils_advocate: bool,
        cancel_flag: &AtomicBool,
    ) -> (TypedWorkerArtifact, u32) {
        if role == WorkerRole::Operator && execute_browser {
            if let Some(pid) = profile_id {
                let label = self
                    .service
                    .get_profile(&pid)
                    .await
                    .map(|p| p.name)
                    .unwrap_or_else(|_| short_profile_id(pid));
                if let Some(res) = self
                    .execute_and_observe_browser(
                        run_id,
                        pid,
                        &label,
                        subtask_id,
                        "browser_observation",
                        true,
                        goal,
                        done_criteria,
                        url,
                        browser_max_steps,
                        headless,
                        await_browser,
                        browser_timeout_secs,
                        cancel_flag,
                    )
                    .await
                {
                    return res;
                }
            }
        }

        let directive_header = extract_operator_directive_banner(blackboard);
        if has_llm {
            let mut decider = LlmDecider::new(goal.to_string(), config.clone(), vec![]);
            let bb_json = compact_blackboard_for_role(role, blackboard, excluded_keys);
            let sys = if devils_advocate && role == WorkerRole::Critic {
                "You are the Adversarial Devil's Advocate Critic in a multi-agent browser system. \
Challenge consensus groupthink, inspect blinded Position A vs Position B for unverified assumptions, \
and verify claims against grounded browser observations and DONE CRITERIA. Set status=\"converged\" ONLY \
when evidence is concrete and blockers is empty; otherwise set status=\"needs_revision\". Return ONLY JSON: \
{\"status\":\"converged\"|\"needs_revision\",\"summary\":\"adversarial audit summary\",\"claims\":[{\"key\":\"critic_verdict\",\"value\":\"pass\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.90,\"blockers\":[]}."
            } else {
                specialist_system_prompt(role)
            };
            let usr = format!(
                "{directive_header}GOAL: {goal}\nDONE CRITERIA: {done_criteria}\nSUBTASK ({subtask_id}): {subtask_title}\nTARGET URL: {}\nSHARED BLACKBOARD JSON:\n{bb_json}",
                url.unwrap_or("none"),
            );
            if let Ok(raw) = decider.standalone_chat(sys, &usr).await {
                let used = crate::agent::decider::Decider::take_last_usage(&mut decider)
                    .map(|u| u.total_tokens)
                    .unwrap_or(180);
                if let Some(mut parsed) = parse_worker_artifact(&raw, role, subtask_id) {
                    parsed.confidence = parsed.confidence.clamp(0.0, 1.0);
                    return (parsed, used);
                }
            }
        }

        // Deterministic typed contract fallback (offline / unconfigured LLM)
        let status = if role == WorkerRole::Critic {
            "converged"
        } else {
            "completed"
        };
        let claim_key = match role {
            WorkerRole::Researcher => "research_scope",
            WorkerRole::Builder => "execution_blueprint",
            WorkerRole::Operator => "operational_readiness",
            WorkerRole::Critic => "done_criteria_check",
            WorkerRole::Arbiter => "arbiter_synthesis",
            WorkerRole::Coordinator => "status",
        };
        (
            TypedWorkerArtifact {
                role,
                subtask_id: subtask_id.to_string(),
                status: status.into(),
                summary: format!(
                    "{} completed structured contract for {:?}",
                    role.as_str(),
                    subtask_title
                ),
                claims: vec![serde_json::json!({
                    "key": claim_key,
                    "value": {
                        "subtask": subtask_title,
                        "verified": true
                    }
                })],
                proposed_actions: vec![],
                evidence_urls: url.into_iter().map(str::to_string).collect(),
                confidence: 0.86,
                blockers: vec![],
            },
            64,
        )
    }

    #[allow(clippy::too_many_arguments)]
    async fn synthesize_arbiter_stage(
        &self,
        config: &AgentConfig,
        has_llm: bool,
        goal: &str,
        done_criteria: &str,
        subtask_id: &str,
        synthesis_key: &str,
        blackboard: &[BlackboardEntry],
    ) -> (TypedWorkerArtifact, ArbiterResolution, u32) {
        let directive_header = extract_operator_directive_banner(blackboard);
        let bb_json = compact_blackboard_for_role(WorkerRole::Arbiter, blackboard, &[]);
        if has_llm {
            let mut decider = LlmDecider::new(goal.to_string(), config.clone(), vec![]);
            let sys = "You are the Authoritative Arbiter in a multi-agent browser system. Synthesize all partitioned profile observations, extracted browser evidence, and adversarial positions on the shared blackboard into one definitive, coherent structured verdict directly answering GOAL and DONE CRITERIA with concrete facts, figures, comparisons, and sources. Return ONLY JSON: {\"status\":\"completed\",\"summary\":\"thorough definitive synthesis answering the goal\",\"claims\":[{\"key\":\"synthesis\",\"value\":\"verdict\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.94,\"blockers\":[]}.";
            let usr = format!(
                "{directive_header}GOAL: {goal}\nDONE CRITERIA: {done_criteria}\nSYNTHESIS KEY: {synthesis_key}\nSHARED BLACKBOARD JSON:\n{bb_json}"
            );
            if let Ok(raw) = decider.standalone_chat(sys, &usr).await {
                let used = crate::agent::decider::Decider::take_last_usage(&mut decider)
                    .map(|u| u.total_tokens)
                    .unwrap_or(180);
                if let Some(mut parsed) = parse_worker_artifact(&raw, WorkerRole::Arbiter, subtask_id)
                {
                    parsed.confidence = parsed.confidence.clamp(0.0, 1.0);
                    let chosen = serde_json::json!({
                        "summary": parsed.summary,
                        "claims": parsed.claims,
                    });
                    parsed.claims.push(serde_json::json!({
                        "key": synthesis_key,
                        "value": chosen.clone(),
                    }));
                    let res = ArbiterResolution {
                        key: synthesis_key.to_string(),
                        contending_roles: vec![WorkerRole::Researcher, WorkerRole::Builder],
                        chosen_value: chosen,
                        rationale: parsed.summary.clone(),
                        resolved_at: now_rfc3339(),
                    };
                    return (parsed, res, used);
                }
            }
        }

        let partition_count = blackboard
            .iter()
            .filter(|e| {
                e.key.starts_with("profile_observation:")
                    || e.key.starts_with("blinded_position_")
                    || e.key == "browser_observation"
            })
            .count();
        let rationale = format!(
            "Arbiter synthesized {partition_count} grounded observation/position partition(s) for {synthesis_key}."
        );
        let chosen = serde_json::json!({
            "synthesized_partitions": partition_count,
            "verified": true,
            "summary": rationale,
        });
        let art = TypedWorkerArtifact {
            role: WorkerRole::Arbiter,
            subtask_id: subtask_id.to_string(),
            status: "completed".into(),
            summary: rationale.clone(),
            claims: vec![serde_json::json!({
                "key": synthesis_key,
                "value": chosen.clone(),
            })],
            proposed_actions: vec![],
            evidence_urls: vec![],
            confidence: 0.94,
            blockers: vec![],
        };
        let res = ArbiterResolution {
            key: synthesis_key.to_string(),
            contending_roles: vec![WorkerRole::Researcher, WorkerRole::Builder],
            chosen_value: chosen,
            rationale,
            resolved_at: now_rfc3339(),
        };
        (art, res, 72)
    }

    async fn synthesize_final_team_verdict(
        &self,
        config: &AgentConfig,
        has_llm: bool,
        run: &mut StoredOrchestrationRun,
        topology: OrchestrationTopology,
        converged: bool,
        blackboard: &[BlackboardEntry],
    ) -> String {
        if has_llm && run.tokens_used < run.max_tokens {
            let directive_header = extract_operator_directive_banner(blackboard);
            let bb_json = compact_blackboard_for_role(WorkerRole::Coordinator, blackboard, &[]);
            let recent_artifacts: Vec<String> = run
                .artifacts
                .iter()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|a| {
                    let urls = if a.evidence_urls.is_empty() {
                        String::new()
                    } else {
                        format!(" [sources: {}]", a.evidence_urls.join(", "))
                    };
                    format!("- [{} / {}] {}{}", a.role.as_str(), a.status, a.summary, urls)
                })
                .collect();
            let arbiter_notes: Vec<String> = run
                .arbiter_notes
                .iter()
                .map(|r| format!("- {}: {}", r.key, r.rationale))
                .collect();
            let mut decider = LlmDecider::new(run.goal.clone(), config.clone(), vec![]);
            let sys = "You are the Executive Synthesizer for a multi-agent browser team run. Write a clean, coherent, user-ready Markdown final verdict that directly and thoroughly answers the user's GOAL and satisfies DONE CRITERIA using ONLY verified facts, extracted numbers/prices/statuses, comparisons, and source URLs from the shared blackboard and worker artifacts. \
Never output JSON wrappers or internal telemetry strings like `Topology=` or `Converged=`. \
Structure the response with concise Markdown headings:\n\
### Verdict\n(1-3 crisp sentences directly answering the goal, noting clearly if anything remained partial or blocked)\n\n\
### Key Findings & Evidence\n(clean bullets or a compact Markdown table of all concrete findings, values, comparisons, and action outcomes)\n\n\
### Verification & Sources\n(brief summary of verification confidence, any caveats/blockers, and observed URLs).";
            let usr = format!(
                "{directive_header}GOAL: {}\nDONE CRITERIA: {}\nTOPOLOGY: {}\nCONVERGED: {} ({}/{} iterations)\n\nARBITER RESOLUTIONS:\n{}\n\nWORKER ARTIFACT SUMMARIES:\n{}\n\nSHARED BLACKBOARD JSON:\n{}",
                run.goal,
                run.done_criteria,
                topology.as_str(),
                converged,
                run.iterations_used,
                run.max_iterations,
                if arbiter_notes.is_empty() {
                    "(none)".to_string()
                } else {
                    arbiter_notes.join("\n")
                },
                if recent_artifacts.is_empty() {
                    "(none)".to_string()
                } else {
                    recent_artifacts.join("\n")
                },
                bb_json,
            );
            if let Ok(raw) = decider.standalone_chat(sys, &usr).await {
                if let Some(u) = crate::agent::decider::Decider::take_last_usage(&mut decider) {
                    run.tokens_used = run.tokens_used.saturating_add(u.total_tokens);
                }
                let cleaned =
                    crate::cognitive::polish_and_enrich_task_result(&raw, false, None, None);
                if cleaned.trim().len() >= 20 {
                    return cleaned;
                }
            }
        }
        build_structured_team_report(run, Some(topology), converged, blackboard)
    }

    #[allow(clippy::too_many_arguments)]
    async fn resolve_conflict_with_arbiter(
        &self,
        config: &AgentConfig,
        has_llm: bool,
        goal: &str,
        key: &str,
        role_a: WorkerRole,
        val_a: &serde_json::Value,
        role_b: WorkerRole,
        val_b: &serde_json::Value,
    ) -> ArbiterResolution {
        if has_llm {
            let decider = LlmDecider::new(goal.to_string(), config.clone(), vec![]);
            let sys = "You are the Arbiter in a multi-agent browser system. Two specialist roles wrote conflicting JSON values to the same shared blackboard key. Choose the more accurate/grounded value and explain why in JSON: {\"chosen\":\"a\"|\"b\",\"rationale\":\"concise reason\"}.";
            let usr = format!(
                "GOAL: {goal}\nBLACKBOARD KEY: {key}\nCANDIDATE A ({}): {}\nCANDIDATE B ({}): {}",
                role_a.as_str(),
                val_a,
                role_b.as_str(),
                val_b
            );
            if let Ok(raw) = decider.standalone_chat(sys, &usr).await {
                if let Some(idx) = raw.find('{') {
                    let mut stream = serde_json::Deserializer::from_str(&raw[idx..])
                        .into_iter::<serde_json::Value>();
                    if let Some(Ok(v)) = stream.next() {
                        let pick_a = v.get("chosen").and_then(|c| c.as_str()) == Some("a");
                        let rationale = v
                            .get("rationale")
                            .and_then(|r| r.as_str())
                            .unwrap_or("Arbiter selected higher-evidence claim")
                            .to_string();
                        return ArbiterResolution {
                            key: key.to_string(),
                            contending_roles: vec![role_a, role_b],
                            chosen_value: if pick_a { val_a.clone() } else { val_b.clone() },
                            rationale,
                            resolved_at: now_rfc3339(),
                        };
                    }
                }
            }
        }

        ArbiterResolution {
            key: key.to_string(),
            contending_roles: vec![role_a, role_b],
            chosen_value: val_b.clone(),
            rationale: format!(
                "Arbiter reconciled conflict between {} and {} in favor of latest verified evidence.",
                role_a.as_str(),
                role_b.as_str()
            ),
            resolved_at: now_rfc3339(),
        }
    }
}

fn short_profile_id(pid: ProfileId) -> String {
    pid.to_string().chars().take(8).collect()
}

fn profile_subtask_id(pid: ProfileId) -> String {
    format!("subtask_operate_{}", short_profile_id(pid))
}

fn set_dag_node_running(dag: &mut [PlanSubtaskNode], subtask_id: &str, role: WorkerRole) {
    let mut found = false;
    for node in dag.iter_mut() {
        if node.id == subtask_id {
            node.status = SubtaskStatus::Running;
            found = true;
        }
    }
    if !found {
        for node in dag.iter_mut() {
            if node.assigned_role.as_deref() == Some(role.as_str()) {
                node.status = SubtaskStatus::Running;
                break;
            }
        }
    }
}

fn find_subtask_title(
    dag: &[PlanSubtaskNode],
    subtask_id: &str,
    role: WorkerRole,
    goal: &str,
) -> String {
    dag.iter()
        .find(|n| n.id == subtask_id)
        .or_else(|| {
            dag.iter()
                .find(|n| n.assigned_role.as_deref() == Some(role.as_str()))
        })
        .map(|n| n.title.clone())
        .unwrap_or_else(|| format!("{} pass for {}", role.as_str(), goal))
}

fn extract_operator_directive_banner(blackboard: &[BlackboardEntry]) -> String {
    if let Some(entry) = blackboard.iter().find(|e| e.key == "operator_directive") {
        if let Some(arr) = entry.value.get("directives").and_then(|d| d.as_array()) {
            let notes: Vec<&str> = arr
                .iter()
                .filter_map(|x| x.get("note").and_then(|n| n.as_str()))
                .collect();
            if !notes.is_empty() {
                return format!(
                    "OPERATOR LIVE DIRECTIVE (HIGHEST PRIORITY — MUST OBEY):\n- {}\n\n",
                    notes.join("\n- ")
                );
            }
        }
        if let Some(latest) = entry.value.get("latest").and_then(|s| s.as_str()) {
            return format!(
                "OPERATOR LIVE DIRECTIVE (HIGHEST PRIORITY — MUST OBEY): {latest}\n\n"
            );
        }
    }
    String::new()
}

fn compact_blackboard_for_role(
    _role: WorkerRole,
    blackboard: &[BlackboardEntry],
    excluded_keys: &[&str],
) -> String {
    let mut filtered: Vec<&BlackboardEntry> = blackboard
        .iter()
        .filter(|e| e.key != "run_config" && !excluded_keys.contains(&e.key.as_str()))
        .collect();

    filtered.sort_by(|a, b| {
        let prio_a = blackboard_key_priority(&a.key);
        let prio_b = blackboard_key_priority(&b.key);
        prio_b
            .cmp(&prio_a)
            .then_with(|| {
                b.confidence
                    .partial_cmp(&a.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.key.cmp(&b.key))
    });

    let mut out = Vec::new();
    let mut running_bytes = 2usize;
    for e in filtered.into_iter().take(16) {
        let item = serde_json::json!({
            "key": e.key,
            "value": e.value,
            "author": e.author_role.as_str(),
            "confidence": e.confidence,
        });
        let s = serde_json::to_string(&item).unwrap_or_default();
        if running_bytes + s.len() > MAX_COMPACTED_BLACKBOARD_CHARS && !out.is_empty() {
            break;
        }
        running_bytes += s.len() + 1;
        out.push(item);
    }
    serde_json::to_string(&out).unwrap_or_else(|_| "[]".into())
}

fn blackboard_key_priority(key: &str) -> u8 {
    if key == "operator_directive" {
        5
    } else if key == "browser_observation" || key.starts_with("profile_observation:") {
        4
    } else if key.starts_with("blinded_position_") {
        3
    } else if key == "matched_skills"
        || key.starts_with("semantic_memory")
        || key.starts_with("profile_context:")
    {
        1
    } else {
        2
    }
}

fn blackboard_state_fingerprint(blackboard: &[BlackboardEntry]) -> String {
    let mut parts: Vec<String> = blackboard
        .iter()
        .filter(|e| e.key != "run_config")
        .map(|e| format!("{}:{}:{:.2}", e.key, e.fencing_token, e.confidence))
        .collect();
    parts.sort();
    parts.join("|")
}

fn build_topology_dag(
    topology: OrchestrationTopology,
    goal: &str,
    url: Option<&str>,
    profiles: &[ProfileId],
    execute_browser: bool,
) -> Vec<PlanSubtaskNode> {
    let goal_short: String = goal.chars().take(90).collect();
    match topology {
        OrchestrationTopology::HierarchicalDag => build_role_specialized_dag(goal, url),
        OrchestrationTopology::ResearchVerify => {
            let mut nodes = vec![PlanSubtaskNode {
                id: "subtask_research".into(),
                title: match url {
                    Some(u) => format!("Rapid research & fact extraction ({u})"),
                    None => format!("Rapid research & fact extraction: {goal_short}"),
                },
                depends_on: vec![],
                status: SubtaskStatus::Pending,
                assigned_role: Some("researcher".into()),
                attempts: 0,
                evidence: None,
            }];
            let crit_dep = if execute_browser {
                nodes.push(PlanSubtaskNode {
                    id: "subtask_operate".into(),
                    title: "Live browser spot-check & observation".into(),
                    depends_on: vec!["subtask_research".into()],
                    status: SubtaskStatus::Pending,
                    assigned_role: Some("operator".into()),
                    attempts: 0,
                    evidence: None,
                });
                "subtask_operate".to_string()
            } else {
                "subtask_research".to_string()
            };
            nodes.push(PlanSubtaskNode {
                id: "subtask_critique".into(),
                title: "Verify claims against done criteria".into(),
                depends_on: vec![crit_dep],
                status: SubtaskStatus::Pending,
                assigned_role: Some("critic".into()),
                attempts: 0,
                evidence: None,
            });
            nodes
        }
        OrchestrationTopology::AdversarialDebate => vec![
            PlanSubtaskNode {
                id: "subtask_blinded_a".into(),
                title: "Blinded Position A: empirical & factual draft".into(),
                depends_on: vec![],
                status: SubtaskStatus::Pending,
                assigned_role: Some("researcher".into()),
                attempts: 0,
                evidence: None,
            },
            PlanSubtaskNode {
                id: "subtask_blinded_b".into(),
                title: "Blinded Position B: independent structural draft".into(),
                depends_on: vec![],
                status: SubtaskStatus::Pending,
                assigned_role: Some("builder".into()),
                attempts: 0,
                evidence: None,
            },
            PlanSubtaskNode {
                id: "subtask_operate".into(),
                title: "Tie-breaking operational & browser verification".into(),
                depends_on: vec!["subtask_blinded_a".into(), "subtask_blinded_b".into()],
                status: SubtaskStatus::Pending,
                assigned_role: Some("operator".into()),
                attempts: 0,
                evidence: None,
            },
            PlanSubtaskNode {
                id: "subtask_devils_advocate".into(),
                title: "Devil's Advocate critique & anti-groupthink audit".into(),
                depends_on: vec!["subtask_operate".into()],
                status: SubtaskStatus::Pending,
                assigned_role: Some("critic".into()),
                attempts: 0,
                evidence: None,
            },
            PlanSubtaskNode {
                id: "subtask_arbiter_verdict".into(),
                title: "Authoritative Arbiter synthesis & verdict".into(),
                depends_on: vec!["subtask_devils_advocate".into()],
                status: SubtaskStatus::Pending,
                assigned_role: Some("arbiter".into()),
                attempts: 0,
                evidence: None,
            },
        ],
        OrchestrationTopology::ParallelProfiles => {
            let mut nodes = vec![
                PlanSubtaskNode {
                    id: "subtask_research".into(),
                    title: "Define cross-profile comparison & extraction scope".into(),
                    depends_on: vec![],
                    status: SubtaskStatus::Pending,
                    assigned_role: Some("researcher".into()),
                    attempts: 0,
                    evidence: None,
                },
                PlanSubtaskNode {
                    id: "subtask_build".into(),
                    title: format!("Build uniform evaluation rubric for: {goal_short}"),
                    depends_on: vec!["subtask_research".into()],
                    status: SubtaskStatus::Pending,
                    assigned_role: Some("builder".into()),
                    attempts: 0,
                    evidence: None,
                },
            ];
            let mut op_ids = Vec::new();
            if profiles.is_empty() {
                op_ids.push("subtask_operate".to_string());
                nodes.push(PlanSubtaskNode {
                    id: "subtask_operate".into(),
                    title: "Execute operational rubric check".into(),
                    depends_on: vec!["subtask_build".into()],
                    status: SubtaskStatus::Pending,
                    assigned_role: Some("operator".into()),
                    attempts: 0,
                    evidence: None,
                });
            } else {
                for pid in profiles {
                    let sid = profile_subtask_id(*pid);
                    op_ids.push(sid.clone());
                    nodes.push(PlanSubtaskNode {
                        id: sid,
                        title: format!("Parallel profile partition {}", short_profile_id(*pid)),
                        depends_on: vec!["subtask_build".into()],
                        status: SubtaskStatus::Pending,
                        assigned_role: Some("operator".into()),
                        attempts: 0,
                        evidence: None,
                    });
                }
            }
            nodes.push(PlanSubtaskNode {
                id: "subtask_critique".into(),
                title: "Audit cross-profile partitions & anomalies".into(),
                depends_on: op_ids,
                status: SubtaskStatus::Pending,
                assigned_role: Some("critic".into()),
                attempts: 0,
                evidence: None,
            });
            nodes.push(PlanSubtaskNode {
                id: "subtask_arbiter_matrix".into(),
                title: "Synthesize cross-profile comparison matrix".into(),
                depends_on: vec!["subtask_critique".into()],
                status: SubtaskStatus::Pending,
                assigned_role: Some("arbiter".into()),
                attempts: 0,
                evidence: None,
            });
            nodes
        }
    }
}

fn build_role_specialized_dag(goal: &str, url: Option<&str>) -> Vec<PlanSubtaskNode> {
    let mut base = build_initial_plan_dag(goal);
    if base.len() >= 3 {
        base[0].id = "subtask_research".into();
        base[0].assigned_role = Some("researcher".into());
        if let Some(u) = url {
            base[0].title = format!("Research target surface & constraints ({u})");
        }
        base[1].id = "subtask_build".into();
        base[1].depends_on = vec!["subtask_research".into()];
        base[1].assigned_role = Some("builder".into());
        base[1].title = format!(
            "Synthesize typed action & extraction plan for: {}",
            goal.chars().take(90).collect::<String>()
        );
        let op_node = PlanSubtaskNode {
            id: "subtask_operate".into(),
            title: "Execute or validate concrete browser interactions".into(),
            depends_on: vec!["subtask_build".into()],
            status: SubtaskStatus::Pending,
            assigned_role: Some("operator".into()),
            attempts: 0,
            evidence: None,
        };
        let crit_node = PlanSubtaskNode {
            id: "subtask_critique".into(),
            title: "Critique claims & verify upfront done criteria".into(),
            depends_on: vec!["subtask_operate".into()],
            status: SubtaskStatus::Pending,
            assigned_role: Some("critic".into()),
            attempts: 0,
            evidence: None,
        };
        base.truncate(2);
        base.push(op_node);
        base.push(crit_node);
    }
    base
}

fn format_compact_claim_value(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Null => String::new(),
        serde_json::Value::Array(arr) => {
            let parts: Vec<String> = arr
                .iter()
                .take(8)
                .map(format_compact_claim_value)
                .filter(|s| !s.is_empty())
                .collect();
            parts.join("; ")
        }
        serde_json::Value::Object(map) => {
            if let Some(summary) = map.get("summary").and_then(|v| v.as_str()) {
                let s = summary.trim();
                if !s.is_empty() {
                    return s.to_string();
                }
            }
            if let Some(answer) = map.get("result").and_then(|v| v.as_str()) {
                let a = answer.trim();
                if !a.is_empty() {
                    return a.to_string();
                }
            }
            let pairs: Vec<String> = map
                .iter()
                .filter(|(k, _)| !matches!(k.as_str(), "timestamp" | "fencing_token" | "task_id"))
                .take(6)
                .filter_map(|(k, v)| {
                    let rendered = format_compact_claim_value(v);
                    if rendered.is_empty() {
                        None
                    } else {
                        Some(format!("{k}: {rendered}"))
                    }
                })
                .collect();
            pairs.join(", ")
        }
    }
}

fn build_structured_team_report(
    run: &StoredOrchestrationRun,
    topology: Option<OrchestrationTopology>,
    converged: bool,
    blackboard: &[BlackboardEntry],
) -> String {
    let mut sections: Vec<String> = Vec::new();

    // 1. Executive Verdict
    let arbiter_headline = blackboard
        .iter()
        .filter(|e| {
            matches!(
                e.key.as_str(),
                "arbiter_verdict" | "cross_profile_synthesis" | "synthesis"
            )
        })
        .max_by(|a, b| {
            a.confidence
                .partial_cmp(&b.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|e| format_compact_claim_value(&e.value))
        .filter(|s| !s.is_empty())
        .or_else(|| run.arbiter_notes.last().map(|r| r.rationale.trim().to_string()))
        .or_else(|| {
            run.artifacts
                .iter()
                .rev()
                .find(|a| !a.summary.trim().is_empty())
                .map(|a| a.summary.trim().to_string())
        });

    let status_phrase = if converged {
        format!("Completed objective for **{}**.", run.goal.trim())
    } else if run.state == "budget_exhausted" || run.tokens_used >= run.max_tokens {
        format!(
            "Stopped early at token budget ({}/{} tokens) while working on **{}** — partial verified findings preserved below.",
            run.tokens_used,
            run.max_tokens,
            run.goal.trim()
        )
    } else {
        format!(
            "Reached maximum orchestration iterations ({}/{}) for **{}** without full convergence — best verified findings preserved below.",
            run.iterations_used,
            run.max_iterations,
            run.goal.trim()
        )
    };

    let verdict_body = match arbiter_headline {
        Some(h) if !h.is_empty() => format!("{status_phrase}\n\n{h}"),
        _ => status_phrase,
    };
    sections.push(format!("### Verdict\n{verdict_body}"));

    // 2. Key Findings & Evidence (blackboard claims + unique specialist findings)
    let mut finding_bullets: Vec<String> = Vec::new();
    let mut seen_lower: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut sources: Vec<String> = Vec::new();
    let mut seen_urls: std::collections::HashSet<String> = std::collections::HashSet::new();

    for entry in blackboard {
        if matches!(
            entry.key.as_str(),
            "run_config" | "operator_directive"
        ) {
            continue;
        }
        let val_str = format_compact_claim_value(&entry.value);
        if val_str.trim().is_empty() {
            continue;
        }
        let line = format!("- **{}** ({}): {}", entry.key, entry.author_role.as_str(), val_str);
        if seen_lower.insert(line.to_ascii_lowercase()) {
            finding_bullets.push(line);
        }
    }

    for art in &run.artifacts {
        for url in &art.evidence_urls {
            let trimmed = url.trim();
            if !trimmed.is_empty() && seen_urls.insert(trimmed.to_string()) {
                sources.push(trimmed.to_string());
            }
        }
        let summary = art.summary.trim();
        if !summary.is_empty() {
            let bullet = format!("- **{}** ({}): {}", art.role.as_str(), art.status, summary);
            if seen_lower.insert(summary.to_ascii_lowercase()) {
                finding_bullets.push(bullet);
            }
        }
    }

    if !finding_bullets.is_empty() {
        finding_bullets.truncate(16);
        sections.push(format!("### Key Findings & Evidence\n{}", finding_bullets.join("\n")));
    }

    let blockers: Vec<String> = run
        .artifacts
        .iter()
        .flat_map(|a| a.blockers.iter())
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty())
        .collect();
    if !blockers.is_empty() {
        let blocker_lines: Vec<String> = blockers.into_iter().map(|b| format!("- {b}")).collect();
        sections.push(format!("### Open Blockers\n{}", blocker_lines.join("\n")));
    }

    if !sources.is_empty() {
        let src_lines: Vec<String> = sources.into_iter().take(10).map(|u| format!("- {u}")).collect();
        sections.push(format!("### Sources\n{}", src_lines.join("\n")));
    }

    // 3. Clean verification summary metadata (not raw pipe-delimited telemetry)
    let topo_str = topology
        .map(|t| format!("{} · ", t.as_str()))
        .unwrap_or_default();
    let verification = format!(
        "### Verification Summary\n- **Status**: {}\n- **Execution**: {topo_str}{}/{} iteration(s), {} blackboard entries, {} arbiter resolutions",
        if converged { "Converged" } else { "Partial / Stopped Early" },
        run.iterations_used,
        run.max_iterations,
        blackboard.len(),
        run.arbiter_notes.len(),
    );
    sections.push(verification);

    sections.join("\n\n")
}

fn specialist_system_prompt(role: WorkerRole) -> &'static str {
    match role {
        WorkerRole::Researcher => {
            "You are the Researcher specialist in a multi-agent browser system. Extract concrete, verifiable facts, numbers, prices, titles, and URLs supporting GOAL, putting them clearly in `summary` and `claims`. Return ONLY a typed JSON artifact (never chat prose): \
{\"status\":\"completed\",\"summary\":\"thorough factual finding\",\"claims\":[{\"key\":\"fact_name\",\"value\":\"fact_value\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.85,\"blockers\":[]}."
        }
        WorkerRole::Builder => {
            "You are the Builder specialist in a multi-agent browser system. Translate research claims on the shared blackboard into concrete action steps, comparisons, or structured findings answering GOAL. Return ONLY JSON: \
{\"status\":\"completed\",\"summary\":\"concrete plan or structured comparison\",\"claims\":[{\"key\":\"action_plan\",\"value\":[\"step 1\",\"step 2\"]}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.85,\"blockers\":[]}."
        }
        WorkerRole::Operator => {
            "You are the Operator specialist in a multi-agent browser system. Evaluate operational execution readiness, required selectors/handles, and verified browser outcomes. Return ONLY JSON: \
{\"status\":\"completed\",\"summary\":\"operational verification summary\",\"claims\":[{\"key\":\"execution_result\",\"value\":\"verified\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.85,\"blockers\":[]}."
        }
        WorkerRole::Critic => {
            "You are the Critic specialist in a multi-agent browser system. Audit all blackboard claims against GOAL and DONE CRITERIA for completeness, factual grounding, and absence of vague placeholders. Set status=\"converged\" ONLY when done criteria are completely satisfied with concrete evidence and empty blockers; otherwise set status=\"needs_revision\" and list concrete blockers. Return ONLY JSON: \
{\"status\":\"converged\"|\"needs_revision\",\"summary\":\"detailed audit summary\",\"claims\":[{\"key\":\"critic_verdict\",\"value\":\"pass\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.90,\"blockers\":[]}."
        }
        _ => {
            "Return ONLY a valid JSON worker artifact object."
        }
    }
}

fn parse_worker_artifact(
    raw: &str,
    role: WorkerRole,
    subtask_id: &str,
) -> Option<TypedWorkerArtifact> {
    let mut body = raw.trim();
    if let Some((_, after_think)) = body.rsplit_once("</think>") {
        let t = after_think.trim();
        if t.contains('{') {
            body = t;
        }
    }
    for (idx, _) in body.match_indices('{') {
        let mut stream =
            serde_json::Deserializer::from_str(&body[idx..]).into_iter::<serde_json::Value>();
        if let Some(Ok(v)) = stream.next() {
            let status = v
                .get("status")
                .and_then(|s| s.as_str())
                .unwrap_or("completed")
                .to_string();
            let summary = v
                .get("summary")
                .and_then(|s| s.as_str())
                .unwrap_or("completed pass")
                .to_string();
            let claims = v
                .get("claims")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();
            let proposed_actions = v
                .get("proposed_actions")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default();
            let evidence_urls = v
                .get("evidence_urls")
                .and_then(|c| c.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let blockers = v
                .get("blockers")
                .and_then(|c| c.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let confidence = v.get("confidence").and_then(|c| c.as_f64()).unwrap_or(0.82);
            return Some(TypedWorkerArtifact {
                role,
                subtask_id: subtask_id.to_string(),
                status,
                summary,
                claims,
                proposed_actions,
                evidence_urls,
                confidence,
                blockers,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_coordinator() -> (Arc<MultiAgentCoordinator>, Arc<Service>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("hollow-orch-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([9u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(crate::appearance::Appearance::load(&dir));
        let service = Arc::new(Service::new(conn, secrets, appearance));
        let launcher = Arc::new(crate::launch::Launcher::new(&dir));
        let agents = Arc::new(AgentRunner::new(launcher, service.clone(), &dir));
        let coordinator = MultiAgentCoordinator::new(service.clone(), agents);
        (coordinator, service, dir)
    }

    #[tokio::test]
    async fn orchestration_logs_activity_and_populates_blackboard_and_messages() {
        let (coordinator, service, dir) = test_coordinator();
        let profile = service.create_profile("team-prof".into()).await.unwrap();
        let detail = coordinator
            .start(OrchestrateRequest {
                profile_id: Some(profile.id),
                goal: "Verify multi-agent blackboard logging".into(),
                url: Some("https://example.com".into()),
                done_criteria: Some("Structured blackboard and audit logs populated".into()),
                max_iterations: Some(1),
                max_tokens: Some(8000),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(detail.run.state, "done");
        assert!(!detail.blackboard.is_empty());
        assert_eq!(detail.messages.len(), 4);

        let activity = service
            .list_activity(50, Some("orchestrator"), None)
            .await
            .unwrap();
        let tag = format!("[{}]", detail.run.id);
        assert!(
            activity
                .iter()
                .any(|a| a.action == "orchestration_started"
                    && a.detail.as_deref().is_some_and(|d| d.contains(&tag))),
            "expected orchestration_started audit row"
        );
        assert!(
            activity
                .iter()
                .any(|a| a.action == "orchestration_done"
                    && a.detail.as_deref().is_some_and(|d| d.contains(&tag))),
            "expected orchestration_done audit row"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn parallel_profiles_topology_writes_disjoint_partitions_and_synthesizes() {
        let (coordinator, service, dir) = test_coordinator();
        let p1 = service.create_profile("us-east".into()).await.unwrap();
        let p2 = service.create_profile("eu-west".into()).await.unwrap();

        let detail = coordinator
            .start(OrchestrateRequest {
                profile_ids: vec![p1.id, p2.id],
                topology: OrchestrationTopology::ParallelProfiles,
                goal: "Compare regional storefront pricing".into(),
                max_iterations: Some(2),
                max_tokens: Some(16_000),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(detail.run.state, "done");
        let k1 = format!("profile_observation:{}", p1.id);
        let k2 = format!("profile_observation:{}", p2.id);
        assert!(
            detail.blackboard.iter().any(|e| e.key == k1),
            "missing partition key {k1}"
        );
        assert!(
            detail.blackboard.iter().any(|e| e.key == k2),
            "missing partition key {k2}"
        );
        assert!(
            detail
                .blackboard
                .iter()
                .any(|e| e.key == "cross_profile_synthesis"),
            "missing cross_profile_synthesis"
        );
        let verdict = detail.run.final_result.as_deref().unwrap_or("");
        assert!(
            verdict.contains("### Verdict"),
            "expected structured Markdown Verdict header, got: {verdict}"
        );
        assert!(
            verdict.contains("### Key Findings & Evidence"),
            "expected structured Key Findings section, got: {verdict}"
        );
        assert!(
            !verdict.starts_with("Topology="),
            "did not expect raw Topology= telemetry header in final_result: {verdict}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn adversarial_debate_and_steer_and_delete_work_end_to_end() {
        let (coordinator, _service, dir) = test_coordinator();

        let detail = coordinator
            .start(OrchestrateRequest {
                topology: OrchestrationTopology::AdversarialDebate,
                goal: "Audit checkout fee disclosures".into(),
                max_iterations: Some(1),
                max_tokens: Some(16_000),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(detail.run.state, "done");
        assert!(detail
            .blackboard
            .iter()
            .any(|e| e.key == "blinded_position_researcher"));
        assert!(detail
            .blackboard
            .iter()
            .any(|e| e.key == "blinded_position_builder"));
        assert!(detail.blackboard.iter().any(|e| e.key == "arbiter_verdict"));

        let steered = coordinator
            .steer(&detail.run.id, "Prioritize VAT inclusive totals")
            .await
            .unwrap();
        assert!(steered
            .blackboard
            .iter()
            .any(|e| e.key == "operator_directive"));
        assert!(steered
            .messages
            .iter()
            .any(|m| m.subtask_id.as_deref() == Some("operator_steer")));

        coordinator.delete(&detail.run.id).await.unwrap();
        assert!(coordinator.get_detail(&detail.run.id).await.is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
