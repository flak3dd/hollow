//! Isolated-world browser Co-Pilot event loop, `@vault` / `@Tab` mention parsers,
//! context extraction, and base64 encoding for vision clips.

use super::registry::{overlay_refusal, ResumeTaskRequest, TaskId, TaskSpec, VisionClipSpec};
use super::AgentRunner;
use crate::launch::Launcher;
use hollow_core::ProfileId;
use std::sync::Arc;
use uuid::Uuid;

impl AgentRunner {
    pub fn serve_overlay_runs(
        self: Arc<Self>,
        mut runs: tokio::sync::mpsc::UnboundedReceiver<hollow_gateway::OverlayRun>,
    ) {
        tokio::spawn(async move {
            while let Some(run) = runs.recv().await {
                let config = self.config();
                if config.base_url.trim().is_empty() || config.model.trim().is_empty() {
                    let _ = run.reply.send(Err(
                        "No model endpoint yet. Add one in Hollow, on the Agents tab.".to_string(),
                    ));
                    continue;
                }
                let outcome = self
                    .start(
                        run.profile,
                        TaskSpec {
                            task: run.task,
                            url: run.url,
                            max_steps: None,
                            credentials: Vec::new(),
                            ..Default::default()
                        },
                    )
                    .await
                    .map(|_| "Started. The steps appear in Hollow, on the Agent tab.".to_string())
                    .map_err(overlay_refusal);
                let _ = run.reply.send(outcome);
            }
        });
    }

    /// Drains validated commands emitted by the isolated-world browser Co-Pilot
    /// (`⌘K` Spotlight, `⌥Click` Picker, selection pill, `⌘⇧E` snip, Yield/Approve,
    /// and the Demonstration-to-Playbook recorder).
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
                        if let Err(e) = self.start(env.profile_id, spec).await {
                            tracing::warn!(profile = %env.profile_id, error = %e, "isolated copilot start_task refused");
                        }
                    }
                    hollow_gateway::CopilotCommand::YieldTask { task_id, reason } => {
                        if let Ok(uid) = Uuid::parse_str(&task_id) {
                            let _ = self.yield_task(&TaskId::from(uid), reason).await;
                        }
                    }
                    hollow_gateway::CopilotCommand::ResumeTask {
                        task_id,
                        operator_note,
                    } => {
                        if let Ok(uid) = Uuid::parse_str(&task_id) {
                            let _ = self
                                .resume(&TaskId::from(uid), ResumeTaskRequest { operator_note })
                                .await;
                        }
                    }
                    hollow_gateway::CopilotCommand::CancelTask { task_id } => {
                        if let Ok(uid) = Uuid::parse_str(&task_id) {
                            let _ = self.cancel(&TaskId::from(uid)).await;
                        }
                    }
                    hollow_gateway::CopilotCommand::SaveRecordedPlaybook { name, steps } => {
                        if !steps.is_empty() {
                            let input = crate::playbooks::compile_recorded_playbook(name, steps);
                            if let Err(e) = self.service.create_playbook(input).await {
                                tracing::warn!(error = %e, "could not persist recorded playbook");
                            }
                        }
                    }
                    hollow_gateway::CopilotCommand::RecordUndo { .. } => {
                        if let Some(ref url) = env.page_url {
                            if let Some(origin) = crate::vault::normalize_origin_from_url(url) {
                                let _ = self
                                    .service
                                    .record_origin_friction_decay(&env.profile_id, &origin)
                                    .await;
                            }
                        }
                    }
                    hollow_gateway::CopilotCommand::MuteAmbientTrigger { trigger_kind } => {
                        if let Some(ref url) = env.page_url {
                            if let Some(origin) = crate::vault::normalize_origin_from_url(url) {
                                let _ = self
                                    .service
                                    .mute_origin_ambient_trigger(
                                        &env.profile_id,
                                        &origin,
                                        &trigger_kind,
                                    )
                                    .await;
                            }
                        }
                    }
                }
            }
        });
    }
}

/// Extracts `@vault:<alias>` mentions from a task prompt (aliases only).
pub fn extract_vault_mentions(task: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in task.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| {
            matches!(c, ',' | '.' | ';' | ')' | '(' | '[' | ']' | '"' | '\'')
        });
        if let Some(alias) = cleaned
            .strip_prefix("@vault:")
            .or_else(|| cleaned.strip_prefix("@Vault:"))
        {
            let trimmed = alias.trim();
            if !trimmed.is_empty() && !out.iter().any(|e: &String| e.eq_ignore_ascii_case(trimmed))
            {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

/// Extracts 1-based `@Tab1`..`@Tab9` indices and `@tab:<query>` substrings from a prompt.
pub fn extract_tab_mentions(task: &str) -> (Vec<usize>, Vec<String>) {
    let mut indices = Vec::new();
    let mut queries = Vec::new();
    for raw in task.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| {
            matches!(c, ',' | '.' | ';' | ')' | '(' | '[' | ']' | '"' | '\'')
        });
        let lower = cleaned.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("@tab:") {
            if !rest.is_empty() && !queries.contains(&rest.to_string()) {
                queries.push(rest.to_string());
            }
        } else if let Some(num_str) = lower.strip_prefix("@tab") {
            if let Ok(idx) = num_str.parse::<usize>() {
                if (1..=16).contains(&idx) && !indices.contains(&idx) {
                    indices.push(idx);
                }
            }
        }
    }
    (indices, queries)
}

pub(crate) async fn build_copilot_context_extras(
    launcher: &Launcher,
    profile_id: ProfileId,
    spec: &TaskSpec,
) -> Option<String> {
    let mut buf = String::new();
    if let Some(ref sel) = spec.selected_text {
        buf.push_str(&format!("Selected text on page:\n\"\"\"\n{sel}\n\"\"\"\n"));
    }
    if let Some(ref pin) = spec.pinned_locator {
        buf.push_str(&format!("User-pinned target locator (`⌥Click`): {pin}\n"));
    }
    if let Some(ref scope) = spec.scope_selector {
        buf.push_str(&format!("Observation scoped to CSS subtree: {scope}\n"));
    }

    let (tab_indices, tab_queries) = extract_tab_mentions(&spec.task);
    if !tab_indices.is_empty() || !tab_queries.is_empty() {
        if let Some(port) = launcher.debug_port(&profile_id).await {
            if let Ok(tabs) = hollow_cdp::list_tabs_on_port(port).await {
                let mut chosen_ids = Vec::new();
                for idx in tab_indices {
                    if let Some(tab) = tabs.get(idx - 1) {
                        if !chosen_ids.contains(&tab.id) {
                            chosen_ids.push(tab.id.clone());
                        }
                    }
                }
                for q in tab_queries {
                    for tab in &tabs {
                        if (tab.title.to_ascii_lowercase().contains(&q)
                            || tab.url.to_ascii_lowercase().contains(&q))
                            && !chosen_ids.contains(&tab.id)
                        {
                            chosen_ids.push(tab.id.clone());
                        }
                    }
                }
                for tid in chosen_ids.into_iter().take(3) {
                    if let Ok((tab, excerpt)) =
                        hollow_cdp::snapshot_tab_excerpt(port, &tid, 1_600).await
                    {
                        buf.push_str(&format!(
                            "\nReferenced Tab ({:?} - {}):\n{}\n",
                            tab.title, tab.url, excerpt
                        ));
                    }
                }
            }
        }
    }

    (!buf.trim().is_empty()).then_some(buf)
}

pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}
