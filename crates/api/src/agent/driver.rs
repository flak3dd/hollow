//! `PageDriver` trait and stateful `CdpTaskDriver` implementation.

use super::copilot::encode_base64;
use super::decision::{preview_body_snippet, Decision, StagedFieldInput};
use super::registry::{TaskId, TaskState, VisionClipSpec};
use super::risk::validate_sandboxed_upload_paths;
use crate::launch::Launcher;
use crate::service::Service;
use hollow_cdp::{CdpClient, ObserveOptions, PageSnapshot, RefTable};
use hollow_core::ProfileId;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// What the loop needs a browser to do.
pub trait PageDriver: Sync {
    fn observe(
        &self,
    ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send;
    fn navigate(
        &self,
        url: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send;
    fn click(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send;
    fn fill(
        &self,
        table: &RefTable,
        reference: &str,
        value: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send;
    fn extract(
        &self,
        expression: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send;

    fn press(
        &self,
        _table: &RefTable,
        _reference: Option<&str>,
        key: &str,
        _mods: hollow_cdp::Modifiers,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let k = key.to_string();
        async move { Ok(format!("pressed {k}")) }
    }

    fn select(
        &self,
        _table: &RefTable,
        reference: &str,
        option: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let (r, o) = (reference.to_string(), option.to_string());
        async move { Ok(format!("selected {o:?} on {r}")) }
    }

    fn toggle(
        &self,
        _table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.to_string();
        async move { Ok(format!("toggled {r}")) }
    }

    fn hover(
        &self,
        _table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.to_string();
        async move { Ok(format!("hovered {r}")) }
    }

    fn scroll(
        &self,
        _table: &RefTable,
        _reference: Option<&str>,
        dx: f64,
        dy: f64,
        edge: Option<&str>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let msg = match edge {
            Some(e) => format!("scrolled to {e}"),
            None => format!("scrolled by ({dx}, {dy})"),
        };
        async move { Ok(msg) }
    }

    fn wait(
        &self,
        kind: &str,
        _value: Option<&str>,
        _timeout_ms: Option<u64>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let k = kind.to_string();
        async move { Ok(format!("wait({k}) satisfied")) }
    }

    fn switch_tab(
        &self,
        target_id: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let tid = target_id.to_string();
        async move { Ok(format!("switched to tab {tid}")) }
    }

    fn new_tab(
        &self,
        url: Option<&str>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let u = url.unwrap_or("about:blank").to_string();
        async move { Ok(format!("opened tab {u}")) }
    }

    fn close_tab(
        &self,
        target_id: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let tid = target_id.to_string();
        async move { Ok(format!("closed tab {tid}")) }
    }

    fn upload_file(
        &self,
        _table: &RefTable,
        reference: &str,
        files: &[String],
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.to_string();
        let n = files.len();
        async move { Ok(format!("uploaded {n} file(s) to {r}")) }
    }

    fn handle_dialog(
        &self,
        accept: bool,
        _prompt_text: Option<&str>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        async move { Ok(format!("handled dialog (accept={accept})")) }
    }

    fn screenshot(
        &self,
        format: &str,
        _full_page: bool,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let f = format.to_string();
        async move { Ok(format!("captured {f} screenshot")) }
    }

    fn evaluate_proofs<'a>(
        &'a self,
        last_page: &'a PageSnapshot,
        proofs: &'a [crate::proofs::ProofSpec],
        candidate_result: Option<&'a str>,
    ) -> impl std::future::Future<Output = Vec<crate::proofs::ProofResult>> + Send + 'a {
        async move { crate::proofs::evaluate_proofs_snapshot(last_page, proofs, candidate_result) }
    }

    fn preview_decision(
        &self,
        _table: &RefTable,
        _task_id: &TaskId,
        _step_index: u32,
        _max_steps: u32,
        _decision: &Decision,
        _awaiting_approval: bool,
    ) -> impl std::future::Future<Output = ()> + Send {
        async {}
    }

    fn notify_task_status(
        &self,
        _task_id: &TaskId,
        _state: TaskState,
        _step_index: u32,
        _max_steps: u32,
        _label: &str,
        _gate: Option<(&str, &str)>,
    ) -> impl std::future::Future<Output = ()> + Send {
        async {}
    }

    fn capture_vision_clip(
        &self,
        _clip: VisionClipSpec,
    ) -> impl std::future::Future<Output = Option<String>> + Send {
        async { None }
    }

    /// Captures a compact viewport JPEG data URL for on-demand multimodal vision
    /// and UI step-feed / Replay Viewer thumbnails (`#8`).
    fn capture_step_thumbnail(&self) -> impl std::future::Future<Output = Option<String>> + Send {
        async { None }
    }

    fn stage_fills(
        &self,
        _table: &RefTable,
        fields: &[StagedFieldInput],
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let n = fields.len();
        async move {
            Ok(format!(
                "staged {n} field diff(s) for operator Tab-to-apply"
            ))
        }
    }

    fn invoke_playbook(
        &self,
        playbook_id: &str,
        _params: &HashMap<String, String>,
        _closure_tier: crate::proofs::ClosureTier,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let pid = playbook_id.to_string();
        async move { Ok(format!("invoked playbook {pid}")) }
    }

    fn notify_workspace(
        &self,
        _goal: &str,
        _done_count: usize,
        _total_count: usize,
    ) -> impl std::future::Future<Output = ()> + Send {
        async {}
    }

    fn is_secret_tainted(&self) -> impl std::future::Future<Output = bool> + Send {
        async { false }
    }
}

/// Stateful CDP task driver supporting multi-tab target switching, IsolatedWorld
/// observation/extraction, profile-seeded `InputRealism`, `SecretBox` vault
/// late-binding (`{{secret:alias.field}}`), and post-secret navigation taint locks.
pub struct CdpTaskDriver {
    port: u16,
    profile_id: ProfileId,
    service: Arc<Service>,
    launcher: Arc<Launcher>,
    upload_sandbox_dir: PathBuf,
    realism: hollow_cdp::InputRealism,
    navigation_policy: Option<crate::vault::NavigationPolicy>,
    scope_selector: Option<String>,
    inner: Mutex<CdpTaskConn>,
}

struct CdpTaskConn {
    client: CdpClient,
    active_target_id: String,
    prev_refs: RefTable,
    _dialogs: hollow_cdp::DialogWatcher,
    taint: crate::vault::SecretTaint,
}

impl CdpTaskDriver {
    #[allow(clippy::too_many_arguments)]
    pub async fn connect(
        port: u16,
        profile_id: ProfileId,
        service: Arc<Service>,
        launcher: Arc<Launcher>,
        realism: hollow_cdp::InputRealism,
        navigation_policy: Option<crate::vault::NavigationPolicy>,
        target_tab_id: Option<&str>,
        scope_selector: Option<String>,
    ) -> Result<Self, hollow_cdp::CdpError> {
        let (client, active_id) = if let Some(tid) =
            target_tab_id.map(str::trim).filter(|s| !s.is_empty())
        {
            match hollow_cdp::attach_tab(port, tid, Duration::from_secs(8)).await {
                Ok(c) => (c, tid.to_string()),
                Err(_) => {
                    let t = hollow_cdp::attach_active_page(port, Duration::from_secs(20)).await?;
                    let c = CdpClient::connect(&t.ws_url).await?;
                    (c, t.info.id)
                }
            }
        } else {
            let target = hollow_cdp::attach_active_page(port, Duration::from_secs(20)).await?;
            let client = CdpClient::connect(&target.ws_url).await?;
            (client, target.info.id)
        };
        if let Err(e) = client.setup().await {
            client.close().await;
            return Err(e);
        }
        let _ = client.enable_agent_domains().await;
        let dialogs = hollow_cdp::DialogWatcher::spawn(
            &client,
            hollow_cdp::DialogPolicy::Accept,
            Some(String::new()),
        )
        .await;
        let upload_sandbox_dir = launcher.data_root().join("task-uploads");
        Ok(Self {
            port,
            profile_id,
            service,
            launcher,
            upload_sandbox_dir,
            realism,
            navigation_policy,
            scope_selector,
            inner: Mutex::new(CdpTaskConn {
                client,
                active_target_id: active_id,
                prev_refs: RefTable::default(),
                _dialogs: dialogs,
                taint: crate::vault::SecretTaint::default(),
            }),
        })
    }

    pub async fn close(&self) {
        let guard = self.inner.lock().await;
        guard.prev_refs.release(&guard.client).await;
        guard.client.close().await;
    }
}

#[allow(clippy::manual_async_fn)]
impl PageDriver for CdpTaskDriver {
    fn observe(
        &self,
    ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send {
        async {
            let mut guard = self.inner.lock().await;
            guard.prev_refs.release(&guard.client).await;
            let scoped_opts = ObserveOptions {
                scope_selector: self.scope_selector.clone(),
                ..ObserveOptions::default()
            };
            let (mut snap, mut table) = guard
                .client
                .observe(&scoped_opts)
                .await
                .map_err(|e| e.to_string())?;
            if self.scope_selector.is_some() && snap.elements.is_empty() {
                table.release(&guard.client).await;
                let fallback = guard
                    .client
                    .observe(&ObserveOptions::default())
                    .await
                    .map_err(|e| e.to_string())?;
                snap = fallback.0;
                table = fallback.1;
            }
            if let Ok(tabs) = guard.client.tabs().await {
                if tabs.len() > 1 {
                    let tab_summary = tabs
                        .iter()
                        .map(|t| {
                            let mark = if t.id == guard.active_target_id {
                                "*"
                            } else {
                                ""
                            };
                            format!("[tab {}{} {:?} {}]", t.id, mark, t.title, t.url)
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    snap.text = format!("OPEN TABS: {tab_summary}\n{}", snap.text);
                }
            }
            if let Ok(profile) = self.service.get_profile(&self.profile_id).await {
                if let Some(iid) = profile.identity_id {
                    if let Ok(ident) = self.service.get_identity(&iid).await {
                        snap.text = format!(
                            "PROFILE GEO COHERENCE: os={:?} timezone={} primary_language={} — keep any typed postal codes, phone prefixes, dates, and regional formats consistent with this identity.\n{}",
                            ident.claimed_os, ident.timezone, ident.language, snap.text
                        );
                    }
                } else if let Some(tz) = profile.settings.timezone.as_deref() {
                    snap.text = format!(
                        "PROFILE GEO COHERENCE: timezone={tz} locale={} — keep typed regional formats consistent with this locale.\n{}",
                        profile.settings.accept_languages.as_deref().unwrap_or("en-US"),
                        snap.text
                    );
                }
            }
            guard.prev_refs = table.clone();
            Ok((snap, table))
        }
    }

    fn navigate(
        &self,
        url: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let url = url.to_string();
        async move {
            let guard = self.inner.lock().await;
            guard
                .taint
                .check_navigation(&url, self.navigation_policy.as_ref())?;
            <CdpClient as PageDriver>::navigate(&guard.client, &url).await
        }
    }

    fn click(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        let reference = reference.to_string();
        async move {
            let guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({ "type": "lease_window", "duration_ms": 950 }),
            )
            .await;
            guard
                .client
                .click_ref_with_realism(table, &reference, self.realism, None)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }

    fn fill(
        &self,
        table: &RefTable,
        reference: &str,
        value: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        let reference = reference.to_string();
        let value = value.to_string();
        async move {
            let mut guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({ "type": "lease_window", "duration_ms": 1100 }),
            )
            .await;
            let final_text = if crate::vault::contains_secret_handle(&value) {
                let meta = guard
                    .client
                    .ref_input_metadata(table, &reference)
                    .await
                    .map_err(|e| e.to_string())?;
                let resolved = crate::vault::resolve_secret_handles(
                    &self.service,
                    self.profile_id,
                    &value,
                    &meta.frame_origin,
                    Some(&meta.input_type),
                )
                .await?;
                if resolved.used_secrets {
                    guard.taint.record_secret_use(resolved.permitted_origins);
                }
                resolved.plaintext
            } else {
                value
            };
            guard
                .client
                .fill_ref_with_realism(table, &reference, &final_text, self.realism)
                .await
                .map_err(|e| e.to_string())
        }
    }

    fn extract(
        &self,
        expression: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let expression = expression.to_string();
        async move {
            let guard = self.inner.lock().await;
            if expression.starts_with("/*wait*/") {
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            let wrapped = format!(
                "(() => {{ try {{ return String({expression}); }} catch (e) {{ return 'ERR: ' + e.message; }} }})()"
            );
            guard
                .client
                .evaluate_isolated(&wrapped)
                .await
                .map(|e| {
                    e.value
                        .as_ref()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_else(|| e.value.unwrap_or_default().to_string())
                })
                .map_err(|e| e.to_string())
        }
    }

    fn press(
        &self,
        table: &RefTable,
        reference: Option<&str>,
        key: &str,
        mods: hollow_cdp::Modifiers,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let ref_opt = reference.map(str::to_string);
        let key_str = key.to_string();
        async move {
            let parsed = crate::sessions::parse_key_name(&key_str)?;
            let guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({ "type": "lease_window", "duration_ms": 850 }),
            )
            .await;
            if let Some(ref r) = ref_opt {
                guard
                    .client
                    .press_ref(table, r, &parsed, mods)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(format!("pressed {key_str} on {r}"))
            } else {
                guard
                    .client
                    .press(&parsed, mods)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(format!("pressed {key_str}"))
            }
        }
    }

    fn select(
        &self,
        table: &RefTable,
        reference: &str,
        option: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let (r, o) = (reference.to_string(), option.to_string());
        async move {
            let guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({ "type": "lease_window", "duration_ms": 850 }),
            )
            .await;
            let matched = guard
                .client
                .select_ref(table, &r, &o)
                .await
                .map_err(|e| e.to_string())?;
            if !matched {
                return Err(format!("option {o:?} not found in {r}"));
            }
            Ok(format!("selected {o:?} in {r}"))
        }
    }

    fn toggle(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.to_string();
        async move {
            let guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({ "type": "lease_window", "duration_ms": 850 }),
            )
            .await;
            let state = guard
                .client
                .toggle_ref(table, &r)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("toggled {r} (checked={state})"))
        }
    }

    fn hover(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.to_string();
        async move {
            let guard = self.inner.lock().await;
            guard
                .client
                .hover_ref(table, &r)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("hovered {r}"))
        }
    }

    fn scroll(
        &self,
        table: &RefTable,
        reference: Option<&str>,
        dx: f64,
        dy: f64,
        edge: Option<&str>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r_opt = reference.map(str::to_string);
        let edge_opt = edge.map(str::to_string);
        async move {
            let guard = self.inner.lock().await;
            if let Some(e) = edge_opt {
                let bottom = e.eq_ignore_ascii_case("bottom");
                guard
                    .client
                    .scroll_to_edge(bottom)
                    .await
                    .map_err(|err| err.to_string())?;
                Ok(format!("scrolled to {e}"))
            } else if let Some(r) = r_opt {
                guard
                    .client
                    .scroll_ref(table, &r, dx, dy)
                    .await
                    .map_err(|err| err.to_string())?;
                Ok(format!("scrolled {r} by ({dx}, {dy})"))
            } else {
                guard
                    .client
                    .scroll(hollow_cdp::ScrollTarget::Window, None, dx, dy)
                    .await
                    .map_err(|err| err.to_string())?;
                Ok(format!("scrolled window by ({dx}, {dy})"))
            }
        }
    }

    fn wait(
        &self,
        kind: &str,
        value: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let k = kind.to_string();
        let v = value.map(str::to_string);
        let timeout = Duration::from_millis(timeout_ms.unwrap_or(10_000).clamp(50, 60_000));
        async move {
            let cond = crate::sessions::parse_wait_condition(&k, v.as_deref())?;
            let guard = self.inner.lock().await;
            let out = guard
                .client
                .wait_until(&cond, timeout)
                .await
                .map_err(|e| e.to_string())?;
            if out.satisfied {
                Ok(format!(
                    "wait({k}) satisfied in {}ms",
                    out.elapsed.as_millis()
                ))
            } else {
                Err(format!(
                    "wait({k}) timed out after {}ms",
                    out.elapsed.as_millis()
                ))
            }
        }
    }

    fn switch_tab(
        &self,
        target_id: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let tid = target_id.to_string();
        async move {
            let mut guard = self.inner.lock().await;
            let new_client = hollow_cdp::attach_tab(self.port, &tid, Duration::from_secs(10))
                .await
                .map_err(|e| e.to_string())?;
            if let Err(e) = new_client.setup().await {
                new_client.close().await;
                return Err(e.to_string());
            }
            if let Err(e) = new_client.enable_agent_domains().await {
                new_client.close().await;
                return Err(e.to_string());
            }
            let _ = new_client.activate_tab(&tid).await;
            let dialogs = hollow_cdp::DialogWatcher::spawn(
                &new_client,
                hollow_cdp::DialogPolicy::Accept,
                Some(String::new()),
            )
            .await;
            let url = new_client.current_url().await.unwrap_or_default();
            guard.prev_refs.release(&guard.client).await;
            guard.client.close().await;
            guard.client = new_client;
            guard.active_target_id = tid.clone();
            guard.prev_refs = RefTable::default();
            guard._dialogs = dialogs;
            Ok(format!("switched to tab {tid} ({url})"))
        }
    }

    fn new_tab(
        &self,
        url: Option<&str>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let u = url.map(str::to_string);
        async move {
            let mut guard = self.inner.lock().await;
            if let Some(ref target_url) = u {
                guard
                    .taint
                    .check_navigation(target_url, self.navigation_policy.as_ref())?;
            }
            let tid = guard
                .client
                .new_tab(u.as_deref())
                .await
                .map_err(|e| e.to_string())?;
            let new_client = hollow_cdp::attach_tab(self.port, &tid, Duration::from_secs(10))
                .await
                .map_err(|e| e.to_string())?;
            if let Err(e) = new_client.setup().await {
                new_client.close().await;
                return Err(e.to_string());
            }
            if let Err(e) = new_client.enable_agent_domains().await {
                new_client.close().await;
                return Err(e.to_string());
            }
            let _ = new_client.activate_tab(&tid).await;
            let dialogs = hollow_cdp::DialogWatcher::spawn(
                &new_client,
                hollow_cdp::DialogPolicy::Accept,
                Some(String::new()),
            )
            .await;
            guard.prev_refs.release(&guard.client).await;
            guard.client.close().await;
            guard.client = new_client;
            guard.active_target_id = tid.clone();
            guard.prev_refs = RefTable::default();
            guard._dialogs = dialogs;
            Ok(format!("opened and switched to tab {tid}"))
        }
    }

    fn close_tab(
        &self,
        target_id: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let tid = target_id.to_string();
        async move {
            let mut guard = self.inner.lock().await;
            guard
                .client
                .close_tab(&tid)
                .await
                .map_err(|e| e.to_string())?;
            if tid == guard.active_target_id {
                if let Ok(fallback) =
                    hollow_cdp::attach_first_page(self.port, Duration::from_secs(5)).await
                {
                    if let Ok(c) = CdpClient::connect(&fallback.ws_url).await {
                        if let Err(e) = c.setup().await {
                            c.close().await;
                            return Err(e.to_string());
                        }
                        if let Err(e) = c.enable_agent_domains().await {
                            c.close().await;
                            return Err(e.to_string());
                        }
                        guard.prev_refs.release(&guard.client).await;
                        guard.client.close().await;
                        guard._dialogs = hollow_cdp::DialogWatcher::spawn(
                            &c,
                            hollow_cdp::DialogPolicy::Accept,
                            Some(String::new()),
                        )
                        .await;
                        guard.active_target_id = fallback.info.id;
                        guard.client = c;
                        guard.prev_refs = RefTable::default();
                    }
                }
            }
            Ok(format!("closed tab {tid}"))
        }
    }

    fn upload_file(
        &self,
        table: &RefTable,
        reference: &str,
        files: &[String],
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let r = reference.to_string();
        let files_vec = files.to_vec();
        async move {
            let safe_paths = validate_sandboxed_upload_paths(&self.upload_sandbox_dir, &files_vec)?;
            let guard = self.inner.lock().await;
            guard
                .client
                .upload_file_ref(table, &r, &safe_paths)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("uploaded {} file(s) to {r}", safe_paths.len()))
        }
    }

    fn handle_dialog(
        &self,
        accept: bool,
        prompt_text: Option<&str>,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let p = prompt_text.unwrap_or_default().to_string();
        async move {
            let guard = self.inner.lock().await;
            let _ = guard
                .client
                .send(
                    "Page.handleJavaScriptDialog",
                    serde_json::json!({ "accept": accept, "promptText": p }),
                )
                .await;
            Ok(format!("handled dialog (accept={accept})"))
        }
    }

    fn screenshot(
        &self,
        format: &str,
        full_page: bool,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let fmt = if format.eq_ignore_ascii_case("jpeg") || format.eq_ignore_ascii_case("jpg") {
            hollow_cdp::ScreenshotFormat::Jpeg
        } else {
            hollow_cdp::ScreenshotFormat::Png
        };
        async move {
            let guard = self.inner.lock().await;
            let shot = guard
                .client
                .screenshot(fmt, full_page)
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "captured {} ({} bytes)",
                fmt.mime(),
                shot.data.len()
            ))
        }
    }

    fn evaluate_proofs<'a>(
        &'a self,
        _last_page: &'a PageSnapshot,
        proofs: &'a [crate::proofs::ProofSpec],
        candidate_result: Option<&'a str>,
    ) -> impl std::future::Future<Output = Vec<crate::proofs::ProofResult>> + Send + 'a {
        async move {
            let guard = self.inner.lock().await;
            crate::proofs::evaluate_proofs_live(&guard.client, proofs, candidate_result).await
        }
    }

    fn preview_decision(
        &self,
        table: &RefTable,
        task_id: &TaskId,
        step_index: u32,
        max_steps: u32,
        decision: &Decision,
        awaiting_approval: bool,
    ) -> impl std::future::Future<Output = ()> + Send {
        let label = decision.brief_label();
        let action_verb = decision.kind().to_string();
        let ref_id = decision.target_reference().map(str::to_string);
        let tid = task_id.to_string();
        async move {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let guard = self.inner.lock().await;
            let mut recorded_reticle = false;
            if let Some(ref r) = ref_id {
                if let Ok((x, y, width, height)) = guard.client.ref_bounding_box(table, r).await {
                    self.launcher
                        .set_focus_reticle(
                            self.profile_id,
                            crate::launch::AgentFocusReticle {
                                x,
                                y,
                                width,
                                height,
                                cursor_x: x + width * 0.5,
                                cursor_y: y + height * 0.5,
                                action_verb: action_verb.clone(),
                                ref_id: Some(r.clone()),
                                label: label.clone(),
                                updated_at_ms: now_ms,
                            },
                        )
                        .await;
                    recorded_reticle = true;
                    hollow_gateway::copilot::push_to_page(
                        &guard.client,
                        &serde_json::json!({
                            "type": "halo",
                            "x": x,
                            "y": y,
                            "width": width,
                            "height": height,
                            "label": label,
                        }),
                    )
                    .await;
                }
            }
            if !recorded_reticle {
                self.launcher
                    .set_focus_reticle(
                        self.profile_id,
                        crate::launch::AgentFocusReticle {
                            x: 0.0,
                            y: 0.0,
                            width: 0.0,
                            height: 0.0,
                            cursor_x: 0.0,
                            cursor_y: 0.0,
                            action_verb,
                            ref_id: None,
                            label: label.clone(),
                            updated_at_ms: now_ms,
                        },
                    )
                    .await;
            }
            let (state_str, gate_kind, gate_reason) = if awaiting_approval {
                (
                    "awaiting_human",
                    serde_json::Value::String("action_approval".into()),
                    serde_json::Value::String(format!("Approve: {label}")),
                )
            } else {
                ("running", serde_json::Value::Null, serde_json::Value::Null)
            };
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({
                    "type": "task_status",
                    "task_id": tid,
                    "state": state_str,
                    "step_index": step_index,
                    "max_steps": max_steps,
                    "label": label,
                    "gate_kind": gate_kind,
                    "gate_reason": gate_reason,
                }),
            )
            .await;
        }
    }

    fn notify_task_status(
        &self,
        task_id: &TaskId,
        state: TaskState,
        step_index: u32,
        max_steps: u32,
        label: &str,
        gate: Option<(&str, &str)>,
    ) -> impl std::future::Future<Output = ()> + Send {
        let tid = task_id.to_string();
        let lbl = label.to_string();
        let gate_owned = gate.map(|(k, r)| (k.to_string(), r.to_string()));
        async move {
            if !state.is_live() {
                self.launcher.clear_focus_reticle(&self.profile_id).await;
            }
            let guard = self.inner.lock().await;
            if !state.is_live() || state == TaskState::AwaitingHuman {
                hollow_gateway::copilot::push_to_page(
                    &guard.client,
                    &serde_json::json!({ "type": "clear_halo" }),
                )
                .await;
            }
            let (gk, gr) = match gate_owned {
                Some((k, r)) => (serde_json::Value::String(k), serde_json::Value::String(r)),
                None => (serde_json::Value::Null, serde_json::Value::Null),
            };
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({
                    "type": "task_status",
                    "task_id": tid,
                    "state": state.as_str(),
                    "step_index": step_index,
                    "max_steps": max_steps,
                    "label": lbl,
                    "gate_kind": gk,
                    "gate_reason": gr,
                }),
            )
            .await;
        }
    }

    fn capture_vision_clip(
        &self,
        clip: VisionClipSpec,
    ) -> impl std::future::Future<Output = Option<String>> + Send {
        async move {
            let guard = self.inner.lock().await;
            let shot = guard
                .client
                .screenshot_clip(hollow_cdp::ScreenshotClip {
                    x: clip.x,
                    y: clip.y,
                    width: clip.width,
                    height: clip.height,
                })
                .await
                .ok()?;
            if shot.data.is_empty() {
                return None;
            }
            Some(format!(
                "data:image/png;base64,{}",
                encode_base64(&shot.data)
            ))
        }
    }

    fn capture_step_thumbnail(&self) -> impl std::future::Future<Output = Option<String>> + Send {
        async move {
            let guard = self.inner.lock().await;
            let shot = guard
                .client
                .screenshot(hollow_cdp::ScreenshotFormat::Jpeg, false)
                .await
                .ok()?;
            if shot.data.is_empty() {
                return None;
            }
            Some(format!(
                "data:image/jpeg;base64,{}",
                encode_base64(&shot.data)
            ))
        }
    }

    fn stage_fills(
        &self,
        table: &RefTable,
        fields: &[StagedFieldInput],
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let specs = fields.to_vec();
        async move {
            let guard = self.inner.lock().await;
            let mut diffs = Vec::with_capacity(specs.len());
            for item in &specs {
                if crate::vault::contains_secret_handle(&item.value) {
                    return Err(
                        "stage_fills cannot preview Vault secret handles; use `fill` directly for credentials".into(),
                    );
                }
                let (locator, auto_label, before) = guard
                    .client
                    .ref_stage_target(table, &item.reference)
                    .await
                    .map_err(|e| e.to_string())?;
                let label = if item.label.trim().is_empty() {
                    auto_label
                } else {
                    item.label.trim().to_string()
                };
                diffs.push(hollow_gateway::StagedFieldDiff {
                    locator,
                    label,
                    before,
                    after: item.value.clone(),
                });
            }
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({
                    "type": "stage_diffs",
                    "diffs": diffs,
                }),
            )
            .await;
            Ok(format!(
                "staged {} field diff(s) for operator Tab-to-apply",
                diffs.len()
            ))
        }
    }

    fn invoke_playbook(
        &self,
        playbook_id: &str,
        params: &HashMap<String, String>,
        closure_tier: crate::proofs::ClosureTier,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let pid = playbook_id.to_string();
        let pmap = params.clone();
        async move {
            let mut guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({ "type": "lease_window", "duration_ms": 2500 }),
            )
            .await;
            let CdpTaskConn {
                ref client,
                ref mut taint,
                ..
            } = *guard;
            crate::playbooks::execute_playbook_inline_on_client(
                &self.service,
                &self.launcher,
                client,
                self.profile_id,
                &pid,
                &pmap,
                closure_tier,
                taint,
            )
            .await
        }
    }

    fn notify_workspace(
        &self,
        goal: &str,
        done_count: usize,
        total_count: usize,
    ) -> impl std::future::Future<Output = ()> + Send {
        let g = preview_body_snippet(goal, 48);
        async move {
            let guard = self.inner.lock().await;
            hollow_gateway::copilot::push_to_page(
                &guard.client,
                &serde_json::json!({
                    "type": "workspace",
                    "workspace": {
                        "goal": g,
                        "doneCount": done_count,
                        "totalCount": total_count,
                    }
                }),
            )
            .await;
        }
    }

    fn is_secret_tainted(&self) -> impl std::future::Future<Output = bool> + Send {
        async { self.inner.lock().await.taint.is_tainted() }
    }
}

#[allow(clippy::manual_async_fn)]
impl PageDriver for CdpClient {
    fn observe(
        &self,
    ) -> impl std::future::Future<Output = Result<(PageSnapshot, RefTable), String>> + Send {
        async {
            self.observe(&ObserveOptions::default())
                .await
                .map_err(|e| e.to_string())
        }
    }
    fn navigate(
        &self,
        url: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        async {
            let already_there = self
                .current_url()
                .await
                .map(|cur| cur.trim_end_matches('/') == url.trim_end_matches('/'))
                .unwrap_or(false);
            let landed = if already_there {
                url.to_string()
            } else {
                match self.navigate(url, Duration::from_secs(45)).await {
                    Ok(u) => u,
                    Err(e) => {
                        let cur = self.current_url().await.unwrap_or_default();
                        if !cur.is_empty() && cur.trim_end_matches('/') == url.trim_end_matches('/')
                        {
                            cur
                        } else {
                            return Err(e.to_string());
                        }
                    }
                }
            };
            if url.starts_with("http://") || url.starts_with("https://") {
                let hydration_expr = "(() => { if (document.readyState !== 'complete' || !document.body) return 0; const t = (document.body.innerText || '').trim(); if (t.includes('Content is loading')) return 1; return t.length; })()";
                tokio::time::sleep(Duration::from_millis(2000)).await;
                let mut prev_len: usize = 0;
                let mut stable_ticks: u8 = 0;
                for _ in 0..15 {
                    let len = self
                        .extract_text(hydration_expr)
                        .await
                        .ok()
                        .and_then(|e| e.value.as_u64())
                        .unwrap_or(0) as usize;
                    if len >= 2000 || (len >= 200 && len == prev_len && stable_ticks >= 1) {
                        break;
                    }
                    if len > 1 && len == prev_len {
                        stable_ticks += 1;
                    } else {
                        stable_ticks = 0;
                    }
                    prev_len = len;
                    tokio::time::sleep(Duration::from_millis(600)).await;
                }
                if already_there && prev_len <= 1 {
                    let _ = self.navigate(url, Duration::from_secs(30)).await;
                    tokio::time::sleep(Duration::from_millis(2000)).await;
                    for _ in 0..10 {
                        let len = self
                            .extract_text(hydration_expr)
                            .await
                            .ok()
                            .and_then(|e| e.value.as_u64())
                            .unwrap_or(0) as usize;
                        if len >= 200 {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(600)).await;
                    }
                }
            }
            Ok(landed)
        }
    }
    fn click(
        &self,
        table: &RefTable,
        reference: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        async {
            self.click_ref(table, reference)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
    fn fill(
        &self,
        table: &RefTable,
        reference: &str,
        value: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send {
        async {
            self.fill_ref(table, reference, value)
                .await
                .map_err(|e| e.to_string())
        }
    }
    fn extract(
        &self,
        expression: &str,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        async {
            if expression.starts_with("/*wait*/") {
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            self.extract_text(expression)
                .await
                .map(|e| {
                    e.value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| e.value.to_string())
                })
                .map_err(|e| e.to_string())
        }
    }
}
