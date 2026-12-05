//! `HarnessCoordinator` — orchestrates the 4-tier fallback stack (`Tier 1 GrokBuild`
//! -> `Tier 2 ExternalAcp` -> `Tier 3 MinimalBuiltin`), exclusive `SessionHub`
//! writer leases, `TaskEvent` SSE emission, and journaled mid-flight failover.

use super::config::{HarnessConfig, HarnessConfigInput, HarnessConfigView};
use super::copilot::{expand_mentions, render_workspace_agents_md};
use super::driver::{
    HarnessControl, HarnessDriver, HarnessError, HarnessEvent, HarnessKind, HarnessOutcome,
    HarnessPlanStep, HarnessRunContext,
};
use super::engine::{
    clear_workspace_grok_auth, ensure_grok_auth_home, grok_auth_file, grok_auth_home,
    inspect_grok_auth_on_disk, inspect_harness_status, prepare_profile_workspace,
    GrokAuthFlowState, GrokAuthStatusView, HarnessEngine, HarnessStatusView,
};
use super::external_acp::ExternalAcpDriver;
use super::grok_acp::GrokBuildAcpDriver;
use super::minimal_builtin::MinimalBuiltinDriver;
use super::types::{
    overlay_refusal_message, ActionRisk, AgentConfigHealth, AgentError, AgentMirrorFrameView,
    PendingApproval, ResumeTaskRequest, RunnerUsageTotals, StepRecord, StepTokenUsage, TaskEvent,
    TaskId, TaskSpec, TaskState, TaskUsageView, TaskView, VisionClipSpec, MAX_STEPS_CAP,
};
use crate::autofill::{AutofillCoordinator, RedactionShield};
use crate::batches::BatchCoordinator;
use crate::cloud_sync::CloudSyncCoordinator;
use crate::launch::Launcher;
use crate::proofs::{ClosureTier, HumanGateView};
use crate::service::Service;
use crate::sessions::{
    ActionJournalEntry, SessionExpirePolicy, SessionHub, SessionObserveRequest, SessionOpenSpec,
};
use hollow_core::{ProfileHarness, ProfileId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use time::OffsetDateTime;
use tokio::sync::{broadcast, mpsc, Mutex, Notify};

pub const MAX_CONCURRENT_HARNESS_TASKS: usize = 8;

struct ActiveSlotGuard(Arc<AtomicUsize>);

impl Drop for ActiveSlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default, Clone)]
struct UsageAtomics {
    prompt_tokens: Arc<AtomicU64>,
    completion_tokens: Arc<AtomicU64>,
    cost_micros_usd: Arc<AtomicU64>,
    completed_tasks: Arc<AtomicU64>,
    failed_tasks: Arc<AtomicU64>,
}

impl UsageAtomics {
    fn record(&self, prompt: u64, completion: u64, cost_usd: f64) {
        self.prompt_tokens.fetch_add(prompt, Ordering::Relaxed);
        self.completion_tokens
            .fetch_add(completion, Ordering::Relaxed);
        let micros = (cost_usd.max(0.0) * 1_000_000.0).round() as u64;
        if micros > 0 {
            self.cost_micros_usd.fetch_add(micros, Ordering::Relaxed);
        }
    }

    fn snapshot(&self) -> RunnerUsageTotals {
        let p = self.prompt_tokens.load(Ordering::Relaxed);
        let c = self.completion_tokens.load(Ordering::Relaxed);
        let micros = self.cost_micros_usd.load(Ordering::Relaxed);
        RunnerUsageTotals {
            total_prompt_tokens: p,
            total_completion_tokens: c,
            total_tokens: p.saturating_add(c),
            estimated_cost_usd: micros as f64 / 1_000_000.0,
            completed_tasks: self.completed_tasks.load(Ordering::Relaxed),
            failed_tasks: self.failed_tasks.load(Ordering::Relaxed),
        }
    }
}

struct ManagedHarnessTask {
    id: TaskId,
    profile_id: ProfileId,
    task: String,
    initial_url: Option<String>,
    output_schema: Option<serde_json::Value>,
    webhook_url: Option<String>,
    record_flight_frames: bool,
    idempotency_key: Option<String>,
    closure_tier: ClosureTier,
    spec_json: String,
    inner: Mutex<ManagedTaskInner>,
    control_tx: Mutex<Option<mpsc::Sender<HarnessControl>>>,
    gate_notify: Notify,
    cancelled: AtomicBool,
    events: broadcast::Sender<TaskEvent>,
    global_events: broadcast::Sender<TaskEvent>,
    service: Arc<Service>,
}

struct ManagedTaskInner {
    state: TaskState,
    max_steps: u32,
    steps: Vec<StepRecord>,
    plan_steps: Vec<HarnessPlanStep>,
    result: Option<String>,
    structured_result: Option<serde_json::Value>,
    error: Option<String>,
    failure_kind: Option<String>,
    usage: TaskUsageView,
    human_gate: Option<HumanGateView>,
    pending_approval: Option<PendingApproval>,
    failover_gate_approved: Option<bool>,
    auto_approve: bool,
    headless: bool,
    phase: Option<String>,
    live_screenshot: Option<String>,
    compiled_steps: Vec<crate::playbooks::PlaybookStep>,
    compiled_params: Vec<crate::playbooks::PlaybookParameter>,
    active_tier: Option<HarnessKind>,
    event_seq: u64,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl ManagedHarnessTask {
    fn emit(&self, ev: TaskEvent) {
        let _ = self.events.send(ev.clone());
        let _ = self.global_events.send(ev);
    }

    async fn view(&self) -> TaskView {
        let inner = self.inner.lock().await;
        TaskView {
            id: self.id,
            profile_id: self.profile_id,
            state: inner.state,
            task: self.task.clone(),
            max_steps: inner.max_steps,
            steps: inner.steps.clone(),
            result: inner.result.clone(),
            error: inner.error.clone(),
            error_class: inner.failure_kind.clone(),
            error_message: inner.error.clone(),
            failure_kind: inner.failure_kind.clone(),
            usage: inner.usage,
            idempotency_key: self.idempotency_key.clone(),
            closure_tier: self.closure_tier,
            human_gate: inner.human_gate.clone(),
            proof_results: Vec::new(),
            phase: inner.phase.clone(),
            live_screenshot: inner.live_screenshot.clone(),
            control: None,
            pending_approval: inner.pending_approval.clone(),
            auto_approve: inner.auto_approve,
            headless: inner.headless,
            output_format: Some("text".into()),
            structured_result: inner.structured_result.clone(),
            workspace: None,
            active_harness_tier: inner.active_tier.map(|t| t.as_str().to_string()),
            plan_steps: inner.plan_steps.clone(),
            created_at: inner.created_at,
            updated_at: inner.updated_at,
        }
    }

    async fn persist(&self, inner: &ManagedTaskInner) {
        let fmt = &time::format_description::well_known::Rfc3339;
        let row = hollow_store::StoredTaskRow {
            id: self.id.to_string(),
            profile_id: self.profile_id,
            batch_id: None,
            playbook_id: None,
            idempotency_key: self.idempotency_key.clone(),
            state: inner.state.as_str().to_string(),
            task: self.task.clone(),
            spec_json: self.spec_json.clone(),
            closure_tier: self.closure_tier.as_str().to_string(),
            human_gate_json: inner
                .human_gate
                .as_ref()
                .and_then(|g| serde_json::to_string(g).ok()),
            proof_results_json: "[]".into(),
            result: inner.result.clone(),
            error: inner.error.clone(),
            created_at: inner.created_at.format(fmt).unwrap_or_default(),
            updated_at: inner.updated_at.format(fmt).unwrap_or_default(),
        };
        let _ = self.service.upsert_task_journal(&row).await;
    }
}

#[derive(Default)]
struct ActiveGrokLogin {
    generation: u64,
    status: Option<GrokAuthStatusView>,
    abort_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

/// Primary coordinator managing all 4 automation tiers, task state, and session failover.
pub struct HarnessCoordinator {
    launcher: Arc<Launcher>,
    service: Arc<Service>,
    data_root: PathBuf,
    sessions: Arc<SessionHub>,
    batches: Arc<BatchCoordinator>,
    cloud_sync: Arc<CloudSyncCoordinator>,
    autofill: Arc<AutofillCoordinator>,
    tasks: Arc<Mutex<HashMap<TaskId, Arc<ManagedHarnessTask>>>>,
    global_events: broadcast::Sender<TaskEvent>,
    active_slots: Arc<AtomicUsize>,
    usage_totals: UsageAtomics,
    api_loopback_url: Mutex<Option<String>>,
    worker_token: Mutex<Option<String>>,
    grok_login: Arc<Mutex<ActiveGrokLogin>>,
    tier1_driver: Arc<dyn HarnessDriver>,
    tier2_driver: Arc<dyn HarnessDriver>,
    tier3_driver: Arc<dyn HarnessDriver>,
}

impl HarnessCoordinator {
    pub fn new(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: impl Into<PathBuf>,
    ) -> Self {
        let root_buf: PathBuf = data_root.into();
        let sessions = Arc::new(SessionHub::new(launcher.clone(), service.clone()));
        let batches = Arc::new(BatchCoordinator::new(service.clone(), launcher.clone()));
        let cloud_sync = Arc::new(CloudSyncCoordinator::new(service.clone(), root_buf.clone()));
        let autofill = Arc::new(AutofillCoordinator::new(
            service.clone(),
            launcher.clone(),
            root_buf.clone(),
            RedactionShield::new(),
        ));
        let (global_events, _) = broadcast::channel(256);
        Self {
            launcher,
            service,
            data_root: root_buf,
            sessions,
            batches,
            cloud_sync,
            autofill,
            tasks: Arc::new(Mutex::new(HashMap::new())),
            global_events,
            active_slots: Arc::new(AtomicUsize::new(0)),
            usage_totals: UsageAtomics::default(),
            api_loopback_url: Mutex::new(None),
            worker_token: Mutex::new(None),
            grok_login: Arc::new(Mutex::new(ActiveGrokLogin::default())),
            tier1_driver: Arc::new(GrokBuildAcpDriver::new()),
            tier2_driver: Arc::new(ExternalAcpDriver::new()),
            tier3_driver: Arc::new(MinimalBuiltinDriver::new()),
        }
    }

    pub fn new_arc(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: impl Into<PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self::new(launcher, service, data_root))
    }

    pub fn harness(self: &Arc<Self>) -> &Arc<Self> {
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_drivers(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: PathBuf,
        sessions: Arc<SessionHub>,
        cloud_sync: Arc<CloudSyncCoordinator>,
        autofill: Arc<AutofillCoordinator>,
        tier1_driver: Arc<dyn HarnessDriver>,
        tier2_driver: Arc<dyn HarnessDriver>,
        tier3_driver: Arc<dyn HarnessDriver>,
    ) -> Arc<Self> {
        let batches = Arc::new(BatchCoordinator::new(service.clone(), launcher.clone()));
        Self::with_drivers_and_batches(
            launcher,
            service,
            data_root,
            sessions,
            batches,
            cloud_sync,
            autofill,
            tier1_driver,
            tier2_driver,
            tier3_driver,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_drivers_and_batches(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: PathBuf,
        sessions: Arc<SessionHub>,
        batches: Arc<BatchCoordinator>,
        cloud_sync: Arc<CloudSyncCoordinator>,
        autofill: Arc<AutofillCoordinator>,
        tier1_driver: Arc<dyn HarnessDriver>,
        tier2_driver: Arc<dyn HarnessDriver>,
        tier3_driver: Arc<dyn HarnessDriver>,
    ) -> Arc<Self> {
        let (global_events, _) = broadcast::channel(256);
        Arc::new(Self {
            launcher,
            service,
            data_root,
            sessions,
            batches,
            cloud_sync,
            autofill,
            tasks: Arc::new(Mutex::new(HashMap::new())),
            global_events,
            active_slots: Arc::new(AtomicUsize::new(0)),
            usage_totals: UsageAtomics::default(),
            api_loopback_url: Mutex::new(None),
            worker_token: Mutex::new(None),
            grok_login: Arc::new(Mutex::new(ActiveGrokLogin::default())),
            tier1_driver,
            tier2_driver,
            tier3_driver,
        })
    }

    pub fn sessions(&self) -> &Arc<SessionHub> {
        &self.sessions
    }

    pub fn batches(&self) -> &Arc<BatchCoordinator> {
        &self.batches
    }

    pub fn active_task_count(&self) -> usize {
        self.active_slots.load(Ordering::Relaxed)
    }

    pub fn max_concurrent_tasks(&self) -> usize {
        MAX_CONCURRENT_HARNESS_TASKS
    }

    pub fn serve_overlay_runs(
        self: Arc<Self>,
        mut runs: tokio::sync::mpsc::UnboundedReceiver<hollow_gateway::OverlayRun>,
    ) {
        tokio::spawn(async move {
            while let Some(run) = runs.recv().await {
                let outcome = self
                    .start(
                        run.profile,
                        TaskSpec {
                            task: run.task,
                            url: run.url,
                            ..Default::default()
                        },
                    )
                    .await
                    .map(|_| "Started. The steps appear in Hollow, on the Agent tab.".to_string())
                    .map_err(|e| overlay_refusal_message(&e));
                let _ = run.reply.send(outcome);
            }
        });
    }

    pub fn serve_copilot_events(
        self: Arc<Self>,
        mut rx: tokio::sync::mpsc::UnboundedReceiver<hollow_gateway::CopilotEnvelope>,
    ) {
        tokio::spawn(async move {
            while let Some(env) = rx.recv().await {
                match env.command {
                    hollow_gateway::CopilotCommand::StartTask {
                        task,
                        url,
                        selected_text,
                        scope_selector,
                        pinned_locator,
                        vision_clip,
                    } => {
                        let spec = TaskSpec {
                            task,
                            url: url.or(env.page_url),
                            selected_text,
                            scope_selector,
                            pinned_locator,
                            vision_clip: vision_clip.map(|c| VisionClipSpec {
                                x: c.x,
                                y: c.y,
                                width: c.width,
                                height: c.height,
                            }),
                            ..Default::default()
                        };
                        let _ = self.start(env.profile_id, spec).await;
                    }
                    hollow_gateway::CopilotCommand::ResumeTask {
                        task_id,
                        operator_note,
                    } => {
                        if let Ok(uid) = uuid::Uuid::parse_str(&task_id) {
                            let _ = self
                                .resume(
                                    &TaskId::from(uid),
                                    ResumeTaskRequest {
                                        operator_note,
                                        ..Default::default()
                                    },
                                )
                                .await;
                        }
                    }
                    hollow_gateway::CopilotCommand::CancelTask { task_id } => {
                        if let Ok(uid) = uuid::Uuid::parse_str(&task_id) {
                            let _ = self.cancel(&TaskId::from(uid)).await;
                        }
                    }
                    hollow_gateway::CopilotCommand::SaveRecordedPlaybook { name, steps }
                        if !steps.is_empty() =>
                    {
                        let input = crate::playbooks::compile_recorded_playbook(name, steps);
                        let _ = self.service.create_playbook(input).await;
                    }
                    _ => {}
                }
            }
        });
    }

    pub fn cloud_sync(&self) -> &Arc<CloudSyncCoordinator> {
        &self.cloud_sync
    }

    pub fn autofill(&self) -> &Arc<AutofillCoordinator> {
        &self.autofill
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    pub async fn bind_worker_endpoint(&self, loopback_url: String, bearer_token: String) {
        *self.api_loopback_url.lock().await = Some(loopback_url);
        *self.worker_token.lock().await = Some(bearer_token);
    }

    /// Redacted external configuration view (`GET /agent/config` and `get_agent_config`).
    pub fn config(&self) -> HarnessConfigView {
        self.raw_config().view()
    }

    /// Unsealed internal configuration for runtime execution.
    pub fn raw_config(&self) -> HarnessConfig {
        HarnessConfig::load_sealed(&self.data_root, self.service.secret_box())
    }

    pub async fn set_config(
        &self,
        input: HarnessConfigInput,
    ) -> Result<HarnessConfigView, AgentError> {
        let mut cfg = HarnessConfig::load_file_sealed(&self.data_root, self.service.secret_box());
        input.apply_to(&mut cfg).map_err(AgentError::BadRequest)?;
        cfg.save_sealed(&self.data_root, self.service.secret_box())
            .map_err(|e| AgentError::ConfigStore(e.to_string()))?;
        Ok(cfg.view())
    }

    pub async fn probe_config_health(&self) -> AgentConfigHealth {
        self.health().await
    }

    pub async fn status(&self) -> HarnessStatusView {
        let cfg = self.raw_config();
        let mut view = inspect_harness_status(
            &self.data_root,
            cfg.default_harness,
            cfg.external_acp_preset,
            cfg.external_acp_command.as_deref(),
        )
        .await;
        view.grok_auth = self.grok_auth_status().await;
        view
    }

    /// Returns the live or persisted Grok xAI OAuth sign-in status.
    pub async fn grok_auth_status(&self) -> GrokAuthStatusView {
        let guard = self.grok_login.lock().await;
        if let Some(ref flow) = guard.status {
            if flow.state == GrokAuthFlowState::AwaitingBrowser {
                return flow.clone();
            }
        }
        let disk = inspect_grok_auth_on_disk(&self.data_root);
        if disk.signed_in {
            return disk;
        }
        if let Some(ref flow) = guard.status {
            return flow.clone();
        }
        disk
    }

    /// Starts an interactive Grok xAI sign-in (`"oauth"` loopback PKCE or `"device_code"`),
    /// returning the browser verification URL (and optional device code) while watching
    /// completion in the background.
    pub async fn start_grok_login(
        self: &Arc<Self>,
        mode: Option<&str>,
    ) -> Result<GrokAuthStatusView, String> {
        let engine = HarnessEngine::discover(&self.data_root)
            .map_err(|e| format!("Install Grok Build first before signing in with xAI ({e})"))?;
        let auth_home = ensure_grok_auth_home(&self.data_root)
            .map_err(|e| format!("could not create grok-auth directory: {e}"))?;

        let is_device = matches!(
            mode.unwrap_or("oauth").trim().to_ascii_lowercase().as_str(),
            "device" | "device_code" | "device-auth"
        );
        let method_name = if is_device { "device_code" } else { "oauth" }.to_string();
        let flag = if is_device {
            "--device-auth"
        } else {
            "--oauth"
        };

        let mut cmd = tokio::process::Command::new(&engine.binary);
        cmd.arg("login")
            .arg(flag)
            .current_dir(&auth_home)
            .env("HOME", &auth_home)
            .env("BROWSER", "/usr/bin/true")
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to launch `grok login`: {e}"))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (line_tx, mut line_rx) = mpsc::channel::<String>(32);

        if let Some(out) = stdout {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if tx.send(l).await.is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = stderr {
            let tx = line_tx.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if tx.send(l).await.is_err() {
                        break;
                    }
                }
            });
        }
        drop(line_tx);

        let mut captured_url: Option<String> = None;
        let mut captured_code: Option<String> = None;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(3_500);

        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout_at(deadline, line_rx.recv()).await {
                Ok(Some(raw_line)) => {
                    let clean = strip_ansi_codes(&raw_line);
                    if captured_url.is_none() {
                        if let Some(u) = extract_https_url(&clean) {
                            if captured_code.is_none() {
                                captured_code = extract_user_code_param(&u);
                            }
                            captured_url = Some(u);
                        }
                    }
                    if is_device && captured_code.is_none() {
                        captured_code = extract_standalone_device_code(&clean);
                    }
                    if captured_url.is_some() && (!is_device || captured_code.is_some()) {
                        break;
                    }
                }
                _ => break,
            }
        }

        let initial_status = GrokAuthStatusView {
            signed_in: false,
            state: GrokAuthFlowState::AwaitingBrowser,
            method: Some(method_name),
            auth_url: captured_url,
            user_code: captured_code,
            account_label: None,
            error: None,
        };

        let (abort_tx, mut abort_rx) = tokio::sync::oneshot::channel::<()>();
        let generation = {
            let mut guard = self.grok_login.lock().await;
            if let Some(prev_abort) = guard.abort_tx.take() {
                let _ = prev_abort.send(());
            }
            guard.generation = guard.generation.wrapping_add(1);
            guard.status = Some(initial_status.clone());
            guard.abort_tx = Some(abort_tx);
            guard.generation
        };

        let coord = self.clone();
        tokio::spawn(async move {
            // Keep draining output lines so child's stderr pipe never blocks.
            let drain_handle = tokio::spawn(async move {
                let mut tail = Vec::<String>::new();
                while let Some(l) = line_rx.recv().await {
                    let c = strip_ansi_codes(&l).trim().to_string();
                    if !c.is_empty() {
                        if tail.len() >= 6 {
                            tail.remove(0);
                        }
                        tail.push(c);
                    }
                }
                tail
            });

            let wait_res = tokio::select! {
                _ = &mut abort_rx => {
                    let _ = child.kill().await;
                    return;
                }
                _ = tokio::time::sleep(Duration::from_secs(300)) => {
                    let _ = child.kill().await;
                    Err("Grok sign-in timed out after 5 minutes.".to_string())
                }
                status = child.wait() => {
                    match status {
                        Ok(s) if s.success() => Ok(()),
                        Ok(s) => Err(format!("grok login exited with {s}")),
                        Err(e) => Err(format!("grok login failed: {e}")),
                    }
                }
            };

            let tail = drain_handle.await.unwrap_or_default();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let auth_path = grok_auth_file(&coord.data_root);
                if auth_path.is_file() {
                    let _ = std::fs::set_permissions(
                        &auth_path,
                        std::fs::Permissions::from_mode(0o600),
                    );
                }
            }

            let disk = inspect_grok_auth_on_disk(&coord.data_root);
            let mut guard = coord.grok_login.lock().await;
            if guard.generation != generation {
                return;
            }
            guard.abort_tx = None;

            if wait_res.is_ok() && disk.signed_in {
                guard.status = None;
                drop(guard);
                // Enable xAI login automatically so subsequent tasks use Grok 4.6 out of the box.
                let mut cfg =
                    HarnessConfig::load_file_sealed(&coord.data_root, coord.service.secret_box());
                cfg.use_grok_login = true;
                let _ = cfg.save_sealed(&coord.data_root, coord.service.secret_box());
                let _ = coord.global_events.send(TaskEvent {
                    seq: 0,
                    task_id: TaskId::from(uuid::Uuid::nil()),
                    kind: "grok_auth_changed".into(),
                    state: TaskState::Done,
                    step_index: None,
                    detail: Some("Signed in with Grok".into()),
                    timestamp: hollow_store::now_rfc3339(),
                });
            } else {
                let err_detail = match wait_res {
                    Err(msg) => {
                        if let Some(last) = tail.last() {
                            format!("{msg}: {last}")
                        } else {
                            msg
                        }
                    }
                    Ok(()) => "Sign-in finished without saving credentials.".into(),
                };
                guard.status = Some(GrokAuthStatusView {
                    signed_in: false,
                    state: GrokAuthFlowState::Failed,
                    method: None,
                    auth_url: None,
                    user_code: None,
                    account_label: None,
                    error: Some(err_detail),
                });
            }
        });

        Ok(initial_status)
    }

    /// Cancels any active sign-in flow and clears cached Grok xAI OAuth credentials
    /// from `<data_root>/grok-auth` and all profile workspaces.
    pub async fn logout_grok(&self) -> Result<GrokAuthStatusView, String> {
        {
            let mut guard = self.grok_login.lock().await;
            guard.generation = guard.generation.wrapping_add(1);
            if let Some(abort) = guard.abort_tx.take() {
                let _ = abort.send(());
            }
            guard.status = None;
        }

        let auth_home = grok_auth_home(&self.data_root);
        if auth_home.exists() {
            if let Ok(engine) = HarnessEngine::discover(&self.data_root) {
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    tokio::process::Command::new(&engine.binary)
                        .arg("logout")
                        .current_dir(&auth_home)
                        .env("HOME", &auth_home)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .output(),
                )
                .await;
            }
        }
        let _ = std::fs::remove_file(grok_auth_file(&self.data_root));
        let _ = std::fs::remove_file(auth_home.join(".grok/auth.json.lock"));

        if let Ok(entries) = std::fs::read_dir(self.data_root.join("profiles")) {
            for entry in entries.flatten() {
                clear_workspace_grok_auth(&entry.path().join("grok_workspace/.grok"));
            }
        }

        let mut cfg = HarnessConfig::load_file_sealed(&self.data_root, self.service.secret_box());
        if cfg.use_grok_login {
            cfg.use_grok_login = false;
            let _ = cfg.save_sealed(&self.data_root, self.service.secret_box());
        }

        Ok(GrokAuthStatusView::default())
    }

    /// Runs `scripts/fetch-harness.sh` on demand to install/update the pinned Grok Build binary.
    pub async fn install_grok_build(
        &self,
        version: Option<&str>,
    ) -> Result<HarnessStatusView, String> {
        let script = resolve_fetch_harness_script(&self.data_root)
            .ok_or_else(|| "fetch-harness.sh script not found".to_string())?;
        let mut cmd = tokio::process::Command::new(&script);
        cmd.env("HOLLOW_DATA_DIR", &self.data_root);
        if let Some(v) = version.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg(v);
        }
        let out = cmd
            .output()
            .await
            .map_err(|e| format!("failed to launch {}: {e}", script.display()))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("Grok Build install failed: {}", stderr.trim()));
        }
        Ok(self.status().await)
    }

    pub async fn health(&self) -> AgentConfigHealth {
        let cfg = self.raw_config();
        let grok_signed_in = inspect_grok_auth_on_disk(&self.data_root).signed_in;
        if cfg.should_use_grok_oauth(grok_signed_in) {
            return AgentConfigHealth {
                reachable: true,
                configured: true,
                base_url: "https://grok.com (xAI OAuth)".into(),
                model: cfg.effective_grok_model().to_string(),
                status_code: Some(200),
                latency_ms: 1,
                error: None,
            };
        }
        if !cfg.has_model() {
            return AgentConfigHealth {
                reachable: false,
                configured: false,
                base_url: cfg.base_url,
                model: cfg.model,
                status_code: None,
                latency_ms: 0,
                error: Some("Model endpoint not configured".into()),
            };
        }
        let started = Instant::now();
        let url = format!("{}/models", cfg.base_url.trim().trim_end_matches('/'));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_default();
        let mut req = client.get(&url);
        if let Some(ref k) = cfg.api_key {
            if !k.trim().is_empty() {
                req = req.bearer_auth(k.trim());
            }
        }
        match req.send().await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                let ok = resp.status().is_success();
                AgentConfigHealth {
                    reachable: ok,
                    configured: true,
                    base_url: cfg.base_url,
                    model: cfg.model,
                    status_code: Some(code),
                    latency_ms: started.elapsed().as_millis() as u64,
                    error: (!ok).then(|| format!("HTTP {code}")),
                }
            }
            Err(e) => AgentConfigHealth {
                reachable: false,
                configured: true,
                base_url: cfg.base_url,
                model: cfg.model,
                status_code: None,
                latency_ms: started.elapsed().as_millis() as u64,
                error: Some(e.to_string()),
            },
        }
    }

    pub fn usage_totals(&self) -> RunnerUsageTotals {
        self.usage_totals.snapshot()
    }

    /// Starts a profile-scoped task on the 4-tier harness stack.
    pub async fn start(
        self: &Arc<Self>,
        profile_id: ProfileId,
        spec: TaskSpec,
    ) -> Result<TaskView, AgentError> {
        let normalized = spec.normalized()?;
        let profile = self
            .service
            .get_profile(&profile_id)
            .await
            .map_err(|_| AgentError::NoSuchProfile)?;
        let cfg = self.raw_config();
        let effective_policy = if profile.harness() != ProfileHarness::Vendored {
            profile.harness()
        } else {
            cfg.default_harness
        };
        let external_acp_ready = matches!(
            effective_policy,
            ProfileHarness::Vendored | ProfileHarness::ExternalAcp
        ) && (!super::engine::discover_external_acp_presets().is_empty()
            || cfg
                .external_acp_command
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty()));
        if !cfg.has_model()
            && super::engine::HarnessEngine::discover(&self.data_root).is_err()
            && !external_acp_ready
        {
            return Err(AgentError::ModelNotConfigured);
        }

        {
            let map = self.tasks.lock().await;
            for existing in map.values() {
                if let Some(ref idem) = normalized.idempotency_key {
                    if existing.idempotency_key.as_deref() == Some(idem.as_str()) {
                        return Ok(existing.view().await);
                    }
                }
                if existing.profile_id == profile_id && existing.inner.lock().await.state.is_live()
                {
                    return Err(AgentError::TaskAlreadyRunning(profile_id.to_string()));
                }
            }
        }

        let current = self.active_slots.fetch_add(1, Ordering::SeqCst);
        if current >= MAX_CONCURRENT_HARNESS_TASKS {
            self.active_slots.fetch_sub(1, Ordering::SeqCst);
            return Err(AgentError::Busy(MAX_CONCURRENT_HARNESS_TASKS));
        }
        let slot_guard = ActiveSlotGuard(self.active_slots.clone());

        let now = OffsetDateTime::now_utc();
        let (tx, _) = broadcast::channel(128);
        let scrubbed_json = serde_json::to_string(&normalized.scrubbed_for_storage())
            .unwrap_or_else(|_| "{}".into());

        let managed = Arc::new(ManagedHarnessTask {
            id: TaskId::from(uuid::Uuid::new_v4()),
            profile_id,
            task: normalized.task.clone(),
            initial_url: normalized.url.clone(),
            output_schema: normalized.effective_output_schema().cloned(),
            webhook_url: normalized.webhook_url.clone(),
            record_flight_frames: normalized.record_flight_frames.unwrap_or(true),
            idempotency_key: normalized.idempotency_key.clone(),
            closure_tier: normalized.closure_tier,
            spec_json: scrubbed_json,
            inner: Mutex::new(ManagedTaskInner {
                state: TaskState::Queued,
                max_steps: normalized.max_steps.unwrap_or(24),
                steps: Vec::new(),
                plan_steps: Vec::new(),
                result: None,
                structured_result: None,
                error: None,
                failure_kind: None,
                usage: TaskUsageView::default(),
                human_gate: None,
                pending_approval: None,
                failover_gate_approved: None,
                auto_approve: normalized.auto_approve,
                headless: normalized.headless.unwrap_or(cfg.default_headless),
                phase: Some("launching".into()),
                live_screenshot: None,
                compiled_steps: Vec::new(),
                compiled_params: Vec::new(),
                active_tier: None,
                event_seq: 0,
                created_at: now,
                updated_at: now,
            }),
            control_tx: Mutex::new(None),
            gate_notify: Notify::new(),
            cancelled: AtomicBool::new(false),
            events: tx,
            global_events: self.global_events.clone(),
            service: self.service.clone(),
        });

        {
            let inner = managed.inner.lock().await;
            managed.persist(&inner).await;
        }
        self.tasks.lock().await.insert(managed.id, managed.clone());

        let initial_view = managed.view().await;
        let coord = self.clone();
        tokio::spawn(async move {
            let _slot = slot_guard;
            coord
                .drive_task(managed, profile, effective_policy, normalized, cfg)
                .await;
        });

        Ok(initial_view)
    }

    /// Testable entry point executing an already-opened `SessionView` across an
    /// explicit driver slice without launching a real browser binary.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_session_across_drivers(
        self: &Arc<Self>,
        profile_id: ProfileId,
        session_id: String,
        initial_lease_id: String,
        prompt: String,
        auto_approve: bool,
        require_plan_review: bool,
        drivers: Vec<Arc<dyn HarnessDriver>>,
    ) -> (
        Arc<ManagedHarnessTaskHandle>,
        tokio::task::JoinHandle<TaskView>,
    ) {
        let now = OffsetDateTime::now_utc();
        let (tx, _) = broadcast::channel(128);
        let cfg = self.raw_config();
        let managed = Arc::new(ManagedHarnessTask {
            id: TaskId::from(uuid::Uuid::new_v4()),
            profile_id,
            task: prompt.clone(),
            initial_url: None,
            output_schema: None,
            webhook_url: None,
            record_flight_frames: false,
            idempotency_key: None,
            closure_tier: ClosureTier::Auto,
            spec_json: "{}".into(),
            inner: Mutex::new(ManagedTaskInner {
                state: TaskState::Running,
                max_steps: 24,
                steps: Vec::new(),
                plan_steps: Vec::new(),
                result: None,
                structured_result: None,
                error: None,
                failure_kind: None,
                usage: TaskUsageView::default(),
                human_gate: None,
                pending_approval: None,
                failover_gate_approved: None,
                auto_approve,
                headless: true,
                phase: Some("launching".into()),
                live_screenshot: None,
                compiled_steps: Vec::new(),
                compiled_params: Vec::new(),
                active_tier: None,
                event_seq: 0,
                created_at: now,
                updated_at: now,
            }),
            control_tx: Mutex::new(None),
            gate_notify: Notify::new(),
            cancelled: AtomicBool::new(false),
            events: tx,
            global_events: self.global_events.clone(),
            service: self.service.clone(),
        });
        self.tasks.lock().await.insert(managed.id, managed.clone());
        let handle = Arc::new(ManagedHarnessTaskHandle {
            id: managed.id,
            coord: self.clone(),
        });
        let coord = self.clone();
        let join = tokio::spawn(async move {
            coord
                .execute_failover_ladder(
                    &managed,
                    &session_id,
                    initial_lease_id,
                    prompt,
                    auto_approve,
                    require_plan_review,
                    &cfg,
                    &drivers,
                )
                .await;
            managed.view().await
        });
        (handle, join)
    }

    async fn drive_task(
        self: &Arc<Self>,
        managed: Arc<ManagedHarnessTask>,
        profile: hollow_core::Profile,
        policy: ProfileHarness,
        spec: TaskSpec,
        cfg: HarnessConfig,
    ) {
        // Materialize per-profile AGENTS.md persona context inside grok_workspace.
        if let Ok(ws) = prepare_profile_workspace(&self.data_root, profile.id) {
            let agents_md = render_workspace_agents_md(
                &profile.name,
                None,
                profile.settings.timezone.as_deref(),
                profile.settings.accept_languages.as_deref(),
            );
            let _ = std::fs::write(ws.root.join("AGENTS.md"), agents_md);
        }

        let mut expanded_prompt = expand_mentions(
            &self.service,
            &self.launcher,
            profile.id,
            &spec.task,
            spec.selected_text.as_deref(),
            spec.pinned_locator.as_deref(),
            spec.scope_selector.as_deref(),
        )
        .await;

        let profile_notes = super::engine::read_profile_agent_notes(&self.data_root, profile.id);
        let trimmed_notes = profile_notes.trim();
        if !trimmed_notes.is_empty()
            && trimmed_notes != super::engine::DEFAULT_PROFILE_GROK_MD.trim()
        {
            expanded_prompt.push_str("\n\n## Profile Persistent Site Notes\n");
            expanded_prompt.push_str(trimmed_notes);
        }

        if let Some(schema) = spec.effective_output_schema() {
            expanded_prompt.push_str(
                "\n\n## Required Structured Output Schema\nReturn your final response as valid JSON matching this JSON Schema:\n```json\n",
            );
            expanded_prompt
                .push_str(&serde_json::to_string_pretty(schema).unwrap_or_else(|_| "{}".into()));
            expanded_prompt.push_str("\n```");
        }

        let open_spec = SessionOpenSpec {
            action_budget: normalized_action_budget(&spec),
            lease_ttl_secs: Some(900),
            on_expire: SessionExpirePolicy::DetachKeepBrowser,
            input_realism: spec.resolved_input_realism(),
            navigation_policy: spec.navigation_policy.clone(),
            themed: crate::launch::pinned_engine_major(self.launcher.data_root()).is_some(),
            record_trace: true,
        };

        let session_view = match self.sessions.open(profile.id, open_spec).await {
            Ok(v) => v,
            Err(e) => {
                self.finish_task(
                    &managed,
                    TaskState::Failed,
                    Some(format!("could not start the browser: {e}")),
                    Some("browser_error"),
                )
                .await;
                return;
            }
        };

        if let Some(ref initial_url) = spec.url {
            let _ = self
                .sessions
                .act_with_lease(
                    &session_view.id,
                    crate::sessions::SessionAction::Navigate {
                        url: initial_url.clone(),
                    },
                    Some(&session_view.lease_id),
                )
                .await;
        }

        let drivers = self.select_driver_chain(policy);
        self.execute_failover_ladder(
            &managed,
            &session_view.id,
            session_view.lease_id.clone(),
            expanded_prompt,
            spec.auto_approve,
            spec.require_action_approval,
            &cfg,
            &drivers,
        )
        .await;

        if let Ok((recorded_steps, recorded_params)) =
            self.sessions.recorded_trace(&session_view.id).await
        {
            if !recorded_steps.is_empty() {
                let mut inner = managed.inner.lock().await;
                inner.compiled_steps = recorded_steps;
                inner.compiled_params = recorded_params;
            }
        }

        let _ = self.sessions.close(&session_view.id, Some(false)).await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_failover_ladder(
        &self,
        managed: &Arc<ManagedHarnessTask>,
        session_id: &str,
        mut lease_id: String,
        base_prompt: String,
        auto_approve: bool,
        require_plan_review: bool,
        cfg: &HarnessConfig,
        drivers: &[Arc<dyn HarnessDriver>],
    ) {
        let mut current_prompt = base_prompt.clone();
        let mut last_error = String::from("No harness drivers configured");
        let mut handoff_resumes: u32 = 0;
        let mut idx: usize = 0;

        while idx < drivers.len() {
            let driver = &drivers[idx];
            if managed.cancelled.load(Ordering::Relaxed) {
                self.finish_task(
                    managed,
                    TaskState::Cancelled,
                    Some("Cancelled".into()),
                    None,
                )
                .await;
                return;
            }

            let tier = driver.kind();
            self.set_task_running_tier(managed, tier).await;

            let (events_tx, mut events_rx) = mpsc::channel::<HarnessEvent>(64);
            let (control_tx, control_rx) = mpsc::channel::<HarnessControl>(16);
            *managed.control_tx.lock().await = Some(control_tx);

            let ctx = HarnessRunContext {
                task_id: managed.id,
                profile_id: managed.profile_id,
                session_id: session_id.to_string(),
                lease_id: lease_id.clone(),
                prompt: current_prompt.clone(),
                max_steps: managed.inner.lock().await.max_steps,
                auto_approve,
                require_plan_review,
                data_root: self.data_root.clone(),
                api_loopback_url: self.api_loopback_url.lock().await.clone(),
                worker_bearer_token: self.worker_token.lock().await.clone(),
                mcp_binary: None,
                config: cfg.clone(),
                sessions: self.sessions.clone(),
            };

            let task_for_pump = managed.clone();
            let cfg_for_pump = cfg.clone();
            let usage_atomics = self.usage_totals.clone();
            let sessions_for_pump = self.sessions.clone();
            let sid_for_pump = session_id.to_string();
            let pump = tokio::spawn(async move {
                while let Some(ev) = events_rx.recv().await {
                    apply_driver_event(
                        &task_for_pump,
                        &cfg_for_pump,
                        &usage_atomics,
                        Some((&sessions_for_pump, sid_for_pump.as_str())),
                        ev,
                    )
                    .await;
                }
            });

            let outcome = driver.run_session(ctx, events_tx, control_rx).await;
            *managed.control_tx.lock().await = None;
            let _ = pump.await;

            match outcome {
                Ok(done) => {
                    // Spec'd 1-turn repair: if an output_schema is configured and the
                    // verdict violates it, re-run exactly one corrective turn on the same
                    // driver/session before failing the task outright.
                    let done = self
                        .repair_verdict_once(
                            driver.as_ref(),
                            managed,
                            session_id,
                            &lease_id,
                            auto_approve,
                            cfg,
                            tier,
                            done,
                        )
                        .await;
                    match done {
                        Ok(final_outcome) => {
                            self.complete_task_verdict(managed, final_outcome).await;
                        }
                        Err(reason) => {
                            self.finish_task(
                                managed,
                                TaskState::Failed,
                                Some(reason),
                                Some("schema_validation_failed"),
                            )
                            .await;
                        }
                    }
                    return;
                }
                Err(HarnessError::Cancelled) => {
                    self.finish_task(
                        managed,
                        TaskState::Cancelled,
                        Some("Cancelled by operator".into()),
                        None,
                    )
                    .await;
                    return;
                }
                Err(HarnessError::Fatal(msg)) => {
                    self.finish_task(
                        managed,
                        TaskState::Failed,
                        Some(msg),
                        Some("provider_error"),
                    )
                    .await;
                    return;
                }
                Err(HarnessError::NotAvailable(reason)) => {
                    last_error = reason.clone();
                    self.emit_tier_transition(
                        managed,
                        "harness_fallback",
                        format!("{} unavailable ({reason})", tier.as_str()),
                    )
                    .await;
                    idx += 1;
                    continue;
                }
                Err(HarnessError::HumanHandoffRequired { kind, reason }) => {
                    if let Ok(fresh_lease) = self.sessions.rotate_lease(session_id).await {
                        lease_id = fresh_lease;
                    }
                    let live_url = self
                        .sessions
                        .observe_with_lease(
                            session_id,
                            SessionObserveRequest {
                                compact_delta: false,
                                ..Default::default()
                            },
                            Some(&lease_id),
                        )
                        .await
                        .ok()
                        .map(|o| o.snapshot.url);

                    match self
                        .await_human_handoff_confirmation(
                            managed,
                            &kind,
                            &reason,
                            live_url.as_deref(),
                        )
                        .await
                    {
                        Some(true) if handoff_resumes < 8 => {
                            handoff_resumes += 1;
                            if let Ok(fresh_lease) = self.sessions.rotate_lease(session_id).await {
                                lease_id = fresh_lease;
                            }
                            let journal =
                                self.sessions.journal(session_id).await.unwrap_or_default();
                            let resumed_url = self
                                .sessions
                                .observe_with_lease(
                                    session_id,
                                    SessionObserveRequest {
                                        compact_delta: false,
                                        ..Default::default()
                                    },
                                    Some(&lease_id),
                                )
                                .await
                                .ok()
                                .map(|o| o.snapshot.url);
                            current_prompt = format_human_handoff_resume_prompt(
                                &base_prompt,
                                &journal,
                                resumed_url.as_deref(),
                            );
                            self.emit_tier_transition(
                                managed,
                                "human_handoff_resumed",
                                format!(
                                    "Operator resumed after {kind}; continuing on {}",
                                    tier.as_str()
                                ),
                            )
                            .await;
                            continue;
                        }
                        Some(false) if idx + 1 < drivers.len() => {
                            last_error = reason.clone();
                            let journal =
                                self.sessions.journal(session_id).await.unwrap_or_default();
                            current_prompt = format_failover_resume_prompt(
                                &base_prompt,
                                &journal,
                                live_url.as_deref(),
                            );
                            idx += 1;
                            continue;
                        }
                        _ => {
                            self.finish_task(
                                managed,
                                TaskState::Cancelled,
                                Some("Stopped during operator verification handoff".into()),
                                None,
                            )
                            .await;
                            return;
                        }
                    }
                }
                Err(HarnessError::RecoverableCrash { reason }) => {
                    last_error = reason.clone();
                    // 1. Always revoke the dead child's session lease immediately!
                    if let Ok(fresh_lease) = self.sessions.rotate_lease(session_id).await {
                        lease_id = fresh_lease;
                    }

                    let has_next_tier = idx + 1 < drivers.len();
                    if !has_next_tier {
                        break;
                    }

                    // 2. Inspect ActionJournal for HighStakesCommit steps!
                    let journal = self.sessions.journal(session_id).await.unwrap_or_default();
                    let high_stakes = self
                        .sessions
                        .has_high_stakes_action(session_id)
                        .await
                        .unwrap_or(false);

                    if high_stakes && !auto_approve {
                        let summary = format_journal_digest(&journal);
                        let approved = self
                            .await_failover_human_confirmation(managed, &reason, &summary)
                            .await;
                        if !approved {
                            self.finish_task(
                                managed,
                                TaskState::Cancelled,
                                Some("Stopped after high-stakes failover check".into()),
                                None,
                            )
                            .await;
                            return;
                        }
                    }

                    // 3. Reconstruct live URL + ActionJournal resume digest for the fallback tier!
                    let live_url = self
                        .sessions
                        .observe_with_lease(
                            session_id,
                            SessionObserveRequest {
                                compact_delta: false,
                                ..Default::default()
                            },
                            Some(&lease_id),
                        )
                        .await
                        .ok()
                        .map(|o| o.snapshot.url);

                    current_prompt =
                        format_failover_resume_prompt(&base_prompt, &journal, live_url.as_deref());
                    self.emit_tier_transition(
                        managed,
                        "harness_failover",
                        format!(
                            "{} exited ({reason}); rotated session lease and resuming with {} journaled step(s)",
                            tier.as_str(),
                            journal.len()
                        ),
                    )
                    .await;
                    idx += 1;
                }
            }
        }

        self.finish_task(
            managed,
            TaskState::Failed,
            Some(last_error),
            Some("provider_error"),
        )
        .await;
    }

    fn select_driver_chain(&self, policy: ProfileHarness) -> Vec<Arc<dyn HarnessDriver>> {
        match policy {
            ProfileHarness::Vendored => vec![
                self.tier1_driver.clone(),
                self.tier2_driver.clone(),
                self.tier3_driver.clone(),
            ],
            ProfileHarness::GrokStrict => vec![self.tier1_driver.clone()],
            ProfileHarness::ExternalAcp => {
                vec![self.tier2_driver.clone(), self.tier3_driver.clone()]
            }
            ProfileHarness::MinimalBuiltin => vec![self.tier3_driver.clone()],
        }
    }

    async fn await_failover_human_confirmation(
        &self,
        managed: &Arc<ManagedHarnessTask>,
        crash_reason: &str,
        journal_summary: &str,
    ) -> bool {
        {
            let mut inner = managed.inner.lock().await;
            inner.state = TaskState::AwaitingHuman;
            inner.phase = Some("needs_you".into());
            inner.failover_gate_approved = None;
            let msg = format!(
                "Harness exited ({crash_reason}) after a high-stakes browser action. Confirm before resuming on fallback tier:\n{journal_summary}"
            );
            let now_str = hollow_store::now_rfc3339();
            inner.human_gate = Some(HumanGateView {
                kind: "consequential_action".into(),
                reason: msg.clone(),
                observed_url: String::new(),
                triggered_at: now_str.clone(),
                lease_expires_at: now_str,
                timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
            });
            inner.pending_approval = Some(PendingApproval {
                risk: ActionRisk::Submit,
                label: "Confirm failover resume after high-stakes step".into(),
                url: String::new(),
            });
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            managed.emit(TaskEvent {
                seq: inner.event_seq,
                task_id: managed.id,
                kind: "failover_gate_requested".into(),
                state: TaskState::AwaitingHuman,
                step_index: None,
                detail: Some(msg),
                timestamp: hollow_store::now_rfc3339(),
            });
            managed.persist(&inner).await;
        }

        loop {
            managed.gate_notify.notified().await;
            if managed.cancelled.load(Ordering::Relaxed) {
                return false;
            }
            let mut inner = managed.inner.lock().await;
            if let Some(decision) = inner.failover_gate_approved.take() {
                inner.human_gate = None;
                inner.pending_approval = None;
                return decision;
            }
        }
    }

    async fn await_human_handoff_confirmation(
        &self,
        managed: &Arc<ManagedHarnessTask>,
        kind: &str,
        reason: &str,
        observed_url: Option<&str>,
    ) -> Option<bool> {
        {
            let mut inner = managed.inner.lock().await;
            inner.state = TaskState::AwaitingHuman;
            inner.phase = Some("needs_you".into());
            inner.failover_gate_approved = None;
            let url_str = observed_url.unwrap_or("").to_string();
            let now_str = hollow_store::now_rfc3339();
            inner.human_gate = Some(HumanGateView {
                kind: kind.to_string(),
                reason: reason.to_string(),
                observed_url: url_str.clone(),
                triggered_at: now_str.clone(),
                lease_expires_at: now_str,
                timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
            });
            inner.pending_approval = Some(PendingApproval {
                risk: ActionRisk::Submit,
                label: "Complete verification in browser, then Resume".into(),
                url: url_str,
            });
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            managed.emit(TaskEvent {
                seq: inner.event_seq,
                task_id: managed.id,
                kind: "gate_requested".into(),
                state: TaskState::AwaitingHuman,
                step_index: None,
                detail: Some(reason.to_string()),
                timestamp: hollow_store::now_rfc3339(),
            });
            managed.persist(&inner).await;
        }

        loop {
            managed.gate_notify.notified().await;
            if managed.cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let mut inner = managed.inner.lock().await;
            if let Some(decision) = inner.failover_gate_approved.take() {
                inner.human_gate = None;
                inner.pending_approval = None;
                return Some(decision);
            }
        }
    }

    async fn set_task_running_tier(&self, managed: &Arc<ManagedHarnessTask>, tier: HarnessKind) {
        let mut inner = managed.inner.lock().await;
        inner.state = TaskState::Running;
        inner.active_tier = Some(tier);
        inner.phase = Some("thinking".into());
        inner.updated_at = OffsetDateTime::now_utc();
        inner.event_seq += 1;
        managed.emit(TaskEvent {
            seq: inner.event_seq,
            task_id: managed.id,
            kind: "tier_selected".into(),
            state: TaskState::Running,
            step_index: None,
            detail: Some(tier.as_str().to_string()),
            timestamp: hollow_store::now_rfc3339(),
        });
        managed.persist(&inner).await;
    }

    /// Validates a completed verdict against the task's `output_schema` and, on violation,
    /// re-runs exactly **one** corrective turn on the same driver and session. Returns the
    /// (possibly repaired) outcome, or the failure reason if the repair turn also misses.
    ///
    /// A task with no configured schema, or one whose verdict already validates, short-circuits
    /// and is returned unchanged so the happy path costs nothing extra.
    #[allow(clippy::too_many_arguments)]
    async fn repair_verdict_once(
        &self,
        driver: &dyn HarnessDriver,
        managed: &Arc<ManagedHarnessTask>,
        session_id: &str,
        lease_id: &str,
        auto_approve: bool,
        cfg: &HarnessConfig,
        tier: HarnessKind,
        done: HarnessOutcome,
    ) -> Result<HarnessOutcome, String> {
        let Some(ref schema) = managed.output_schema else {
            return Ok(done);
        };

        // First pass: does the verdict already satisfy the schema?
        let first_violation = match done
            .structured_result
            .clone()
            .or_else(|| super::types::extract_json_value_from_text(&done.final_text))
        {
            None => Some(
                "output_schema required valid JSON, but the agent response contained no JSON \
                 object/array"
                    .to_string(),
            ),
            Some(val) => super::types::validate_json_against_schema(&val, schema).err(),
        };
        let Some(violation) = first_violation else {
            return Ok(done);
        };

        // One corrective turn, directed at the specific violation we observed.
        self.emit_tier_transition(
            managed,
            "schema_repair",
            format!(
                "{} verdict violated output_schema; requesting 1-turn repair",
                tier.as_str()
            ),
        )
        .await;

        let repair_prompt = format!(
            "Your previous answer did not satisfy the required output_schema.\n\
             Violation: {violation}\n\
             Schema: {schema}\n\
             Reply with ONLY a corrected JSON value that validates against that schema. \
             No prose, no markdown fences."
        );

        let (events_tx, mut events_rx) = mpsc::channel::<HarnessEvent>(64);
        let (control_tx, control_rx) = mpsc::channel::<HarnessControl>(16);
        *managed.control_tx.lock().await = Some(control_tx);

        let ctx = HarnessRunContext {
            task_id: managed.id,
            profile_id: managed.profile_id,
            session_id: session_id.to_string(),
            lease_id: lease_id.to_string(),
            prompt: repair_prompt,
            max_steps: 1,
            auto_approve,
            require_plan_review: false,
            data_root: self.data_root.clone(),
            api_loopback_url: self.api_loopback_url.lock().await.clone(),
            worker_bearer_token: self.worker_token.lock().await.clone(),
            mcp_binary: None,
            config: cfg.clone(),
            sessions: self.sessions.clone(),
        };

        let task_for_pump = managed.clone();
        let cfg_for_pump = cfg.clone();
        let usage_atomics = self.usage_totals.clone();
        let sessions_for_pump = self.sessions.clone();
        let sid_for_pump = session_id.to_string();
        let pump = tokio::spawn(async move {
            while let Some(ev) = events_rx.recv().await {
                apply_driver_event(
                    &task_for_pump,
                    &cfg_for_pump,
                    &usage_atomics,
                    Some((&sessions_for_pump, sid_for_pump.as_str())),
                    ev,
                )
                .await;
            }
        });

        let repaired = driver.run_session(ctx, events_tx, control_rx).await;
        *managed.control_tx.lock().await = None;
        let _ = pump.await;

        let repaired = match repaired {
            Ok(r) => r,
            Err(HarnessError::Cancelled) => return Err("Cancelled during schema repair".into()),
            Err(e) => return Err(format!("output_schema repair turn failed: {e}")),
        };

        // Second pass: the repair turn must validate, or the task genuinely fails.
        match repaired
            .structured_result
            .clone()
            .or_else(|| super::types::extract_json_value_from_text(&repaired.final_text))
        {
            None => Err(
                "output_schema required valid JSON, but the repair turn contained no JSON \
                 object/array"
                    .into(),
            ),
            Some(val) => match super::types::validate_json_against_schema(&val, schema) {
                Ok(()) => Ok(HarnessOutcome {
                    structured_result: Some(val),
                    ..repaired
                }),
                Err(err) => Err(format!(
                    "output_schema validation failed after 1-turn repair: {err}"
                )),
            },
        }
    }

    async fn emit_tier_transition(
        &self,
        managed: &Arc<ManagedHarnessTask>,
        kind: &str,
        detail: String,
    ) {
        let mut inner = managed.inner.lock().await;
        inner.updated_at = OffsetDateTime::now_utc();
        inner.event_seq += 1;
        managed.emit(TaskEvent {
            seq: inner.event_seq,
            task_id: managed.id,
            kind: kind.to_string(),
            state: inner.state,
            step_index: None,
            detail: Some(detail),
            timestamp: hollow_store::now_rfc3339(),
        });
    }

    async fn complete_task_verdict(&self, managed: &Arc<ManagedHarnessTask>, done: HarnessOutcome) {
        let structured = done
            .structured_result
            .or_else(|| super::types::extract_json_value_from_text(&done.final_text));
        if let Some(ref schema) = managed.output_schema {
            match structured.as_ref() {
                Some(val) => {
                    if let Err(err) = super::types::validate_json_against_schema(val, schema) {
                        self.finish_task(
                            managed,
                            TaskState::Failed,
                            Some(format!("output_schema validation failed: {err}")),
                            Some("schema_validation_failed"),
                        )
                        .await;
                        return;
                    }
                }
                None => {
                    self.finish_task(
                        managed,
                        TaskState::Failed,
                        Some(
                            "output_schema required valid JSON, but the agent response contained no JSON object/array"
                                .into(),
                        ),
                        Some("schema_validation_failed"),
                    )
                    .await;
                    return;
                }
            }
        }

        self.usage_totals
            .completed_tasks
            .fetch_add(1, Ordering::Relaxed);
        {
            let mut inner = managed.inner.lock().await;
            inner.state = TaskState::Done;
            inner.phase = None;
            inner.human_gate = None;
            inner.pending_approval = None;
            inner.result = Some(done.final_text.clone());
            inner.structured_result = structured;
            inner.updated_at = OffsetDateTime::now_utc();
            inner.event_seq += 1;
            managed.emit(TaskEvent {
                seq: inner.event_seq,
                task_id: managed.id,
                kind: "task_finished".into(),
                state: TaskState::Done,
                step_index: None,
                detail: Some(done.final_text),
                timestamp: hollow_store::now_rfc3339(),
            });
            managed.persist(&inner).await;
        }
        self.dispatch_webhook_if_configured(managed).await;
    }

    async fn dispatch_webhook_if_configured(&self, managed: &Arc<ManagedHarnessTask>) {
        let Some(raw_url) = managed
            .webhook_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        else {
            return;
        };
        let allowed = raw_url.starts_with("https://")
            || raw_url.starts_with("http://127.0.0.1")
            || raw_url.starts_with("http://localhost")
            || raw_url.starts_with("http://[::1]");
        if !allowed {
            return;
        }
        let url = raw_url.to_string();
        let payload = managed.view().await;
        tokio::spawn(async move {
            if let Ok(client) = reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
            {
                let _ = client.post(&url).json(&payload).send().await;
            }
        });
    }

    async fn finish_task(
        &self,
        managed: &Arc<ManagedHarnessTask>,
        state: TaskState,
        error: Option<String>,
        failure_kind: Option<&str>,
    ) {
        let was_cancelled = managed.cancelled.load(Ordering::SeqCst);
        let effective_state = if was_cancelled && state == TaskState::Failed {
            TaskState::Cancelled
        } else {
            state
        };
        let effective_failure_kind = if effective_state == TaskState::Cancelled {
            None
        } else {
            failure_kind
        };
        if effective_state == TaskState::Failed {
            self.usage_totals
                .failed_tasks
                .fetch_add(1, Ordering::Relaxed);
        }
        let mut inner = managed.inner.lock().await;
        let already_cancelled = inner.state == TaskState::Cancelled;
        inner.state = effective_state;
        inner.phase = None;
        inner.human_gate = None;
        inner.pending_approval = None;
        inner.error = error.clone();
        inner.failure_kind = effective_failure_kind.map(str::to_string);
        inner.updated_at = OffsetDateTime::now_utc();
        if !already_cancelled || effective_state != TaskState::Cancelled {
            inner.event_seq += 1;
            managed.emit(TaskEvent {
                seq: inner.event_seq,
                task_id: managed.id,
                kind: "task_finished".into(),
                state: effective_state,
                step_index: None,
                detail: error,
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        managed.persist(&inner).await;
        drop(inner);
        self.dispatch_webhook_if_configured(managed).await;
    }

    pub async fn list(&self) -> Vec<TaskView> {
        self.list_filtered(None).await
    }

    pub async fn list_filtered(&self, profile_filter: Option<ProfileId>) -> Vec<TaskView> {
        let handles: Vec<Arc<ManagedHarnessTask>> = {
            let map = self.tasks.lock().await;
            map.values()
                .filter(|t| profile_filter.is_none_or(|p| t.profile_id == p))
                .cloned()
                .collect()
        };
        let mut out = Vec::with_capacity(handles.len());
        for h in handles {
            out.push(h.view().await);
        }
        out.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        out
    }

    pub async fn get(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        Ok(t.view().await)
    }

    pub async fn subscribe(
        &self,
        id: &TaskId,
    ) -> Result<(TaskView, Option<broadcast::Receiver<TaskEvent>>), AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        let view = t.view().await;
        let rx = view.state.is_live().then(|| t.events.subscribe());
        Ok((view, rx))
    }

    pub fn subscribe_all(&self) -> broadcast::Receiver<TaskEvent> {
        self.global_events.subscribe()
    }

    pub async fn approve(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.approve_with_plan(id, None).await
    }

    pub async fn approve_with_plan(
        &self,
        id: &TaskId,
        edited_plan: Option<Vec<String>>,
    ) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        let was_plan_gate = {
            let mut inner = t.inner.lock().await;
            let plan_gate = inner
                .human_gate
                .as_ref()
                .is_some_and(|g| g.kind == "plan_review");
            if let Some(ref edited) = edited_plan {
                inner.plan_steps = edited
                    .iter()
                    .enumerate()
                    .map(|(i, s)| super::driver::HarnessPlanStep {
                        index: (i + 1) as u32,
                        title: s.clone(),
                        status: "approved".into(),
                    })
                    .collect();
            }
            if inner.state == TaskState::AwaitingHuman {
                inner.state = TaskState::Running;
                inner.phase = Some("acting".into());
                inner.pending_approval = None;
                inner.human_gate = None;
                inner.failover_gate_approved = Some(true);
            }
            plan_gate
        };
        t.gate_notify.notify_waiters();
        if let Some(tx) = t.control_tx.lock().await.clone() {
            if was_plan_gate || edited_plan.is_some() {
                let _ = tx
                    .send(HarnessControl::ApprovePlan {
                        edited_steps: edited_plan,
                    })
                    .await;
            } else {
                let _ = tx
                    .send(HarnessControl::ResolveApproval {
                        approved: true,
                        note: None,
                    })
                    .await;
            }
        }
        Ok(t.view().await)
    }

    pub async fn resume(
        &self,
        id: &TaskId,
        req: ResumeTaskRequest,
    ) -> Result<TaskView, AgentError> {
        let view = self.approve_with_plan(id, req.edited_plan_steps).await?;
        if let Some(note) = req.operator_note.filter(|s| !s.trim().is_empty()) {
            let _ = self.nudge(id, note).await;
        }
        Ok(view)
    }

    pub async fn skip(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.skip_approval(id).await
    }

    pub async fn skip_approval(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        {
            let mut inner = t.inner.lock().await;
            if inner.state == TaskState::AwaitingHuman {
                inner.state = TaskState::Running;
                inner.pending_approval = None;
                inner.human_gate = None;
                inner.failover_gate_approved = Some(false);
            }
        }
        t.gate_notify.notify_waiters();
        if let Some(tx) = t.control_tx.lock().await.clone() {
            let _ = tx
                .send(HarnessControl::ResolveApproval {
                    approved: false,
                    note: None,
                })
                .await;
        }
        Ok(t.view().await)
    }

    pub async fn nudge(&self, id: &TaskId, message: String) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        if let Some(tx) = t.control_tx.lock().await.clone() {
            let _ = tx.send(HarnessControl::Steer { message }).await;
        }
        Ok(t.view().await)
    }

    pub async fn message_task(&self, id: &TaskId, text: &str) -> Result<TaskView, AgentError> {
        self.nudge(id, text.to_string()).await
    }

    pub async fn pause(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.yield_task(id, Some("Paused by operator".into())).await
    }

    pub async fn takeover(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        self.yield_task(id, Some("Operator took control of tab".into()))
            .await
    }

    pub async fn handback(
        &self,
        id: &TaskId,
        req: ResumeTaskRequest,
    ) -> Result<TaskView, AgentError> {
        self.resume(id, req).await
    }

    pub async fn yield_task(
        &self,
        id: &TaskId,
        reason: Option<String>,
    ) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        {
            let mut inner = t.inner.lock().await;
            if inner.state.is_live() {
                inner.state = TaskState::AwaitingHuman;
                inner.phase = Some("needs_you".into());
                let now_str = hollow_store::now_rfc3339();
                inner.human_gate = Some(HumanGateView {
                    kind: "agent_requested".into(),
                    reason: reason.unwrap_or_else(|| "Operator paused task".into()),
                    observed_url: String::new(),
                    triggered_at: now_str.clone(),
                    lease_expires_at: now_str,
                    timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
                });
            }
        }
        Ok(t.view().await)
    }

    pub async fn extend_lease(
        &self,
        id: &TaskId,
        _extra_secs: u64,
    ) -> Result<TaskView, AgentError> {
        self.get(id).await
    }

    pub async fn set_auto_approve(
        &self,
        id: &TaskId,
        enabled: bool,
    ) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        t.inner.lock().await.auto_approve = enabled;
        if enabled {
            let _ = self.approve_with_plan(id, None).await;
        }
        Ok(t.view().await)
    }

    pub async fn set_max_steps(&self, id: &TaskId, max_steps: u32) -> Result<TaskView, AgentError> {
        if max_steps == 0 || max_steps > MAX_STEPS_CAP {
            return Err(AgentError::BadRequest(format!(
                "max_steps must be between 1 and {MAX_STEPS_CAP}"
            )));
        }
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        t.inner.lock().await.max_steps = max_steps;
        Ok(t.view().await)
    }

    pub async fn continue_task(
        self: &Arc<Self>,
        id: &TaskId,
        extra_steps: Option<u32>,
    ) -> Result<TaskView, AgentError> {
        let prev = self.get(id).await?;
        self.start(
            prev.profile_id,
            TaskSpec {
                task: prev.task,
                max_steps: Some(extra_steps.unwrap_or(16).clamp(1, MAX_STEPS_CAP)),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn step_prompt(&self, id: &TaskId, _step: u32) -> Result<String, AgentError> {
        let view = self.get(id).await?;
        Ok(view.task)
    }

    pub fn artifact_dir(&self, id: &TaskId) -> PathBuf {
        self.data_root.join("task-artifacts").join(id.to_string())
    }

    pub async fn scrub_text(&self, text: &str) -> String {
        text.to_string()
    }

    pub async fn capture_profile_mirror(
        &self,
        profile_id: &ProfileId,
    ) -> Result<AgentMirrorFrameView, AgentError> {
        self.service
            .get_profile(profile_id)
            .await
            .map_err(|_| AgentError::NoSuchProfile)?;
        let captured_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let browser_running = self.launcher.debug_port(profile_id).await.is_some();
        let tasks = self.list_filtered(Some(*profile_id)).await;
        let active = tasks.first();
        Ok(AgentMirrorFrameView {
            profile_id: *profile_id,
            browser_running,
            url: String::new(),
            title: String::new(),
            viewport_width: 1280.0,
            viewport_height: 800.0,
            frame_data_url: None,
            active_task_id: active.map(|t| t.id),
            task_state: active.map(|t| t.state),
            step_index: active.map(|t| t.steps.len() as u32),
            max_steps: active.map(|t| t.max_steps),
            active_action_label: active
                .and_then(|t| t.steps.last())
                .and_then(|s| s.label.clone()),
            active_thought: None,
            focus_reticle: None,
            recalled_memories: Vec::new(),
            memory_account_id: "local-default".into(),
            captured_at_ms,
        })
    }

    pub async fn cancel(&self, id: &TaskId) -> Result<TaskView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        t.cancelled.store(true, Ordering::SeqCst);
        {
            let mut inner = t.inner.lock().await;
            if inner.state.is_live() {
                inner.state = TaskState::Cancelled;
                inner.phase = None;
                inner.human_gate = None;
                inner.pending_approval = None;
                inner.error = Some("Cancelled by operator".into());
                inner.failure_kind = None;
                inner.updated_at = OffsetDateTime::now_utc();
                inner.event_seq += 1;
                t.emit(TaskEvent {
                    seq: inner.event_seq,
                    task_id: t.id,
                    kind: "task_finished".into(),
                    state: TaskState::Cancelled,
                    step_index: None,
                    detail: Some("Cancelled by operator".into()),
                    timestamp: hollow_store::now_rfc3339(),
                });
                t.persist(&inner).await;
            }
        }
        t.gate_notify.notify_waiters();
        if let Some(tx) = t.control_tx.lock().await.clone() {
            let _ = tx.send(HarnessControl::Cancel).await;
        }
        Ok(t.view().await)
    }

    pub async fn pin_element_steer(
        &self,
        id: &TaskId,
        req: super::types::PinElementSteerRequest,
    ) -> Result<TaskView, AgentError> {
        let sel = req.selector.trim();
        if sel.is_empty() {
            return Err(AgentError::BadRequest("selector must not be empty".into()));
        }
        let mut msg = format!("Operator pinned element `{sel}`");
        if let Some(lbl) = req
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            msg.push_str(&format!(" ({lbl:?})"));
        }
        if let Some(note) = req.note.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            msg.push_str(&format!(": {note}"));
        } else {
            msg.push_str(" — focus your next browser action on this element.");
        }
        self.nudge(id, msg).await
    }

    pub async fn compile_task_playbook(
        &self,
        id: &TaskId,
        req: super::types::CompilePlaybookRequest,
    ) -> Result<crate::playbooks::PlaybookView, AgentError> {
        let t = self
            .tasks
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or(AgentError::NoSuchTask)?;
        let (mut steps, params, max_steps) = {
            let inner = t.inner.lock().await;
            (
                inner.compiled_steps.clone(),
                inner.compiled_params.clone(),
                inner.max_steps,
            )
        };
        if steps.is_empty() {
            if let Some(ref u) = t.initial_url {
                steps.push(crate::playbooks::PlaybookStep::Navigate { url: u.clone() });
            }
            steps.push(crate::playbooks::PlaybookStep::AgentStep {
                goal: t.task.clone(),
                max_steps: Some(max_steps.clamp(1, 12)),
                output_key: Some("result".into()),
            });
        }
        let default_name = {
            let preview: String = t.task.chars().take(42).collect();
            format!("Compiled: {}", preview.trim())
        };
        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or(default_name);
        let description = req
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Auto-compiled from task {} ({})", t.id, t.task));

        self.service
            .create_playbook(crate::playbooks::PlaybookInput {
                name,
                description,
                parameters: params,
                steps,
                proofs: Vec::new(),
                on_locator_miss: Default::default(),
            })
            .await
            .map_err(|e| AgentError::BadRequest(e.to_string()))
    }
}

/// Handle returned by [`HarnessCoordinator::run_session_across_drivers`] for tests.
pub struct ManagedHarnessTaskHandle {
    pub id: TaskId,
    coord: Arc<HarnessCoordinator>,
}

impl ManagedHarnessTaskHandle {
    pub async fn view(&self) -> TaskView {
        self.coord.get(&self.id).await.expect("task exists")
    }

    pub async fn approve(&self, edited_plan: Option<Vec<String>>) -> TaskView {
        self.coord
            .approve_with_plan(&self.id, edited_plan)
            .await
            .expect("approve ok")
    }
}

async fn apply_driver_event(
    task: &Arc<ManagedHarnessTask>,
    cfg: &HarnessConfig,
    totals: &UsageAtomics,
    flight_ctx: Option<(&Arc<SessionHub>, &str)>,
    ev: HarnessEvent,
) {
    let flight_frame =
        if task.record_flight_frames && matches!(ev, HarnessEvent::StepCompleted { .. }) {
            match flight_ctx {
                Some((hub, sid)) => hub
                    .capture_compact_frame(sid)
                    .await
                    .map(|(_, data_url)| data_url),
                None => None,
            }
        } else {
            None
        };

    let mut inner = task.inner.lock().await;
    inner.updated_at = OffsetDateTime::now_utc();
    match ev {
        HarnessEvent::StatusChanged { phase, detail } => {
            inner.phase = Some(phase.clone());
            inner.event_seq += 1;
            let seq = inner.event_seq;
            let st = inner.state;
            task.emit(TaskEvent {
                seq,
                task_id: task.id,
                kind: format!("phase_{phase}"),
                state: st,
                step_index: None,
                detail,
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        HarnessEvent::PlanProposed { steps, summary } => {
            inner.plan_steps = steps;
            inner.event_seq += 1;
            let seq = inner.event_seq;
            let st = inner.state;
            task.emit(TaskEvent {
                seq,
                task_id: task.id,
                kind: "plan_ready".into(),
                state: st,
                step_index: None,
                detail: Some(summary),
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        HarnessEvent::StepStarted { step_index, label } => {
            inner.state = TaskState::Running;
            inner.phase = Some("acting".into());
            inner.event_seq += 1;
            let seq = inner.event_seq;
            task.emit(TaskEvent {
                seq,
                task_id: task.id,
                kind: "step_started".into(),
                state: TaskState::Running,
                step_index: Some(step_index),
                detail: Some(label),
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        HarnessEvent::StepCompleted {
            step_index,
            label,
            outcome,
            elapsed_ms,
            ..
        } => {
            let mut rec =
                StepRecord::new(step_index, label, outcome.clone()).with_elapsed(elapsed_ms);
            if let Some(frame) = flight_frame {
                inner.live_screenshot = Some(frame.clone());
                rec.screenshot_data_url = Some(frame);
            }
            inner.steps.push(rec);
            inner.event_seq += 1;
            let seq = inner.event_seq;
            task.emit(TaskEvent {
                seq,
                task_id: task.id,
                kind: "step_recorded".into(),
                state: TaskState::Running,
                step_index: Some(step_index),
                detail: Some(outcome),
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        HarnessEvent::MessageDelta { text } => {
            inner.event_seq += 1;
            let seq = inner.event_seq;
            let st = inner.state;
            task.emit(TaskEvent {
                seq,
                task_id: task.id,
                kind: "message_delta".into(),
                state: st,
                step_index: None,
                detail: Some(text),
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        HarnessEvent::ApprovalRequired {
            kind,
            title,
            detail,
            target_url,
        } => {
            inner.state = TaskState::AwaitingHuman;
            inner.phase = Some("needs_you".into());
            let obs_url = target_url.unwrap_or_default();
            let now_str = hollow_store::now_rfc3339();
            inner.pending_approval = Some(PendingApproval {
                risk: ActionRisk::Submit,
                label: format!("{title}: {detail}"),
                url: obs_url.clone(),
            });
            inner.human_gate = Some(HumanGateView {
                kind,
                reason: format!("{title}: {detail}"),
                observed_url: obs_url,
                triggered_at: now_str.clone(),
                lease_expires_at: now_str,
                timeout_policy: crate::proofs::HumanTimeoutPolicy::DetachKeepBrowser,
            });
            inner.event_seq += 1;
            let seq = inner.event_seq;
            task.emit(TaskEvent {
                seq,
                task_id: task.id,
                kind: "gate_requested".into(),
                state: TaskState::AwaitingHuman,
                step_index: None,
                detail: Some(title),
                timestamp: hollow_store::now_rfc3339(),
            });
        }
        HarnessEvent::UsageReported {
            prompt_tokens,
            completion_tokens,
        } => {
            let step_u = StepTokenUsage {
                prompt_tokens,
                completion_tokens,
                total_tokens: prompt_tokens.saturating_add(completion_tokens),
            };
            let delta_usd =
                cfg.estimate_cost_usd(u64::from(prompt_tokens), u64::from(completion_tokens));
            inner.usage.prompt_tokens = inner
                .usage
                .prompt_tokens
                .saturating_add(u64::from(prompt_tokens));
            inner.usage.completion_tokens = inner
                .usage
                .completion_tokens
                .saturating_add(u64::from(completion_tokens));
            inner.usage.total_tokens = inner
                .usage
                .total_tokens
                .saturating_add(u64::from(step_u.total_tokens));
            inner.usage.estimated_cost_usd += delta_usd;
            totals.record(
                u64::from(prompt_tokens),
                u64::from(completion_tokens),
                delta_usd,
            );
        }
    }
}

pub fn format_journal_digest(journal: &[ActionJournalEntry]) -> String {
    if journal.is_empty() {
        return "No prior browser actions were executed.".into();
    }
    journal
        .iter()
        .map(|e| {
            format!(
                "- Step {} [{} | {:?}]: {} (url_after={})",
                e.step_seq, e.action, e.risk_class, e.summary, e.url_after
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_failover_resume_prompt(
    original_prompt: &str,
    journal: &[ActionJournalEntry],
    live_url: Option<&str>,
) -> String {
    let mut out = format!("{original_prompt}\n\n---\n## Mid-Run Failover Context\n");
    if let Some(u) = live_url.filter(|s| !s.is_empty()) {
        out.push_str(&format!("Current live browser tab URL: {u}\n"));
    }
    out.push_str(
        "The following steps have ALREADY been executed on this live browser tab. \
         Inspect the current page state and continue from here without repeating completed steps:\n",
    );
    out.push_str(&format_journal_digest(journal));
    out
}

pub fn format_human_handoff_resume_prompt(
    original_prompt: &str,
    journal: &[ActionJournalEntry],
    live_url: Option<&str>,
) -> String {
    let mut out =
        format!("{original_prompt}\n\n---\n## Operator Verification Completed — Resume Context\n");
    if let Some(u) = live_url.filter(|s| !s.is_empty()) {
        out.push_str(&format!("Current live browser tab URL: {u}\n"));
    }
    out.push_str(
        "The human operator just completed the required verification / challenge step in the open browser window. \
         Call `session_observe` to inspect the updated page state and continue the remaining task steps without repeating already-completed actions:\n",
    );
    out.push_str(&format_journal_digest(journal));
    out
}

fn normalized_action_budget(spec: &TaskSpec) -> Option<u32> {
    spec.max_steps.map(|n| n.saturating_mul(6).max(50))
}

fn resolve_fetch_harness_script(data_root: &Path) -> Option<PathBuf> {
    let repo_candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(|r| r.join("scripts/fetch-harness.sh"));
    if let Some(p) = repo_candidate.filter(|p| p.is_file()) {
        return Some(p);
    }
    let data_candidate = data_root.join("scripts/fetch-harness.sh");
    data_candidate.is_file().then_some(data_candidate)
}

fn strip_ansi_codes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for ch in chars.by_ref() {
                    if ('@'..='~').contains(&ch) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn extract_https_url(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '<' | '>'));
        if trimmed.starts_with("https://") && trimmed.len() > 12 {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn extract_user_code_param(url: &str) -> Option<String> {
    let (_, query) = url.split_once('?')?;
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("user_code=") {
            let clean = val.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn extract_standalone_device_code(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.len() == 9 {
        let bytes = trimmed.as_bytes();
        if bytes[4] == b'-'
            && bytes[..4].iter().all(|b| b.is_ascii_alphanumeric())
            && bytes[5..].iter().all(|b| b.is_ascii_alphanumeric())
        {
            return Some(trimmed.to_ascii_uppercase());
        }
    }
    None
}
