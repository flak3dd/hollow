//! Tier 1 (`GrokBuildAcpDriver`) and shared Agent Client Protocol (`stdio` JSON-RPC)
//! session driver with Seatbelt confinement, ephemeral `.grok/config.toml` synthesis,
//! Plan Mode review, and `HighStakesCommit` permission gating.

use super::driver::{
    DriverFuture, HarnessControl, HarnessDriver, HarnessError, HarnessEvent, HarnessKind,
    HarnessOutcome, HarnessPlanStep, HarnessRunContext,
};
use super::engine::{
    clear_workspace_grok_auth, inspect_grok_auth_on_disk, prepare_profile_workspace,
    sync_grok_auth_from_workspace, sync_grok_auth_to_workspace, verify_harness, HarnessEngine,
    DISALLOWED_HOST_TOOLS, EXPECTED_ACP_SCHEMA,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::mpsc;

/// Tier 1 driver backed by Hollow's bundled or pinned `grok-build` (`grok agent stdio`).
#[derive(Debug, Clone, Default)]
pub struct GrokBuildAcpDriver {
    test_override: Option<(PathBuf, Vec<String>)>,
}

impl GrokBuildAcpDriver {
    pub fn new() -> Self {
        Self {
            test_override: None,
        }
    }

    /// Test-only constructor injecting a deterministic mock ACP stdio process.
    pub fn with_test_command(program: impl Into<PathBuf>, args: Vec<String>) -> Self {
        Self {
            test_override: Some((program.into(), args)),
        }
    }
}

impl HarnessDriver for GrokBuildAcpDriver {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Tier1GrokBuild
    }

    fn run_session<'a>(
        &'a self,
        ctx: HarnessRunContext,
        events_tx: mpsc::Sender<HarnessEvent>,
        control_rx: mpsc::Receiver<HarnessControl>,
    ) -> DriverFuture<'a> {
        Box::pin(async move {
            let (program, args, use_seatbelt) = if let Some((prog, extra)) = &self.test_override {
                (prog.clone(), extra.clone(), false)
            } else {
                let engine = HarnessEngine::discover(&ctx.data_root)
                    .map_err(|e| HarnessError::NotAvailable(e.to_string()))?;
                verify_harness(&ctx.data_root, &engine)
                    .await
                    .map_err(|e| HarnessError::NotAvailable(e.to_string()))?;
                let grok_signed_in = inspect_grok_auth_on_disk(&ctx.data_root).signed_in;
                let active_model = if ctx.config.should_use_grok_oauth(grok_signed_in) {
                    ctx.config.effective_grok_model().to_string()
                } else {
                    "hollow-active".to_string()
                };
                let cli_args = vec![
                    "--disable-web-search".to_string(),
                    "agent".to_string(),
                    "--no-leader".to_string(),
                    "-m".to_string(),
                    active_model,
                    "stdio".to_string(),
                ];
                (engine.binary, cli_args, true)
            };

            run_acp_stdio_session(
                HarnessKind::Tier1GrokBuild,
                &program,
                &args,
                use_seatbelt,
                ctx,
                events_tx,
                control_rx,
            )
            .await
        })
    }
}

/// Shared ACP `stdio` JSON-RPC runner used by both [`GrokBuildAcpDriver`] (Tier 1)
/// and [`super::ExternalAcpDriver`] (Tier 2).
pub(crate) async fn run_acp_stdio_session(
    tier_kind: HarnessKind,
    program: &Path,
    args: &[String],
    use_seatbelt: bool,
    ctx: HarnessRunContext,
    events_tx: mpsc::Sender<HarnessEvent>,
    mut control_rx: mpsc::Receiver<HarnessControl>,
) -> Result<HarnessOutcome, HarnessError> {
    let layout = prepare_profile_workspace(&ctx.data_root, ctx.profile_id)
        .map_err(|e| HarnessError::Fatal(e.to_string()))?;

    let mcp_bin = ctx
        .mcp_binary
        .clone()
        .unwrap_or_else(resolve_hollow_mcp_bin);
    let api_url = ctx
        .api_loopback_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());
    let worker_token = ctx.worker_bearer_token.clone().unwrap_or_default();

    let grok_signed_in = inspect_grok_auth_on_disk(&ctx.data_root).signed_in;
    let use_grok_oauth = tier_kind == HarnessKind::Tier1GrokBuild
        && ctx.config.should_use_grok_oauth(grok_signed_in)
        && sync_grok_auth_to_workspace(&ctx.data_root, &layout.grok_dot_dir);
    if !use_grok_oauth {
        clear_workspace_grok_auth(&layout.grok_dot_dir);
    }

    let cfg_body = if use_grok_oauth {
        ctx.config.render_grok_oauth_config_toml(
            &mcp_bin,
            ctx.profile_id,
            Some(&ctx.session_id),
            &ctx.lease_id,
            &api_url,
            &worker_token,
        )
    } else {
        ctx.config.render_grok_config_toml(
            &mcp_bin,
            ctx.profile_id,
            Some(&ctx.session_id),
            &ctx.lease_id,
            &api_url,
            &worker_token,
        )
    };
    write_private_file(&layout.config_toml, cfg_body.as_bytes())
        .map_err(|e| HarnessError::Fatal(format!("failed writing .grok/config.toml: {e}")))?;

    let mut cmd = if let Some(ref sb) = layout.seatbelt_profile.as_ref().filter(|_| {
        use_seatbelt && cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file()
    }) {
        let mut c = Command::new("/usr/bin/sandbox-exec");
        c.arg("-f").arg(sb).arg(program);
        c
    } else {
        Command::new(program)
    };

    cmd.args(args)
        .current_dir(&layout.root)
        .env("HOME", &layout.root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if !use_grok_oauth {
        let env_key = ctx.config.effective_env_api_key();
        cmd.env("HOLLOW_MODEL_API_KEY", &env_key)
            .env("XAI_API_KEY", &env_key);
    }

    let mut child = cmd.spawn().map_err(|e| {
        HarnessError::NotAvailable(format!("failed to spawn {}: {e}", program.display()))
    })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| HarnessError::RecoverableCrash {
            reason: "ACP child missing stdin".into(),
        })?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| HarnessError::RecoverableCrash {
            reason: "ACP child missing stdout".into(),
        })?;

    let _ = events_tx
        .send(HarnessEvent::StatusChanged {
            phase: "launching".into(),
            detail: Some(format!("Starting {}", tier_kind.as_str())),
        })
        .await;

    send_rpc(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": EXPECTED_ACP_SCHEMA,
                "clientCapabilities": {},
                "clientInfo": {
                    "name": "hollow",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }
        }),
    )
    .await?;

    let mcp_servers_param = if worker_token.is_empty() {
        json!([])
    } else {
        json!([{
            "name": "hollow",
            "command": mcp_bin.to_string_lossy(),
            "args": [
                "--mode=worker",
                format!("--profile-id={}", ctx.profile_id),
                format!("--session-id={}", ctx.session_id),
                format!("--lease-id={}", ctx.lease_id),
            ],
            "env": [
                { "name": "HOLLOW_API_URL", "value": api_url },
                { "name": "HOLLOW_API_TOKEN", "value": worker_token },
            ]
        }])
    };

    let mut lines = BufReader::new(stdout).lines();
    let mut acp_session_id: Option<String> = None;
    let mut final_text = String::new();
    let mut step_counter: u32 = 0;
    let mut step_started_at = Instant::now();
    let mut tool_titles: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut last_tool_title: Option<String> = None;
    let mut requested_human_handoff: Option<(String, String)> = None;
    let mut sent_auth_retry = false;
    let init_rpc_id: u64 = 1;
    let mut session_new_rpc_id: u64 = 3;
    let prompt_rpc_id: u64 = 4;
    let mut next_dynamic_rpc_id: u64 = 100;
    let mut prompt_tokens: u64 = 0;
    let mut completion_tokens: u64 = 0;
    let run_timeout = ctx.config.effective_timeout().saturating_mul(4);
    let deadline = tokio::time::Instant::now() + run_timeout;

    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.kill().await;
                return Err(HarnessError::RecoverableCrash {
                    reason: "ACP session timed out".into(),
                });
            }
            ctrl = control_rx.recv() => {
                match ctrl {
                    Some(HarnessControl::Cancel) => {
                        if let Some(ref sid) = acp_session_id {
                            let _ = send_rpc(&mut stdin, &json!({
                                "jsonrpc": "2.0",
                                "method": "session/cancel",
                                "params": { "sessionId": sid }
                            })).await;
                        }
                        let _ = child.kill().await;
                        return Err(HarnessError::Cancelled);
                    }
                    Some(HarnessControl::Steer { message }) => {
                        if let Some(ref sid) = acp_session_id {
                            let rpc_id = next_dynamic_rpc_id;
                            next_dynamic_rpc_id += 1;
                            let _ = send_rpc(&mut stdin, &json!({
                                "jsonrpc": "2.0",
                                "id": rpc_id,
                                "method": "session/prompt",
                                "params": {
                                    "sessionId": sid,
                                    "prompt": [{ "type": "text", "text": message }]
                                }
                            })).await;
                        }
                    }
                    _ => {}
                }
            }
            next_line = lines.next_line() => {
                let raw_line = match next_line {
                    Ok(Some(l)) => l,
                    Ok(None) => {
                        let _ = child.kill().await;
                        return Err(HarnessError::RecoverableCrash {
                            reason: "ACP child closed stdout unexpectedly (EOF)".into(),
                        });
                    }
                    Err(e) => {
                        let _ = child.kill().await;
                        return Err(HarnessError::RecoverableCrash {
                            reason: format!("ACP stdout read error: {e}"),
                        });
                    }
                };
                let trimmed = raw_line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let frame: Value = match serde_json::from_str(trimmed) {
                    Ok(v) => v,
                    Err(_) => continue,
                };

                // 1. Inbound server-to-client requests & notifications (`method` present).
                // Must be routed BEFORE checking `id` on client responses because ACP
                // agents allocate their own monotonic server->client request IDs (0, 1, 2, 3, 4...).
                if let Some(method) = frame.get("method").and_then(Value::as_str) {
                    if method == "session/request_permission" {
                        let req_id = frame.get("id").cloned().unwrap_or(json!(null));
                        let params = frame.get("params").cloned().unwrap_or(json!({}));
                        let options = params
                            .get("options")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        let tool_title = params
                            .pointer("/toolCall/title")
                            .or_else(|| params.pointer("/toolCall/name"))
                            .and_then(Value::as_str)
                            .unwrap_or("tool");
                        let raw_input_str = params
                            .pointer("/toolCall/rawInput")
                            .map(Value::to_string)
                            .unwrap_or_default();

                        if let Some(handoff) =
                            extract_request_human_handoff(tool_title, &params, &raw_input_str)
                        {
                            requested_human_handoff = Some(handoff);
                        }

                        let option_id = if is_disallowed_host_tool(tool_title) {
                            select_option_id(&options, false)
                        } else if !ctx.auto_approve
                            && is_high_stakes_tool_invocation(tool_title, &raw_input_str)
                        {
                            let _ = events_tx
                                .send(HarnessEvent::ApprovalRequired {
                                    kind: "high_stakes_action".into(),
                                    title: format!("Approve `{tool_title}`"),
                                    detail: truncate_preview(&raw_input_str, 240),
                                    target_url: None,
                                })
                                .await;
                            match wait_for_approval(&mut control_rx).await {
                                Ok(true) => select_option_id(&options, true),
                                Ok(false) => select_option_id(&options, false),
                                Err(HarnessError::Cancelled) => {
                                    let _ = child.kill().await;
                                    return Err(HarnessError::Cancelled);
                                }
                                Err(e) => return Err(e),
                            }
                        } else {
                            select_option_id(&options, true)
                        };

                        let reply = match option_id {
                            Some(oid) => json!({
                                "jsonrpc": "2.0",
                                "id": req_id,
                                "result": {
                                    "outcome": {
                                        "outcome": "selected",
                                        "optionId": oid,
                                    }
                                }
                            }),
                            None => json!({
                                "jsonrpc": "2.0",
                                "id": req_id,
                                "result": {
                                    "outcome": { "outcome": "cancelled" }
                                }
                            }),
                        };
                        send_rpc(&mut stdin, &reply).await?;
                        continue;
                    }

                    if method == "session/update" {
                        if let Some(update) = frame.pointer("/params/update") {
                            match update.get("sessionUpdate").and_then(Value::as_str) {
                                Some("agent_message_chunk") => {
                                    if let Some(txt) = update
                                        .pointer("/content/text")
                                        .and_then(Value::as_str)
                                    {
                                        final_text.push_str(txt);
                                        let _ = events_tx
                                            .send(HarnessEvent::MessageDelta {
                                                text: txt.to_string(),
                                            })
                                            .await;
                                    }
                                }
                                Some("plan") => {
                                    let steps = parse_acp_plan_entries(update);
                                    let summary = steps
                                        .iter()
                                        .map(|s| format!("{}. {}", s.index, s.title))
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    let _ = events_tx
                                        .send(HarnessEvent::PlanProposed {
                                            steps,
                                            summary: summary.clone(),
                                        })
                                        .await;
                                    if ctx.require_plan_review && !ctx.auto_approve {
                                        let _ = events_tx
                                            .send(HarnessEvent::ApprovalRequired {
                                                kind: "plan_review".into(),
                                                title: "Review execution plan".into(),
                                                detail: summary,
                                                target_url: None,
                                            })
                                            .await;
                                        match wait_for_plan_approval(&mut control_rx).await {
                                            Ok(Some(edits)) if !edits.is_empty() => {
                                                if let Some(ref sid) = acp_session_id {
                                                    let rpc_id = next_dynamic_rpc_id;
                                                    next_dynamic_rpc_id += 1;
                                                    let note = format!(
                                                        "Approved plan with updated steps:\n{}",
                                                        edits.join("\n")
                                                    );
                                                    let _ = send_rpc(
                                                        &mut stdin,
                                                        &json!({
                                                            "jsonrpc": "2.0",
                                                            "id": rpc_id,
                                                            "method": "session/prompt",
                                                            "params": {
                                                                "sessionId": sid,
                                                                "prompt": [{ "type": "text", "text": note }]
                                                            }
                                                        }),
                                                    )
                                                    .await;
                                                }
                                            }
                                            Ok(_) => {}
                                            Err(e) => {
                                                let _ = child.kill().await;
                                                return Err(e);
                                            }
                                        }
                                    }
                                }
                                Some("tool_call") => {
                                    step_counter = step_counter.saturating_add(1);
                                    step_started_at = Instant::now();
                                    let title = update
                                        .get("title")
                                        .or_else(|| update.get("name"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("Browser step")
                                        .to_string();
                                    if let Some(tcid) =
                                        update.get("toolCallId").and_then(Value::as_str)
                                    {
                                        tool_titles.insert(tcid.to_string(), title.clone());
                                    }
                                    last_tool_title = Some(title.clone());
                                    let _ = events_tx
                                        .send(HarnessEvent::StepStarted {
                                            step_index: step_counter,
                                            label: title,
                                        })
                                        .await;
                                }
                                Some("tool_call_update") => {
                                    let status = update
                                        .get("status")
                                        .and_then(Value::as_str)
                                        .unwrap_or("");
                                    if matches!(status, "completed" | "failed") {
                                        let title = update
                                            .get("title")
                                            .or_else(|| update.get("name"))
                                            .and_then(Value::as_str)
                                            .map(str::to_string)
                                            .or_else(|| {
                                                update
                                                    .get("toolCallId")
                                                    .and_then(Value::as_str)
                                                    .and_then(|id| tool_titles.get(id).cloned())
                                            })
                                            .or_else(|| last_tool_title.clone())
                                            .unwrap_or_else(|| "Browser step".to_string());
                                        let _ = events_tx
                                            .send(HarnessEvent::StepCompleted {
                                                step_index: step_counter.max(1),
                                                action_name: "mcp_tool".into(),
                                                label: title.clone(),
                                                outcome: format!("{title} ({status})"),
                                                elapsed_ms: step_started_at.elapsed().as_millis()
                                                    as u64,
                                            })
                                            .await;
                                        if let Some((kind, reason)) =
                                            requested_human_handoff.take()
                                        {
                                            let _ = child.kill().await;
                                            return Err(HarnessError::HumanHandoffRequired {
                                                kind,
                                                reason,
                                            });
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        continue;
                    }

                    // Any other server->client request (non-null `id`) must receive a JSON-RPC
                    // error reply so the ACP child never blocks awaiting a client capability.
                    if let Some(req_id) = frame.get("id").filter(|v| !v.is_null()) {
                        let _ = send_rpc(
                            &mut stdin,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": req_id,
                                "error": {
                                    "code": -32601,
                                    "message": format!("Client method not supported: {method}"),
                                }
                            }),
                        )
                        .await;
                    }
                    continue;
                }

                let resp_id = frame.get("id").and_then(Value::as_u64);

                // 2. Response to `initialize`
                if resp_id == Some(init_rpc_id) {
                    if let Some(err) = frame.get("error") {
                        let _ = child.kill().await;
                        return Err(HarnessError::NotAvailable(format!(
                            "ACP initialize failed: {err}"
                        )));
                    }
                    send_rpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": session_new_rpc_id,
                            "method": "session/new",
                            "params": {
                                "cwd": layout.root.to_string_lossy(),
                                "mcpServers": mcp_servers_param,
                            }
                        }),
                    )
                    .await?;
                    continue;
                }

                // 3. Response to `session/new`
                if resp_id == Some(session_new_rpc_id) {
                    if let Some(err) = frame.get("error") {
                        let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
                        if code == -32000 && !sent_auth_retry {
                            sent_auth_retry = true;
                            let auth_method = if use_grok_oauth {
                                "grok.com"
                            } else {
                                "xai.api_key"
                            };
                            send_rpc(
                                &mut stdin,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "id": 2,
                                    "method": "authenticate",
                                    "params": { "methodId": auth_method }
                                }),
                            )
                            .await?;
                            session_new_rpc_id = 5;
                            send_rpc(
                                &mut stdin,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "id": session_new_rpc_id,
                                    "method": "session/new",
                                    "params": {
                                        "cwd": layout.root.to_string_lossy(),
                                        "mcpServers": mcp_servers_param,
                                    }
                                }),
                            )
                            .await?;
                            continue;
                        }
                        let _ = child.kill().await;
                        return Err(HarnessError::RecoverableCrash {
                            reason: format!("ACP session/new failed: {err}"),
                        });
                    }
                    let sid = frame
                        .pointer("/result/sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    if sid.is_empty() {
                        let _ = child.kill().await;
                        return Err(HarnessError::RecoverableCrash {
                            reason: "ACP session/new returned empty sessionId".into(),
                        });
                    }
                    acp_session_id = Some(sid.clone());
                    let _ = events_tx
                        .send(HarnessEvent::StatusChanged {
                            phase: "thinking".into(),
                            detail: Some("Session active".into()),
                        })
                        .await;
                    send_rpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": prompt_rpc_id,
                            "method": "session/prompt",
                            "params": {
                                "sessionId": sid,
                                "prompt": [{ "type": "text", "text": ctx.prompt }]
                            }
                        }),
                    )
                    .await?;
                    continue;
                }

                // 4. Final `session/prompt` response
                if resp_id == Some(prompt_rpc_id) {
                    let _ = child.kill().await;
                    if let Some(usage_obj) = frame
                        .pointer("/result/_meta")
                        .or_else(|| frame.pointer("/error/data/promptUsage"))
                    {
                        prompt_tokens = usage_obj
                            .get("inputTokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        completion_tokens = usage_obj
                            .get("outputTokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        if prompt_tokens > 0 || completion_tokens > 0 {
                            let _ = events_tx
                                .send(HarnessEvent::UsageReported {
                                    prompt_tokens: prompt_tokens.min(u32::MAX as u64) as u32,
                                    completion_tokens: completion_tokens.min(u32::MAX as u64)
                                        as u32,
                                })
                                .await;
                        }
                    }
                    if use_grok_oauth {
                        sync_grok_auth_from_workspace(&ctx.data_root, &layout.grok_dot_dir);
                    }
                    if let Some((kind, reason)) = requested_human_handoff.take() {
                        return Err(HarnessError::HumanHandoffRequired { kind, reason });
                    }
                    if let Some(err) = frame.get("error") {
                        return Err(classify_acp_prompt_error(err, step_counter));
                    }
                    let trimmed_verdict = final_text.trim().to_string();
                    let structured_result = serde_json::from_str::<Value>(&trimmed_verdict).ok();
                    return Ok(HarnessOutcome {
                        final_text: if trimmed_verdict.is_empty() {
                            "Completed.".to_string()
                        } else {
                            trimmed_verdict
                        },
                        structured_result,
                        tier_used: tier_kind,
                        prompt_tokens,
                        completion_tokens,
                    });
                }
            }
        }
    }
}

async fn send_rpc(stdin: &mut ChildStdin, payload: &Value) -> Result<(), HarnessError> {
    let mut line = serde_json::to_vec(payload).map_err(|e| HarnessError::Fatal(e.to_string()))?;
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|e| HarnessError::RecoverableCrash {
            reason: format!("ACP stdin write failed: {e}"),
        })?;
    stdin
        .flush()
        .await
        .map_err(|e| HarnessError::RecoverableCrash {
            reason: format!("ACP stdin flush failed: {e}"),
        })
}

async fn wait_for_approval(
    control_rx: &mut mpsc::Receiver<HarnessControl>,
) -> Result<bool, HarnessError> {
    while let Some(ctrl) = tokio::time::timeout(Duration::from_secs(600), control_rx.recv())
        .await
        .map_err(|_| HarnessError::Fatal("Timed out waiting for operator approval".into()))?
    {
        match ctrl {
            HarnessControl::ResolveApproval { approved, .. } => return Ok(approved),
            HarnessControl::ApprovePlan { .. } => return Ok(true),
            HarnessControl::Cancel => return Err(HarnessError::Cancelled),
            HarnessControl::Steer { .. } => continue,
        }
    }
    Err(HarnessError::Cancelled)
}

async fn wait_for_plan_approval(
    control_rx: &mut mpsc::Receiver<HarnessControl>,
) -> Result<Option<Vec<String>>, HarnessError> {
    while let Some(ctrl) = tokio::time::timeout(Duration::from_secs(600), control_rx.recv())
        .await
        .map_err(|_| HarnessError::Fatal("Timed out waiting for plan approval".into()))?
    {
        match ctrl {
            HarnessControl::ApprovePlan { edited_steps } => return Ok(edited_steps),
            HarnessControl::ResolveApproval { approved: true, .. } => return Ok(None),
            HarnessControl::ResolveApproval {
                approved: false, ..
            }
            | HarnessControl::Cancel => return Err(HarnessError::Cancelled),
            HarnessControl::Steer { .. } => continue,
        }
    }
    Err(HarnessError::Cancelled)
}

fn select_option_id(options: &[Value], allow: bool) -> Option<String> {
    let needle = if allow { "allow" } else { "reject" };
    options
        .iter()
        .find(|o| {
            let kind = o.get("kind").and_then(Value::as_str).unwrap_or("");
            let oid = o.get("optionId").and_then(Value::as_str).unwrap_or("");
            kind.contains(needle) || oid.contains(needle) || (!allow && oid.contains("deny"))
        })
        .or_else(|| {
            if allow {
                options.first()
            } else {
                options.last()
            }
        })
        .and_then(|o| o.get("optionId"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn is_disallowed_host_tool(tool_title: &str) -> bool {
    let lower = tool_title.to_ascii_lowercase();
    if lower.contains("hollow") || lower.starts_with("session_") || lower.contains("autofill") {
        return false;
    }
    DISALLOWED_HOST_TOOLS.iter().any(|d| lower.contains(d))
        || matches!(lower.as_str(), "bash" | "sh" | "terminal" | "exec")
}

fn is_high_stakes_tool_invocation(tool_title: &str, raw_input: &str) -> bool {
    let tl = tool_title.to_ascii_lowercase();
    let il = raw_input.to_ascii_lowercase();
    if tl.contains("request_autofill") || il.contains("upload_file") {
        return true;
    }
    const HIGH_STAKES: &[&str] = &[
        "pay now",
        "confirm payment",
        "place order",
        "complete purchase",
        "buy now",
        "wire transfer",
        "send money",
        "delete account",
        "permanently delete",
    ];
    HIGH_STAKES.iter().any(|kw| il.contains(kw))
}

fn parse_acp_plan_entries(update: &Value) -> Vec<HarnessPlanStep> {
    update
        .get("entries")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, item)| HarnessPlanStep {
                    index: (i + 1) as u32,
                    title: item
                        .get("content")
                        .or_else(|| item.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or("Step")
                        .to_string(),
                    status: item
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("pending")
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn is_recoverable_rpc_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("502")
        || lower.contains("503")
        || lower.contains("504")
        || lower.contains("overloaded")
        || lower.contains("connection")
        || lower.contains("timed out")
}

fn extract_request_human_handoff(
    tool_title: &str,
    params: &Value,
    raw_input_str: &str,
) -> Option<(String, String)> {
    let tl = tool_title.to_ascii_lowercase();
    let il = raw_input_str.to_ascii_lowercase();
    let is_req_human = tl.contains("request_human") || il.contains("hollow__request_human");
    if !is_req_human {
        return None;
    }
    let raw_in = params.pointer("/toolCall/rawInput");
    let inner_in = raw_in.and_then(|v| v.get("tool_input")).or(raw_in);
    let kind = inner_in
        .and_then(|v| v.get("kind"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("human_verification")
        .to_string();
    let reason = inner_in
        .and_then(|v| v.get("reason"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Operator verification required in the open browser window. Complete the step and click Resume.")
        .to_string();
    Some((kind, reason))
}

pub(crate) fn classify_acp_prompt_error(err: &Value, step_counter: u32) -> HarnessError {
    let raw = err.to_string();
    let http_status = err.pointer("/data/http_status").and_then(Value::as_u64);
    let data_msg = err
        .pointer("/data/message")
        .and_then(Value::as_str)
        .or_else(|| err.get("message").and_then(Value::as_str))
        .unwrap_or("ACP prompt error");
    let num_turns = err
        .pointer("/data/promptUsage/numTurns")
        .and_then(Value::as_u64)
        .unwrap_or(step_counter as u64);

    if is_recoverable_rpc_error(&raw) {
        return HarnessError::RecoverableCrash {
            reason: data_msg.to_string(),
        };
    }

    let msg_lower = data_msg.to_ascii_lowercase();
    let is_policy_refusal = http_status == Some(403)
        && (msg_lower.contains("permission-denied")
            || msg_lower.contains("can't help with that request")
            || msg_lower.contains("cannot help with that request")
            || msg_lower.contains("refused"));

    if is_policy_refusal {
        let reason = if step_counter > 0 || num_turns > 1 {
            format!(
                "Paused after {} turn(s) — Grok hit a verification or policy boundary (xAI 403 permission-denied, commonly triggered by Cloudflare Turnstile / CAPTCHA or email/SMS verification). Complete the verification directly in the open browser window, then click Resume to continue.",
                num_turns.max(1)
            )
        } else {
            "Grok declined this request (xAI 403 permission-denied). Complete the initial verification step in the open browser window and click Resume, or configure a custom OpenAI-compatible model in Agents → Models.".to_string()
        };
        return HarnessError::HumanHandoffRequired {
            kind: "verification_or_policy_gate".into(),
            reason,
        };
    }

    let clean = match http_status {
        Some(code) => format!("Grok ACP error (HTTP {code}): {data_msg}"),
        None => format!("Grok ACP error: {data_msg}"),
    };
    HarnessError::Fatal(clean)
}

fn truncate_preview(raw: &str, max_chars: usize) -> String {
    let mut s: String = raw.chars().take(max_chars).collect();
    if raw.chars().count() > max_chars {
        s.push('…');
    }
    s
}

fn resolve_hollow_mcp_bin() -> PathBuf {
    let exe_name = if cfg!(windows) {
        "hollow-mcp.exe"
    } else {
        "hollow-mcp"
    };
    if let Some(raw) = std::env::var_os("HOLLOW_MCP_BIN") {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return sibling;
            }
            if let Some(parent) = dir.parent() {
                let parent_bin = parent.join(exe_name);
                if parent_bin.is_file() {
                    return parent_bin;
                }
            }
        }
    }
    PathBuf::from(exe_name)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let tmp = path.with_extension("tmp");
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}
