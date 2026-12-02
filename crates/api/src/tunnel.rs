//! Runtime HTTPS Tunnel coordinator for remote iOS / iPadOS Companion access.
//!
//! # Security Model
//!
//! `hollow-api` always binds strictly to `127.0.0.1:<port>`. Starting an HTTPS
//! tunnel never opens a routable listening socket; instead, an outbound tunnel
//! connector (`cloudflared`, `tailscale serve`/`funnel`, or a user-managed
//! HTTPS reverse proxy) terminates TLS and forwards requests into loopback with
//! the tunnel's public `Host` header preserved.
//!
//! Because `Auth::authorize_host` only admits loopback hosts (`127.0.0.1:<port>`,
//! `localhost:<port>`), traffic arriving over the HTTPS tunnel is automatically
//! blocked (`403 Forbidden`) from:
//! - the web control panel (`GET /`, `POST /panel/exchange`),
//! - the root `api.token` on every route, and
//! - privileged management routes (`/auth/*`, `/panel/*`, `/companion/*`, `/tunnel/*`).
//!
//! Only least-privilege `hlw_tok_` scoped companion tokens minted on desktop
//! are admitted over the active tunnel hostname, and stopping the tunnel (or
//! shutting down the server) immediately kills the connector process and
//! revokes the hostname from `Auth`.

use crate::auth::Auth;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{oneshot, Mutex};

const QUICK_TUNNEL_READY_TIMEOUT: Duration = Duration::from_secs(25);
const NAMED_TUNNEL_READY_TIMEOUT: Duration = Duration::from_secs(20);
const REGISTRATION_SETTLE_WAIT: Duration = Duration::from_secs(5);
const MAX_RECENT_LOGS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelProvider {
    CloudflaredQuick,
    CloudflaredToken,
    TailscaleServe,
    TailscaleFunnel,
    CustomHttps,
}

impl TunnelProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CloudflaredQuick => "cloudflared_quick",
            Self::CloudflaredToken => "cloudflared_token",
            Self::TailscaleServe => "tailscale_serve",
            Self::TailscaleFunnel => "tailscale_funnel",
            Self::CustomHttps => "custom_https",
        }
    }

    pub fn from_cli_str(raw: &str) -> Result<Self, TunnelError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" | "cloudflared" | "cloudflare" | "quick" | "cloudflared_quick" => {
                Ok(Self::CloudflaredQuick)
            }
            "cloudflared_token" | "cloudflare_token" | "named" => Ok(Self::CloudflaredToken),
            "tailscale" | "tailscale_serve" | "serve" => Ok(Self::TailscaleServe),
            "tailscale_funnel" | "funnel" => Ok(Self::TailscaleFunnel),
            "custom" | "custom_https" | "https" => Ok(Self::CustomHttps),
            other => Err(TunnelError::InvalidInput(format!(
                "unsupported tunnel provider {other:?}; expected cloudflared_quick, cloudflared_token, tailscale_serve, tailscale_funnel, or custom_https"
            ))),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartTunnelRequest {
    #[serde(default = "default_provider")]
    pub provider: TunnelProvider,
    /// Public `https://...` URL (required for `cloudflared_token` and `custom_https`).
    #[serde(default)]
    pub public_url: Option<String>,
    /// Cloudflare Zero Trust named tunnel token (used by `cloudflared_token`;
    /// passed strictly via `TUNNEL_TOKEN` env var, never CLI argv or logs).
    #[serde(default)]
    pub tunnel_token: Option<String>,
}

fn default_provider() -> TunnelProvider {
    TunnelProvider::CloudflaredQuick
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelProviderInfo {
    pub id: String,
    pub label: String,
    pub available: bool,
    pub requires_url: bool,
    pub requires_token: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelStatus {
    pub active: bool,
    pub provider: Option<TunnelProvider>,
    pub public_url: Option<String>,
    pub host: Option<String>,
    pub local_port: u16,
    pub started_at: Option<String>,
    pub pid: Option<u32>,
    pub last_error: Option<String>,
    pub available_providers: Vec<TunnelProviderInfo>,
}

#[derive(Debug, thiserror::Error)]
pub enum TunnelError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    Unavailable(String),
    #[error("tunnel startup failed: {0}")]
    StartupFailed(String),
}

struct ActiveTunnel {
    id: u64,
    provider: TunnelProvider,
    public_url: String,
    host: String,
    started_at: String,
    pid: Option<u32>,
    child: Option<Child>,
    tailscale_mode: Option<TailscaleMode>,
    tailscale_bin: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TailscaleMode {
    Serve,
    Funnel,
}

#[derive(Default)]
struct TunnelInner {
    next_id: u64,
    active: Option<ActiveTunnel>,
    last_error: Option<String>,
}

pub struct TunnelCoordinator {
    local_port: u16,
    auth: Arc<Auth>,
    inner: Arc<Mutex<TunnelInner>>,
}

impl TunnelCoordinator {
    pub fn new(local_port: u16, auth: Arc<Auth>) -> Self {
        Self {
            local_port,
            auth,
            inner: Arc::new(Mutex::new(TunnelInner::default())),
        }
    }

    pub async fn active_public_url(&self) -> Option<String> {
        let mut guard = self.inner.lock().await;
        self.reap_exited_locked(&mut guard);
        guard.active.as_ref().map(|t| t.public_url.clone())
    }

    pub async fn status(&self) -> TunnelStatus {
        let mut guard = self.inner.lock().await;
        self.reap_exited_locked(&mut guard);
        self.build_status_locked(&guard)
    }

    pub async fn start(&self, req: StartTunnelRequest) -> Result<TunnelStatus, TunnelError> {
        // Stop any existing tunnel first so only one tunnel host is active at a time.
        let _ = self.stop().await;

        let started = match req.provider {
            TunnelProvider::CloudflaredQuick => self.start_cloudflared_quick().await,
            TunnelProvider::CloudflaredToken => {
                self.start_cloudflared_token(req.public_url.as_deref(), req.tunnel_token.as_deref())
                    .await
            }
            TunnelProvider::TailscaleServe => self.start_tailscale(TailscaleMode::Serve).await,
            TunnelProvider::TailscaleFunnel => self.start_tailscale(TailscaleMode::Funnel).await,
            TunnelProvider::CustomHttps => self.start_custom_https(req.public_url.as_deref()).await,
        };

        match started {
            Ok(mut tunnel) => {
                if let Err(e) = self.auth.add_companion_host(&tunnel.host) {
                    cleanup_tunnel_process(&mut tunnel).await;
                    let msg = format!("host {:?} rejected by auth policy: {e}", tunnel.host);
                    let mut guard = self.inner.lock().await;
                    guard.last_error = Some(msg.clone());
                    return Err(TunnelError::InvalidInput(msg));
                }

                let mut guard = self.inner.lock().await;
                guard.next_id += 1;
                tunnel.id = guard.next_id;
                let tunnel_id = tunnel.id;
                let host = tunnel.host.clone();
                let provider = tunnel.provider;
                let public_url = tunnel.public_url.clone();
                let has_child = tunnel.child.is_some();
                guard.active = Some(tunnel);
                guard.last_error = None;
                let status = self.build_status_locked(&guard);
                drop(guard);

                tracing::info!(
                    provider = provider.as_str(),
                    public_url = %public_url,
                    host = %host,
                    "HTTPS tunnel active for scoped companion traffic"
                );

                if has_child {
                    self.spawn_exit_watcher(tunnel_id);
                }

                Ok(status)
            }
            Err(err) => {
                let mut guard = self.inner.lock().await;
                guard.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub async fn stop(&self) -> TunnelStatus {
        let mut removed = {
            let mut guard = self.inner.lock().await;
            guard.active.take()
        };
        if let Some(ref mut active) = removed {
            self.auth.remove_companion_host(&active.host);
            cleanup_tunnel_process(active).await;
            tracing::info!(
                provider = active.provider.as_str(),
                host = %active.host,
                "HTTPS tunnel stopped and host revoked"
            );
        }
        let guard = self.inner.lock().await;
        self.build_status_locked(&guard)
    }

    fn build_status_locked(&self, guard: &TunnelInner) -> TunnelStatus {
        let available_providers = detect_providers();
        if let Some(ref active) = guard.active {
            TunnelStatus {
                active: true,
                provider: Some(active.provider),
                public_url: Some(active.public_url.clone()),
                host: Some(active.host.clone()),
                local_port: self.local_port,
                started_at: Some(active.started_at.clone()),
                pid: active.pid,
                last_error: None,
                available_providers,
            }
        } else {
            TunnelStatus {
                active: false,
                provider: None,
                public_url: None,
                host: None,
                local_port: self.local_port,
                started_at: None,
                pid: None,
                last_error: guard.last_error.clone(),
                available_providers,
            }
        }
    }

    fn reap_exited_locked(&self, guard: &mut TunnelInner) {
        let exited = if let Some(ref mut active) = guard.active {
            if let Some(ref mut child) = active.child {
                matches!(child.try_wait(), Ok(Some(_)))
            } else {
                false
            }
        } else {
            false
        };
        if exited {
            if let Some(active) = guard.active.take() {
                self.auth.remove_companion_host(&active.host);
                guard.last_error = Some(format!(
                    "tunnel connector ({}) exited unexpectedly",
                    active.provider.as_str()
                ));
                tracing::warn!(
                    provider = active.provider.as_str(),
                    host = %active.host,
                    "HTTPS tunnel process exited unexpectedly; host revoked"
                );
            }
        }
    }

    fn spawn_exit_watcher(&self, tunnel_id: u64) {
        let inner = self.inner.clone();
        let auth = self.auth.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(2));
            loop {
                interval.tick().await;
                let mut guard = inner.lock().await;
                let Some(active) = guard.active.as_mut() else {
                    break;
                };
                if active.id != tunnel_id {
                    break;
                }
                let Some(child) = active.child.as_mut() else {
                    break;
                };
                match child.try_wait() {
                    Ok(Some(exit)) => {
                        let host = active.host.clone();
                        let provider = active.provider.as_str();
                        guard.active = None;
                        guard.last_error = Some(format!(
                            "tunnel connector ({provider}) exited with status {exit}"
                        ));
                        auth.remove_companion_host(&host);
                        tracing::warn!(
                            provider = provider,
                            host = %host,
                            status = %exit,
                            "HTTPS tunnel exited; companion host revoked"
                        );
                        break;
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        });
    }

    async fn start_cloudflared_quick(&self) -> Result<ActiveTunnel, TunnelError> {
        let bin = find_cloudflared().ok_or_else(|| {
            TunnelError::Unavailable(
                "cloudflared is not installed. Install with `brew install cloudflared` (macOS) or `winget install Cloudflare.cloudflared` (Windows), or use Custom HTTPS."
                    .to_string(),
            )
        })?;

        let origin = format!("http://127.0.0.1:{}", self.local_port);
        let mut cmd = Command::new(&bin);
        cmd.arg("tunnel")
            .arg("--no-autoupdate")
            .arg("--url")
            .arg(&origin)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            TunnelError::StartupFailed(format!(
                "failed to spawn cloudflared ({}): {e}",
                bin.display()
            ))
        })?;
        let pid = child.id();

        let (url_tx, url_rx) = oneshot::channel::<String>();
        let (reg_tx, reg_rx) = oneshot::channel::<()>();
        let recent_logs = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(
            MAX_RECENT_LOGS,
        )));

        let url_tx = Arc::new(Mutex::new(Some(url_tx)));
        let reg_tx = Arc::new(Mutex::new(Some(reg_tx)));

        if let Some(stdout) = child.stdout.take() {
            spawn_cloudflared_reader(stdout, url_tx.clone(), reg_tx.clone(), recent_logs.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_cloudflared_reader(stderr, url_tx.clone(), reg_tx.clone(), recent_logs.clone());
        }

        let public_url = match tokio::time::timeout(QUICK_TUNNEL_READY_TIMEOUT, url_rx).await {
            Ok(Ok(url)) => url,
            Ok(Err(_)) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                let tail = recent_logs
                    .lock()
                    .await
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" | ");
                return Err(TunnelError::StartupFailed(if tail.is_empty() {
                    "cloudflared exited before assigning a trycloudflare.com URL".into()
                } else {
                    format!("cloudflared exited before assigning a URL: {tail}")
                }));
            }
            Err(_) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(TunnelError::StartupFailed(
                    "timed out waiting for cloudflared quick tunnel URL".into(),
                ));
            }
        };

        // Wait for the first edge tunnel connection to register, then allow
        // Cloudflare's authoritative trycloudflare.com DNS (~2-4s) to publish
        // WITHOUT querying any recursive DNS resolver prematurely (which would
        // trigger trycloudflare.com's 60-second SOA negative NXDOMAIN cache).
        let _ = tokio::time::timeout(REGISTRATION_SETTLE_WAIT, reg_rx).await;
        tokio::time::sleep(Duration::from_secs(4)).await;

        let (canonical_url, host) = extract_https_origin(&public_url)?;

        Ok(ActiveTunnel {
            id: 0,
            provider: TunnelProvider::CloudflaredQuick,
            public_url: canonical_url,
            host,
            started_at: now_rfc3339(),
            pid,
            child: Some(child),
            tailscale_mode: None,
            tailscale_bin: None,
        })
    }

    async fn start_cloudflared_token(
        &self,
        public_url: Option<&str>,
        tunnel_token: Option<&str>,
    ) -> Result<ActiveTunnel, TunnelError> {
        let bin = find_cloudflared().ok_or_else(|| {
            TunnelError::Unavailable(
                "cloudflared is not installed. Install with `brew install cloudflared` (macOS) or `winget install Cloudflare.cloudflared` (Windows)."
                    .to_string(),
            )
        })?;
        let raw_url = public_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                TunnelError::InvalidInput(
                    "public_url (e.g. https://hollow.yourdomain.com) is required for cloudflared_token"
                        .into(),
                )
            })?;
        let (canonical_url, host) = extract_https_origin(raw_url)?;

        let env_token = std::env::var("HOLLOW_TUNNEL_TOKEN").ok();
        let token = tunnel_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                env_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .ok_or_else(|| {
                TunnelError::InvalidInput(
                    "tunnel_token (or HOLLOW_TUNNEL_TOKEN env) is required for cloudflared_token"
                        .into(),
                )
            })?;

        let mut cmd = Command::new(&bin);
        cmd.arg("tunnel")
            .arg("--no-autoupdate")
            .arg("run")
            // Pass the tunnel token strictly via env, never CLI argv.
            .env("TUNNEL_TOKEN", token)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| TunnelError::StartupFailed(format!("failed to spawn cloudflared: {e}")))?;
        let pid = child.id();

        let (reg_tx, reg_rx) = oneshot::channel::<()>();
        let reg_tx = Arc::new(Mutex::new(Some(reg_tx)));
        let noop_url = Arc::new(Mutex::new(None));
        let recent_logs = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(
            MAX_RECENT_LOGS,
        )));

        if let Some(stdout) = child.stdout.take() {
            spawn_cloudflared_reader(
                stdout,
                noop_url.clone(),
                reg_tx.clone(),
                recent_logs.clone(),
            );
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_cloudflared_reader(stderr, noop_url, reg_tx, recent_logs.clone());
        }

        match tokio::time::timeout(NAMED_TUNNEL_READY_TIMEOUT, reg_rx).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                let tail = recent_logs
                    .lock()
                    .await
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" | ");
                return Err(TunnelError::StartupFailed(if tail.is_empty() {
                    "cloudflared named tunnel exited before connecting".into()
                } else {
                    format!("cloudflared named tunnel failed: {tail}")
                }));
            }
            Err(_) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Err(TunnelError::StartupFailed(
                    "timed out waiting for cloudflared named tunnel to register".into(),
                ));
            }
        }

        Ok(ActiveTunnel {
            id: 0,
            provider: TunnelProvider::CloudflaredToken,
            public_url: canonical_url,
            host,
            started_at: now_rfc3339(),
            pid,
            child: Some(child),
            tailscale_mode: None,
            tailscale_bin: None,
        })
    }

    async fn start_tailscale(&self, mode: TailscaleMode) -> Result<ActiveTunnel, TunnelError> {
        let bin = find_tailscale().ok_or_else(|| {
            TunnelError::Unavailable(
                "tailscale CLI is not installed or not found in PATH.".to_string(),
            )
        })?;

        // Discover the node's MagicDNS hostname from `tailscale status --json`.
        let status_out = Command::new(&bin)
            .arg("status")
            .arg("--json")
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| TunnelError::StartupFailed(format!("tailscale status failed: {e}")))?;
        if !status_out.status.success() {
            let err = String::from_utf8_lossy(&status_out.stderr);
            return Err(TunnelError::StartupFailed(format!(
                "tailscale is not connected or logged in: {}",
                err.trim()
            )));
        }
        let parsed: serde_json::Value =
            serde_json::from_slice(&status_out.stdout).map_err(|e| {
                TunnelError::StartupFailed(format!("invalid tailscale status JSON: {e}"))
            })?;
        let dns_name = parsed["Self"]["DNSName"]
            .as_str()
            .map(|s| s.trim().trim_end_matches('.'))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                TunnelError::StartupFailed(
                    "Tailscale MagicDNS hostname is unavailable (enable MagicDNS & HTTPS certificates in your Tailscale admin console)."
                        .into(),
                )
            })?;

        let subcmd = match mode {
            TailscaleMode::Serve => "serve",
            TailscaleMode::Funnel => "funnel",
        };
        let target = format!("http://127.0.0.1:{}", self.local_port);
        let apply_out = Command::new(&bin)
            .arg(subcmd)
            .arg("--bg")
            .arg("--https=443")
            .arg(&target)
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| TunnelError::StartupFailed(format!("tailscale {subcmd} failed: {e}")))?;

        if !apply_out.status.success() {
            let stderr = String::from_utf8_lossy(&apply_out.stderr);
            let stdout = String::from_utf8_lossy(&apply_out.stdout);
            let detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            return Err(TunnelError::StartupFailed(format!(
                "tailscale {subcmd} rejected: {detail}"
            )));
        }

        let raw_url = format!("https://{dns_name}");
        let (canonical_url, host) = extract_https_origin(&raw_url)?;
        let provider = match mode {
            TailscaleMode::Serve => TunnelProvider::TailscaleServe,
            TailscaleMode::Funnel => TunnelProvider::TailscaleFunnel,
        };
        Ok(ActiveTunnel {
            id: 0,
            provider,
            public_url: canonical_url,
            host,
            started_at: now_rfc3339(),
            pid: None,
            child: None,
            tailscale_mode: Some(mode),
            tailscale_bin: Some(bin),
        })
    }

    async fn start_custom_https(
        &self,
        public_url: Option<&str>,
    ) -> Result<ActiveTunnel, TunnelError> {
        let raw = public_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                TunnelError::InvalidInput(
                    "public_url (e.g. https://hollow.yourdomain.com) is required for custom_https"
                        .into(),
                )
            })?;
        let (canonical_url, host) = extract_https_origin(raw)?;
        Ok(ActiveTunnel {
            id: 0,
            provider: TunnelProvider::CustomHttps,
            public_url: canonical_url,
            host,
            started_at: now_rfc3339(),
            pid: None,
            child: None,
            tailscale_mode: None,
            tailscale_bin: None,
        })
    }
}

async fn cleanup_tunnel_process(active: &mut ActiveTunnel) {
    if let Some(ref mut child) = active.child {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
    }
    if let (Some(mode), Some(bin)) = (active.tailscale_mode, active.tailscale_bin.as_ref()) {
        let subcmd = match mode {
            TailscaleMode::Serve => "serve",
            TailscaleMode::Funnel => "funnel",
        };
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            Command::new(bin)
                .arg(subcmd)
                .arg("--https=443")
                .arg("off")
                .stdin(Stdio::null())
                .output(),
        )
        .await;
    }
}

fn spawn_cloudflared_reader<R>(
    stream: R,
    url_tx: Arc<Mutex<Option<oneshot::Sender<String>>>>,
    reg_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
    recent_logs: Arc<Mutex<VecDeque<String>>>,
) where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut reader = BufReader::new(stream).lines();
        while let Ok(Some(line)) = reader.next_line().await {
            if let Some(url) = extract_trycloudflare_url(&line) {
                if let Some(tx) = url_tx.lock().await.take() {
                    let _ = tx.send(url);
                }
            }
            if line.contains("Registered tunnel connection")
                || line.contains("Connection registered")
            {
                if let Some(tx) = reg_tx.lock().await.take() {
                    let _ = tx.send(());
                }
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.contains("TUNNEL_TOKEN") {
                let mut logs = recent_logs.lock().await;
                if logs.len() >= MAX_RECENT_LOGS {
                    logs.pop_front();
                }
                logs.push_back(trimmed.to_string());
            }
        }
    });
}

/// Validates and canonicalizes an `https://` tunnel origin, returning
/// `(canonical_origin, host_header)`.
pub fn extract_https_origin(raw: &str) -> Result<(String, String), TunnelError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .ok_or_else(|| {
            TunnelError::InvalidInput("tunnel URL must start with https://".to_string())
        })?;
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('\\')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
        || rest.contains('*')
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(TunnelError::InvalidInput(format!(
            "invalid HTTPS tunnel origin {raw:?}: must be https://<host>[:<port>] with no path or wildcards"
        )));
    }
    let normalized_host = rest.to_ascii_lowercase();
    let host_only = if let Some(bracketed) = normalized_host.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or(&normalized_host)
    } else if let Some((h, port_str)) = normalized_host.rsplit_once(':') {
        let port: u16 = port_str.parse().map_err(|_| {
            TunnelError::InvalidInput(format!("invalid port in tunnel URL {raw:?}"))
        })?;
        if port == 0 {
            return Err(TunnelError::InvalidInput("tunnel port cannot be 0".into()));
        }
        h
    } else {
        normalized_host.as_str()
    };

    if host_only.is_empty() || matches!(host_only, "localhost" | "127.0.0.1" | "0.0.0.0" | "::1") {
        return Err(TunnelError::InvalidInput(
            "tunnel URL must point to a non-loopback HTTPS host".into(),
        ));
    }

    // Omit default :443 in the canonical display URL and bare host header.
    let canonical_host = normalized_host
        .strip_suffix(":443")
        .unwrap_or(&normalized_host)
        .to_string();
    Ok((format!("https://{canonical_host}"), canonical_host))
}

/// Scans a `cloudflared` output line for a `https://<slug>.trycloudflare.com` URL.
pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let idx = line.find("https://")?;
    let candidate = line[idx..]
        .split(|c: char| c.is_whitespace() || matches!(c, '|' | '"' | '\'' | ')' | ']' | ','))
        .next()?
        .trim_end_matches('/');
    let host = candidate.strip_prefix("https://")?;
    if !host.ends_with(".trycloudflare.com") || host == ".trycloudflare.com" {
        return None;
    }
    let valid_chars = host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'));
    if valid_chars {
        Some(candidate.to_string())
    } else {
        None
    }
}

pub fn detect_providers() -> Vec<TunnelProviderInfo> {
    let cf_path = find_cloudflared();
    let ts_path = find_tailscale();
    vec![
        TunnelProviderInfo {
            id: TunnelProvider::CloudflaredQuick.as_str().into(),
            label: "Cloudflare Quick HTTPS Tunnel".into(),
            available: cf_path.is_some(),
            requires_url: false,
            requires_token: false,
            detail: match cf_path.as_ref() {
                Some(p) => format!("Zero-account CA-trusted https://*.trycloudflare.com ({})", p.display()),
                None => "Install cloudflared (`brew install cloudflared` or `winget install Cloudflare.cloudflared`)".into(),
            },
        },
        TunnelProviderInfo {
            id: TunnelProvider::CloudflaredToken.as_str().into(),
            label: "Cloudflare Named Tunnel (Custom Domain)".into(),
            available: cf_path.is_some(),
            requires_url: true,
            requires_token: true,
            detail: "Persistent custom HTTPS hostname via Cloudflare Zero Trust tunnel token".into(),
        },
        TunnelProviderInfo {
            id: TunnelProvider::TailscaleServe.as_str().into(),
            label: "Tailscale Serve (Private Tailnet HTTPS)".into(),
            available: ts_path.is_some(),
            requires_url: false,
            requires_token: false,
            detail: match ts_path.as_ref() {
                Some(_) => "Private encrypted https://*.ts.net reachable only by your Tailscale devices".into(),
                None => "Install Tailscale to serve privately over your Tailnet".into(),
            },
        },
        TunnelProviderInfo {
            id: TunnelProvider::TailscaleFunnel.as_str().into(),
            label: "Tailscale Funnel (Public HTTPS)".into(),
            available: ts_path.is_some(),
            requires_url: false,
            requires_token: false,
            detail: "Public CA-trusted https://*.ts.net via Tailscale Funnel".into(),
        },
        TunnelProviderInfo {
            id: TunnelProvider::CustomHttps.as_str().into(),
            label: "Custom HTTPS Reverse Proxy".into(),
            available: true,
            requires_url: true,
            requires_token: false,
            detail: "Allowlist an existing HTTPS proxy (Caddy, Nginx, or managed tunnel) forwarding to loopback".into(),
        },
    ]
}

fn find_cloudflared() -> Option<PathBuf> {
    #[cfg(windows)]
    let binary_name = "cloudflared.exe";
    #[cfg(not(windows))]
    let binary_name = "cloudflared";

    let mut extra = Vec::new();
    #[cfg(not(windows))]
    {
        extra.push(PathBuf::from("/opt/homebrew/bin/cloudflared"));
        extra.push(PathBuf::from("/usr/local/bin/cloudflared"));
        extra.push(PathBuf::from("/usr/bin/cloudflared"));
    }
    #[cfg(windows)]
    {
        extra.push(PathBuf::from(
            r"C:\Program Files\cloudflared\cloudflared.exe",
        ));
        extra.push(PathBuf::from(
            r"C:\Program Files (x86)\cloudflared\cloudflared.exe",
        ));
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            extra.push(
                PathBuf::from(local)
                    .join("cloudflared")
                    .join("cloudflared.exe"),
            );
        }
    }
    find_binary(binary_name, "HOLLOW_CLOUDFLARED_BIN", &extra)
}

fn find_tailscale() -> Option<PathBuf> {
    #[cfg(windows)]
    let binary_name = "tailscale.exe";
    #[cfg(not(windows))]
    let binary_name = "tailscale";

    let mut extra = Vec::new();
    #[cfg(target_os = "macos")]
    {
        extra.push(PathBuf::from("/opt/homebrew/bin/tailscale"));
        extra.push(PathBuf::from("/usr/local/bin/tailscale"));
        extra.push(PathBuf::from(
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        ));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        extra.push(PathBuf::from("/usr/local/bin/tailscale"));
        extra.push(PathBuf::from("/usr/bin/tailscale"));
    }
    #[cfg(windows)]
    {
        extra.push(PathBuf::from(r"C:\Program Files\Tailscale\tailscale.exe"));
        extra.push(PathBuf::from(
            r"C:\Program Files (x86)\Tailscale\tailscale.exe",
        ));
    }
    find_binary(binary_name, "HOLLOW_TAILSCALE_BIN", &extra)
}

fn find_binary(name: &str, env_override: &str, extra_paths: &[PathBuf]) -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var(env_override) {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for candidate in extra_paths {
        if candidate.is_file() {
            return Some(candidate.clone());
        }
    }
    None
}

fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_valid_trycloudflare_url_from_banner_lines() {
        let line =
            "2026-12-02T00:01:02Z INF |  https://amber-falcon-hollow-92.trycloudflare.com  |";
        assert_eq!(
            extract_trycloudflare_url(line).as_deref(),
            Some("https://amber-falcon-hollow-92.trycloudflare.com")
        );
        assert_eq!(extract_trycloudflare_url("no url here"), None);
        assert_eq!(
            extract_trycloudflare_url("https://evil.com/trycloudflare.com"),
            None
        );
    }

    #[test]
    fn validates_and_canonicalizes_https_origins() {
        assert_eq!(
            extract_https_origin("https://Hollow.Example.com:443/").unwrap(),
            (
                "https://hollow.example.com".to_string(),
                "hollow.example.com".to_string()
            )
        );
        assert_eq!(
            extract_https_origin("https://mac.tailnet.ts.net:8443").unwrap(),
            (
                "https://mac.tailnet.ts.net:8443".to_string(),
                "mac.tailnet.ts.net:8443".to_string()
            )
        );
        assert!(extract_https_origin("http://hollow.example.com").is_err());
        assert!(extract_https_origin("https://127.0.0.1:8787").is_err());
        assert!(extract_https_origin("https://localhost").is_err());
        assert!(extract_https_origin("https://*.trycloudflare.com").is_err());
        assert!(extract_https_origin("https://hollow.example.com/subpath").is_err());
    }

    #[tokio::test]
    async fn custom_https_tunnel_registers_and_revokes_companion_host() {
        let auth = Arc::new(Auth::new("a".repeat(64), 8787));
        let coord = TunnelCoordinator::new(8787, auth.clone());

        let started = coord
            .start(StartTunnelRequest {
                provider: TunnelProvider::CustomHttps,
                public_url: Some("https://bridge.hollow.test".into()),
                tunnel_token: None,
            })
            .await
            .unwrap();
        assert!(started.active);
        assert_eq!(
            started.public_url.as_deref(),
            Some("https://bridge.hollow.test")
        );
        assert_eq!(started.host.as_deref(), Some("bridge.hollow.test"));
        assert!(auth
            .authorize_scoped_host(Some("bridge.hollow.test"))
            .is_ok());
        assert!(auth
            .authorize_scoped_host(Some("bridge.hollow.test:443"))
            .is_ok());
        assert!(auth.authorize_host(Some("bridge.hollow.test")).is_err());

        let stopped = coord.stop().await;
        assert!(!stopped.active);
        assert!(stopped.public_url.is_none());
        assert!(auth
            .authorize_scoped_host(Some("bridge.hollow.test"))
            .is_err());
    }
}
