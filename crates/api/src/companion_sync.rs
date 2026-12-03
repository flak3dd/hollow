//! Hollow Carry workspace snapshot sync and idempotent offline action queue
//! execution — shared between direct companion HTTP (`GET /companion/snapshot`,
//! `POST /companion/queue/drain`) and zero-knowledge Encrypted Node Mailbox
//! drains (`crates/api/src/cloud_sync.rs`).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hollow_core::{GeoIdentity, Profile, ProfileId};
use hollow_store::{now_rfc3339, sha256_hex, ScopedTokenRecord};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::agent::{AgentRunner, ResumeTaskRequest, TaskId, TaskSpec, TaskView};
use crate::autofill::{AutofillCoordinator, PendingFillApprovalView};
use crate::batches::{BatchSpec, BatchView};
use crate::launch::Launcher;
use crate::node::NodeInfoView;
use crate::playbooks::{PlaybookView, RunPlaybookRequest};
use crate::schedule::{ScheduleCoordinator, ScheduleView};
use crate::service::{ApiError, ProfileSpec, ProxyView, Service};

const MAX_LEDGER_ENTRIES: usize = 512;

/// Coherent single-roundtrip workspace snapshot returned by `GET /companion/snapshot`
/// so mobile companions (`Hollow Carry`) and peer nodes can hydrate a full offline
/// workspace and validate freshness via `snapshot_sha256` / `If-None-Match`.
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceSnapshotView {
    pub node: NodeInfoView,
    pub snapshot_sha256: String,
    pub generated_at: String,
    pub profiles: Vec<Profile>,
    pub running: HashMap<ProfileId, u16>,
    pub proxies: Vec<ProxyView>,
    pub identities: Vec<GeoIdentity>,
    pub tasks: Vec<TaskView>,
    pub playbooks: Vec<PlaybookView>,
    pub schedules: Vec<ScheduleView>,
    pub batches: Vec<BatchView>,
    pub triggers: Vec<hollow_store::StoredEventTrigger>,
    pub orchestrations: Vec<hollow_store::StoredOrchestrationRun>,
    pub pending_approvals: Vec<PendingFillApprovalView>,
}

/// One queued offline mutation or automation request submitted by a companion
/// or dropped into a node's Encrypted Mailbox.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct QueuedActionEnvelope {
    /// Client-generated UUID for strict at-most-once idempotency.
    pub action_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(flatten)]
    pub payload: QueuedActionPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueuedActionPayload {
    CreateProfile {
        spec: ProfileSpec,
    },
    UpdateProfile {
        profile_id: ProfileId,
        patch: serde_json::Value,
    },
    StartTask {
        profile_id: ProfileId,
        spec: TaskSpec,
    },
    RunPlaybook {
        playbook_id: String,
        profile_id: ProfileId,
        #[serde(default)]
        request: RunPlaybookRequest,
    },
    CreateBatch {
        spec: BatchSpec,
    },
    TaskControl {
        task_id: TaskId,
        /// One of `approve`, `cancel`, `pause`, `resume`, `nudge`, `auto_approve`, `skip`, `max_steps`.
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_steps: Option<u32>,
    },
    AutoFixCoherence {
        profile_id: ProfileId,
    },
    LaunchProfile {
        profile_id: ProfileId,
        #[serde(default)]
        themed: bool,
    },
    StopProfile {
        profile_id: ProfileId,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DrainQueueRequest {
    pub actions: Vec<QueuedActionEnvelope>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ActionDrainOutcome {
    pub action_id: String,
    /// `"applied"`, `"deduped_replay"`, `"forbidden"`, or `"failed"`.
    pub status: String,
    pub executed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DrainQueueResponse {
    pub node_id: String,
    pub node_name: String,
    pub outcomes: Vec<ActionDrainOutcome>,
    pub applied_count: usize,
    pub deduped_count: usize,
    pub failed_count: usize,
}

/// Persistent idempotency ledger & executor for queued companion and mailbox actions.
pub struct CompanionSyncCoordinator {
    ledger_path: PathBuf,
    ledger: Mutex<VecDeque<ActionDrainOutcome>>,
}

impl CompanionSyncCoordinator {
    pub fn new(data_root: &Path) -> Arc<Self> {
        let ledger_path = data_root.join("companion_queue_ledger.json");
        let initial = std::fs::read(&ledger_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<ActionDrainOutcome>>(&b).ok())
            .map(VecDeque::from)
            .unwrap_or_default();
        Arc::new(Self {
            ledger_path,
            ledger: Mutex::new(initial),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn build_snapshot(
        &self,
        node: NodeInfoView,
        service: &Service,
        launcher: &Launcher,
        agents: &AgentRunner,
        schedules: &ScheduleCoordinator,
        autofill: &AutofillCoordinator,
        scoped: Option<&ScopedTokenRecord>,
    ) -> Result<WorkspaceSnapshotView, ApiError> {
        let restricted = scoped.is_some_and(|r| !r.allowed_profiles.is_empty());
        let allows_profile = |pid: &ProfileId| -> bool {
            match scoped {
                Some(r) if !r.allowed_profiles.is_empty() => r.allowed_profiles.contains(pid),
                _ => true,
            }
        };

        let profiles: Vec<Profile> = service
            .list_profiles()
            .await?
            .into_iter()
            .filter(|p| allows_profile(&p.id))
            .collect();

        let running: HashMap<ProfileId, u16> = launcher
            .running_ports()
            .await
            .into_iter()
            .filter(|(pid, _)| allows_profile(pid))
            .collect();

        let proxies = if restricted {
            Vec::new()
        } else {
            service.list_proxies().await.unwrap_or_default()
        };
        let identities = if restricted {
            Vec::new()
        } else {
            service.list_identities().await.unwrap_or_default()
        };

        let tasks: Vec<TaskView> = agents
            .list()
            .await
            .into_iter()
            .filter(|t| allows_profile(&t.profile_id))
            .collect();

        let playbooks = if restricted {
            Vec::new()
        } else {
            service.list_playbooks().await.unwrap_or_default()
        };
        let schedule_views = schedules
            .list(false)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|s| allows_profile(&s.profile_id))
            .collect();
        let batches = if restricted {
            Vec::new()
        } else {
            agents.batches().list().await.unwrap_or_default()
        };
        let triggers = if restricted {
            Vec::new()
        } else {
            service.list_proactive_triggers(false).await.unwrap_or_default()
        };
        let orchestrations = if restricted {
            Vec::new()
        } else {
            service.list_orchestration_runs(30).await.unwrap_or_default()
        };
        let pending_approvals = autofill
            .list_pending()
            .into_iter()
            .filter(|a| match a.profile_id.as_ref() {
                Some(pid) => allows_profile(pid),
                None => !restricted,
            })
            .collect();

        // Compute deterministic content digest over workspace state (excluding `generated_at`).
        let digest_basis = serde_json::json!({
            "node_id": &node.node_id,
            "profiles": &profiles,
            "running": &running,
            "proxies": &proxies,
            "identities": &identities,
            "tasks": &tasks,
            "playbooks": &playbooks,
            "schedules": &schedule_views,
            "batches": &batches,
            "triggers": &triggers,
            "orchestrations": &orchestrations,
            "pending_approvals": &pending_approvals,
        });
        let snapshot_sha256 = sha256_hex(
            serde_json::to_string(&digest_basis)
                .unwrap_or_default()
                .as_bytes(),
        );

        Ok(WorkspaceSnapshotView {
            node,
            snapshot_sha256,
            generated_at: now_rfc3339(),
            profiles,
            running,
            proxies,
            identities,
            tasks,
            playbooks,
            schedules: schedule_views,
            batches,
            triggers,
            orchestrations,
            pending_approvals,
        })
    }

    /// Drains a batch of queued actions in FIFO order with persistent `action_id`
    /// deduplication and per-action capability + profile ACL checks.
    #[allow(clippy::too_many_arguments)]
    pub async fn drain_actions(
        &self,
        node_id: &str,
        node_name: &str,
        actions: Vec<QueuedActionEnvelope>,
        service: &Arc<Service>,
        launcher: &Arc<Launcher>,
        agents: &Arc<AgentRunner>,
        scoped: Option<&ScopedTokenRecord>,
    ) -> DrainQueueResponse {
        let mut outcomes = Vec::with_capacity(actions.len());
        let mut applied_count = 0usize;
        let mut deduped_count = 0usize;
        let mut failed_count = 0usize;

        for action in actions {
            let trimmed_id = action.action_id.trim().to_string();
            if trimmed_id.is_empty() || trimmed_id.len() > 128 {
                failed_count += 1;
                outcomes.push(ActionDrainOutcome {
                    action_id: trimmed_id,
                    status: "failed".into(),
                    executed_at: now_rfc3339(),
                    error: Some("action_id must be 1..=128 non-empty characters".into()),
                    result: None,
                });
                continue;
            }

            // 1. Check idempotency ledger first.
            if let Some(prev) = self.lookup_ledger(&trimmed_id).await {
                deduped_count += 1;
                let mut replay = prev;
                replay.status = "deduped_replay".into();
                outcomes.push(replay);
                continue;
            }

            // 2. Enforce scoped token capabilities & profile ACLs when applicable.
            if let Some(rec) = scoped {
                if let Err(reason) = authorize_queued_payload(rec, &action.payload, agents).await {
                    failed_count += 1;
                    outcomes.push(ActionDrainOutcome {
                        action_id: trimmed_id,
                        status: "forbidden".into(),
                        executed_at: now_rfc3339(),
                        error: Some(reason),
                        result: None,
                    });
                    continue;
                }
            }

            // 3. Execute action and persist applied outcome in the idempotency ledger.
            let executed_at = now_rfc3339();
            match execute_single_payload(action.payload, service, launcher, agents).await {
                Ok(val) => {
                    applied_count += 1;
                    let outcome = ActionDrainOutcome {
                        action_id: trimmed_id,
                        status: "applied".into(),
                        executed_at,
                        error: None,
                        result: Some(val),
                    };
                    self.record_ledger(outcome.clone()).await;
                    outcomes.push(outcome);
                }
                Err(err_msg) => {
                    failed_count += 1;
                    outcomes.push(ActionDrainOutcome {
                        action_id: trimmed_id,
                        status: "failed".into(),
                        executed_at,
                        error: Some(err_msg),
                        result: None,
                    });
                }
            }
        }

        DrainQueueResponse {
            node_id: node_id.to_string(),
            node_name: node_name.to_string(),
            outcomes,
            applied_count,
            deduped_count,
            failed_count,
        }
    }

    pub async fn lookup_ledger(&self, action_id: &str) -> Option<ActionDrainOutcome> {
        let guard = self.ledger.lock().await;
        guard.iter().find(|e| e.action_id == action_id).cloned()
    }

    async fn record_ledger(&self, entry: ActionDrainOutcome) {
        let mut guard = self.ledger.lock().await;
        guard.retain(|e| e.action_id != entry.action_id);
        guard.push_back(entry);
        while guard.len() > MAX_LEDGER_ENTRIES {
            guard.pop_front();
        }
        let snapshot: Vec<&ActionDrainOutcome> = guard.iter().collect();
        if let Ok(bytes) = serde_json::to_vec_pretty(&snapshot) {
            if let Some(parent) = self.ledger_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = self
                .ledger_path
                .with_extension(format!("tmp-{}", Uuid::new_v4()));
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &self.ledger_path);
            }
        }
    }
}

async fn authorize_queued_payload(
    rec: &ScopedTokenRecord,
    payload: &QueuedActionPayload,
    agents: &AgentRunner,
) -> Result<(), String> {
    let caps = &rec.capabilities;
    let restricted = !rec.allowed_profiles.is_empty();
    let check_profile = |pid: &ProfileId| -> Result<(), String> {
        if !restricted || rec.allowed_profiles.contains(pid) {
            Ok(())
        } else {
            Err(format!("token is not authorized for profile {pid}"))
        }
    };

    match payload {
        QueuedActionPayload::CreateProfile { .. } => {
            if restricted || !caps.manage_profiles {
                return Err("token lacks `manage_profiles` scope".into());
            }
        }
        QueuedActionPayload::UpdateProfile { profile_id, .. } => {
            if !caps.manage_profiles {
                return Err("token lacks `manage_profiles` scope".into());
            }
            check_profile(profile_id)?;
        }
        QueuedActionPayload::StartTask { profile_id, .. } => {
            if !caps.run_tasks {
                return Err("token lacks `run_tasks` scope".into());
            }
            check_profile(profile_id)?;
        }
        QueuedActionPayload::RunPlaybook { profile_id, .. } => {
            if !caps.run_playbooks {
                return Err("token lacks `run_playbooks` scope".into());
            }
            check_profile(profile_id)?;
        }
        QueuedActionPayload::CreateBatch { .. } => {
            if restricted || !caps.run_batches {
                return Err("token lacks `run_batches` scope".into());
            }
        }
        QueuedActionPayload::TaskControl { task_id, .. } => {
            if !caps.run_tasks {
                return Err("token lacks `run_tasks` scope".into());
            }
            if restricted {
                let task = agents
                    .get(task_id)
                    .await
                    .map_err(|e| e.to_string())?;
                check_profile(&task.profile_id)?;
            }
        }
        QueuedActionPayload::AutoFixCoherence { profile_id } => {
            if !caps.manage_profiles && !caps.fingerprint {
                return Err("token lacks `fingerprint` or `manage_profiles` scope".into());
            }
            check_profile(profile_id)?;
        }
        QueuedActionPayload::LaunchProfile { profile_id, .. }
        | QueuedActionPayload::StopProfile { profile_id } => {
            if !caps.session_act && !caps.run_tasks && !caps.run_playbooks {
                return Err("token lacks `session_act` or `run_tasks` scope".into());
            }
            check_profile(profile_id)?;
        }
    }
    Ok(())
}

async fn execute_single_payload(
    payload: QueuedActionPayload,
    service: &Arc<Service>,
    launcher: &Arc<Launcher>,
    agents: &Arc<AgentRunner>,
) -> Result<serde_json::Value, String> {
    match payload {
        QueuedActionPayload::CreateProfile { spec } => {
            let p = service
                .create_profile_spec(spec)
                .await
                .map_err(|e| e.sentence())?;
            serde_json::to_value(p).map_err(|e| e.to_string())
        }
        QueuedActionPayload::UpdateProfile {
            profile_id,
            mut patch,
        } => {
            let existing = service
                .get_profile(&profile_id)
                .await
                .map_err(|e| e.sentence())?;
            if let serde_json::Value::Object(ref mut map) = patch {
                if !map.contains_key("name") {
                    map.insert(
                        "name".into(),
                        serde_json::Value::String(existing.name.clone()),
                    );
                }
            }
            let spec: ProfileSpec = serde_json::from_value(patch)
                .map_err(|e| format!("invalid profile patch: {e}"))?;
            launcher
                .ensure_profile_route_mutable(&existing, &spec)
                .await
                .map_err(|e| e.sentence())?;
            let updated = service
                .update_profile(&profile_id, spec)
                .await
                .map_err(|e| e.sentence())?;
            if launcher.is_running(&profile_id).await == Some(true) {
                let upstream = service.profile_proxy(&profile_id).await.ok().flatten();
                let identity = match updated.identity_id {
                    Some(iid) => service.get_identity(&iid).await.ok(),
                    None => None,
                };
                launcher
                    .refresh_running_profile(&updated, upstream.as_ref(), identity.as_ref())
                    .await;
            }
            serde_json::to_value(updated).map_err(|e| e.to_string())
        }
        QueuedActionPayload::StartTask { profile_id, spec } => {
            let view = agents
                .start(profile_id, spec)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(view).map_err(|e| e.to_string())
        }
        QueuedActionPayload::RunPlaybook {
            playbook_id,
            profile_id,
            request,
        } => {
            let res = crate::playbooks::execute_playbook(
                service,
                launcher,
                agents,
                profile_id,
                &playbook_id,
                request,
            )
            .await
            .map_err(|e| e.sentence())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        QueuedActionPayload::CreateBatch { spec } => {
            let view = agents
                .batches()
                .start(agents.clone(), spec)
                .await
                .map_err(|e| e.sentence())?;
            serde_json::to_value(view).map_err(|e| e.to_string())
        }
        QueuedActionPayload::TaskControl {
            task_id,
            operation,
            note,
            enabled,
            max_steps,
        } => {
            let op = operation.trim().to_ascii_lowercase();
            let view = match op.as_str() {
                "approve" => agents.approve(&task_id).await.map_err(|e| e.to_string())?,
                "cancel" => agents.cancel(&task_id).await.map_err(|e| e.to_string())?,
                "pause" => agents.pause(&task_id).await.map_err(|e| e.to_string())?,
                "resume" => agents
                    .resume(&task_id, ResumeTaskRequest { operator_note: note })
                    .await
                    .map_err(|e| e.to_string())?,
                "nudge" | "message" => {
                    let msg = note.unwrap_or_default();
                    if msg.trim().is_empty() {
                        return Err("nudge operation requires non-empty `note`".into());
                    }
                    agents
                        .message_task(&task_id, &msg)
                        .await
                        .map_err(|e| e.to_string())?
                }
                "auto_approve" => agents
                    .set_auto_approve(&task_id, enabled.unwrap_or(true))
                    .await
                    .map_err(|e| e.to_string())?,
                "skip" => agents
                    .skip_approval(&task_id)
                    .await
                    .map_err(|e| e.to_string())?,
                "max_steps" => agents
                    .set_max_steps(&task_id, max_steps.unwrap_or(24))
                    .await
                    .map_err(|e| e.to_string())?,
                other => return Err(format!("unsupported task control operation `{other}`")),
            };
            serde_json::to_value(view).map_err(|e| e.to_string())
        }
        QueuedActionPayload::AutoFixCoherence { profile_id } => {
            let fixed = crate::fingerprint::auto_fix_coherence_with_options(
                service,
                launcher,
                &profile_id,
                Default::default(),
            )
            .await
            .map_err(|e| e.sentence())?;
            serde_json::to_value(fixed).map_err(|e| e.to_string())
        }
        QueuedActionPayload::LaunchProfile { profile_id, themed } => {
            let profile = service
                .get_profile(&profile_id)
                .await
                .map_err(|e| e.sentence())?;
            service
                .enforce_launch_lifecycle_gate(&profile)
                .map_err(|e| e.sentence())?;
            crate::fingerprint::enforce_prelaunch_coherence_gate(service, launcher, &profile)
                .await
                .map_err(|e| e.sentence())?;
            let upstream = service
                .profile_proxy(&profile_id)
                .await
                .map_err(|e| e.sentence())?;
            let identity = match profile.identity_id {
                Some(iid) => Some(service.get_identity(&iid).await.map_err(|e| e.sentence())?),
                None => None,
            };
            let launched = launcher
                .launch(&profile, upstream.as_ref(), identity.as_ref(), themed)
                .await
                .map_err(|e| e.to_string())?;
            launcher
                .finalize_post_launch(service, &profile, &launched)
                .await;
            serde_json::to_value(launched).map_err(|e| e.to_string())
        }
        QueuedActionPayload::StopProfile { profile_id } => {
            launcher
                .stop(&profile_id)
                .await
                .map_err(|e| e.to_string())?;
            Ok(serde_json::json!({ "stopped": true, "profile_id": profile_id }))
        }
    }
}
