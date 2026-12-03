//! `PageDriver` trait and stateful `CdpTaskDriver` implementation.

use super::copilot::encode_base64;
use super::decision::{preview_body_snippet, Decision, SiteCredential, StagedFieldInput};
use super::prompt::{credential_matches_page, EXTRACT_CHARS_FOR_PROMPT};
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

/// Characters a `read` returns: one history outcome's worth.
pub(crate) const READ_CHARS: usize = EXTRACT_CHARS_FOR_PROMPT;

/// Finds the class selectors that repeat on the page (product cards, quotes,
/// rows), so a model counting or listing items has a real selector. Binds
/// `blocks` to a short `"div.quote x10, span.text x10"` string.
pub(crate) const REPEATED_BLOCKS_JS: &str = "const counts = new Map(); \
    const all = document.body ? document.body.getElementsByTagName('*') : []; \
    for (let i = 0; i < all.length && i < 8000; i++) { const el = all[i]; \
      const c = el.classList && el.classList[0]; if (!c || c.length > 32) continue; \
      if (!(el.textContent || '').trim()) continue; \
      const k = el.tagName.toLowerCase() + '.' + c; counts.set(k, (counts.get(k) || 0) + 1); } \
    const blocks = [...counts.entries()].filter(e => e[1] >= 3).sort((a, b) => b[1] - a[1]) \
      .slice(0, 8).map(e => e[0] + ' x' + e[1]).join(', ');";

/// Climbs from a ref to the smallest enclosing block with real content, and
/// returns that block's selector and text. Runs on the ref's own element, so
/// the model never writes the selector it is trying to learn.
pub(crate) const READ_BLOCK_FN: &str = r#"function(maxChars) {
  const desc = (n) => {
    let s = (n.tagName || '').toLowerCase();
    if (n.id) s += '#' + n.id;
    const cl = Array.from(n.classList || []).slice(0, 3);
    if (cl.length) s += '.' + cl.join('.');
    return s;
  };
  const textOf = (n) => ((n.innerText || n.textContent || '') + '').replace(/\n{3,}/g, '\n\n').trim();
  let n = this;
  let text = textOf(n);
  const blockMax = Math.min(maxChars, 1500);
  while (n.parentElement && n.parentElement !== document.body && n.parentElement !== document.documentElement) {
    const t = textOf(n.parentElement);
    // Stop at a real block; never climb into a page-sized container, which
    // is what the snapshot's page text already shows.
    if (text.length >= 80 || t.length > blockMax) break;
    n = n.parentElement;
    text = t;
  }
  return desc(n) + ': ' + text.slice(0, maxChars);
}"#;

/// Prefix of a per-task site-credential handle, `{{credential:N.field}}`.
pub const CREDENTIAL_HANDLE_PREFIX: &str = "{{credential:";

/// Resolves `{{credential:N.username|password}}` handles against the task's
/// legacy site credentials, with the same rules the vault applies: the
/// credential's site must match the field's frame origin, and a password only
/// goes into `<input type="password">`. Returns the filled text and whether a
/// handle was used.
pub fn resolve_credential_handles(
    raw: &str,
    creds: &[SiteCredential],
    frame_origin: &str,
    input_type: &str,
) -> Result<(String, bool), String> {
    let mut out = String::with_capacity(raw.len());
    let mut cursor = raw;
    let mut used = false;
    while let Some(start) = cursor.find(CREDENTIAL_HANDLE_PREFIX) {
        out.push_str(&cursor[..start]);
        let rest = &cursor[start + CREDENTIAL_HANDLE_PREFIX.len()..];
        let Some(end) = rest.find("}}") else {
            return Err("unclosed {{credential:...}} handle".into());
        };
        let spec = rest[..end].trim();
        let (idx, field) = spec
            .split_once('.')
            .ok_or_else(|| format!("invalid credential handle {{{{credential:{spec}}}}}"))?;
        let n: usize = idx
            .trim()
            .parse()
            .map_err(|_| format!("invalid credential number {idx:?}"))?;
        let cred = n
            .checked_sub(1)
            .and_then(|i| creds.get(i))
            .ok_or_else(|| format!("no site credential number {n}"))?;
        if !credential_matches_page(frame_origin, &cred.site) {
            return Err(format!(
                "site credential {n} is for {} and was refused on {frame_origin:?}",
                cred.site
            ));
        }
        let piece = match field.trim() {
            "username" | "user" => cred.username.clone(),
            "password" | "pass" => {
                if !input_type.eq_ignore_ascii_case("password") {
                    return Err(format!(
                        "site credential {n} password refused: target is <input type={input_type:?}>, not type=\"password\""
                    ));
                }
                cred.password.clone()
            }
            other => {
                return Err(format!(
                    "unknown credential field {other:?}; expected username or password"
                ))
            }
        };
        out.push_str(&piece);
        used = true;
        cursor = &rest[end + 2..];
    }
    out.push_str(cursor);
    Ok((out, used))
}

/// Network quiet this long counts as idle after a navigation.
const NAV_IDLE_QUIET: Duration = Duration::from_millis(220);
/// Cap on the network-idle wait; long-polling pages never go idle.
const NAV_IDLE_CAP: Duration = Duration::from_millis(2_000);
/// Cap on waiting for client-rendered text to stop changing.
const NAV_TEXT_CAP: Duration = Duration::from_millis(1_400);

/// Waits, briefly and with hard caps, for a just-loaded page to settle:
/// network idle, then body text that is present and stable. Returns whether
/// the page rendered any text at all.
async fn settle_after_navigation(client: &CdpClient) -> bool {
    let _ = client
        .wait_until(
            &hollow_cdp::WaitFor::NetworkIdle {
                quiet_for: NAV_IDLE_QUIET,
            },
            NAV_IDLE_CAP,
        )
        .await;
    let probe_js = "(() => { if (!document.body) return 0; const t = (document.body.innerText || '').trim(); if (t.includes('Content is loading')) return 1; const ready = document.readyState === 'complete' ? 1 : 0; return ready * 10000000 + Math.min(t.length, 9999999); })()";
    let started = std::time::Instant::now();
    let mut prev = usize::MAX;
    loop {
        let raw = client
            .extract_text(probe_js)
            .await
            .ok()
            .and_then(|e| e.value.as_u64())
            .unwrap_or(0) as usize;
        let is_complete = raw >= 10_000_000;
        let len = raw % 10_000_000;
        if (is_complete && len >= 48) || (len > 1 && len == prev) {
            return true;
        }
        if started.elapsed() >= NAV_TEXT_CAP {
            return len > 1;
        }
        prev = len;
        tokio::time::sleep(Duration::from_millis(90)).await;
    }
}

/// How long the agent keeps trying to attach to a just-launched browser. A
/// freshly branded engine copy can take well over 20 s to open its DevTools
/// port on first run.
pub const ATTACH_DEADLINE: Duration = Duration::from_secs(60);

/// Attaches to the profile's first page, retrying with backoff until
/// [`ATTACH_DEADLINE`] instead of giving up after one fixed wait.
pub(crate) async fn attach_with_backoff(
    port: u16,
) -> Result<hollow_cdp::PageTarget, hollow_cdp::CdpError> {
    let started = std::time::Instant::now();
    let mut delay = Duration::from_millis(250);
    loop {
        let remaining = ATTACH_DEADLINE.saturating_sub(started.elapsed());
        let attempt = remaining
            .min(Duration::from_secs(10))
            .max(Duration::from_secs(1));
        match hollow_cdp::attach_first_page(port, attempt).await {
            Ok(t) => return Ok(t),
            Err(e) if started.elapsed() + delay < ATTACH_DEADLINE => {
                tracing::info!(port, error = %e, "browser not ready for DevTools yet; retrying");
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(4));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Attaches to the profile's active/preferred page tab, retrying with backoff
/// until [`ATTACH_DEADLINE`].
pub(crate) async fn attach_active_with_backoff(
    port: u16,
) -> Result<hollow_cdp::PageTarget, hollow_cdp::CdpError> {
    let started = std::time::Instant::now();
    let mut delay = Duration::from_millis(250);
    loop {
        let remaining = ATTACH_DEADLINE.saturating_sub(started.elapsed());
        let attempt = remaining
            .min(Duration::from_secs(10))
            .max(Duration::from_secs(1));
        match hollow_cdp::attach_active_page(port, attempt).await {
            Ok(t) => return Ok(t),
            Err(e) if started.elapsed() + delay < ATTACH_DEADLINE => {
                tracing::info!(port, error = %e, "browser not ready for DevTools yet; retrying");
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(4));
            }
            Err(e) => return Err(e),
        }
    }
}

/// The `read` action over a CDP client: a ref's enclosing block, or a slice of
/// the page's visible text. Callers scrub the result.
async fn read_with_client(
    client: &CdpClient,
    table: &RefTable,
    reference: Option<&str>,
    from: usize,
) -> Result<String, String> {
    match reference {
        Some(r) => client
            .call_on_ref(
                table,
                r,
                READ_BLOCK_FN,
                &[serde_json::json!({ "value": READ_CHARS })],
            )
            .await
            .map(|v| v.as_str().map(str::to_string).unwrap_or_default())
            .map_err(|e| e.to_string()),
        None => {
            let js = format!(
                "(() => {{ const t = document.body ? document.body.innerText : ''; \
                 const s = t.slice({from}, {from} + {READ_CHARS}); \
                 {REPEATED_BLOCKS_JS} \
                 return 'page text ' + {from} + '-' + ({from} + s.length) + ' of ' + t.length + \
                 (blocks ? '\\nrepeated blocks (selector x count): ' + blocks : '') + ':\\n' + s; }})()"
            );
            client
                .evaluate_isolated(&js)
                .await
                .map(|e| {
                    e.value
                        .as_ref()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_default()
                })
                .map_err(|e| e.to_string())
        }
    }
}

/// What the loop needs a browser to do.
pub trait PageDriver: Sync {
    /// Removes any secret this driver has handled from `text`. Every string
    /// the loop records, prompts or streams passes through here.
    fn scrub(&self, text: &str) -> String {
        text.to_string()
    }

    /// Current credential-field values on the page, used to skip thumbnails
    /// that would otherwise show a secret in pixels.
    fn sensitive_field_values(&self) -> impl std::future::Future<Output = Vec<String>> + Send {
        async { Vec::new() }
    }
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

    /// Reads text without model-written JavaScript: the enclosing block of
    /// `reference`, or the page's visible text from character `from`.
    fn read(
        &self,
        _table: &RefTable,
        _reference: Option<&str>,
        _from: usize,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        async { Err("read is not supported by this driver".to_string()) }
    }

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

    /// Bytes of a page screenshot, when the driver can produce them.
    fn capture_screenshot(
        &self,
        _format: &str,
        _full_page: bool,
    ) -> impl std::future::Future<Output = Result<(Vec<u8>, String), String>> + Send {
        async move { Err("screenshots are not available".into()) }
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

    /// True when `capture_safe_jpeg` is natively implemented (avoiding fallback to `capture_step_thumbnail`).
    fn has_native_safe_jpeg(&self) -> bool {
        false
    }

    /// Captures a single safe JPEG viewport frame (returning `None` if sensitive fields
    /// are populated) so callers can reuse one screenshot buffer across disk artifacts
    /// (`step-{i}.jpg`, `live.jpg`) and inline `data:image/jpeg;base64,...` thumbnails.
    fn capture_safe_jpeg(&self) -> impl std::future::Future<Output = Option<Vec<u8>>> + Send {
        async {
            if !self.sensitive_field_values().await.is_empty() {
                return None;
            }
            let (bytes, _) = self.capture_screenshot("jpeg", false).await.ok()?;
            if bytes.is_empty() {
                None
            } else {
                Some(bytes)
            }
        }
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
    geo_coherence_banner: Option<String>,
    last_had_sensitive_inputs: std::sync::atomic::AtomicBool,
    inner: Mutex<CdpTaskConn>,
    scrubber: crate::redact::SecretScrubber,
    site_credentials: Vec<SiteCredential>,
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
        let attach_timeout = launcher.attach_timeout(&profile_id).await;
        let (client, active_id) =
            if let Some(tid) = target_tab_id.map(str::trim).filter(|s| !s.is_empty()) {
                match hollow_cdp::attach_tab(port, tid, Duration::from_secs(8)).await {
                    Ok(c) => (c, tid.to_string()),
                    Err(_) => {
                        let t = hollow_cdp::attach_active_page(port, attach_timeout).await?;
                        let c = CdpClient::connect(&t.ws_url).await?;
                        (c, t.info.id)
                    }
                }
            } else {
                let target = hollow_cdp::attach_active_page(port, attach_timeout).await?;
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
        let mut geo_coherence_banner = None;
        if let Ok(profile) = service.get_profile(&profile_id).await {
            if let Some(iid) = profile.identity_id {
                if let Ok(ident) = service.get_identity(&iid).await {
                    geo_coherence_banner = Some(format!(
                        "PROFILE GEO COHERENCE: os={:?} timezone={} primary_language={} — keep any typed postal codes, phone prefixes, dates, and regional formats consistent with this identity.",
                        ident.claimed_os, ident.timezone, ident.language
                    ));
                }
            } else if let Some(tz) = profile.settings.timezone.as_deref() {
                geo_coherence_banner = Some(format!(
                    "PROFILE GEO COHERENCE: timezone={tz} locale={} — keep typed regional formats consistent with this locale.",
                    profile.settings.accept_languages.as_deref().unwrap_or("en-US")
                ));
            }
        }
        Ok(Self {
            port,
            profile_id,
            service,
            launcher,
            upload_sandbox_dir,
            realism,
            navigation_policy,
            scope_selector,
            geo_coherence_banner,
            last_had_sensitive_inputs: std::sync::atomic::AtomicBool::new(false),
            inner: Mutex::new(CdpTaskConn {
                client,
                active_target_id: active_id,
                prev_refs: RefTable::default(),
                _dialogs: dialogs,
                taint: crate::vault::SecretTaint::default(),
            }),
            scrubber: crate::redact::SecretScrubber::new(),
            site_credentials: Vec::new(),
        })
    }

    /// Registers the task's legacy site credentials so they can be filled by
    /// blind `{{credential:N.field}}` handle and scrubbed from outputs.
    pub fn with_site_credentials(mut self, creds: &[SiteCredential]) -> Self {
        self.scrubber.add(
            creds
                .iter()
                .map(|c| c.password.clone())
                .filter(|p| !p.is_empty()),
        );
        self.site_credentials = creds.to_vec();
        self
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
            if let Some(ref banner) = self.geo_coherence_banner {
                snap.text = format!("{banner}\n{}", snap.text);
            }
            let has_sensitive_dom = snap.elements.iter().any(|e| {
                e.sensitive.is_some()
                    || e.input_type
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case("password"))
            });
            self.last_had_sensitive_inputs
                .store(has_sensitive_dom, std::sync::atomic::Ordering::Relaxed);
            guard.prev_refs = table.clone();
            let on_page = if has_sensitive_dom
                || guard.taint.is_tainted()
                || !self.site_credentials.is_empty()
            {
                guard.client.sensitive_field_values().await
            } else {
                Vec::new()
            };
            crate::redact::scrub_snapshot(&mut snap, &self.scrubber, &on_page);
            Ok((snap, table))
        }
    }

    fn scrub(&self, text: &str) -> String {
        self.scrubber.scrub(text)
    }

    fn sensitive_field_values(&self) -> impl std::future::Future<Output = Vec<String>> + Send {
        async {
            let guard = self.inner.lock().await;
            guard.client.sensitive_field_values().await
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
            let value = if value.contains(CREDENTIAL_HANDLE_PREFIX) {
                let meta = guard
                    .client
                    .ref_input_metadata(table, &reference)
                    .await
                    .map_err(|e| e.to_string())?;
                let resolved = resolve_credential_handles(
                    &value,
                    &self.site_credentials,
                    &meta.frame_origin,
                    &meta.input_type,
                )?;
                if resolved.1 {
                    let origins: Vec<String> = self
                        .site_credentials
                        .iter()
                        .filter(|c| credential_matches_page(&meta.frame_origin, &c.site))
                        .map(|c| c.site.clone())
                        .collect();
                    guard.taint.record_secret_use(origins);
                }
                resolved.0
            } else {
                value
            };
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
                self.scrubber.add(resolved.secret_values.iter().cloned());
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
            let on_page = guard.client.sensitive_field_values().await;
            let result = guard
                .client
                .evaluate_isolated(&wrapped)
                .await
                .map(|e| {
                    e.value
                        .as_ref()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_else(|| e.value.unwrap_or_default().to_string())
                })
                .map_err(|e| e.to_string());
            match result {
                Ok(v) => Ok(self.scrubber.scrub_with(&v, &on_page)),
                Err(e) => Err(self.scrubber.scrub_with(&e, &on_page)),
            }
        }
    }

    fn read(
        &self,
        table: &RefTable,
        reference: Option<&str>,
        from: usize,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let reference = reference.map(str::to_string);
        async move {
            let guard = self.inner.lock().await;
            let on_page = guard.client.sensitive_field_values().await;
            let result = read_with_client(&guard.client, table, reference.as_deref(), from).await;
            match result {
                Ok(v) => Ok(self.scrubber.scrub_with(&v, &on_page)),
                Err(e) => Err(self.scrubber.scrub_with(&e, &on_page)),
            }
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
            let bytes = self.capture_safe_jpeg().await?;
            Some(format!("data:image/jpeg;base64,{}", encode_base64(&bytes)))
        }
    }

    fn has_native_safe_jpeg(&self) -> bool {
        true
    }

    fn capture_safe_jpeg(&self) -> impl std::future::Future<Output = Option<Vec<u8>>> + Send {
        async move {
            let guard = self.inner.lock().await;
            let needs_sensitive_scan = self
                .last_had_sensitive_inputs
                .load(std::sync::atomic::Ordering::Relaxed)
                || guard.taint.is_tainted()
                || !self.site_credentials.is_empty();
            if needs_sensitive_scan && !guard.client.sensitive_field_values().await.is_empty() {
                return None;
            }
            let shot = guard
                .client
                .screenshot(hollow_cdp::ScreenshotFormat::Jpeg, false)
                .await
                .ok()?;
            if shot.data.is_empty() {
                None
            } else {
                Some(shot.data)
            }
        }
    }

    fn capture_screenshot(
        &self,
        format: &str,
        full_page: bool,
    ) -> impl std::future::Future<Output = Result<(Vec<u8>, String), String>> + Send {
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
            let ext = if matches!(fmt, hollow_cdp::ScreenshotFormat::Jpeg) {
                "jpg"
            } else {
                "png"
            };
            Ok((shot.data, ext.to_string()))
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
                let settled = settle_after_navigation(self).await;
                if already_there && !settled {
                    let _ = self.navigate(url, Duration::from_secs(30)).await;
                    let _ = settle_after_navigation(self).await;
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
    fn read(
        &self,
        table: &RefTable,
        reference: Option<&str>,
        from: usize,
    ) -> impl std::future::Future<Output = Result<String, String>> + Send {
        let reference = reference.map(str::to_string);
        async move { read_with_client(self, table, reference.as_deref(), from).await }
    }
    fn capture_screenshot(
        &self,
        format: &str,
        full_page: bool,
    ) -> impl std::future::Future<Output = Result<(Vec<u8>, String), String>> + Send {
        let fmt = if format.eq_ignore_ascii_case("jpeg") || format.eq_ignore_ascii_case("jpg") {
            hollow_cdp::ScreenshotFormat::Jpeg
        } else {
            hollow_cdp::ScreenshotFormat::Png
        };
        async move {
            let shot = self
                .screenshot(fmt, full_page)
                .await
                .map_err(|e| e.to_string())?;
            let ext = if matches!(fmt, hollow_cdp::ScreenshotFormat::Jpeg) {
                "jpg"
            } else {
                "png"
            };
            Ok((shot.data, ext.to_string()))
        }
    }
}
