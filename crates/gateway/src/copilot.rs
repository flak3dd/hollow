//! Isolated-World Browser Co-Pilot (`Page.createIsolatedWorld` + scoped `Runtime.addBinding`).
//!
//! Unlike the retired page-world [`super::overlay`], every binding and script in
//! this module executes strictly inside Chromium's named isolated world
//! [`COPILOT_WORLD`] (`"hollow_agent_ui"`). Untrusted page JavaScript in the
//! main world cannot see `window.__hollowCopilot`, cannot invoke task controls,
//! and cannot inspect the closed Shadow DOM prompt bar, element picker, snip
//! overlay, or approval pill.

use hollow_cdp::CdpClient;
use hollow_core::{AgentPresenceMode, ProfileId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

/// Dedicated Chromium isolated execution world name.
pub const COPILOT_WORLD: &str = "hollow_agent_ui";

/// Binding exposed ONLY inside [`COPILOT_WORLD`] (`executionContextName`).
pub const COPILOT_BINDING: &str = "__hollowCopilot";

/// Inbound push function inside [`COPILOT_WORLD`].
pub const COPILOT_PUSH_FN: &str = "__hollowCopilotPush";

const SCRIPT: &str = include_str!("copilot.js");
const CONFIG_PLACEHOLDER: &str = "/*__HOLLOW_COPILOT_CONFIG__*/ {\n    profileId: \"\",\n    label: \"Profile\",\n    presence: \"whisper\",\n    vaultAliases: [],\n    recentPrompts: [],\n  }";

/// Per-profile configuration baked into the isolated-world Co-Pilot script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopilotConfig {
    pub profile_id: ProfileId,
    pub label: String,
    #[serde(default)]
    pub presence: AgentPresenceMode,
    #[serde(default)]
    pub vault_aliases: Vec<String>,
    #[serde(default)]
    pub recent_prompts: Vec<String>,
}

impl CopilotConfig {
    pub fn new(
        profile_id: ProfileId,
        label: impl Into<String>,
        vault_aliases: Vec<String>,
    ) -> Self {
        Self {
            profile_id,
            label: label.into(),
            presence: AgentPresenceMode::Whisper,
            vault_aliases,
            recent_prompts: Vec::new(),
        }
    }

    pub fn with_presence_and_recall(
        mut self,
        presence: AgentPresenceMode,
        recent_prompts: Vec<String>,
    ) -> Self {
        self.presence = presence;
        self.recent_prompts = recent_prompts;
        self
    }
}

/// One staged form-field diff rendered as a non-mutating ghost preview in the isolated world.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedFieldDiff {
    pub locator: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub before: String,
    pub after: String,
}

/// Rectangular viewport clip selected via `⌘⇧E` Drag-to-Snip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CopilotVisionClip {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One recorded user interaction from the Demonstration-to-Playbook recorder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedBrowserStep {
    pub step: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// Typed event emitted from the isolated-world Co-Pilot UI to `hollow-api`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CopilotCommand {
    StartTask {
        task: String,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        selected_text: Option<String>,
        #[serde(default)]
        scope_selector: Option<String>,
        #[serde(default)]
        pinned_locator: Option<String>,
        #[serde(default)]
        vision_clip: Option<CopilotVisionClip>,
    },
    YieldTask {
        task_id: String,
        #[serde(default)]
        reason: Option<String>,
    },
    ResumeTask {
        task_id: String,
        #[serde(default)]
        operator_note: Option<String>,
    },
    CancelTask {
        task_id: String,
    },
    SaveRecordedPlaybook {
        name: String,
        steps: Vec<RecordedBrowserStep>,
    },
    RecordUndo {
        #[serde(default)]
        count: usize,
    },
    MuteAmbientTrigger {
        trigger_kind: String,
    },
}

/// Envelope carrying profile ownership + page metadata alongside a [`CopilotCommand`].
#[derive(Debug, Clone)]
pub struct CopilotEnvelope {
    pub profile_id: ProfileId,
    pub page_url: Option<String>,
    pub page_title: Option<String>,
    pub command: CopilotCommand,
}

/// Cloneable handle carried by the target watcher in [`super::overrides`].
#[derive(Debug, Clone)]
pub struct CopilotTap {
    config: CopilotConfig,
    tx: mpsc::UnboundedSender<CopilotEnvelope>,
}

impl CopilotTap {
    pub fn new(config: CopilotConfig, tx: mpsc::UnboundedSender<CopilotEnvelope>) -> Self {
        Self { config, tx }
    }

    pub fn config(&self) -> &CopilotConfig {
        &self.config
    }

    pub fn dispatch_raw(&self, raw_json: &str) -> Result<(), &'static str> {
        let env =
            parse_envelope(self.config.profile_id, raw_json).ok_or("malformed copilot payload")?;
        self.tx.send(env).map_err(|_| "copilot receiver closed")
    }
}

/// Renders the isolated-world JavaScript source with JSON-encoded profile config.
pub fn script(cfg: &CopilotConfig) -> String {
    let json_cfg = json!({
        "profileId": cfg.profile_id.to_string(),
        "label": cfg.label,
        "presence": cfg.presence.as_str(),
        "vaultAliases": cfg.vault_aliases,
        "recentPrompts": cfg.recent_prompts,
    })
    .to_string();
    if SCRIPT.contains(CONFIG_PLACEHOLDER) {
        SCRIPT.replacen(
            CONFIG_PLACEHOLDER,
            &format!("/*__HOLLOW_COPILOT_CONFIG__*/ {json_cfg}"),
            1,
        )
    } else {
        format!("window.__HOLLOW_CFG = {json_cfg};\n{SCRIPT}")
    }
}

/// Parses an inbound `__hollowCopilot` JSON string into a validated [`CopilotEnvelope`].
pub fn parse_envelope(profile_id: ProfileId, raw: &str) -> Option<CopilotEnvelope> {
    if raw.len() > 32_768 {
        return None;
    }
    let v: Value = serde_json::from_str(raw).ok()?;
    let kind = v.get("kind")?.as_str()?;
    let page_url = v
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| !u.is_empty() && u.len() <= 2048)
        .map(str::to_string);
    let page_title = v
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(160).collect());
    let payload = v.get("payload").cloned().unwrap_or_else(|| json!({}));

    let mut merged = match payload {
        Value::Object(map) => map,
        _ => return None,
    };
    merged.insert("kind".into(), Value::String(kind.to_string()));
    if !merged.contains_key("url") {
        if let Some(ref u) = page_url {
            if u.starts_with("http://") || u.starts_with("https://") {
                merged.insert("url".into(), Value::String(u.clone()));
            }
        }
    }

    let cmd: CopilotCommand = serde_json::from_value(Value::Object(merged)).ok()?;
    if let CopilotCommand::StartTask { ref task, .. } = cmd {
        let trimmed = task.trim();
        if trimmed.is_empty() || trimmed.len() > super::overlay::MAX_TASK_BYTES {
            return None;
        }
    }
    Some(CopilotEnvelope {
        profile_id,
        page_url,
        page_title,
        command: cmd,
    })
}

/// Registers the isolated-world Co-Pilot binding and document-start script on a page session.
pub async fn install_isolated(
    client: &CdpClient,
    session: &str,
    cfg: &CopilotConfig,
) -> hollow_cdp::Result<()> {
    client
        .send_in_session(session, "Runtime.enable", json!({}))
        .await?;
    client
        .send_in_session(session, "Page.enable", json!({}))
        .await?;
    // Bind `__hollowCopilot` EXCLUSIVELY to the `hollow_agent_ui` isolated world.
    client
        .send_in_session(
            session,
            "Runtime.addBinding",
            json!({
                "name": COPILOT_BINDING,
                "executionContextName": COPILOT_WORLD,
            }),
        )
        .await?;
    let src = script(cfg);
    client
        .send_in_session(
            session,
            "Page.addScriptToEvaluateOnNewDocument",
            json!({
                "source": src,
                "worldName": COPILOT_WORLD,
            }),
        )
        .await?;
    Ok(())
}

/// Evaluates the Co-Pilot script immediately in an already-loaded tab's isolated world.
pub async fn evaluate_current_isolated(
    client: &CdpClient,
    session: &str,
    cfg: &CopilotConfig,
) -> hollow_cdp::Result<()> {
    let tree = client
        .send_in_session(session, "Page.getFrameTree", json!({}))
        .await?;
    let Some(frame_id) = tree.pointer("/frameTree/frame/id").and_then(Value::as_str) else {
        return Ok(());
    };
    let world = client
        .send_in_session(
            session,
            "Page.createIsolatedWorld",
            json!({
                "frameId": frame_id,
                "worldName": COPILOT_WORLD,
                "grantUniveralAccess": false,
            }),
        )
        .await?;
    let Some(context_id) = world.get("executionContextId").and_then(Value::as_i64) else {
        return Ok(());
    };
    let src = script(cfg);
    let _ = client
        .send_in_session(
            session,
            "Runtime.evaluate",
            json!({
                "expression": src,
                "contextId": context_id,
                "returnByValue": false,
            }),
        )
        .await?;
    Ok(())
}

/// Pushes a live status/halo update into a tab's isolated Co-Pilot world (`CdpClient` direct connection).
pub async fn push_to_page(client: &CdpClient, message: &Value) {
    let Ok(tree) = client.send("Page.getFrameTree", json!({})).await else {
        return;
    };
    let Some(frame_id) = tree.pointer("/frameTree/frame/id").and_then(Value::as_str) else {
        return;
    };
    let Ok(world) = client
        .send(
            "Page.createIsolatedWorld",
            json!({
                "frameId": frame_id,
                "worldName": COPILOT_WORLD,
                "grantUniveralAccess": false,
            }),
        )
        .await
    else {
        return;
    };
    let Some(context_id) = world.get("executionContextId").and_then(Value::as_i64) else {
        return;
    };
    let expr = format!(
        "window.{COPILOT_PUSH_FN} && window.{COPILOT_PUSH_FN}({})",
        message
    );
    let _ = client
        .send(
            "Runtime.evaluate",
            json!({
                "expression": expr,
                "contextId": context_id,
                "returnByValue": false,
            }),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_embeds_profile_label_and_vault_aliases_safely() {
        let cfg = CopilotConfig::new(
            ProfileId::new(),
            "Ops \"Berlin\" </script>",
            vec!["github".into(), "stripe".into()],
        );
        let rendered = script(&cfg);
        assert!(rendered.contains("github"));
        assert!(rendered.contains("Ops \\\"Berlin\\\""));
        assert!(!rendered.contains("label: \"Profile\""));
    }

    #[test]
    fn parses_start_yield_resume_and_recorded_playbook_envelopes() {
        let pid = ProfileId::new();
        let raw = r##"{
            "kind": "start_task",
            "url": "https://example.com/orders",
            "title": "Orders",
            "payload": {
                "task": "Extract table to JSON",
                "selected_text": "Order #1042 - $49.00",
                "scope_selector": "table#orders",
                "pinned_locator": "#orders",
                "vision_clip": {"x": 10.0, "y": 20.0, "width": 300.0, "height": 180.0}
            }
        }"##;
        let env = parse_envelope(pid, raw).expect("valid start_task envelope");
        assert_eq!(env.profile_id, pid);
        assert_eq!(env.page_url.as_deref(), Some("https://example.com/orders"));
        match env.command {
            CopilotCommand::StartTask {
                task,
                selected_text,
                scope_selector,
                pinned_locator,
                vision_clip,
                ..
            } => {
                assert_eq!(task, "Extract table to JSON");
                assert_eq!(selected_text.as_deref(), Some("Order #1042 - $49.00"));
                assert_eq!(scope_selector.as_deref(), Some("table#orders"));
                assert_eq!(pinned_locator.as_deref(), Some("#orders"));
                assert_eq!(vision_clip.unwrap().width, 300.0);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let rec = r##"{
            "kind": "save_recorded_playbook",
            "url": "https://example.com/login",
            "payload": {
                "name": "Recorded Login",
                "steps": [
                    {"step": "navigate", "url": "https://example.com/login"},
                    {"step": "fill", "locator": "#pass", "value": "{{secret:site.password}}"}
                ]
            }
        }"##;
        let rec_env = parse_envelope(pid, rec).expect("valid playbook envelope");
        assert!(matches!(
            rec_env.command,
            CopilotCommand::SaveRecordedPlaybook { .. }
        ));

        let undo_env = parse_envelope(
            pid,
            r#"{"kind":"record_undo","url":"https://shop.example.com","payload":{"count":2}}"#,
        )
        .expect("valid undo envelope");
        assert_eq!(undo_env.command, CopilotCommand::RecordUndo { count: 2 });

        let mute_env = parse_envelope(
            pid,
            r#"{"kind":"mute_ambient_trigger","url":"https://shop.example.com","payload":{"trigger_kind":"form_error"}}"#,
        )
        .expect("valid mute envelope");
        assert_eq!(
            mute_env.command,
            CopilotCommand::MuteAmbientTrigger {
                trigger_kind: "form_error".into()
            }
        );
    }

    #[test]
    fn script_embeds_presence_mode_and_recent_prompts() {
        let cfg = CopilotConfig::new(ProfileId::new(), "Calm Ops", vec!["github".into()])
            .with_presence_and_recall(
                AgentPresenceMode::CoPilot,
                vec!["Compare flight prices".into()],
            );
        let rendered = script(&cfg);
        assert!(rendered.contains("\"presence\":\"co_pilot\""));
        assert!(rendered.contains("Compare flight prices"));
    }

    #[test]
    fn rejects_empty_or_oversized_tasks() {
        let pid = ProfileId::new();
        assert!(parse_envelope(pid, r#"{"kind":"start_task","payload":{"task":"   "}}"#).is_none());
        let huge = "a".repeat(5000);
        let raw = json!({"kind": "start_task", "payload": {"task": huge}}).to_string();
        assert!(parse_envelope(pid, &raw).is_none());
    }
}
