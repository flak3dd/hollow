//! Closed browser-agent action space (`Decision`) and resilient JSON parsing/repair.

use hollow_core::ProfileId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Maximum length of a model `thought` string, in bytes.
pub(crate) const MAX_THOUGHT_BYTES: usize = 4096;

/// A site credential the agent may use during the task.
///
/// Passwords are serialized (sent in task specs and recorded in step
/// prompts) but never persisted to the database — they live only for the
/// duration of the task, in the same way the task text does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SiteCredential {
    /// The site this credential belongs to, e.g. `https://example.com`.
    pub site: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StagedFieldInput {
    pub reference: String,
    #[serde(default)]
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkspaceMilestoneInput {
    pub label: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkspaceEntityInput {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub raw_quote: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkspaceEntityView {
    pub key: String,
    pub value: String,
    pub source_url: String,
    pub raw_quote: String,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TaskWorkspaceView {
    pub task_id: String,
    pub profile_id: ProfileId,
    pub goal: String,
    pub milestones: Vec<WorkspaceMilestoneInput>,
    pub entities: Vec<WorkspaceEntityView>,
    pub updated_at: String,
}

impl From<hollow_store::StoredTaskWorkspaceRow> for TaskWorkspaceView {
    fn from(row: hollow_store::StoredTaskWorkspaceRow) -> Self {
        Self {
            task_id: row.task_id,
            profile_id: row.profile_id,
            goal: row.goal,
            milestones: row
                .milestones
                .into_iter()
                .map(|m| WorkspaceMilestoneInput {
                    label: m.label,
                    done: m.done,
                })
                .collect(),
            entities: row
                .entities
                .into_iter()
                .map(|e| WorkspaceEntityView {
                    key: e.key,
                    value: e.value,
                    source_url: e.source_url,
                    raw_quote: e.raw_quote,
                    verified: e.verified,
                })
                .collect(),
            updated_at: row.updated_at,
        }
    }
}

fn default_scroll_dy() -> f64 {
    480.0
}

fn default_wait_kind() -> String {
    "network_idle".into()
}

fn default_human_gate_kind() -> String {
    "agent_requested".into()
}

/// One action the model chose, exactly as it will be recorded and executed.
///
/// Serialized with a `tag` on the `action` field, because that is the wire
/// shape the prompt promises and the shape the step list shows: a person
/// reading a task's history sees `{"action":"click","reference":"e7"}`, not
/// an enum variant name they have to look up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Decision {
    Navigate {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Click {
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Fill {
        reference: String,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    StageFills {
        fields: Vec<StagedFieldInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Press {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        key: String,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        meta: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Select {
        reference: String,
        option: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Toggle {
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Hover {
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Scroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default)]
        dx: f64,
        #[serde(default = "default_scroll_dy")]
        dy: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Wait {
        #[serde(default = "default_wait_kind")]
        kind: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    SwitchTab {
        target_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    NewTab {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    CloseTab {
        target_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    UploadFile {
        reference: String,
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    HandleDialog {
        accept: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt_text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    UpdateWorkspace {
        milestones: Vec<WorkspaceMilestoneInput>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entities: Vec<WorkspaceEntityInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    InvokePlaybook {
        playbook_id: String,
        #[serde(default, skip_serializing_if = "HashMap::is_empty")]
        params: HashMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Extract {
        expression: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Read {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Screenshot {
        format: String,
        #[serde(default)]
        full_page: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    RequestHuman {
        #[serde(default = "default_human_gate_kind")]
        kind: String,
        reason: String,
    },
    /// Requests per-fill human approval for an encrypted Saved Card, Personal
    /// Detail Preset, Entity Pack, or Blind Document. The agent never sees raw
    /// secrets and cannot submit checkout after a card fill.
    RequestAutofill {
        preset_alias: String,
        #[serde(default)]
        fields: Vec<crate::autofill::ProposedFillField>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible_total: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        currency: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thought: Option<String>,
    },
    Done {
        #[serde(default)]
        result: String,
    },
    Fail {
        reason: String,
    },
}

impl Decision {
    /// Returns the model's reasoning `thought` text when attached to this decision.
    pub fn thought_text(&self) -> Option<&str> {
        match self {
            Decision::Navigate { thought, .. }
            | Decision::Click { thought, .. }
            | Decision::Fill { thought, .. }
            | Decision::StageFills { thought, .. }
            | Decision::Press { thought, .. }
            | Decision::Select { thought, .. }
            | Decision::Toggle { thought, .. }
            | Decision::Hover { thought, .. }
            | Decision::Scroll { thought, .. }
            | Decision::Wait { thought, .. }
            | Decision::SwitchTab { thought, .. }
            | Decision::NewTab { thought, .. }
            | Decision::CloseTab { thought, .. }
            | Decision::UploadFile { thought, .. }
            | Decision::HandleDialog { thought, .. }
            | Decision::UpdateWorkspace { thought, .. }
            | Decision::InvokePlaybook { thought, .. }
            | Decision::Extract { thought, .. }
            | Decision::Read { thought, .. }
            | Decision::Screenshot { thought, .. }
            | Decision::RequestAutofill { thought, .. } => {
                thought.as_deref().map(str::trim).filter(|s| !s.is_empty())
            }
            Decision::RequestHuman { reason, .. } | Decision::Fail { reason } => {
                Some(reason.trim()).filter(|s| !s.is_empty())
            }
            Decision::Done { result } => Some(result.trim()).filter(|s| !s.is_empty()),
        }
    }

    /// The word the step list shows for the action kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Decision::Navigate { .. } => "navigate",
            Decision::Click { .. } => "click",
            Decision::Fill { .. } => "fill",
            Decision::StageFills { .. } => "stage_fills",
            Decision::Press { .. } => "press",
            Decision::Select { .. } => "select",
            Decision::Toggle { .. } => "toggle",
            Decision::Hover { .. } => "hover",
            Decision::Scroll { .. } => "scroll",
            Decision::Wait { .. } => "wait",
            Decision::SwitchTab { .. } => "switch_tab",
            Decision::NewTab { .. } => "new_tab",
            Decision::CloseTab { .. } => "close_tab",
            Decision::UploadFile { .. } => "upload_file",
            Decision::HandleDialog { .. } => "handle_dialog",
            Decision::UpdateWorkspace { .. } => "update_workspace",
            Decision::InvokePlaybook { .. } => "invoke_playbook",
            Decision::Extract { .. } => "extract",
            Decision::Read { .. } => "read",
            Decision::Screenshot { .. } => "screenshot",
            Decision::RequestHuman { .. } => "request_human",
            Decision::RequestAutofill { .. } => "request_autofill",
            Decision::Done { .. } => "done",
            Decision::Fail { .. } => "fail",
        }
    }

    /// A concise, secret-safe summary of the action for live `step_started` SSE events.
    pub fn brief_label(&self) -> String {
        match self {
            Decision::Navigate { url, .. } => {
                format!("navigate {}", preview_body_snippet(url, 160))
            }
            Decision::Click { reference, .. } => format!("click {reference}"),
            Decision::Fill { reference, .. } => format!("fill {reference}"),
            Decision::StageFills { fields, .. } => {
                format!("stage_fills ({} field(s))", fields.len())
            }
            Decision::Press { reference, key, .. } => match reference {
                Some(r) => format!("press {key} on {r}"),
                None => format!("press {key}"),
            },
            Decision::Select {
                reference, option, ..
            } => format!("select {} on {reference}", preview_body_snippet(option, 60)),
            Decision::Toggle { reference, .. } => format!("toggle {reference}"),
            Decision::Hover { reference, .. } => format!("hover {reference}"),
            Decision::Scroll {
                reference,
                dx,
                dy,
                edge,
                ..
            } => {
                if let Some(edge) = edge {
                    format!("scroll to {edge}")
                } else if let Some(r) = reference {
                    format!("scroll {r} ({dx:.0},{dy:.0})")
                } else {
                    format!("scroll ({dx:.0},{dy:.0})")
                }
            }
            Decision::Wait { kind, .. } => format!("wait {kind}"),
            Decision::SwitchTab { target_id, .. } => format!("switch_tab {target_id}"),
            Decision::NewTab { url, .. } => match url {
                Some(u) => format!("new_tab {}", preview_body_snippet(u, 140)),
                None => "new_tab".into(),
            },
            Decision::CloseTab { target_id, .. } => format!("close_tab {target_id}"),
            Decision::UploadFile {
                reference, files, ..
            } => {
                format!("upload_file {reference} ({} file(s))", files.len())
            }
            Decision::HandleDialog { accept, .. } => {
                format!("handle_dialog accept={accept}")
            }
            Decision::UpdateWorkspace {
                milestones,
                entities,
                ..
            } => format!(
                "update_workspace ({} milestones, {} entities)",
                milestones.len(),
                entities.len()
            ),
            Decision::InvokePlaybook { playbook_id, .. } => {
                format!("invoke_playbook {}", preview_body_snippet(playbook_id, 64))
            }
            Decision::Extract { expression, .. } => {
                format!("extract {}", preview_body_snippet(expression, 100))
            }
            Decision::Read {
                reference, from, ..
            } => match (reference, from) {
                (Some(r), _) => format!("read {r}"),
                (None, Some(f)) if *f > 0 => format!("read page text from {f}"),
                _ => "read page text".into(),
            },
            Decision::Screenshot { format, .. } => format!("screenshot ({format})"),
            Decision::RequestHuman { kind, .. } => format!("request_human ({kind})"),
            Decision::RequestAutofill {
                preset_alias,
                fields,
                ..
            } => format!(
                "request_autofill ({}, {} field(s))",
                preview_body_snippet(preset_alias, 48),
                fields.len()
            ),
            Decision::Done { .. } => "done".into(),
            Decision::Fail { reason } => format!("fail {}", preview_body_snippet(reason, 120)),
        }
    }

    /// True when replaying this action after an unclean daemon crash could
    /// double-submit a form or repeat an external side effect.
    pub fn is_mutating(&self) -> bool {
        matches!(
            self,
            Decision::Click { .. }
                | Decision::Fill { .. }
                | Decision::Press { .. }
                | Decision::Select { .. }
                | Decision::Toggle { .. }
                | Decision::UploadFile { .. }
                | Decision::HandleDialog { .. }
                | Decision::InvokePlaybook { .. }
        )
    }

    /// Returns the element `Ref` id targeted by this action, when applicable.
    pub fn target_reference(&self) -> Option<&str> {
        match self {
            Decision::Click { reference, .. }
            | Decision::Fill { reference, .. }
            | Decision::Select { reference, .. }
            | Decision::Toggle { reference, .. }
            | Decision::Hover { reference, .. }
            | Decision::UploadFile { reference, .. } => Some(reference.as_str()),
            Decision::StageFills { fields, .. } => fields.first().map(|f| f.reference.as_str()),
            Decision::Press { reference, .. }
            | Decision::Scroll { reference, .. }
            | Decision::Read { reference, .. } => reference.as_deref(),
            _ => None,
        }
    }

    /// The model's stated reason for the action, when it gave one.
    pub fn thought(&self) -> Option<&str> {
        match self {
            Decision::Navigate { thought, .. }
            | Decision::Click { thought, .. }
            | Decision::Fill { thought, .. }
            | Decision::StageFills { thought, .. }
            | Decision::Press { thought, .. }
            | Decision::Select { thought, .. }
            | Decision::Toggle { thought, .. }
            | Decision::Hover { thought, .. }
            | Decision::Scroll { thought, .. }
            | Decision::Wait { thought, .. }
            | Decision::SwitchTab { thought, .. }
            | Decision::NewTab { thought, .. }
            | Decision::CloseTab { thought, .. }
            | Decision::UploadFile { thought, .. }
            | Decision::HandleDialog { thought, .. }
            | Decision::UpdateWorkspace { thought, .. }
            | Decision::InvokePlaybook { thought, .. }
            | Decision::Extract { thought, .. }
            | Decision::Read { thought, .. }
            | Decision::Screenshot { thought, .. }
            | Decision::RequestAutofill { thought, .. } => thought.as_deref(),
            _ => None,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let cap = |s: &str, max: usize, what: &str| {
            if s.len() > max {
                Err(format!(
                    "the {what} is {} bytes, over the {max} byte cap",
                    s.len()
                ))
            } else {
                Ok(())
            }
        };
        if let Some(thought) = self.thought() {
            cap(thought, MAX_THOUGHT_BYTES, "thought")?;
        }
        match self {
            Decision::Navigate { url, .. } => {
                let trimmed = url.trim();
                if trimmed.is_empty() {
                    return Err("navigate needs a url".into());
                }
                let lower = trimmed.to_ascii_lowercase();
                if !lower.starts_with("https://") && !lower.starts_with("http://") {
                    return Err("navigate url must start with http:// or https://".into());
                }
                cap(url, 2048, "url")
            }
            Decision::Click { reference, .. }
            | Decision::Toggle { reference, .. }
            | Decision::Hover { reference, .. } => {
                if reference.trim().is_empty() {
                    return Err(format!("{} needs a reference", self.kind()));
                }
                cap(reference, 64, "reference")
            }
            Decision::Fill {
                reference, value, ..
            } => {
                if reference.trim().is_empty() {
                    return Err("fill needs a reference".into());
                }
                cap(reference, 64, "reference")?;
                cap(value, 8192, "value")
            }
            Decision::StageFills { fields, .. } => {
                if fields.is_empty() || fields.len() > 24 {
                    return Err("stage_fills needs between 1 and 24 fields".into());
                }
                for f in fields {
                    if f.reference.trim().is_empty() {
                        return Err("stage_fills field needs a reference".into());
                    }
                    cap(&f.reference, 64, "reference")?;
                    cap(&f.label, 160, "field label")?;
                    cap(&f.value, 8192, "field value")?;
                }
                Ok(())
            }
            Decision::Press { reference, key, .. } => {
                if let Some(r) = reference {
                    cap(r, 64, "reference")?;
                }
                crate::sessions::parse_key_name(key)?;
                Ok(())
            }
            Decision::Select {
                reference, option, ..
            } => {
                if reference.trim().is_empty() || option.trim().is_empty() {
                    return Err("select needs a reference and an option".into());
                }
                cap(reference, 64, "reference")?;
                cap(option, 512, "option")
            }
            Decision::Scroll {
                reference, edge, ..
            } => {
                if let Some(r) = reference {
                    cap(r, 64, "reference")?;
                }
                if let Some(e) = edge {
                    if !matches!(e.to_ascii_lowercase().as_str(), "top" | "bottom") {
                        return Err("scroll edge must be 'top' or 'bottom'".into());
                    }
                }
                Ok(())
            }
            Decision::Wait { kind, value, .. } => {
                crate::sessions::parse_wait_condition(kind, value.as_deref())?;
                Ok(())
            }
            Decision::SwitchTab { target_id, .. } | Decision::CloseTab { target_id, .. } => {
                if target_id.trim().is_empty() {
                    return Err("tab action needs a target_id".into());
                }
                cap(target_id, 128, "target_id")
            }
            Decision::NewTab { url, .. } => {
                if let Some(u) = url {
                    let lower = u.trim().to_ascii_lowercase();
                    if !lower.is_empty()
                        && !lower.starts_with("https://")
                        && !lower.starts_with("http://")
                    {
                        return Err("new_tab url must start with http:// or https://".into());
                    }
                    cap(u, 2048, "url")?;
                }
                Ok(())
            }
            Decision::UploadFile {
                reference, files, ..
            } => {
                if reference.trim().is_empty() || files.is_empty() {
                    return Err("upload_file needs a reference and at least one file".into());
                }
                cap(reference, 64, "reference")?;
                for f in files {
                    cap(f, 1024, "file path")?;
                }
                Ok(())
            }
            Decision::HandleDialog { prompt_text, .. } => {
                if let Some(p) = prompt_text {
                    cap(p, 2048, "prompt_text")?;
                }
                Ok(())
            }
            Decision::UpdateWorkspace {
                milestones,
                entities,
                ..
            } => {
                if milestones.len() > 24 || entities.len() > 32 {
                    return Err("update_workspace exceeds milestone/entity cap".into());
                }
                for m in milestones {
                    cap(&m.label, 240, "milestone label")?;
                }
                for e in entities {
                    if e.key.trim().is_empty() {
                        return Err("workspace entity needs a key".into());
                    }
                    cap(&e.key, 128, "entity key")?;
                    cap(&e.value, 2048, "entity value")?;
                    cap(&e.raw_quote, 2048, "entity raw_quote")?;
                }
                Ok(())
            }
            Decision::InvokePlaybook {
                playbook_id,
                params,
                ..
            } => {
                if playbook_id.trim().is_empty() {
                    return Err("invoke_playbook needs a playbook_id".into());
                }
                cap(playbook_id, 128, "playbook_id")?;
                if params.len() > 24 {
                    return Err("invoke_playbook allows at most 24 parameters".into());
                }
                for (k, v) in params {
                    cap(k, 128, "param key")?;
                    cap(v, 4096, "param value")?;
                }
                Ok(())
            }
            Decision::Extract { expression, .. } => {
                if expression.trim().is_empty() {
                    return Err("extract needs an expression".into());
                }
                cap(expression, 2048, "expression")
            }
            Decision::Read { reference, .. } => {
                if let Some(r) = reference {
                    cap(r, 64, "reference")?;
                }
                Ok(())
            }
            Decision::Screenshot { format, .. } => {
                if !matches!(format.to_ascii_lowercase().as_str(), "png" | "jpeg" | "jpg") {
                    return Err("screenshot format must be 'png' or 'jpeg'".into());
                }
                Ok(())
            }
            Decision::RequestHuman { kind, reason } => {
                if reason.trim().is_empty() {
                    return Err("request_human needs a reason".into());
                }
                cap(kind, 64, "kind")?;
                cap(reason, 1024, "reason")
            }
            Decision::RequestAutofill {
                preset_alias,
                fields,
                ..
            } => {
                if preset_alias.trim().is_empty() {
                    return Err("request_autofill needs a preset_alias".into());
                }
                if fields.len() > 24 {
                    return Err("request_autofill accepts at most 24 fields".into());
                }
                cap(preset_alias, 64, "preset_alias")
            }
            Decision::Done { result } => cap(result, 16_384, "result"),
            Decision::Fail { reason } => {
                if reason.trim().is_empty() {
                    return Err("fail needs a reason".into());
                }
                cap(reason, 2048, "reason")
            }
        }
    }
}

/// Deterministic JSON candidate repair pass for slightly malformed local/open-weights
/// model replies: strips closed `<think>` blocks, Markdown fences, JS comments
/// outside string literals, unescaped newlines/tabs inside strings, and trailing
/// commas before `}` or `]`.
pub fn repair_json_candidate(raw: &str) -> String {
    let mut body = raw.trim();
    if let Some((_, after_think)) = body.rsplit_once("</think>") {
        let trimmed = after_think.trim();
        if trimmed.contains('{') {
            body = trimmed;
        }
    }
    if body.starts_with("```") {
        body = body.trim_start_matches('`');
        if let Some(rest) = body.strip_prefix("json") {
            body = rest;
        } else {
            body = body.trim_start_matches("json");
        }
        body = body.trim_end_matches('`').trim();
    }

    // Pass 1: strip `//` and `/* ... */` comments outside strings and escape
    // raw literal control newlines/tabs inside strings.
    let mut pass1 = String::with_capacity(body.len());
    let mut chars = body.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;

    while let Some(c) = chars.next() {
        if in_string {
            if escaped {
                escaped = false;
                pass1.push(c);
            } else if c == '\\' {
                escaped = true;
                pass1.push(c);
            } else if c == '"' {
                in_string = false;
                pass1.push(c);
            } else if c == '\n' {
                pass1.push_str("\\n");
            } else if c == '\r' {
                pass1.push_str("\\r");
            } else if c == '\t' {
                pass1.push_str("\\t");
            } else {
                pass1.push(c);
            }
            continue;
        }

        if c == '"' {
            in_string = true;
            pass1.push(c);
            continue;
        }

        if c == '/' {
            if chars.peek() == Some(&'/') {
                chars.next();
                for nc in chars.by_ref() {
                    if nc == '\n' {
                        pass1.push('\n');
                        break;
                    }
                }
                continue;
            }
            if chars.peek() == Some(&'*') {
                chars.next();
                while let Some(nc) = chars.next() {
                    if nc == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
        }
        pass1.push(c);
    }

    // Pass 2: remove trailing commas before `}` or `]` outside strings.
    let mut out = String::with_capacity(pass1.len());
    let mut iter = pass1.chars().peekable();
    let mut in_str = false;
    let mut esc = false;

    while let Some(c) = iter.next() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            out.push(c);
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            continue;
        }
        if c == ',' {
            let mut lookahead = iter.clone();
            let mut drop_comma = false;
            while let Some(&nc) = lookahead.peek() {
                if nc.is_whitespace() {
                    lookahead.next();
                } else {
                    if nc == '}' || nc == ']' {
                        drop_comma = true;
                    }
                    break;
                }
            }
            if drop_comma {
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Self-reported confidence and uncertainty metadata extracted alongside a [`Decision`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DecisionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<String>,
}

/// Extracts optional `confidence` (`0.0..=1.0`) and `uncertainty` fields from a model JSON reply.
pub fn extract_decision_meta(reply: &str) -> DecisionMeta {
    let mut body = reply.trim();
    if let Some((_, after_think)) = body.rsplit_once("</think>") {
        let trimmed = after_think.trim();
        if trimmed.contains('{') {
            body = trimmed;
        }
    }
    for (idx, _) in body.match_indices('{') {
        let tail = &body[idx..];
        let mut stream = serde_json::Deserializer::from_str(tail).into_iter::<serde_json::Value>();
        if let Some(Ok(mut v)) = stream.next() {
            let _ = normalize_decision_value(&mut v);
            if v.get("action").and_then(|a| a.as_str()).is_some() {
                let confidence = v
                    .get("confidence")
                    .and_then(|c| c.as_f64())
                    .filter(|c| c.is_finite())
                    .map(|c| c.clamp(0.0, 1.0));
                let uncertainty = v
                    .get("uncertainty")
                    .and_then(|u| u.as_str())
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .map(str::to_string);
                return DecisionMeta {
                    confidence,
                    uncertainty,
                };
            }
        }
    }
    DecisionMeta::default()
}

fn copy_first_alias(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    canonical: &str,
    aliases: &[&str],
) -> bool {
    if obj.get(canonical).is_some_and(|v| !v.is_null()) {
        return false;
    }
    for &alias in aliases {
        if obj.get(alias).is_some_and(|v| !v.is_null()) {
            if let Some(val) = obj.remove(alias) {
                obj.insert(canonical.to_string(), val);
                return true;
            }
        }
    }
    false
}

/// Normalizes common Playwright / Puppeteer / browser-use / MCP action and field
/// aliases (such as `"action":"goto"` -> `"navigate"`, `"type"` -> `"fill"`,
/// `"ref"` -> `"reference"`) into Hollow's canonical [`Decision`] wire shape.
pub(crate) fn normalize_decision_value(v: &mut serde_json::Value) -> bool {
    let Some(obj) = v.as_object_mut() else {
        return false;
    };
    let mut changed = false;

    // 1. Unwrap inline tool-call envelopes (`{"name":"goto","arguments":{...}}`)
    // emitted directly inside `message.content`.
    if !obj.contains_key("action") {
        let tool_name = obj
            .get("name")
            .or_else(|| obj.get("tool"))
            .and_then(|n| n.as_str())
            .map(str::to_string);
        if let Some(name) = tool_name {
            let inner_val = obj
                .remove("arguments")
                .or_else(|| obj.remove("parameters"))
                .or_else(|| obj.remove("args"));
            if let Some(inner) = inner_val {
                let parsed_inner = match inner {
                    serde_json::Value::String(s) => {
                        serde_json::from_str::<serde_json::Value>(&s).ok()
                    }
                    other @ serde_json::Value::Object(_) => Some(other),
                    _ => None,
                };
                if let Some(serde_json::Value::Object(inner_map)) = parsed_inner {
                    for (k, val) in inner_map {
                        obj.entry(k).or_insert(val);
                    }
                }
            }
            obj.insert("action".into(), serde_json::Value::String(name));
            changed = true;
        } else if copy_first_alias(obj, "action", &["command", "type"]) {
            changed = true;
        }
    }

    let Some(raw_action) = obj
        .get("action")
        .and_then(|a| a.as_str())
        .map(str::to_string)
    else {
        return changed;
    };

    let mut norm = raw_action
        .trim()
        .to_ascii_lowercase()
        .replace(['-', ' '], "_");
    for prefix in ["mcp_hollow_", "hollow_", "browser_", "playwright_", "page_"] {
        if let Some(stripped) = norm.strip_prefix(prefix) {
            if !stripped.is_empty() {
                norm = stripped.to_string();
                break;
            }
        }
    }

    let canonical_action: &str = match norm.as_str() {
        "goto" | "go_to" | "go_to_url" | "open" | "open_url" | "visit" | "visit_url" | "browse"
        | "load_url" => "navigate",
        "click_element" | "left_click" | "single_click" | "tap" | "press_button" => "click",
        "type" | "type_text" | "input" | "input_text" | "enter_text" | "set_value"
        | "fill_input" | "write" => "fill",
        "press_key" | "send_keys" | "key" | "key_press" | "keydown" | "keyboard_press" => "press",
        "select_option" | "choose" | "choose_option" | "dropdown_select" => "select",
        "check" | "uncheck" | "toggle_checkbox" => "toggle",
        "mouse_over" | "mouseover" | "move_to" => "hover",
        "scroll_down" => {
            if !obj.contains_key("dy") {
                obj.insert("dy".into(), serde_json::json!(480.0));
            }
            "scroll"
        }
        "scroll_up" => {
            if !obj.contains_key("dy") {
                obj.insert("dy".into(), serde_json::json!(-480.0));
            }
            "scroll"
        }
        "scroll_to_bottom" => {
            if !obj.contains_key("edge") {
                obj.insert("edge".into(), serde_json::Value::String("bottom".into()));
            }
            "scroll"
        }
        "scroll_to_top" => {
            if !obj.contains_key("edge") {
                obj.insert("edge".into(), serde_json::Value::String("top".into()));
            }
            "scroll"
        }
        "sleep" | "wait_for" | "wait_for_timeout" | "delay" | "pause" => "wait",
        "open_tab" | "create_tab" | "new_page" => "new_tab",
        "activate_tab" | "focus_tab" | "select_tab" => "switch_tab",
        "upload" | "set_input_files" => "upload_file",
        "dialog" => "handle_dialog",
        "accept_dialog" => {
            obj.entry("accept").or_insert(serde_json::Value::Bool(true));
            "handle_dialog"
        }
        "dismiss_dialog" => {
            obj.entry("accept")
                .or_insert(serde_json::Value::Bool(false));
            "handle_dialog"
        }
        "evaluate" | "eval" | "js" | "run_js" | "execute_script" | "extract_content" => "extract",
        "read_page" | "get_text" | "read_text" => "read",
        "ask_human" | "ask_user" | "human" | "escalate" | "pause_for_human" | "wait_for_human" => {
            "request_human"
        }
        "autofill" | "fill_card" | "fill_preset" => "request_autofill",
        "finish" | "complete" | "answer" | "final_answer" | "succeed" => "done",
        "abort" | "give_up" | "error" => "fail",
        other => other,
    };

    if canonical_action != raw_action {
        obj.insert(
            "action".into(),
            serde_json::Value::String(canonical_action.to_string()),
        );
        changed = true;
    }

    changed |= copy_first_alias(
        obj,
        "thought",
        &["reasoning", "rationale", "why", "explanation"],
    );

    const REF_ALIASES: &[&str] = &[
        "ref",
        "ref_id",
        "element",
        "element_id",
        "target",
        "selector",
        "id",
    ];

    match canonical_action {
        "navigate" | "new_tab" => {
            changed |= copy_first_alias(
                obj,
                "url",
                &["href", "uri", "link", "target_url", "address"],
            );
        }
        "click" | "toggle" | "hover" => {
            changed |= copy_first_alias(obj, "reference", REF_ALIASES);
        }
        "fill" => {
            changed |= copy_first_alias(obj, "reference", REF_ALIASES);
            changed |= copy_first_alias(obj, "value", &["text", "input", "content"]);
        }
        "stage_fills" => {
            if let Some(fields) = obj.get_mut("fields").and_then(|f| f.as_array_mut()) {
                for item in fields {
                    if let Some(item_obj) = item.as_object_mut() {
                        changed |= copy_first_alias(
                            item_obj,
                            "reference",
                            &["ref", "ref_id", "element", "element_id", "id"],
                        );
                        changed |=
                            copy_first_alias(item_obj, "value", &["text", "input", "content"]);
                    }
                }
            }
        }
        "press" => {
            changed |= copy_first_alias(
                obj,
                "reference",
                &["ref", "ref_id", "element", "element_id"],
            );
            changed |= copy_first_alias(obj, "key", &["keys", "key_name", "button"]);
        }
        "select" => {
            changed |= copy_first_alias(
                obj,
                "reference",
                &["ref", "ref_id", "element", "element_id", "id"],
            );
            changed |= copy_first_alias(obj, "option", &["value", "label", "text", "choice"]);
        }
        "scroll" => {
            changed |= copy_first_alias(
                obj,
                "reference",
                &["ref", "ref_id", "element", "element_id"],
            );
            if !obj.contains_key("dy") && !obj.contains_key("edge") {
                if let Some(dir) = obj
                    .get("direction")
                    .and_then(|d| d.as_str())
                    .map(|s| s.trim().to_ascii_lowercase())
                {
                    let amount = obj
                        .get("amount")
                        .or_else(|| obj.get("pixels"))
                        .and_then(|a| a.as_f64())
                        .filter(|a| a.is_finite() && *a > 0.0)
                        .unwrap_or(480.0);
                    match dir.as_str() {
                        "up" => {
                            obj.insert("dy".into(), serde_json::json!(-amount));
                            changed = true;
                        }
                        "down" => {
                            obj.insert("dy".into(), serde_json::json!(amount));
                            changed = true;
                        }
                        "top" | "bottom" => {
                            obj.insert("edge".into(), serde_json::Value::String(dir));
                            changed = true;
                        }
                        _ => {}
                    }
                }
            }
        }
        "wait" => {
            changed |= copy_first_alias(
                obj,
                "timeout_ms",
                &["ms", "duration_ms", "milliseconds", "timeout"],
            );
            if !obj.contains_key("timeout_ms") {
                if let Some(secs) = obj.get("seconds").and_then(|s| s.as_f64()) {
                    if secs.is_finite() && secs >= 0.0 {
                        obj.insert(
                            "timeout_ms".into(),
                            serde_json::json!((secs * 1000.0).round() as u64),
                        );
                        changed = true;
                    }
                }
            }
            if let Some(kind_str) = obj
                .get("kind")
                .and_then(|k| k.as_str())
                .map(|s| s.trim().to_ascii_lowercase())
            {
                match kind_str.as_str() {
                    "timeout" | "delay" | "sleep" | "time" | "ms" | "idle" => {
                        obj.insert(
                            "kind".into(),
                            serde_json::Value::String("network_idle".into()),
                        );
                        changed = true;
                    }
                    "domcontentloaded" | "navigation" | "page_load" => {
                        obj.insert("kind".into(), serde_json::Value::String("load".into()));
                        changed = true;
                    }
                    _ => {}
                }
            }
        }
        "switch_tab" | "close_tab" => {
            changed |= copy_first_alias(obj, "target_id", &["tab_id", "tab", "id", "page_id"]);
        }
        "upload_file" => {
            changed |= copy_first_alias(
                obj,
                "reference",
                &["ref", "ref_id", "element", "element_id", "id"],
            );
            if !obj.contains_key("files") {
                if let Some(single) = obj
                    .remove("file")
                    .or_else(|| obj.remove("path"))
                    .or_else(|| obj.remove("file_path"))
                {
                    if single.is_string() {
                        obj.insert("files".into(), serde_json::Value::Array(vec![single]));
                        changed = true;
                    } else if single.is_array() {
                        obj.insert("files".into(), single);
                        changed = true;
                    }
                }
            }
        }
        "extract" => {
            changed |= copy_first_alias(
                obj,
                "expression",
                &["script", "code", "js", "javascript", "query"],
            );
            if !obj.contains_key("expression") && norm == "extract_content" {
                obj.insert(
                    "expression".into(),
                    serde_json::Value::String(
                        "document.body ? document.body.innerText.slice(0, 4000) : ''".into(),
                    ),
                );
                changed = true;
            }
        }
        "read" => {
            changed |= copy_first_alias(
                obj,
                "reference",
                &["ref", "ref_id", "element", "element_id"],
            );
            changed |= copy_first_alias(obj, "from", &["offset", "start"]);
        }
        "screenshot" if obj.get("format").is_none_or(|f| f.is_null()) => {
            obj.insert("action".into(), serde_json::Value::String("extract".into()));
            obj.insert(
                "expression".into(),
                serde_json::Value::String(
                    "document.body ? document.body.innerText.slice(0, 4000) : ''".into(),
                ),
            );
            changed = true;
        }
        "request_human" => {
            changed |= copy_first_alias(
                obj,
                "reason",
                &["message", "question", "prompt", "text", "explanation"],
            );
        }
        "request_autofill" => {
            changed |= copy_first_alias(obj, "preset_alias", &["alias", "preset", "card_alias"]);
        }
        "done" => {
            changed |= copy_first_alias(
                obj,
                "result",
                &["answer", "output", "summary", "message", "text", "response"],
            );
        }
        "fail" => {
            changed |=
                copy_first_alias(obj, "reason", &["error", "message", "explanation", "text"]);
        }
        _ => {}
    }

    changed
}

/// Parses a model reply into a [`Decision`].
///
/// Models are told to answer with JSON and mostly do; the rest answer with
/// JSON in a Markdown fence, with prose around it, or with minor trailing
/// commas/comments. Stripping fences, scanning candidate `{` offsets, and
/// applying [`repair_json_candidate`] handles benign formatting noise while
/// keeping any genuinely invalid reply diagnosable with the raw reply echoed.
pub fn parse_decision(reply: &str) -> Result<Decision, String> {
    let mut body = reply.trim();
    if body.contains("<think>") && !body.contains("</think>") {
        return Err("the reply contained an unclosed <think> block".into());
    }
    if let Some((_, after_think)) = body.rsplit_once("</think>") {
        let trimmed = after_think.trim();
        if trimmed.contains('{') || !body.contains('{') {
            body = trimmed;
        }
    }
    if body.starts_with("```") {
        body = body.trim_start_matches('`');
        if let Some(rest) = body.strip_prefix("json") {
            body = rest;
        } else {
            body = body.trim_start_matches("json");
        }
        body = body.trim_end_matches('`').trim();
    } else if let Some(fence_idx) = body.find("```json") {
        let after = &body[fence_idx + 7..];
        if let Some(end_idx) = after.find("```") {
            let fenced = after[..end_idx].trim();
            if fenced.contains('{') {
                body = fenced;
            }
        }
    }
    let Some(first_open) = body.find('{') else {
        let snippet = preview_body_snippet(body, 220);
        return Err(if snippet.is_empty() {
            "the reply contained no JSON object".into()
        } else {
            format!("the reply contained no JSON object: {snippet}")
        });
    };
    let last_close = body.rfind('}').ok_or("the reply's JSON was not closed")?;
    if last_close < first_open {
        return Err("the reply's JSON was not closed".into());
    }

    let mut last_err = None;
    if let Some(decision) = scan_for_decision(body, &mut last_err)? {
        return Ok(decision);
    }

    let repaired = repair_json_candidate(body);
    if repaired != body {
        if let Some(decision) = scan_for_decision(&repaired, &mut last_err)? {
            return Ok(decision);
        }
    }

    let slice = &body[first_open..=last_close];
    let err = last_err.unwrap_or_else(|| serde_json::from_str::<Decision>(slice).unwrap_err());
    Err(format!("could not read the action ({err}): {reply}"))
}

fn scan_for_decision(
    body: &str,
    last_err: &mut Option<serde_json::Error>,
) -> Result<Option<Decision>, String> {
    for (idx, _) in body.match_indices('{') {
        let tail = &body[idx..];
        if let Some(decision) = try_parse_decision_candidate(tail, last_err)? {
            return Ok(Some(decision));
        }
        // Repair a missing closing quote before the final `}` that some local
        // fine-tuned models omit at the end of a long `thought` string.
        if tail.ends_with('}') && !tail.ends_with("\"}}") {
            let without_brace = tail[..tail.len() - 1].trim_end();
            if !without_brace.ends_with('"') {
                let repaired = format!("{without_brace}\"}}");
                if let Some(decision) = try_parse_decision_candidate(&repaired, last_err)? {
                    return Ok(Some(decision));
                }
            }
        }
    }
    Ok(None)
}

fn try_parse_decision_candidate(
    candidate: &str,
    last_err: &mut Option<serde_json::Error>,
) -> Result<Option<Decision>, String> {
    let mut val_stream =
        serde_json::Deserializer::from_str(candidate).into_iter::<serde_json::Value>();
    if let Some(res) = val_stream.next() {
        match res {
            Ok(mut v) => {
                let _ = normalize_decision_value(&mut v);
                match serde_json::from_value::<Decision>(v) {
                    Ok(decision) => {
                        decision.validate()?;
                        return Ok(Some(decision));
                    }
                    Err(e) => {
                        if last_err.is_none() || candidate.starts_with("{\"action\"") {
                            *last_err = Some(e);
                        }
                    }
                }
            }
            Err(e) => {
                if last_err.is_none() || candidate.starts_with("{\"action\"") {
                    *last_err = Some(e);
                }
            }
        }
    }
    Ok(None)
}

/// Bounds and single-lines a raw response body or snippet so error payloads
/// and structured logs stay readable and UTF-8 safe.
pub(crate) fn preview_body_snippet(raw: &str, max_chars: usize) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    let mut chars = collapsed.chars();
    for _ in 0..max_chars {
        match chars.next() {
            Some(c) => out.push(c),
            None => return out,
        }
    }
    if chars.next().is_some() {
        out.push('…');
    }
    out
}
