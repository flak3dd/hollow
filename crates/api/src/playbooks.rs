//! Tier 2 — Hybrid Playbooks & Quarantined Selector Self-Healing (`Pillar 6` & `Decision A4`).
//!
//! Combines deterministic zero-token `hollow-cdp` steps with bounded `agent_step`
//! micro-blocks, typed `{{param.x}}` parameters, `{{secret:alias.field}}` vault
//! bindings, and **quarantined selector self-healing** (`pending_heals` stored
//! for explicit operator promotion via `POST /playbooks/{id}/promote-heals`,
//! never auto-mutating `steps` on disk).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use hollow_cdp::{
    CdpClient, ClickOptions, DialogPolicy, DialogWatcher, Locator, ObserveOptions, PageSnapshot,
    TypeOptions,
};
use hollow_core::ProfileId;
use hollow_store::{now_rfc3339, PendingSelectorHeal, StoredPlaybookRow};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::agent::{TaskSpec, TaskState};
use crate::harness::{prepare_profile_workspace, HarnessCoordinator};
use crate::launch::Launcher;
use crate::proofs::{evaluate_proofs_live, ClosureTier, ProofResult, ProofSpec};
use crate::service::{ApiError, Service};
use crate::sessions::{parse_key_name, parse_wait_condition};
use crate::vault::{normalize_origin_from_url, resolve_secret_handles, SecretTaint};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LocatorMissPolicy {
    /// Quarantine a role-matched healed selector in `pending_heals` for operator
    /// promotion without modifying the saved Playbook (`Decision A4`).
    #[default]
    QuarantineHeal,
    /// Fail immediately when a deterministic locator does not resolve.
    FailFast,
}

impl LocatorMissPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::QuarantineHeal => "quarantine_heal",
            Self::FailFast => "fail_fast",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim() {
            "fail_fast" => Self::FailFast,
            _ => Self::QuarantineHeal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlaybookParameter {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
}

/// One step in a Hybrid Playbook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum PlaybookStep {
    Navigate {
        url: String,
    },
    Click {
        locator: String,
    },
    Fill {
        locator: String,
        value: String,
    },
    Press {
        key: String,
    },
    Select {
        locator: String,
        option: String,
    },
    Wait {
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    Extract {
        expression: String,
        /// Key under which the extracted JSON/string value is saved in `outputs`.
        output_key: String,
    },
    ExportCookies {
        /// Key under which exported JSON cookies count/summary is recorded.
        output_key: String,
    },
    /// Bounded LLM sub-pass (1..=12 steps) for dynamic UI segments or unstructured extraction.
    AgentStep {
        goal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_steps: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_key: Option<String>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlaybookInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: Vec<PlaybookParameter>,
    pub steps: Vec<PlaybookStep>,
    #[serde(default)]
    pub proofs: Vec<ProofSpec>,
    #[serde(default)]
    pub on_locator_miss: LocatorMissPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PendingHealView {
    pub heal_id: String,
    pub step_index: usize,
    pub original_locator: String,
    pub proposed_locator: String,
    pub matched_role: String,
    pub matched_name: String,
    pub observed_url: String,
    pub created_at: String,
}

impl From<PendingSelectorHeal> for PendingHealView {
    fn from(h: PendingSelectorHeal) -> Self {
        Self {
            heal_id: h.heal_id,
            step_index: h.step_index,
            original_locator: h.original_locator,
            proposed_locator: h.proposed_locator,
            matched_role: h.matched_role,
            matched_name: h.matched_name,
            observed_url: h.observed_url,
            created_at: h.created_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlaybookView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub parameters: Vec<PlaybookParameter>,
    pub steps: Vec<PlaybookStep>,
    pub proofs: Vec<ProofSpec>,
    pub on_locator_miss: LocatorMissPolicy,
    pub pending_heals: Vec<PendingHealView>,
    pub created_at: String,
    pub updated_at: String,
}

impl PlaybookView {
    pub fn from_row(row: StoredPlaybookRow) -> Self {
        let parameters = serde_json::from_str(&row.parameters_json).unwrap_or_default();
        let steps = serde_json::from_str(&row.steps_json).unwrap_or_default();
        let proofs = serde_json::from_str(&row.proofs_json).unwrap_or_default();
        let heals: Vec<PendingSelectorHeal> =
            serde_json::from_str(&row.pending_heals_json).unwrap_or_default();
        Self {
            id: row.id,
            name: row.name,
            description: row.description,
            version: row.version,
            parameters,
            steps,
            proofs,
            on_locator_miss: LocatorMissPolicy::from_str_lossy(&row.on_locator_miss),
            pending_heals: heals.into_iter().map(PendingHealView::from).collect(),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RunPlaybookRequest {
    #[serde(default)]
    pub params: HashMap<String, String>,
    #[serde(default)]
    pub closure_tier: ClosureTier,
    #[serde(default)]
    pub stop_browser_on_complete: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PromoteHealsRequest {
    /// Specific `heal_id`s to promote into `steps`. Empty means promote all pending heals.
    #[serde(default)]
    pub heal_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlaybookStepTrace {
    pub step_index: usize,
    pub step_kind: String,
    pub status: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarantined_heal: Option<PendingHealView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PlaybookRunResult {
    pub playbook_id: String,
    pub profile_id: ProfileId,
    pub passed: bool,
    pub step_traces: Vec<PlaybookStepTrace>,
    pub outputs: HashMap<String, serde_json::Value>,
    pub proof_results: Vec<ProofResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Validates and binds `{{param.<name>}}` placeholders for a playbook run.
pub fn bind_parameters(
    declared: &[PlaybookParameter],
    supplied: &HashMap<String, String>,
) -> Result<HashMap<String, String>, String> {
    let mut resolved = HashMap::new();
    for p in declared {
        match supplied.get(&p.name).or(p.default_value.as_ref()) {
            Some(v) => {
                resolved.insert(p.name.clone(), v.clone());
            }
            None if p.required => {
                return Err(format!("missing required playbook parameter {:?}", p.name));
            }
            None => {}
        }
    }
    for (k, v) in supplied {
        resolved.entry(k.clone()).or_insert_with(|| v.clone());
    }
    Ok(resolved)
}

pub fn interpolate_params(template: &str, params: &HashMap<String, String>) -> String {
    let mut out = template.to_string();
    for (k, v) in params {
        let token = format!("{{{{param.{k}}}}}");
        if out.contains(&token) {
            out = out.replace(&token, v);
        }
    }
    out
}

/// Applies selected pending selector heals to `steps` (`POST /playbooks/{id}/promote-heals`).
pub fn apply_promoted_heals(
    mut steps: Vec<PlaybookStep>,
    heals: Vec<PendingSelectorHeal>,
    selected_ids: &[String],
) -> (Vec<PlaybookStep>, Vec<PendingSelectorHeal>) {
    let promote_all = selected_ids.is_empty();
    let mut remaining = Vec::new();
    for heal in heals {
        let should_promote = promote_all || selected_ids.iter().any(|id| id == &heal.heal_id);
        if should_promote {
            if let Some(
                PlaybookStep::Click { locator }
                | PlaybookStep::Fill { locator, .. }
                | PlaybookStep::Select { locator, .. },
            ) = steps.get_mut(heal.step_index)
            {
                *locator = heal.proposed_locator.clone();
            }
        } else {
            remaining.push(heal);
        }
    }
    (steps, remaining)
}

/// Compiles user-demonstrated browser interactions from the isolated-world
/// recorder (`⌘K -> Record`) into a reusable, parameterized Hybrid Playbook.
///
/// - Consecutive `fill` events on the same locator are coalesced into one final `Fill`.
/// - Vault secret handles (`{{secret:...}}`) emitted for masked password/OTP fields
///   are preserved verbatim without exposing or storing plaintext credentials.
/// - Non-secret text fills become typed `{{param.input_N}}` parameters with the
///   demonstrated value as `default_value` so the playbook runs out-of-the-box
///   and can be overridden per run.
pub fn compile_recorded_playbook(
    name: String,
    raw_steps: Vec<hollow_gateway::RecordedBrowserStep>,
) -> PlaybookInput {
    let trimmed_name = {
        let t = name.trim();
        if t.is_empty() {
            format!(
                "Recorded Flow {}",
                &Uuid::new_v4().simple().to_string()[..6]
            )
        } else {
            t.chars().take(120).collect()
        }
    };

    // Coalesce consecutive fills on the same locator and adjacent duplicate clicks.
    let mut coalesced: Vec<hollow_gateway::RecordedBrowserStep> =
        Vec::with_capacity(raw_steps.len());
    for item in raw_steps {
        if let Some(last) = coalesced.last_mut() {
            if item.step == "fill" && last.step == "fill" && item.locator == last.locator {
                last.value = item.value;
                continue;
            }
            if item.step == "click" && last.step == "click" && item.locator == last.locator {
                continue;
            }
        }
        coalesced.push(item);
    }

    let mut parameters = Vec::new();
    let mut steps = Vec::new();
    let mut param_counter = 0usize;

    for item in coalesced {
        match item.step.as_str() {
            "navigate" => {
                if let Some(url) = item
                    .url
                    .map(|u| u.trim().to_string())
                    .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                {
                    steps.push(PlaybookStep::Navigate { url });
                }
            }
            "click" => {
                if let Some(locator) = item
                    .locator
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                {
                    steps.push(PlaybookStep::Click { locator });
                }
            }
            "fill" => {
                let Some(locator) = item
                    .locator
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                else {
                    continue;
                };
                let val = item.value.unwrap_or_default();
                if crate::vault::contains_secret_handle(&val) {
                    steps.push(PlaybookStep::Fill {
                        locator,
                        value: val,
                    });
                } else {
                    param_counter += 1;
                    let param_name = format!("input_{param_counter}");
                    parameters.push(PlaybookParameter {
                        name: param_name.clone(),
                        description: format!("Value for {locator}"),
                        required: false,
                        default_value: Some(val),
                    });
                    steps.push(PlaybookStep::Fill {
                        locator,
                        value: format!("{{{{param.{param_name}}}}}"),
                    });
                }
            }
            "select" => {
                if let (Some(locator), Some(option)) = (
                    item.locator
                        .map(|l| l.trim().to_string())
                        .filter(|l| !l.is_empty()),
                    item.value
                        .map(|v| v.trim().to_string())
                        .filter(|v| !v.is_empty()),
                ) {
                    steps.push(PlaybookStep::Select { locator, option });
                }
            }
            "press" => {
                if let Some(key) = item
                    .value
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
                {
                    steps.push(PlaybookStep::Press { key });
                }
            }
            _ => {}
        }
    }

    PlaybookInput {
        name: trimmed_name,
        description: "Compiled from in-browser Demonstration Recorder (`⌘K -> Record`).".into(),
        parameters,
        steps,
        proofs: Vec::new(),
        on_locator_miss: LocatorMissPolicy::QuarantineHeal,
    }
}

/// Executes a Hybrid Playbook against `profile_id`.
pub async fn execute_playbook(
    service: &Arc<Service>,
    launcher: &Arc<Launcher>,
    harness: &Arc<HarnessCoordinator>,
    profile_id: ProfileId,
    playbook_id: &str,
    req: RunPlaybookRequest,
) -> Result<PlaybookRunResult, ApiError> {
    let playbook = service.get_playbook(playbook_id).await?;
    let bound_params =
        bind_parameters(&playbook.parameters, &req.params).map_err(ApiError::BadRequest)?;
    let profile = service.get_profile(&profile_id).await?;
    let _ = export_playbook_readonly_skill(harness.data_root(), profile_id, &playbook);

    let port = match launcher.debug_port(&profile_id).await {
        Some(p) => p,
        None => {
            let upstream = service.profile_proxy(&profile_id).await?;
            let identity = match profile.identity_id {
                Some(iid) => Some(service.get_identity(&iid).await?),
                None => None,
            };
            let launched = launcher
                .launch(&profile, upstream.as_ref(), identity.as_ref(), false)
                .await
                .map_err(|e| ApiError::Conflict {
                    message: e.to_string(),
                    detail: None,
                })?;
            crate::cookies::apply_staged(service, launcher, &profile_id).await;
            launched.debug_port
        }
    };

    let target = attach_playbook_page_with_backoff(port)
        .await
        .map_err(|e| ApiError::Internal(format!("attach failed: {e}")))?;
    let client = CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| ApiError::Internal(format!("connect failed: {e}")))?;
    if let Err(e) = client.setup().await {
        client.close().await;
        return Err(ApiError::Internal(format!("cdp setup failed: {e}")));
    }
    let _dialogs = DialogWatcher::spawn(&client, DialogPolicy::Accept, Some(String::new())).await;

    let mut traces = Vec::with_capacity(playbook.steps.len());
    let mut outputs: HashMap<String, serde_json::Value> = HashMap::new();
    let mut taint = SecretTaint::default();
    let mut run_err: Option<String> = None;

    for (idx, step) in playbook.steps.iter().enumerate() {
        let step_res = execute_one_step(
            service,
            launcher,
            Some(harness),
            &client,
            profile_id,
            &playbook,
            idx,
            step,
            &bound_params,
            req.closure_tier,
            &mut taint,
            &mut outputs,
        )
        .await;

        match step_res {
            Ok(trace) => traces.push(trace),
            Err((kind, msg)) => {
                traces.push(PlaybookStepTrace {
                    step_index: idx,
                    step_kind: kind,
                    status: "failed".into(),
                    detail: msg.clone(),
                    quarantined_heal: None,
                });
                run_err = Some(msg);
                break;
            }
        }
    }

    let proof_results = if run_err.is_none() && !playbook.proofs.is_empty() {
        let serialized_outputs = serde_json::to_string(&outputs).ok();
        evaluate_proofs_live(&client, &playbook.proofs, serialized_outputs.as_deref()).await
    } else {
        Vec::new()
    };

    if run_err.is_none() && proof_results.iter().any(|p| !p.passed) {
        let failed_summary = proof_results
            .iter()
            .filter(|p| !p.passed)
            .map(|p| p.detail.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        run_err = Some(format!("proof verification failed: {failed_summary}"));
    }

    client.close().await;
    if req.stop_browser_on_complete {
        let _ = launcher.stop(&profile_id).await;
    }

    Ok(PlaybookRunResult {
        playbook_id: playbook.id,
        profile_id,
        passed: run_err.is_none(),
        step_traces: traces,
        outputs,
        proof_results,
        error: run_err,
    })
}

/// Executes a parameterized Hybrid Playbook inline on an already-attached [`CdpClient`]
/// from `Decision::InvokePlaybook`, sharing the caller's [`SecretTaint`] fence and
/// forbidding nested `agent_step` recursion.
#[allow(clippy::too_many_arguments)]
pub async fn execute_playbook_inline_on_client(
    service: &Arc<Service>,
    launcher: &Arc<Launcher>,
    client: &CdpClient,
    profile_id: ProfileId,
    playbook_id: &str,
    supplied_params: &HashMap<String, String>,
    closure_tier: ClosureTier,
    taint: &mut SecretTaint,
) -> Result<String, String> {
    let playbook = service
        .get_playbook(playbook_id)
        .await
        .map_err(|e| format!("playbook {playbook_id:?} not found: {e}"))?;
    let bound_params = bind_parameters(&playbook.parameters, supplied_params)?;
    let mut outputs: HashMap<String, serde_json::Value> = HashMap::new();
    let mut completed = 0usize;

    for (idx, step) in playbook.steps.iter().enumerate() {
        execute_one_step(
            service,
            launcher,
            None,
            client,
            profile_id,
            &playbook,
            idx,
            step,
            &bound_params,
            closure_tier,
            taint,
            &mut outputs,
        )
        .await
        .map_err(|(kind, msg)| format!("playbook step #{idx} ({kind}) failed: {msg}"))?;
        completed += 1;
    }

    if !playbook.proofs.is_empty() {
        let serialized_outputs = serde_json::to_string(&outputs).ok();
        let proofs =
            evaluate_proofs_live(client, &playbook.proofs, serialized_outputs.as_deref()).await;
        if proofs.iter().any(|p| !p.passed) {
            let failed = proofs
                .iter()
                .filter(|p| !p.passed)
                .map(|p| p.detail.as_str())
                .collect::<Vec<_>>()
                .join("; ");
            return Err(format!("playbook proof failed: {failed}"));
        }
    }

    if outputs.is_empty() {
        Ok(format!(
            "playbook {:?} passed ({completed} steps)",
            playbook.name
        ))
    } else {
        let out_json = serde_json::to_string(&outputs).unwrap_or_default();
        Ok(format!(
            "playbook {:?} passed ({completed} steps) outputs={out_json}",
            playbook.name
        ))
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_one_step(
    service: &Arc<Service>,
    launcher: &Arc<Launcher>,
    harness: Option<&Arc<HarnessCoordinator>>,
    client: &CdpClient,
    profile_id: ProfileId,
    playbook: &PlaybookView,
    idx: usize,
    step: &PlaybookStep,
    params: &HashMap<String, String>,
    closure_tier: ClosureTier,
    taint: &mut SecretTaint,
    outputs: &mut HashMap<String, serde_json::Value>,
) -> Result<PlaybookStepTrace, (String, String)> {
    match step {
        PlaybookStep::Navigate { url } => {
            let resolved_url = interpolate_params(url, params);
            taint
                .check_navigation(&resolved_url, None)
                .map_err(|e| ("navigate".into(), e))?;
            client
                .navigate(&resolved_url, Duration::from_secs(45))
                .await
                .map_err(|e| ("navigate".into(), e.to_string()))?;
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "navigate".into(),
                status: "ok".into(),
                detail: format!("navigated to {resolved_url}"),
                quarantined_heal: None,
            })
        }
        PlaybookStep::Click { locator } => {
            let loc_str = interpolate_params(locator, params);
            match client
                .click(&Locator::new(&loc_str), &ClickOptions::default())
                .await
            {
                Ok(res) => Ok(PlaybookStepTrace {
                    step_index: idx,
                    step_kind: "click".into(),
                    status: "ok".into(),
                    detail: format!("clicked {}", res.summary),
                    quarantined_heal: None,
                }),
                Err(orig_err) => {
                    if playbook.on_locator_miss == LocatorMissPolicy::FailFast {
                        return Err(("click".into(), orig_err.to_string()));
                    }
                    let heal = attempt_role_constrained_heal(
                        service,
                        client,
                        &playbook.id,
                        idx,
                        &loc_str,
                        &["button", "link", "menuitem", "tab"],
                        closure_tier,
                    )
                    .await
                    .map_err(|e| ("click".into(), format!("{orig_err}; heal failed: {e}")))?;
                    Ok(PlaybookStepTrace {
                        step_index: idx,
                        step_kind: "click".into(),
                        status: "healed_quarantined".into(),
                        detail: format!(
                            "original locator {loc_str:?} missed; quarantined candidate {:?}",
                            heal.proposed_locator
                        ),
                        quarantined_heal: Some(heal),
                    })
                }
            }
        }
        PlaybookStep::Fill { locator, value } => {
            let loc_str = interpolate_params(locator, params);
            let param_val = interpolate_params(value, params);
            let cur_url = client.current_url().await.unwrap_or_default();
            let origin = normalize_origin_from_url(&cur_url).unwrap_or(cur_url);
            let input_kind = infer_locator_input_kind(client, &loc_str).await;
            let resolved = resolve_secret_handles(
                service,
                profile_id,
                &param_val,
                &origin,
                input_kind.as_deref(),
            )
            .await
            .map_err(|e| ("fill".into(), e))?;
            if resolved.used_secrets {
                taint.record_secret_use(resolved.permitted_origins);
            }
            match client
                .type_text(
                    &Locator::new(&loc_str),
                    &resolved.plaintext,
                    &TypeOptions::default(),
                )
                .await
            {
                Ok(_) => Ok(PlaybookStepTrace {
                    step_index: idx,
                    step_kind: "fill".into(),
                    status: "ok".into(),
                    detail: format!("filled {loc_str}"),
                    quarantined_heal: None,
                }),
                Err(orig_err) => {
                    if playbook.on_locator_miss == LocatorMissPolicy::FailFast {
                        return Err(("fill".into(), orig_err.to_string()));
                    }
                    if resolved.used_secrets {
                        return Err((
                            "fill".into(),
                            format!(
                                "{orig_err}; refused fuzzy self-heal fill for vault secret handle"
                            ),
                        ));
                    }
                    let heal = attempt_role_constrained_heal_fill(
                        service,
                        client,
                        &playbook.id,
                        idx,
                        &loc_str,
                        &resolved.plaintext,
                        closure_tier,
                    )
                    .await
                    .map_err(|e| ("fill".into(), format!("{orig_err}; heal failed: {e}")))?;
                    Ok(PlaybookStepTrace {
                        step_index: idx,
                        step_kind: "fill".into(),
                        status: "healed_quarantined".into(),
                        detail: format!(
                            "original locator {loc_str:?} missed; quarantined candidate {:?}",
                            heal.proposed_locator
                        ),
                        quarantined_heal: Some(heal),
                    })
                }
            }
        }
        PlaybookStep::Press { key } => {
            let parsed = parse_key_name(key).map_err(|e| ("press".into(), e))?;
            client
                .press(&parsed, Default::default())
                .await
                .map_err(|e| ("press".into(), e.to_string()))?;
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "press".into(),
                status: "ok".into(),
                detail: format!("pressed {key}"),
                quarantined_heal: None,
            })
        }
        PlaybookStep::Select { locator, option } => {
            let loc_str = interpolate_params(locator, params);
            let opt_str = interpolate_params(option, params);
            let ok = client
                .select_option(&Locator::new(&loc_str), &opt_str)
                .await
                .map_err(|e| ("select".into(), e.to_string()))?;
            if !ok {
                return Err((
                    "select".into(),
                    format!("option {opt_str:?} not found on {loc_str:?}"),
                ));
            }
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "select".into(),
                status: "ok".into(),
                detail: format!("selected {opt_str:?}"),
                quarantined_heal: None,
            })
        }
        PlaybookStep::Wait {
            kind,
            value,
            timeout_ms,
        } => {
            let val = value.as_ref().map(|v| interpolate_params(v, params));
            let cond =
                parse_wait_condition(kind, val.as_deref()).map_err(|e| ("wait".into(), e))?;
            let timeout = Duration::from_millis(timeout_ms.unwrap_or(10_000).clamp(50, 60_000));
            let out = client
                .wait_until(&cond, timeout)
                .await
                .map_err(|e| ("wait".into(), e.to_string()))?;
            if !out.satisfied {
                return Err(("wait".into(), format!("wait({kind}) timed out")));
            }
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "wait".into(),
                status: "ok".into(),
                detail: format!("wait({kind}) satisfied in {}ms", out.elapsed.as_millis()),
                quarantined_heal: None,
            })
        }
        PlaybookStep::Extract {
            expression,
            output_key,
        } => {
            let expr = interpolate_params(expression, params);
            let wrapped = format!(
                "(() => {{ try {{ return JSON.stringify({expr}); }} catch (e) {{ return JSON.stringify('ERR: ' + e.message); }} }})()"
            );
            let eval = client
                .evaluate_isolated(&wrapped)
                .await
                .map_err(|e| ("extract".into(), e.to_string()))?;
            let val = eval
                .as_str()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_else(|| eval.value.unwrap_or(serde_json::Value::Null));
            outputs.insert(output_key.clone(), val);
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "extract".into(),
                status: "ok".into(),
                detail: format!("saved output {output_key:?}"),
                quarantined_heal: None,
            })
        }
        PlaybookStep::ExportCookies { output_key } => {
            let jar = crate::cookies::list(launcher, &profile_id)
                .await
                .map_err(|e| ("export_cookies".into(), e.to_string()))?;
            outputs.insert(
                output_key.clone(),
                serde_json::json!({ "count": jar.len(), "cookies": jar }),
            );
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "export_cookies".into(),
                status: "ok".into(),
                detail: format!("exported {} cookies into {output_key:?}", jar.len()),
                quarantined_heal: None,
            })
        }
        PlaybookStep::AgentStep {
            goal,
            max_steps,
            output_key,
        } => {
            let Some(harness) = harness else {
                return Err((
                    "agent_step".into(),
                    "nested agent_step inside invoke_playbook is refused to prevent recursion"
                        .into(),
                ));
            };
            let _ = export_playbook_readonly_skill(harness.data_root(), profile_id, playbook);
            let interpolated_goal = interpolate_params(goal, params);
            let bounded_steps = max_steps.unwrap_or(5).clamp(1, 12);
            let view = harness
                .start(
                    profile_id,
                    TaskSpec {
                        task: interpolated_goal,
                        url: None,
                        max_steps: Some(bounded_steps),
                        credentials: Vec::new(),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|e| ("agent_step".into(), e.to_string()))?;

            let mut latest = view;
            let deadline = std::time::Instant::now() + Duration::from_secs(180);
            while latest.state.is_live() && std::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if let Ok(next) = harness.get(&latest.id).await {
                    latest = next;
                } else {
                    break;
                }
            }
            if latest.state != TaskState::Done {
                return Err((
                    "agent_step".into(),
                    latest
                        .error
                        .unwrap_or_else(|| format!("agent_step ended in {:?}", latest.state)),
                ));
            }
            let result_text = latest.result.unwrap_or_default();
            if let Some(key) = output_key {
                let val = serde_json::from_str(&result_text)
                    .unwrap_or_else(|_| serde_json::Value::String(result_text.clone()));
                outputs.insert(key.clone(), val);
            }
            Ok(PlaybookStepTrace {
                step_index: idx,
                step_kind: "agent_step".into(),
                status: "ok".into(),
                detail: result_text,
                quarantined_heal: None,
            })
        }
    }
}

async fn infer_locator_input_kind(client: &CdpClient, loc_str: &str) -> Option<String> {
    let loc = Locator::new(loc_str);
    let res = client.resolve(&loc).await.ok()?;
    let lit = serde_json::to_string(loc_str).ok()?;
    let expr = match res.strategy {
        hollow_cdp::Strategy::Css => format!(
            r#"(() => {{
                 const el = document.querySelector({lit});
                 if (!el) return null;
                 return (el.getAttribute('type') || el.type || el.tagName || '').toLowerCase();
               }})()"#
        ),
        hollow_cdp::Strategy::TestId => format!(
            r#"(() => {{
                 const v = {lit};
                 const el = document.querySelector(`[data-testid="${{CSS.escape(v)}}"],[data-test="${{CSS.escape(v)}}"],[data-qa="${{CSS.escape(v)}}"]`);
                 if (!el) return null;
                 return (el.getAttribute('type') || el.type || el.tagName || '').toLowerCase();
               }})()"#
        ),
        hollow_cdp::Strategy::XPath => format!(
            r#"(() => {{
                 const r = document.evaluate({lit}, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null);
                 const el = r.singleNodeValue;
                 if (!el || !el.getAttribute) return null;
                 return (el.getAttribute('type') || el.type || el.tagName || '').toLowerCase();
               }})()"#
        ),
        _ => return None,
    };
    client
        .evaluate_isolated(&expr)
        .await
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
}

/// Role-constrained fuzzy candidate selection that records a [`PendingSelectorHeal`]
/// without mutating `steps_json` (`Decision A4`).
async fn attempt_role_constrained_heal(
    service: &Service,
    client: &CdpClient,
    playbook_id: &str,
    step_index: usize,
    original_locator: &str,
    allowed_roles: &[&str],
    closure_tier: ClosureTier,
) -> Result<PendingHealView, String> {
    let (snapshot, refs) = client
        .observe(&ObserveOptions::roles(allowed_roles))
        .await
        .map_err(|e| e.to_string())?;
    let candidate = pick_best_heal_candidate(&snapshot, original_locator)
        .ok_or_else(|| "no role-compatible candidate found on page".to_string())?;

    let proposed = format!("{}:{}", candidate.role, candidate.name);
    let heal = PendingSelectorHeal {
        heal_id: format!("heal_{}", Uuid::new_v4().simple()),
        step_index,
        original_locator: original_locator.to_string(),
        proposed_locator: proposed,
        matched_role: candidate.role.clone(),
        matched_name: candidate.name.clone(),
        observed_url: snapshot.url.clone(),
        created_at: now_rfc3339(),
    };
    service
        .record_playbook_heal(playbook_id, heal.clone())
        .await
        .map_err(|e| e.to_string())?;

    if closure_tier == ClosureTier::HumanGate {
        refs.release(client).await;
        return Err(format!(
            "closure_tier=human_gate: quarantined candidate {:?} without clicking; promote heal to execute",
            heal.proposed_locator
        ));
    }

    let click_res = client.click_ref(&refs, &candidate.id).await;
    refs.release(client).await;
    click_res.map_err(|e| e.to_string())?;
    Ok(PendingHealView::from(heal))
}

async fn attempt_role_constrained_heal_fill(
    service: &Service,
    client: &CdpClient,
    playbook_id: &str,
    step_index: usize,
    original_locator: &str,
    plaintext: &str,
    closure_tier: ClosureTier,
) -> Result<PendingHealView, String> {
    let (snapshot, refs) = client
        .observe(&ObserveOptions::roles(&["textbox", "searchbox"]))
        .await
        .map_err(|e| e.to_string())?;
    let candidate = pick_best_heal_candidate(&snapshot, original_locator)
        .ok_or_else(|| "no textbox candidate found on page".to_string())?;

    let proposed = format!("{}:{}", candidate.role, candidate.name);
    let heal = PendingSelectorHeal {
        heal_id: format!("heal_{}", Uuid::new_v4().simple()),
        step_index,
        original_locator: original_locator.to_string(),
        proposed_locator: proposed,
        matched_role: candidate.role.clone(),
        matched_name: candidate.name.clone(),
        observed_url: snapshot.url.clone(),
        created_at: now_rfc3339(),
    };
    service
        .record_playbook_heal(playbook_id, heal.clone())
        .await
        .map_err(|e| e.to_string())?;

    if closure_tier == ClosureTier::HumanGate {
        refs.release(client).await;
        return Err(format!(
            "closure_tier=human_gate: quarantined candidate {:?} without filling",
            heal.proposed_locator
        ));
    }

    let fill_res = client.fill_ref(&refs, &candidate.id, plaintext).await;
    refs.release(client).await;
    fill_res.map_err(|e| e.to_string())?;
    Ok(PendingHealView::from(heal))
}

pub fn pick_best_heal_candidate<'a>(
    snapshot: &'a PageSnapshot,
    original_locator: &str,
) -> Option<&'a hollow_cdp::Ref> {
    let needle_raw = original_locator
        .split_once(':')
        .map(|(_, r)| r)
        .unwrap_or(original_locator)
        .to_ascii_lowercase();
    let tokens: Vec<&str> = needle_raw
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .collect();
    if tokens.is_empty() {
        return None;
    }

    snapshot
        .elements
        .iter()
        .filter(|e| !e.name.trim().is_empty() && e.disabled != Some(true))
        .filter_map(|e| {
            let hay = e.name.to_ascii_lowercase();
            let hits = tokens.iter().filter(|t| hay.contains(**t)).count();
            (hits > 0).then_some((hits, e))
        })
        .max_by_key(|(hits, _)| *hits)
        .map(|(_, e)| e)
}

async fn attach_playbook_page_with_backoff(
    port: u16,
) -> Result<hollow_cdp::PageTarget, hollow_cdp::CdpError> {
    let deadline = Duration::from_secs(20);
    let started = std::time::Instant::now();
    let mut delay = Duration::from_millis(250);
    loop {
        let remaining = deadline.saturating_sub(started.elapsed());
        let attempt = remaining
            .min(Duration::from_secs(10))
            .max(Duration::from_secs(1));
        match hollow_cdp::attach_first_page(port, attempt).await {
            Ok(t) => return Ok(t),
            Err(e) if started.elapsed() + delay < deadline => {
                let _ = e;
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(2));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Exports a playbook into a **read-only (`0444`)** `SKILL.md` file inside
/// `profiles/<profile_id>/grok_workspace/skills/<slug>/SKILL.md` so Grok Build
/// can read the playbook procedure while being unable to self-mutate `SKILL.md`
/// on disk (all selector repairs flow into `pending_heals` via `propose_playbook_heal`).
pub fn export_playbook_readonly_skill(
    data_root: &std::path::Path,
    profile_id: ProfileId,
    playbook: &PlaybookView,
) -> std::io::Result<std::path::PathBuf> {
    let ws = prepare_profile_workspace(data_root, profile_id)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let slug: String = playbook
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let folder = if slug.is_empty() {
        playbook.id.clone()
    } else {
        format!("{slug}-{}", &playbook.id[..playbook.id.len().min(8)])
    };
    let skill_dir = ws.skills_dir.join(folder);
    std::fs::create_dir_all(&skill_dir)?;
    let skill_md = skill_dir.join("SKILL.md");

    // Temporarily unlink any prior 0444 copy owned by Hollow before writing fresh content.
    if skill_md.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&skill_md, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::remove_file(&skill_md);
    }

    let step_lines = playbook
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            format!(
                "{}. `{}`",
                i + 1,
                serde_json::to_string(s).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let body = format!(
        "---\n\
         name: {}\n\
         description: {}\n\
         ---\n\n\
         # Playbook `{}` (`{}`)\n\n\
         > Read-only (`0444`) skill mounted by Hollow. Do NOT attempt to edit this file.\n\
         > Submit any broken-selector repairs exclusively via the `propose_playbook_heal` MCP tool.\n\n\
         ## Compiled Steps\n\
         {}\n",
        playbook.name.replace('\n', " "),
        if playbook.description.trim().is_empty() {
            "Compiled Hollow browser playbook".to_string()
        } else {
            playbook.description.replace('\n', " ")
        },
        playbook.name,
        playbook.id,
        step_lines,
    );

    std::fs::write(&skill_md, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&skill_md, std::fs::Permissions::from_mode(0o444))?;
    }
    Ok(skill_md)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_binding_and_interpolation_work_and_reject_missing_required() {
        let declared = vec![
            PlaybookParameter {
                name: "month".into(),
                description: String::new(),
                required: true,
                default_value: None,
            },
            PlaybookParameter {
                name: "env".into(),
                description: String::new(),
                required: false,
                default_value: Some("prod".into()),
            },
        ];
        assert!(bind_parameters(&declared, &HashMap::new()).is_err());

        let mut supplied = HashMap::new();
        supplied.insert("month".into(), "2026-11".into());
        let bound = bind_parameters(&declared, &supplied).unwrap();
        assert_eq!(
            interpolate_params(
                "https://{{param.env}}.example/reports/{{param.month}}",
                &bound
            ),
            "https://prod.example/reports/2026-11"
        );
    }

    #[test]
    fn quarantined_heals_only_mutate_steps_when_explicitly_promoted() {
        let steps = vec![PlaybookStep::Click {
            locator: "button:Old Label".into(),
        }];
        let heals = vec![PendingSelectorHeal {
            heal_id: "h1".into(),
            step_index: 0,
            original_locator: "button:Old Label".into(),
            proposed_locator: "button:New Label".into(),
            matched_role: "button".into(),
            matched_name: "New Label".into(),
            observed_url: "https://example.com".into(),
            created_at: "2026-11-23T00:00:00Z".into(),
        }];

        // Promoting a non-matching id leaves step untouched and keeps heal quarantined.
        let (unchanged, rem) =
            apply_promoted_heals(steps.clone(), heals.clone(), &["other".into()]);
        assert_eq!(
            unchanged[0],
            PlaybookStep::Click {
                locator: "button:Old Label".into()
            }
        );
        assert_eq!(rem.len(), 1);

        // Promoting h1 updates step 0 and clears the heal.
        let (promoted, rem2) = apply_promoted_heals(steps, heals, &["h1".into()]);
        assert_eq!(
            promoted[0],
            PlaybookStep::Click {
                locator: "button:New Label".into()
            }
        );
        assert!(rem2.is_empty());
    }

    #[test]
    fn recorded_demonstration_coalesces_fills_parameterizes_inputs_and_preserves_secret_handles() {
        let raw = vec![
            hollow_gateway::RecordedBrowserStep {
                step: "navigate".into(),
                url: Some("https://portal.example.com/login".into()),
                locator: None,
                value: None,
            },
            hollow_gateway::RecordedBrowserStep {
                step: "fill".into(),
                url: None,
                locator: Some("#email".into()),
                value: Some("al".into()),
            },
            hollow_gateway::RecordedBrowserStep {
                step: "fill".into(),
                url: None,
                locator: Some("#email".into()),
                value: Some("alice@example.com".into()),
            },
            hollow_gateway::RecordedBrowserStep {
                step: "fill".into(),
                url: None,
                locator: Some("#password".into()),
                value: Some("{{secret:site.password}}".into()),
            },
            hollow_gateway::RecordedBrowserStep {
                step: "click".into(),
                url: None,
                locator: Some("button:Sign in".into()),
                value: None,
            },
        ];
        let compiled = compile_recorded_playbook("Portal Sign-In".into(), raw);
        assert_eq!(compiled.name, "Portal Sign-In");
        assert_eq!(compiled.parameters.len(), 1);
        assert_eq!(compiled.parameters[0].name, "input_1");
        assert_eq!(
            compiled.parameters[0].default_value.as_deref(),
            Some("alice@example.com")
        );
        assert_eq!(compiled.steps.len(), 4);
        assert_eq!(
            compiled.steps[1],
            PlaybookStep::Fill {
                locator: "#email".into(),
                value: "{{param.input_1}}".into(),
            }
        );
        assert_eq!(
            compiled.steps[2],
            PlaybookStep::Fill {
                locator: "#password".into(),
                value: "{{secret:site.password}}".into(),
            }
        );
    }

    #[test]
    fn readonly_skill_export_writes_0444_skill_md_inside_profile_workspace() {
        let dir = std::env::temp_dir().join(format!("hollow-pb-skill-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid = ProfileId::new();
        let pb = PlaybookView {
            id: "pb_invoice_01".into(),
            name: "Download Invoice".into(),
            description: "Fetches monthly statement".into(),
            version: 1,
            parameters: Vec::new(),
            steps: vec![PlaybookStep::Click {
                locator: "button:Download PDF".into(),
            }],
            proofs: Vec::new(),
            on_locator_miss: LocatorMissPolicy::QuarantineHeal,
            pending_heals: Vec::new(),
            created_at: "2026-12-05T00:00:00Z".into(),
            updated_at: "2026-12-05T00:00:00Z".into(),
        };

        let skill_path = export_playbook_readonly_skill(&dir, pid, &pb).unwrap();
        assert!(skill_path.is_file());
        let text = std::fs::read_to_string(&skill_path).unwrap();
        assert!(text.contains("propose_playbook_heal"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&skill_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o444, "SKILL.md must be mounted read-only (0444)");
            assert!(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&skill_path)
                    .is_err(),
                "0444 SKILL.md must reject direct write attempts"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
