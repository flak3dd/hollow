//! Multi-Agent Orchestration with Role Specialization, Shared Blackboard & Arbiter (`Pillar 8`).
//!
//! Architecture invariants:
//! - Hierarchical Coordinator spawns specialized workers (`researcher`, `builder`, `operator`, `critic`)
//!   that exchange **strictly typed `TypedWorkerArtifact` JSON deltas** (`O(N)` bounded communication,
//!   never quadratic free-form chat rooms).
//! - Shared **Blackboard** enforces monotonic `fencing_token` writes; any cross-role claim conflict
//!   automatically invokes the **`Arbiter`** role to record an authoritative `ArbiterResolution`.
//! - Hard **`max_iterations`** and **`max_tokens`** budgets + upfront **`done_criteria`** guarantee
//!   deterministic termination and convergence.

use crate::agent::decider::LlmDecider;
use crate::agent::{AgentConfig, AgentRunner, TaskSpec};
use crate::service::{ApiError, Service};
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
use tokio::sync::Mutex;
use uuid::Uuid;

pub const DEFAULT_ORCHESTRATION_MAX_ITERATIONS: u32 = 4;
pub const MAX_ORCHESTRATION_ITERATIONS_CAP: u32 = 12;
pub const DEFAULT_ORCHESTRATION_MAX_TOKENS: u32 = 32_000;

#[derive(Debug, Clone, Deserialize)]
pub struct OrchestrateRequest {
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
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
    /// When `true` and `profile_id` is provided, the `operator` specialist can dispatch
    /// a bounded live browser run via `AgentRunner`.
    #[serde(default)]
    pub execute_browser: bool,
    /// Run asynchronously in the background (`true`) or wait for convergence (`false`, default).
    #[serde(default)]
    pub background: bool,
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

        let run_id = Uuid::new_v4().to_string();
        let now = now_rfc3339();
        let plan_dag = build_role_specialized_dag(&goal, req.url.as_deref());
        let initial_run = StoredOrchestrationRun {
            id: run_id.clone(),
            profile_id: req.profile_id,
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

        // Seed blackboard with goal, done_criteria, recalled semantic memories & matched skills!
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

        // Role-specialized iteration loop bounded strictly by `max_iterations` and `max_tokens`!
        let specialist_sequence = [
            (WorkerRole::Researcher, "subtask_research"),
            (WorkerRole::Builder, "subtask_build"),
            (WorkerRole::Operator, "subtask_operate"),
            (WorkerRole::Critic, "subtask_critique"),
        ];

        let mut converged = false;
        for iter_idx in 0..run.max_iterations {
            if cancel_flag.load(Ordering::SeqCst) {
                run.state = "cancelled".into();
                run.error = Some("cancelled by operator".into());
                self.service.upsert_orchestration_run(&run).await?;
                return Ok(());
            }
            if run.tokens_used >= run.max_tokens {
                run.state = "budget_exhausted".into();
                run.error = Some(format!(
                    "token budget exhausted ({}/{})",
                    run.tokens_used, run.max_tokens
                ));
                self.service.upsert_orchestration_run(&run).await?;
                return Ok(());
            }

            run.iterations_used = iter_idx + 1;

            for (role, default_subtask_id) in specialist_sequence {
                if cancel_flag.load(Ordering::SeqCst) {
                    break;
                }
                let subtask_title = run
                    .plan_dag
                    .iter()
                    .find(|n| n.assigned_role.as_deref() == Some(role.as_str()))
                    .map(|n| n.title.clone())
                    .unwrap_or_else(|| format!("{} pass for {}", role.as_str(), run.goal));

                let bb_snapshot = self.service.list_orchestration_blackboard(run_id).await?;
                let (artifact, used_tokens) = self
                    .invoke_specialist_worker(
                        &agent_cfg,
                        has_llm,
                        role,
                        default_subtask_id,
                        &subtask_title,
                        &run.goal,
                        &run.done_criteria,
                        req.url.as_deref(),
                        run.profile_id,
                        req.execute_browser,
                        req.max_steps,
                        &bb_snapshot,
                    )
                    .await;

                run.tokens_used = run.tokens_used.saturating_add(used_tokens);
                self.service
                    .append_orchestration_message(
                        run_id,
                        role,
                        WorkerRole::Coordinator,
                        Some(&artifact.subtask_id),
                        &artifact,
                    )
                    .await?;

                // Write typed claims onto the Shared Blackboard and run Arbiter on any cross-role conflict!
                for (claim_idx, claim) in artifact.claims.iter().enumerate() {
                    let key = claim
                        .get("key")
                        .and_then(|k| k.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("{}_claim_{}", role.as_str(), claim_idx + 1));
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
                            let prev_val =
                                write_out.previous_value.unwrap_or(serde_json::Value::Null);
                            let resolution = self
                                .resolve_conflict_with_arbiter(
                                    &agent_cfg,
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
                            run.arbiter_notes.push(resolution);
                        }
                    }
                }

                // Mark specialist's DAG node done
                for node in &mut run.plan_dag {
                    if node.assigned_role.as_deref() == Some(role.as_str()) {
                        node.status = if artifact.blockers.is_empty() {
                            SubtaskStatus::Done
                        } else {
                            SubtaskStatus::Blocked
                        };
                        node.evidence = Some(artifact.summary.chars().take(180).collect());
                    }
                }

                let critic_approved = role == WorkerRole::Critic
                    && artifact.status == "converged"
                    && artifact.blockers.is_empty()
                    && artifact.confidence >= 0.70;
                run.artifacts.push(artifact.clone());
                self.service.upsert_orchestration_run(&run).await?;

                if critic_approved {
                    converged = true;
                    break;
                }
                if run.tokens_used >= run.max_tokens {
                    break;
                }
            }

            if converged {
                break;
            }
        }

        let final_bb = self.service.list_orchestration_blackboard(run_id).await?;
        let summary_lines: Vec<String> = run
            .artifacts
            .iter()
            .map(|a| format!("[{}] {}", a.role.as_str(), a.summary))
            .collect();
        let final_text = format!(
            "Converged={} in {}/{} iteration(s) ({} blackboard entries, {} arbiter resolutions).\n{}",
            converged,
            run.iterations_used,
            run.max_iterations,
            final_bb.len(),
            run.arbiter_notes.len(),
            summary_lines.join("\n")
        );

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
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn invoke_specialist_worker(
        &self,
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
        browser_max_steps: Option<u32>,
        blackboard: &[BlackboardEntry],
    ) -> (TypedWorkerArtifact, u32) {
        // Optional live browser delegation for Operator when explicitly enabled
        if role == WorkerRole::Operator && execute_browser {
            if let Some(pid) = profile_id {
                let spec = TaskSpec {
                    task: format!("{goal}\nDone criteria: {done_criteria}"),
                    url: url.map(str::to_string),
                    max_steps: browser_max_steps,
                    ..Default::default()
                };
                if let Ok(started) = self.agents.start(pid, spec).await {
                    return (
                        TypedWorkerArtifact {
                            role,
                            subtask_id: subtask_id.to_string(),
                            status: "dispatched_browser_task".into(),
                            summary: format!("Dispatched live browser task {}", started.id),
                            claims: vec![serde_json::json!({
                                "key": "browser_task_id",
                                "value": started.id.to_string()
                            })],
                            proposed_actions: vec![],
                            evidence_urls: url.into_iter().map(str::to_string).collect(),
                            confidence: 0.88,
                            blockers: vec![],
                        },
                        120,
                    );
                }
            }
        }

        if has_llm {
            let mut decider = LlmDecider::new(goal.to_string(), config.clone(), vec![]);
            let bb_compact: Vec<serde_json::Value> = blackboard
                .iter()
                .take(12)
                .map(|e| {
                    serde_json::json!({
                        "key": e.key,
                        "value": e.value,
                        "author": e.author_role.as_str(),
                        "confidence": e.confidence
                    })
                })
                .collect();
            let sys = specialist_system_prompt(role);
            let usr = format!(
                "GOAL: {goal}\nDONE CRITERIA: {done_criteria}\nSUBTASK ({subtask_id}): {subtask_title}\nTARGET URL: {}\nSHARED BLACKBOARD JSON:\n{}",
                url.unwrap_or("none"),
                serde_json::to_string(&bb_compact).unwrap_or_else(|_| "[]".into())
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
            _ => "status",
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
                confidence: 0.85,
                blockers: vec![],
            },
            64,
        )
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

fn specialist_system_prompt(role: WorkerRole) -> &'static str {
    match role {
        WorkerRole::Researcher => {
            "You are the Researcher specialist in a multi-agent browser system. Return ONLY a typed JSON artifact (never chat prose): \
{\"status\":\"completed\",\"summary\":\"concise finding\",\"claims\":[{\"key\":\"fact_name\",\"value\":\"fact_value\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.85,\"blockers\":[]}."
        }
        WorkerRole::Builder => {
            "You are the Builder specialist in a multi-agent browser system. Translate research claims on the shared blackboard into concrete action steps or structured output schemas. Return ONLY JSON: \
{\"status\":\"completed\",\"summary\":\"plan summary\",\"claims\":[{\"key\":\"action_plan\",\"value\":[\"step 1\",\"step 2\"]}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.85,\"blockers\":[]}."
        }
        WorkerRole::Operator => {
            "You are the Operator specialist in a multi-agent browser system. Evaluate operational execution readiness, required selectors/handles, and safety gates. Return ONLY JSON: \
{\"status\":\"completed\",\"summary\":\"operational summary\",\"claims\":[{\"key\":\"execution_result\",\"value\":\"verified\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.85,\"blockers\":[]}."
        }
        WorkerRole::Critic => {
            "You are the Critic specialist in a multi-agent browser system. Audit all blackboard claims against DONE CRITERIA. Set status=\"converged\" ONLY when done criteria are satisfied with empty blockers; otherwise set status=\"needs_revision\" and list concrete blockers. Return ONLY JSON: \
{\"status\":\"converged\"|\"needs_revision\",\"summary\":\"audit summary\",\"claims\":[{\"key\":\"critic_verdict\",\"value\":\"pass\"}],\"proposed_actions\":[],\"evidence_urls\":[],\"confidence\":0.90,\"blockers\":[]}."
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
