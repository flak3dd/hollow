//! Pillar 7 — Multi-Profile Fleet Batch Orchestration (`Map/Reduce` Contract).
//!
//! Fans out a Hybrid Playbook or Autonomous [`TaskSpec`] across $N$ disjoint
//! anti-detect profiles with bounded concurrency, per-partition idempotency
//! keys (`{batch_id}:{profile_id}`), proxy-required preflight, staggered launch
//! jitter, automatic browser teardown, and real-time `SSE` progress events.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hollow_core::ProfileId;
use hollow_store::{now_rfc3339, StoredBatchRow};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Mutex, Semaphore};
use uuid::Uuid;

use crate::agent::{AgentRunner, TaskSpec, TaskState};
use crate::launch::Launcher;
use crate::playbooks::{execute_playbook, RunPlaybookRequest};
use crate::proofs::ClosureTier;
use crate::service::{ApiError, Service};

pub const DEFAULT_BATCH_CONCURRENCY: usize = 3;
pub const MAX_BATCH_CONCURRENCY: usize = 16;
pub const MAX_BATCH_PROFILES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchWorkload {
    Playbook {
        playbook_id: String,
        #[serde(default)]
        params: HashMap<String, String>,
    },
    Task {
        spec: TaskSpec,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BatchSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    pub profile_ids: Vec<ProfileId>,
    pub workload: BatchWorkload,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<usize>,
    /// When `true`, refuses to run two partitions whose attached proxies declare
    /// the same `expected_ip` (preventing cross-account exit-IP correlation).
    #[serde(default)]
    pub enforce_unique_egress_ip: bool,
    #[serde(default = "default_true")]
    pub stop_browser_on_complete: bool,
    #[serde(default = "default_stagger_ms")]
    pub stagger_ms: u64,
    #[serde(default)]
    pub closure_tier: ClosureTier,
}

fn default_true() -> bool {
    true
}

fn default_stagger_ms() -> u64 {
    250
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartitionState {
    Queued,
    Running,
    Done,
    Failed,
    AwaitingHuman,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BatchPartitionView {
    pub profile_id: ProfileId,
    pub partition_idempotency_key: String,
    pub state: PartitionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_egress_ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BatchView {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// `"queued"`, `"running"`, `"completed"`, `"partial_failure"`, or `"cancelled"`.
    pub state: String,
    pub concurrency: usize,
    pub partitions: Vec<BatchPartitionView>,
    pub succeeded_count: usize,
    /// Partitions whose task failed. Cancelled ones are counted separately.
    pub failed_count: usize,
    #[serde(default)]
    pub cancelled_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchEvent {
    pub batch_id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

struct LiveBatchHandle {
    cancelled: Arc<AtomicBool>,
    events: broadcast::Sender<BatchEvent>,
}

pub struct BatchCoordinator {
    service: Arc<Service>,
    launcher: Arc<Launcher>,
    live: Mutex<HashMap<String, LiveBatchHandle>>,
}

impl BatchCoordinator {
    pub fn new(service: Arc<Service>, launcher: Arc<Launcher>) -> Self {
        Self {
            service,
            launcher,
            live: Mutex::new(HashMap::new()),
        }
    }

    pub async fn start(
        self: &Arc<Self>,
        agents: Arc<AgentRunner>,
        spec: BatchSpec,
    ) -> Result<BatchView, ApiError> {
        let name = spec.name.trim().to_string();
        if name.is_empty() || name.len() > 128 {
            return Err(ApiError::BadRequest(
                "batch name must be 1..=128 characters".into(),
            ));
        }
        if spec.profile_ids.is_empty() || spec.profile_ids.len() > MAX_BATCH_PROFILES {
            return Err(ApiError::BadRequest(format!(
                "batch profile_ids must contain 1..={MAX_BATCH_PROFILES} distinct profiles"
            )));
        }

        // Disjoint partition invariant (`reliable-autonomy` Step 4).
        let mut seen = HashSet::new();
        for pid in &spec.profile_ids {
            if !seen.insert(*pid) {
                return Err(ApiError::BadRequest(format!(
                    "duplicate profile_id {pid} in batch; partitions must be disjoint"
                )));
            }
        }

        if let Some(ref idem) = spec.idempotency_key {
            let trimmed = idem.trim();
            if !trimmed.is_empty() {
                if let Some(existing) = self.service.get_batch_by_idempotency(trimmed).await? {
                    return Ok(Self::row_to_view(existing));
                }
            }
        }

        // Validate profiles and preflight unique expected egress IP when requested.
        let mut claimed_ips = HashSet::new();
        let mut partitions = Vec::with_capacity(spec.profile_ids.len());
        let batch_id = format!("bat_{}", Uuid::new_v4().simple());

        for pid in &spec.profile_ids {
            let profile = self.service.get_profile(pid).await?;
            let proxy = self.service.profile_proxy(pid).await?;
            if profile.proxy_required && proxy.is_none() {
                return Err(ApiError::Conflict {
                    message: format!(
                        "profile '{}' ({pid}) requires a proxy before batch execution",
                        profile.name
                    ),
                    detail: None,
                });
            }
            let expected_ip = proxy.as_ref().and_then(|p| p.expected_ip.clone());
            if spec.enforce_unique_egress_ip {
                if let Some(ref ip) = expected_ip {
                    if !claimed_ips.insert(ip.clone()) {
                        return Err(ApiError::Conflict {
                            message: format!(
                                "unique egress IP violation: expected_ip {ip:?} is shared by multiple profiles in batch"
                            ),
                            detail: None,
                        });
                    }
                }
            }
            partitions.push(BatchPartitionView {
                profile_id: *pid,
                partition_idempotency_key: format!("{batch_id}:{pid}"),
                state: PartitionState::Queued,
                task_id: None,
                expected_egress_ip: expected_ip,
                output: None,
                error: None,
            });
        }

        if let BatchWorkload::Playbook {
            ref playbook_id, ..
        } = spec.workload
        {
            let _ = self.service.get_playbook(playbook_id).await?;
        }

        let concurrency = spec
            .concurrency
            .unwrap_or(DEFAULT_BATCH_CONCURRENCY)
            .clamp(1, MAX_BATCH_CONCURRENCY);
        let now = now_rfc3339();
        let row = StoredBatchRow {
            id: batch_id.clone(),
            name: name.clone(),
            idempotency_key: spec
                .idempotency_key
                .clone()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            state: "queued".into(),
            spec_json: serde_json::to_string(&spec).unwrap_or_else(|_| "{}".into()),
            partitions_json: serde_json::to_string(&partitions).unwrap_or_else(|_| "[]".into()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.service.upsert_batch(&row).await?;

        let cancelled = Arc::new(AtomicBool::new(false));
        let (tx, _) = broadcast::channel(256);
        self.live.lock().await.insert(
            batch_id.clone(),
            LiveBatchHandle {
                cancelled: cancelled.clone(),
                events: tx.clone(),
            },
        );

        let coord = self.clone();
        let spawn_id = batch_id.clone();
        tokio::spawn(async move {
            coord
                .run_batch_loop(
                    spawn_id,
                    spec,
                    partitions,
                    concurrency,
                    agents,
                    cancelled,
                    tx,
                )
                .await;
        });

        Ok(Self::row_to_view(row))
    }

    pub async fn live_partition_count(&self) -> usize {
        self.live.lock().await.len()
    }

    pub async fn get(&self, id: &str) -> Result<BatchView, ApiError> {
        let row = self
            .service
            .get_batch(id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("batch {id}")))?;
        Ok(Self::row_to_view(row))
    }

    pub async fn list(&self) -> Result<Vec<BatchView>, ApiError> {
        let rows = self.service.list_batches(100).await?;
        Ok(rows.into_iter().map(Self::row_to_view).collect())
    }

    pub async fn cancel(&self, id: &str) -> Result<BatchView, ApiError> {
        if let Some(handle) = self.live.lock().await.get(id) {
            handle.cancelled.store(true, Ordering::SeqCst);
            let _ = handle.events.send(BatchEvent {
                batch_id: id.to_string(),
                kind: "batch_cancelling".into(),
                profile_id: None,
                state: "cancelled".into(),
                detail: Some("operator requested batch cancellation".into()),
            });
        }
        let Some(mut row) = self.service.get_batch(id).await? else {
            return Err(ApiError::NotFound(format!("batch {id}")));
        };
        if matches!(row.state.as_str(), "queued" | "running") {
            let mut parts: Vec<BatchPartitionView> =
                serde_json::from_str(&row.partitions_json).unwrap_or_default();
            for p in &mut parts {
                if matches!(p.state, PartitionState::Queued | PartitionState::Running) {
                    p.state = PartitionState::Cancelled;
                }
            }
            row.state = "cancelled".into();
            row.partitions_json = serde_json::to_string(&parts).unwrap_or_else(|_| "[]".into());
            row.updated_at = now_rfc3339();
            self.service.upsert_batch(&row).await?;
        }
        Ok(Self::row_to_view(row))
    }

    pub async fn subscribe(
        &self,
        id: &str,
    ) -> Result<Option<broadcast::Receiver<BatchEvent>>, ApiError> {
        let _ = self.get(id).await?;
        Ok(self.live.lock().await.get(id).map(|h| h.events.subscribe()))
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_batch_loop(
        self: Arc<Self>,
        batch_id: String,
        spec: BatchSpec,
        initial_partitions: Vec<BatchPartitionView>,
        concurrency: usize,
        agents: Arc<AgentRunner>,
        cancelled: Arc<AtomicBool>,
        events: broadcast::Sender<BatchEvent>,
    ) {
        let shared_parts = Arc::new(Mutex::new(initial_partitions));
        self.persist_state(&batch_id, "running", &shared_parts)
            .await;
        let _ = events.send(BatchEvent {
            batch_id: batch_id.clone(),
            kind: "batch_started".into(),
            profile_id: None,
            state: "running".into(),
            detail: None,
        });

        let sem = Arc::new(Semaphore::new(concurrency));
        let mut join_handles = Vec::new();

        for (idx, pid) in spec.profile_ids.iter().copied().enumerate() {
            if cancelled.load(Ordering::SeqCst) {
                break;
            }
            if idx > 0 && spec.stagger_ms > 0 {
                tokio::time::sleep(Duration::from_millis(spec.stagger_ms.min(5_000))).await;
            }

            let permit = match sem.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => break,
            };
            let coord = self.clone();
            let b_id = batch_id.clone();
            let wload = spec.workload.clone();
            let stop_after = spec.stop_browser_on_complete;
            let tier = spec.closure_tier;
            let parts_ref = shared_parts.clone();
            let cancel_ref = cancelled.clone();
            let ev_ref = events.clone();
            let agents_ref = agents.clone();

            join_handles.push(tokio::spawn(async move {
                let _permit = permit;
                if cancel_ref.load(Ordering::SeqCst) {
                    coord
                        .update_partition(&b_id, idx, &parts_ref, |p| {
                            p.state = PartitionState::Cancelled;
                        })
                        .await;
                    return;
                }

                coord
                    .update_partition(&b_id, idx, &parts_ref, |p| {
                        p.state = PartitionState::Running;
                    })
                    .await;
                let _ = ev_ref.send(BatchEvent {
                    batch_id: b_id.clone(),
                    kind: "partition_started".into(),
                    profile_id: Some(pid),
                    state: "running".into(),
                    detail: None,
                });

                match wload {
                    BatchWorkload::Playbook {
                        playbook_id,
                        params,
                    } => {
                        let res = execute_playbook(
                            &coord.service,
                            &coord.launcher,
                            &agents_ref,
                            pid,
                            &playbook_id,
                            RunPlaybookRequest {
                                params,
                                closure_tier: tier,
                                stop_browser_on_complete: stop_after,
                            },
                        )
                        .await;
                        match res {
                            Ok(run) if run.passed => {
                                coord
                                    .update_partition(&b_id, idx, &parts_ref, |p| {
                                        p.state = PartitionState::Done;
                                        p.output = serde_json::to_value(&run.outputs).ok();
                                    })
                                    .await;
                                let _ = ev_ref.send(BatchEvent {
                                    batch_id: b_id.clone(),
                                    kind: "partition_finished".into(),
                                    profile_id: Some(pid),
                                    state: "done".into(),
                                    detail: None,
                                });
                            }
                            Ok(run) => {
                                let err = run.error.unwrap_or_else(|| "playbook failed".into());
                                coord
                                    .update_partition(&b_id, idx, &parts_ref, |p| {
                                        p.state = PartitionState::Failed;
                                        p.error = Some(err.clone());
                                    })
                                    .await;
                                let _ = ev_ref.send(BatchEvent {
                                    batch_id: b_id.clone(),
                                    kind: "partition_finished".into(),
                                    profile_id: Some(pid),
                                    state: "failed".into(),
                                    detail: Some(err),
                                });
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                coord
                                    .update_partition(&b_id, idx, &parts_ref, |p| {
                                        p.state = PartitionState::Failed;
                                        p.error = Some(msg.clone());
                                    })
                                    .await;
                                let _ = ev_ref.send(BatchEvent {
                                    batch_id: b_id.clone(),
                                    kind: "partition_finished".into(),
                                    profile_id: Some(pid),
                                    state: "failed".into(),
                                    detail: Some(msg),
                                });
                            }
                        }
                    }
                    BatchWorkload::Task { mut spec } => {
                        spec.idempotency_key = Some(format!("{b_id}:{pid}"));
                        spec.closure_tier = tier;
                        match agents_ref
                            .start_for_batch(pid, spec, Some(b_id.clone()))
                            .await
                        {
                            Ok(mut view) => {
                                coord
                                    .update_partition(&b_id, idx, &parts_ref, |p| {
                                        p.task_id = Some(view.id.to_string());
                                    })
                                    .await;
                                let deadline = std::time::Instant::now() + Duration::from_secs(600);
                                while view.state.is_live() && std::time::Instant::now() < deadline {
                                    if cancel_ref.load(Ordering::SeqCst) {
                                        let _ = agents_ref.cancel(&view.id).await;
                                        break;
                                    }
                                    tokio::time::sleep(Duration::from_millis(300)).await;
                                    if let Ok(next) = agents_ref.get(&view.id).await {
                                        if next.state == TaskState::AwaitingHuman {
                                            coord
                                                .update_partition(&b_id, idx, &parts_ref, |p| {
                                                    p.state = PartitionState::AwaitingHuman;
                                                })
                                                .await;
                                        }
                                        view = next;
                                    } else {
                                        break;
                                    }
                                }
                                if stop_after && view.state != TaskState::Detached {
                                    let _ = coord.launcher.stop(&pid).await;
                                }
                                let final_pstate = match view.state {
                                    TaskState::Done => PartitionState::Done,
                                    TaskState::Cancelled => PartitionState::Cancelled,
                                    _ => PartitionState::Failed,
                                };
                                coord
                                    .update_partition(&b_id, idx, &parts_ref, |p| {
                                        p.state = final_pstate.clone();
                                        p.output = view.result.map(serde_json::Value::String);
                                        p.error = view.error.clone();
                                    })
                                    .await;
                                let _ = ev_ref.send(BatchEvent {
                                    batch_id: b_id.clone(),
                                    kind: "partition_finished".into(),
                                    profile_id: Some(pid),
                                    state: format!("{:?}", view.state).to_ascii_lowercase(),
                                    detail: view.error,
                                });
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                coord
                                    .update_partition(&b_id, idx, &parts_ref, |p| {
                                        p.state = PartitionState::Failed;
                                        p.error = Some(msg.clone());
                                    })
                                    .await;
                            }
                        }
                    }
                }
            }));
        }

        for h in join_handles {
            let _ = h.await;
        }

        // Single-Announcer Map/Reduce closure (`reliable-autonomy` Step 4).
        let final_state = if cancelled.load(Ordering::SeqCst) {
            "cancelled"
        } else {
            let guard = shared_parts.lock().await;
            let all_done = guard.iter().all(|p| p.state == PartitionState::Done);
            if all_done {
                "completed"
            } else {
                "partial_failure"
            }
        };
        self.persist_state(&batch_id, final_state, &shared_parts)
            .await;
        let _ = events.send(BatchEvent {
            batch_id: batch_id.clone(),
            kind: "batch_finished".into(),
            profile_id: None,
            state: final_state.into(),
            detail: None,
        });
        self.live.lock().await.remove(&batch_id);
    }

    async fn update_partition(
        &self,
        batch_id: &str,
        idx: usize,
        shared_parts: &Arc<Mutex<Vec<BatchPartitionView>>>,
        f: impl FnOnce(&mut BatchPartitionView),
    ) {
        {
            let mut guard = shared_parts.lock().await;
            if let Some(p) = guard.get_mut(idx) {
                f(p);
            }
        }
        self.persist_state(batch_id, "running", shared_parts).await;
    }

    async fn persist_state(
        &self,
        batch_id: &str,
        state: &str,
        shared_parts: &Arc<Mutex<Vec<BatchPartitionView>>>,
    ) {
        let parts_json = {
            let guard = shared_parts.lock().await;
            serde_json::to_string(&*guard).unwrap_or_else(|_| "[]".into())
        };
        if let Ok(Some(mut row)) = self.service.get_batch(batch_id).await {
            row.state = state.to_string();
            row.partitions_json = parts_json;
            row.updated_at = now_rfc3339();
            let _ = self.service.upsert_batch(&row).await;
        }
    }

    fn row_to_view(row: StoredBatchRow) -> BatchView {
        let spec: Option<BatchSpec> = serde_json::from_str(&row.spec_json).ok();
        let concurrency = spec
            .and_then(|s| s.concurrency)
            .unwrap_or(DEFAULT_BATCH_CONCURRENCY);
        let partitions: Vec<BatchPartitionView> =
            serde_json::from_str(&row.partitions_json).unwrap_or_default();
        let succeeded_count = partitions
            .iter()
            .filter(|p| p.state == PartitionState::Done)
            .count();
        let failed_count = partitions
            .iter()
            .filter(|p| p.state == PartitionState::Failed)
            .count();
        let cancelled_count = partitions
            .iter()
            .filter(|p| p.state == PartitionState::Cancelled)
            .count();
        BatchView {
            id: row.id,
            name: row.name,
            idempotency_key: row.idempotency_key,
            state: row.state,
            concurrency,
            partitions,
            succeeded_count,
            failed_count,
            cancelled_count,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[cfg(test)]
mod count_tests {
    use super::*;

    #[test]
    fn a_cancelled_partition_counts_as_cancelled_not_failed() {
        let part = |state| BatchPartitionView {
            profile_id: ProfileId::new(),
            partition_idempotency_key: "k".into(),
            state,
            task_id: None,
            expected_egress_ip: None,
            output: None,
            error: None,
        };
        let parts = vec![
            part(PartitionState::Done),
            part(PartitionState::Failed),
            part(PartitionState::Cancelled),
            part(PartitionState::Cancelled),
        ];
        let view = BatchCoordinator::row_to_view(StoredBatchRow {
            id: "b".into(),
            name: "b".into(),
            idempotency_key: None,
            state: "cancelled".into(),
            spec_json: "{}".into(),
            partitions_json: serde_json::to_string(&parts).unwrap(),
            created_at: String::new(),
            updated_at: String::new(),
        });
        assert_eq!(
            (
                view.succeeded_count,
                view.failed_count,
                view.cancelled_count
            ),
            (1, 1, 2)
        );
    }
}
