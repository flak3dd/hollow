//! Tier 3 (`MinimalBuiltinDriver`, `<350` LoC) — zero-binary OpenAI-compatible
//! `chat/completions` fallback micro-loop driving `SessionHub` directly.

use super::driver::{
    DriverFuture, HarnessControl, HarnessDriver, HarnessError, HarnessEvent, HarnessKind,
    HarnessOutcome, HarnessRunContext,
};
use crate::sessions::{
    classify_session_action_risk, SessionAction, SessionObserveRequest, SessionRiskClass,
};
use hollow_cdp::PageSnapshot;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const MAX_BUILTIN_TURNS: u32 = 25;

#[derive(Debug, Clone, Default)]
pub struct MinimalBuiltinDriver;

impl MinimalBuiltinDriver {
    pub fn new() -> Self {
        Self
    }
}

impl HarnessDriver for MinimalBuiltinDriver {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Tier3MinimalBuiltin
    }

    fn run_session<'a>(
        &'a self,
        ctx: HarnessRunContext,
        events_tx: mpsc::Sender<HarnessEvent>,
        mut control_rx: mpsc::Receiver<HarnessControl>,
    ) -> DriverFuture<'a> {
        Box::pin(async move {
            if !ctx.config.has_model() {
                return Err(HarnessError::NotAvailable(
                    "No model endpoint configured in agent.json".into(),
                ));
            }
            let client = reqwest::Client::builder()
                .timeout(ctx.config.effective_timeout())
                .build()
                .map_err(|e| HarnessError::Fatal(format!("HTTP client init failed: {e}")))?;

            let base = ctx.config.base_url.trim().trim_end_matches('/');
            let endpoint = format!("{base}/chat/completions");
            let max_turns = ctx.max_steps.clamp(1, MAX_BUILTIN_TURNS);
            let tools = builtin_tools_schema();

            let mut messages = vec![
                json!({
                    "role": "system",
                    "content": "You are Hollow's built-in browser fallback loop. Call `browser_observe` to inspect the live page, `browser_act` to interact using element `ref_id`s or `{{secret:alias.field}}` vault handles, and `finish_task` when the goal is achieved."
                }),
                json!({ "role": "user", "content": ctx.prompt }),
            ];

            let mut last_snapshot: Option<PageSnapshot> = None;
            let (mut total_prompt, mut total_completion) = (0u64, 0u64);

            for turn in 1..=max_turns {
                while let Ok(ctrl) = control_rx.try_recv() {
                    match ctrl {
                        HarnessControl::Cancel => return Err(HarnessError::Cancelled),
                        HarnessControl::Steer { message } => {
                            messages.push(json!({ "role": "user", "content": message }));
                        }
                        _ => {}
                    }
                }

                let _ = events_tx
                    .send(HarnessEvent::StatusChanged {
                        phase: "thinking".into(),
                        detail: Some(format!("Turn {turn}/{max_turns}")),
                    })
                    .await;

                let mut req = client.post(&endpoint).json(&json!({
                    "model": ctx.config.model.trim(),
                    "messages": messages,
                    "tools": tools,
                    "tool_choice": "auto",
                }));
                if let Some(k) = ctx
                    .config
                    .api_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|k| !k.is_empty())
                {
                    req = req.bearer_auth(k);
                }

                let resp = req
                    .send()
                    .await
                    .map_err(|e| HarnessError::RecoverableCrash {
                        reason: format!("model request failed: {e}"),
                    })?;
                let status = resp.status();
                let body_text = resp.text().await.unwrap_or_default();
                if !status.is_success() {
                    let msg = format!("HTTP {status}: {body_text}");
                    return if status.as_u16() == 429 || status.is_server_error() {
                        Err(HarnessError::RecoverableCrash { reason: msg })
                    } else {
                        Err(HarnessError::Fatal(msg))
                    };
                }

                let parsed: Value = serde_json::from_str(&body_text)
                    .map_err(|e| HarnessError::Fatal(format!("Invalid model JSON: {e}")))?;
                if let Some(u) = parsed.get("usage") {
                    let pt = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
                    let ct = u
                        .get("completion_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    total_prompt = total_prompt.saturating_add(pt);
                    total_completion = total_completion.saturating_add(ct);
                    let _ = events_tx
                        .send(HarnessEvent::UsageReported {
                            prompt_tokens: pt as u32,
                            completion_tokens: ct as u32,
                        })
                        .await;
                }

                let Some(msg) = parsed.pointer("/choices/0/message").cloned() else {
                    return Err(HarnessError::Fatal("Missing choices[0].message".into()));
                };
                let text = msg
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let calls = msg
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                messages.push(msg);

                if calls.is_empty() {
                    let final_text = if text.is_empty() {
                        "Completed.".into()
                    } else {
                        text
                    };
                    return Ok(make_outcome(final_text, total_prompt, total_completion));
                }

                for tc in calls {
                    let tc_id = tc
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("call")
                        .to_string();
                    let fn_name = tc
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let raw_args = tc
                        .pointer("/function/arguments")
                        .and_then(Value::as_str)
                        .unwrap_or("{}");
                    let args_val: Value =
                        serde_json::from_str(raw_args).unwrap_or_else(|_| json!({}));

                    if fn_name == "finish_task" {
                        let fallback = if text.is_empty() { "Completed." } else { &text };
                        let summary = args_val
                            .get("summary")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or(fallback)
                            .to_string();
                        return Ok(make_outcome(summary, total_prompt, total_completion));
                    }

                    let tool_output = execute_builtin_tool(
                        &ctx,
                        &events_tx,
                        &mut control_rx,
                        &mut last_snapshot,
                        turn,
                        fn_name,
                        raw_args,
                        args_val,
                    )
                    .await?;
                    messages.push(
                        json!({ "role": "tool", "tool_call_id": tc_id, "content": tool_output }),
                    );
                }
            }

            Err(HarnessError::Fatal(format!(
                "MinimalBuiltinDriver reached the {max_turns}-turn ceiling without finishing"
            )))
        })
    }
}

fn make_outcome(final_text: String, prompt_tokens: u64, completion_tokens: u64) -> HarnessOutcome {
    HarnessOutcome {
        structured_result: serde_json::from_str(&final_text).ok(),
        final_text,
        tier_used: HarnessKind::Tier3MinimalBuiltin,
        prompt_tokens,
        completion_tokens,
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_builtin_tool(
    ctx: &HarnessRunContext,
    events_tx: &mpsc::Sender<HarnessEvent>,
    control_rx: &mut mpsc::Receiver<HarnessControl>,
    last_snapshot: &mut Option<PageSnapshot>,
    turn: u32,
    fn_name: &str,
    raw_args: &str,
    args_val: Value,
) -> Result<String, HarnessError> {
    let started = Instant::now();
    match fn_name {
        "browser_observe" => {
            let req = SessionObserveRequest {
                compact_delta: turn > 1,
                ..Default::default()
            };
            match ctx
                .sessions
                .observe_with_lease(&ctx.session_id, req, Some(&ctx.lease_id))
                .await
            {
                Ok(o) => {
                    *last_snapshot = Some(o.snapshot.clone());
                    let text: String = o.snapshot.text.chars().take(4_000).collect();
                    Ok(json!({
                        "url": o.snapshot.url,
                        "title": o.snapshot.title,
                        "elements": o.snapshot.elements,
                        "text": text,
                    })
                    .to_string())
                }
                Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
            }
        }
        "browser_act" => {
            let kind_str = args_val
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("act")
                .to_string();
            let Ok(action) = serde_json::from_value::<SessionAction>(args_val) else {
                return Ok(json!({ "error": "invalid action JSON" }).to_string());
            };
            let label = format!("browser_act ({kind_str})");
            let _ = events_tx
                .send(HarnessEvent::StepStarted {
                    step_index: turn,
                    label: label.clone(),
                })
                .await;
            if !ctx.auto_approve
                && last_snapshot.as_ref().is_some_and(|s| {
                    classify_session_action_risk(&action, &s.url, &s.elements, false)
                        == SessionRiskClass::HighStakesCommit
                })
            {
                let url = last_snapshot.as_ref().map(|s| s.url.clone());
                let _ = events_tx
                    .send(HarnessEvent::ApprovalRequired {
                        kind: "high_stakes_action".into(),
                        title: format!("Approve {label}"),
                        detail: raw_args.chars().take(200).collect(),
                        target_url: url,
                    })
                    .await;
                if !await_builtin_approval(control_rx).await? {
                    return Ok("{\"error\":\"Action declined by operator\"}".into());
                }
            }
            match ctx
                .sessions
                .act_with_lease(&ctx.session_id, action, Some(&ctx.lease_id))
                .await
            {
                Ok(res) => {
                    let _ = events_tx
                        .send(HarnessEvent::StepCompleted {
                            step_index: turn,
                            action_name: "browser_act".into(),
                            label,
                            outcome: res.outcome.clone(),
                            elapsed_ms: started.elapsed().as_millis() as u64,
                        })
                        .await;
                    Ok(serde_json::to_string(&res).unwrap_or_default())
                }
                Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
            }
        }
        other => Ok(json!({ "error": format!("unknown tool `{other}`") }).to_string()),
    }
}

async fn await_builtin_approval(
    control_rx: &mut mpsc::Receiver<HarnessControl>,
) -> Result<bool, HarnessError> {
    while let Some(ctrl) = tokio::time::timeout(Duration::from_secs(600), control_rx.recv())
        .await
        .map_err(|_| HarnessError::Fatal("Timed out awaiting operator approval".into()))?
    {
        match ctrl {
            HarnessControl::ResolveApproval { approved, .. } => return Ok(approved),
            HarnessControl::Cancel => return Err(HarnessError::Cancelled),
            _ => continue,
        }
    }
    Err(HarnessError::Cancelled)
}

fn builtin_tools_schema() -> Value {
    serde_json::from_str(
        r#"[
          {"type":"function","function":{"name":"browser_observe","description":"Observe the live browser tab (interactive element ref_ids, URL, title, and visible text).","parameters":{"type":"object","properties":{}}}},
          {"type":"function","function":{"name":"browser_act","description":"Perform one browser action (`kind` = navigate, click, fill, press, select, scroll, extract, wait).","parameters":{"type":"object","properties":{"kind":{"type":"string"},"url":{"type":"string"},"ref_id":{"type":"integer"},"value":{"type":"string"},"key":{"type":"string"},"direction":{"type":"string"},"expression":{"type":"string"},"ms":{"type":"integer"}},"required":["kind"]}}},
          {"type":"function","function":{"name":"finish_task","description":"Complete the task with the final user-facing answer or markdown report.","parameters":{"type":"object","properties":{"summary":{"type":"string"}},"required":["summary"]}}}
        ]"#,
    )
    .expect("valid builtin tools JSON")
}
