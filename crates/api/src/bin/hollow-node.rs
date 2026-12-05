//! `hollow-node` — standalone headless Hollow execution node for always-on
//! deployments (Mac mini, Linux mini-PC, NAS container, Windows box, or VPS).
//!
//! Implements `docs/hollow-server-spec.md` §4:
//! - `hollow-node [run]`: Start the headless node daemon, schedule ticker,
//!   proactive watchers, Xvfb supervisor (on Linux when `--display auto`),
//!   HTTPS tunnel, and Encrypted Mailbox worker.
//! - `hollow-node pair`: Mint a scoped `hlw_tok_` companion token against the
//!   running node and print a scannable QR code + `hollow://pair` URI.
//! - `hollow-node status`: Report live health, tunnel URL, mailbox status, wake
//!   relay, browser binary, and display (`--quiet` exits 0/1 for Docker `HEALTHCHECK`).
//! - `hollow-node doctor`: Run preflight checks on data dir, master key, browser,
//!   `/dev/shm`, user namespaces, tunnel binary, Hollow Cloud, and UDP broadcast.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use hollow_api::appearance::Appearance;
use hollow_api::{
    auth, http, launch, mailbox_worker::MailboxWorkerStatus, render_terminal_qr, NodeMetadata,
    NodeRole, Service, StartTunnelRequest, TunnelProvider,
};
use hollow_store::{default_key_sources, resolve_key_with_source, KeySource};
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

#[cfg(unix)]
fn raise_nofile_limit() {
    let mut rl = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl) } != 0 {
        return;
    }
    for &wanted in &[65_536, 10_240, 4_096] {
        let cap = if rl.rlim_max == libc::RLIM_INFINITY {
            wanted
        } else {
            wanted.min(rl.rlim_max)
        };
        if cap <= rl.rlim_cur {
            return;
        }
        let next = libc::rlimit {
            rlim_cur: cap,
            rlim_max: rl.rlim_max,
        };
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) } == 0 {
            return;
        }
    }
}

#[cfg(not(unix))]
fn raise_nofile_limit() {}

fn default_node_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HOLLOW_DATA_DIR") {
        return PathBuf::from(dir);
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("HollowNode");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("HollowNode");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("hollow-node");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("hollow-node");
    }
    PathBuf::from("./hollow-node-data")
}

fn print_help() {
    eprintln!(
        "\
hollow-node {} — Always-on headless execution node for Hollow & Hollow Carry

USAGE:
  hollow-node [run] [OPTIONS]
  hollow-node pair --name \"<phone name>\" [OPTIONS]
  hollow-node status [--json|--quiet]
  hollow-node doctor [--data-dir <PATH>]

RUN OPTIONS:
  --data-dir <PATH>          Node state directory (or env HOLLOW_DATA_DIR)
  --port <PORT>              Loopback HTTP port (default: 8787, or env HOLLOW_API_PORT)
  --name <NAME>              Node display name (or env HOLLOW_NODE_NAME)
  --companion-host <HOST>    Allowed external TLS Host header (comma-separated)
  --tunnel <PROVIDER>        `cloudflared_quick`, `cloudflared_token`, `tailscale_serve`,
                             `tailscale_funnel`, or `custom_https` (or env HOLLOW_TUNNEL)
  --tunnel-url <URL>         Public URL for `cloudflared_token` / `custom_https` (or HOLLOW_TUNNEL_URL)
  --display <auto|:N|none>   X11 display mode (default `auto` on Linux, or env HOLLOW_DISPLAY)
  --headless                 Opt-in headless default for browser launches (or HOLLOW_HEADLESS=1)
  --wake-relay <on|off>      Allow `/node/wake` UDP Wake-on-LAN broadcast (or HOLLOW_WAKE_RELAY)

PAIR OPTIONS:
  --name <PHONE_NAME>        Phone label (e.g. \"Alex's iPhone\")
  --node-name <NODE_NAME>    Optional node display name override
  --url <HTTPS_URL>          Explicit public base URL (defaults to active tunnel URL)
  --scopes <CSV>             Comma-separated scopes (`observe,session_act,run_tasks,…`)
  --ttl <DURATION>           Token lifetime (e.g. `30d`, `72h`, `2592000`; default `30d`)
  --no-mailbox               Omit the Encrypted Mailbox grant from the pairing link
  --allow-loopback           Permit loopback `127.0.0.1` URL when testing without a tunnel
  --json                     Print the JSON response only

STATUS OPTIONS:
  --data-dir <PATH>          Node state directory
  --json                     Print status as JSON
  --quiet                    Print nothing; exit 0 when healthy, 1 otherwise

DOCTOR OPTIONS:
  --data-dir <PATH>          Node state directory
",
        env!("CARGO_PKG_VERSION")
    );
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    raise_nofile_limit();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args
        .iter()
        .any(|a| a == "-h" || a == "--help" || a == "help")
    {
        print_help();
        return;
    }

    let res = match raw_args.first().map(String::as_str) {
        Some("pair") => cmd_pair(&raw_args[1..]).await,
        Some("status") => cmd_status(&raw_args[1..]).await,
        Some("doctor") => cmd_doctor(&raw_args[1..]).await,
        Some("run") => cmd_run(&raw_args[1..]).await,
        _ => cmd_run(&raw_args).await,
    };

    if let Err(e) = res {
        if !e.to_string().is_empty() {
            eprintln!("error: {e}");
        }
        std::process::exit(1);
    }
}

fn open_service(data_root: &Path) -> Result<Arc<Service>, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(data_root)?;
    let (sources, key_file) = default_key_sources(data_root);
    let source_refs: Vec<&dyn KeySource> = sources.iter().map(|s| s.as_ref()).collect();
    let resolved = resolve_key_with_source(&source_refs, &key_file)?;
    tracing::info!(source = %resolved.source, "master key resolved");
    let secrets = Arc::new(hollow_store::SecretBox::new(&resolved.key));
    let conn = hollow_store::open(&data_root.join("hollow.db"), &secrets)?;
    let appearance = Arc::new(Appearance::load(data_root));
    Ok(Arc::new(Service::new(conn, secrets, appearance)))
}

fn parse_on_off(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!("expected on or off, got {other:?}")),
    }
}

fn parse_ttl_duration(raw: &str) -> Result<u64, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Err("empty --ttl value".into());
    }
    if let Some(days) = s.strip_suffix('d') {
        return days
            .trim()
            .parse::<u64>()
            .map(|n| n.saturating_mul(86_400))
            .map_err(|_| format!("invalid --ttl duration {raw:?}"));
    }
    if let Some(hours) = s.strip_suffix('h') {
        return hours
            .trim()
            .parse::<u64>()
            .map(|n| n.saturating_mul(3_600))
            .map_err(|_| format!("invalid --ttl duration {raw:?}"));
    }
    if let Some(mins) = s.strip_suffix('m') {
        return mins
            .trim()
            .parse::<u64>()
            .map(|n| n.saturating_mul(60))
            .map_err(|_| format!("invalid --ttl duration {raw:?}"));
    }
    if let Some(secs) = s.strip_suffix('s') {
        return secs
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("invalid --ttl duration {raw:?}"));
    }
    s.parse::<u64>()
        .map_err(|_| format!("invalid --ttl duration {raw:?} (expected e.g. 30d, 72h, or seconds)"))
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut sigterm) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = sigterm.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn resolve_display_mode(cli_display: Option<String>) -> String {
    if let Some(d) = cli_display.filter(|s| !s.trim().is_empty()) {
        return d.trim().to_string();
    }
    if let Ok(env_d) = std::env::var("HOLLOW_DISPLAY") {
        let t = env_d.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    #[cfg(target_os = "linux")]
    {
        "auto".to_string()
    }
    #[cfg(not(target_os = "linux"))]
    {
        "none".to_string()
    }
}

fn maybe_spawn_xvfb(display_mode: &str, mut shutdown_rx: watch::Receiver<bool>) -> Option<String> {
    let mode_lower = display_mode.trim().to_ascii_lowercase();
    if mode_lower == "none" || mode_lower == "off" || mode_lower == "false" {
        return std::env::var("DISPLAY")
            .ok()
            .filter(|s| !s.trim().is_empty());
    }

    let target_display = if mode_lower == "auto" {
        if let Ok(existing) = std::env::var("DISPLAY") {
            if !existing.trim().is_empty() {
                return Some(existing);
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            ":99".to_string()
        }
    } else if display_mode.trim().starts_with(':') {
        display_mode.trim().to_string()
    } else {
        return std::env::var("DISPLAY")
            .ok()
            .filter(|s| !s.trim().is_empty());
    };

    std::env::set_var("DISPLAY", &target_display);
    let disp = target_display.clone();
    tokio::spawn(async move {
        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            let mut cmd = tokio::process::Command::new("Xvfb");
            cmd.args([&disp, "-screen", "0", "1920x1080x24", "-nolisten", "tcp"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .kill_on_drop(true);

            match cmd.spawn() {
                Ok(mut child) => {
                    tracing::info!(display = %disp, "Xvfb started");
                    tokio::select! {
                        status = child.wait() => {
                            if *shutdown_rx.borrow() {
                                break;
                            }
                            tracing::warn!(display = %disp, ?status, "Xvfb exited unexpectedly; restarting in 1s");
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                        _ = shutdown_rx.changed() => {
                            if *shutdown_rx.borrow() {
                                let _ = child.kill().await;
                                break;
                            }
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(display = %disp, error = %e, "could not start Xvfb");
                    break;
                }
            }
        }
    });

    Some(target_display)
}

async fn cmd_run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut data_root = default_node_data_dir();
    let mut port: u16 = std::env::var("HOLLOW_API_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8787);
    let mut node_name: Option<String> = None;
    let mut companion_hosts: Option<String> = None;
    let mut tunnel_provider: Option<String> = None;
    let mut tunnel_url: Option<String> = std::env::var("HOLLOW_TUNNEL_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut cli_display: Option<String> = None;
    let mut headless_flag = false;
    let mut wake_relay_override: Option<bool> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                if let Some(v) = args.get(i + 1) {
                    data_root = PathBuf::from(v);
                    i += 2;
                    continue;
                }
            }
            "--port" => {
                if let Some(v) = args.get(i + 1) {
                    port = v.parse()?;
                    i += 2;
                    continue;
                }
            }
            "--name" => {
                if let Some(v) = args.get(i + 1) {
                    node_name = Some(v.trim().to_string());
                    i += 2;
                    continue;
                }
            }
            "--companion-host" => {
                if let Some(v) = args.get(i + 1) {
                    companion_hosts = Some(v.trim().to_string());
                    i += 2;
                    continue;
                }
            }
            "--tunnel" => {
                if let Some(next) = args.get(i + 1) {
                    if !next.starts_with('-') {
                        tunnel_provider = Some(next.clone());
                        i += 2;
                        continue;
                    }
                }
                tunnel_provider = Some("cloudflared_quick".into());
            }
            "--tunnel-url" => {
                if let Some(v) = args.get(i + 1) {
                    tunnel_url = Some(v.trim().to_string()).filter(|s| !s.is_empty());
                    i += 2;
                    continue;
                }
            }
            "--display" => {
                if let Some(v) = args.get(i + 1) {
                    cli_display = Some(v.clone());
                    i += 2;
                    continue;
                }
            }
            "--headless" => {
                headless_flag = true;
            }
            "--wake-relay" => {
                if let Some(v) = args.get(i + 1) {
                    wake_relay_override = Some(parse_on_off(v)?);
                    i += 2;
                    continue;
                }
            }
            other => {
                if let Some(v) = other.strip_prefix("--data-dir=") {
                    data_root = PathBuf::from(v);
                } else if let Some(v) = other.strip_prefix("--port=") {
                    port = v.parse()?;
                } else if let Some(v) = other.strip_prefix("--name=") {
                    node_name = Some(v.trim().to_string());
                } else if let Some(v) = other.strip_prefix("--companion-host=") {
                    companion_hosts = Some(v.trim().to_string());
                } else if let Some(v) = other.strip_prefix("--tunnel=") {
                    tunnel_provider = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--tunnel-url=") {
                    tunnel_url = Some(v.trim().to_string()).filter(|s| !s.is_empty());
                } else if let Some(v) = other.strip_prefix("--display=") {
                    cli_display = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--wake-relay=") {
                    wake_relay_override = Some(parse_on_off(v)?);
                }
            }
        }
        i += 1;
    }

    if headless_flag {
        std::env::set_var("HOLLOW_HEADLESS", "1");
    }
    if let Some(ref hosts) = companion_hosts {
        std::env::set_var("HOLLOW_COMPANION_HOSTS", hosts);
    }

    if tunnel_provider.is_none() {
        if let Ok(env_val) = std::env::var("HOLLOW_TUNNEL") {
            let t = env_val.trim();
            if !t.is_empty()
                && !matches!(
                    t.to_ascii_lowercase().as_str(),
                    "0" | "false" | "off" | "none"
                )
            {
                tunnel_provider =
                    Some(if matches!(t.to_ascii_lowercase().as_str(), "1" | "true") {
                        "cloudflared_quick".into()
                    } else {
                        t.to_string()
                    });
            }
        }
    }

    // Validate tunnel configuration upfront (§4.2: fail fast with a one-line message, never silent fallback).
    let tunnel_token = std::env::var("HOLLOW_TUNNEL_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let validated_provider = match tunnel_provider {
        Some(ref raw) => {
            let p = TunnelProvider::from_cli_str(raw)?;
            if p == TunnelProvider::CloudflaredToken && tunnel_token.is_none() {
                return Err(
                    "HOLLOW_TUNNEL=cloudflared_token requires HOLLOW_TUNNEL_TOKEN to be set".into(),
                );
            }
            if p == TunnelProvider::CustomHttps && tunnel_url.is_none() {
                return Err(
                    "HOLLOW_TUNNEL=custom_https requires --tunnel-url or HOLLOW_TUNNEL_URL to be set"
                        .into(),
                );
            }
            Some(p)
        }
        None => None,
    };

    let (xvfb_shutdown_tx, xvfb_shutdown_rx) = watch::channel(false);
    let display_mode = resolve_display_mode(cli_display);
    let active_display = maybe_spawn_xvfb(&display_mode, xvfb_shutdown_rx);

    std::fs::create_dir_all(&data_root)?;
    let mut meta = NodeMetadata::load_or_init(&data_root, NodeRole::Headless);
    let mut meta_dirty = false;
    if !meta.always_on {
        meta.always_on = true;
        meta_dirty = true;
    }
    if let Some(name) = node_name.filter(|s| !s.is_empty()) {
        if meta.node_name != name {
            meta.node_name = name;
            meta_dirty = true;
        }
    }
    if let Some(relay) = wake_relay_override {
        if meta.wake_relay != relay {
            meta.wake_relay = relay;
            meta_dirty = true;
        }
    }
    if meta_dirty {
        meta.save(&data_root)?;
    }

    let service = open_service(&data_root)?;
    let _ = service.scrub_task_history_once().await;
    let launcher = Arc::new(launch::Launcher::new(&data_root));
    let agents = Arc::new(hollow_api::AgentRunner::new(
        launcher.clone(),
        service.clone(),
        &data_root,
    ));

    let handle = http::serve_with_role(
        service,
        &data_root,
        port,
        launcher,
        agents,
        NodeRole::Headless,
    )
    .await?;

    let mut active_public_url: Option<String> = None;
    if let Some(provider) = validated_provider {
        match handle
            .tunnel()
            .start(StartTunnelRequest {
                provider,
                public_url: tunnel_url,
                tunnel_token,
            })
            .await
        {
            Ok(st) => active_public_url = st.public_url,
            Err(e) => {
                let _ = xvfb_shutdown_tx.send(true);
                handle.shutdown().await;
                return Err(format!("tunnel failed to start ({}): {e}", provider.as_str()).into());
            }
        }
    }

    eprintln!("  hollow-node v{} online", env!("CARGO_PKG_VERSION"));
    eprintln!("  node       {} ({})", meta.node_name, meta.node_id);
    eprintln!("  data dir   {}", data_root.display());
    eprintln!("  loopback   http://{}", handle.local_addr());
    if let Some(ref disp) = active_display {
        eprintln!("  display    {disp}");
    }
    eprintln!(
        "  wake relay {}",
        if meta.wake_relay { "on" } else { "off" }
    );
    if let Some(ref pub_url) = active_public_url {
        eprintln!("  tunnel     {pub_url} (scoped hlw_tok_ only)");
    }
    eprintln!(
        "  pair       hollow-node pair --data-dir \"{}\" --name \"My iPhone\"",
        data_root.display()
    );

    wait_for_shutdown_signal().await;
    tracing::info!("shutdown signal received; stopping hollow-node within 20s");
    let _ = tokio::time::timeout(Duration::from_secs(20), handle.shutdown()).await;
    let _ = xvfb_shutdown_tx.send(true);
    Ok(())
}

async fn cmd_pair(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut data_root = default_node_data_dir();
    let mut device_name = "Hollow Carry iPhone".to_string();
    let mut node_name: Option<String> = None;
    let mut explicit_url: Option<String> = None;
    let mut raw_scopes: Option<String> = None;
    let mut include_mailbox = true;
    let mut ttl_seconds: u64 = 86_400 * 30;
    let mut allow_loopback = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                if let Some(v) = args.get(i + 1) {
                    data_root = PathBuf::from(v);
                    i += 2;
                    continue;
                }
            }
            "--name" | "--device" => {
                if let Some(v) = args.get(i + 1) {
                    device_name = v.clone();
                    i += 2;
                    continue;
                }
            }
            "--node-name" => {
                if let Some(v) = args.get(i + 1) {
                    node_name = Some(v.clone());
                    i += 2;
                    continue;
                }
            }
            "--url" => {
                if let Some(v) = args.get(i + 1) {
                    explicit_url = Some(v.clone());
                    i += 2;
                    continue;
                }
            }
            "--scopes" => {
                if let Some(v) = args.get(i + 1) {
                    raw_scopes = Some(v.clone());
                    i += 2;
                    continue;
                }
            }
            "--ttl" => {
                if let Some(v) = args.get(i + 1) {
                    ttl_seconds = parse_ttl_duration(v)?;
                    i += 2;
                    continue;
                }
            }
            "--no-mailbox" => include_mailbox = false,
            "--mailbox" => include_mailbox = true,
            "--allow-loopback" => allow_loopback = true,
            "--json" => as_json = true,
            other => {
                if let Some(v) = other.strip_prefix("--data-dir=") {
                    data_root = PathBuf::from(v);
                } else if let Some(v) = other.strip_prefix("--name=") {
                    device_name = v.to_string();
                } else if let Some(v) = other.strip_prefix("--device=") {
                    device_name = v.to_string();
                } else if let Some(v) = other.strip_prefix("--node-name=") {
                    node_name = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--url=") {
                    explicit_url = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--scopes=") {
                    raw_scopes = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--ttl=") {
                    ttl_seconds = parse_ttl_duration(v)?;
                }
            }
        }
        i += 1;
    }

    let scopes_list: Option<Vec<String>> = match raw_scopes.as_deref().map(str::trim) {
        None | Some("") | Some("full") | Some("all") | Some("*") => None,
        Some("tasks_only") => Some(vec![
            "observe".into(),
            "session_act".into(),
            "run_tasks".into(),
            "run_playbooks".into(),
            "run_batches".into(),
        ]),
        Some("readonly") | Some("read_only") => Some(vec!["observe".into(), "fingerprint".into()]),
        Some(csv) => Some(
            csv.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        ),
    };

    let addr = std::fs::read_to_string(http::api_addr_path(&data_root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            format!(
                "hollow-node is not running in {} (start it first with `hollow-node run`)",
                data_root.display()
            )
        })?;
    let root_token = std::fs::read_to_string(auth::token_path(&data_root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            format!(
                "missing api.token in {} (is hollow-node running?)",
                data_root.display()
            )
        })?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()?;

    // Verify node is actually reachable on loopback and inspect tunnel URL before minting.
    let tunnel_resp = client
        .get(format!("http://{addr}/tunnel/status"))
        .header("Host", &addr)
        .bearer_auth(&root_token)
        .send()
        .await
        .map_err(|_| {
            format!(
                "hollow-node is not responding at http://{addr} (start it first with `hollow-node run`)"
            )
        })?;
    if !tunnel_resp.status().is_success() {
        return Err(format!(
            "hollow-node rejected root token at http://{addr} (HTTP {})",
            tunnel_resp.status().as_u16()
        )
        .into());
    }
    let tunnel_json: serde_json::Value = tunnel_resp.json().await.unwrap_or_default();
    let tunnel_public_url = tunnel_json["public_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let effective_base_url = explicit_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or(tunnel_public_url)
        .or_else(|| {
            std::env::var("HOLLOW_TUNNEL_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            std::env::var("HOLLOW_COMPANION_HOSTS").ok().and_then(|h| {
                h.split(',')
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .map(|host| format!("https://{host}"))
            })
        });

    if !allow_loopback {
        match effective_base_url.as_deref() {
            None => {
                return Err(
                    "no active HTTPS tunnel or companion host is configured (the pairing link would point at 127.0.0.1, which a phone cannot reach; start with `--tunnel cloudflared_quick` or pass `--url https://...`)"
                        .into(),
                );
            }
            Some(u) if is_loopback_url(u) => {
                return Err(format!(
                    "refusing to generate a loopback pairing link ({u}); pass `--url https://...`, configure a tunnel, or add `--allow-loopback` for local testing"
                )
                .into());
            }
            _ => {}
        }
    }

    let mut body = serde_json::json!({
        "device_name": device_name,
        "base_url": effective_base_url,
        "include_mailbox": include_mailbox,
        "ttl_seconds": ttl_seconds,
    });
    if let Some(ref nn) = node_name {
        body["node_name"] = serde_json::json!(nn);
    }
    if let Some(ref sc) = scopes_list {
        body["scopes"] = serde_json::json!(sc);
    }

    let resp = client
        .post(format!("http://{addr}/companion/pair"))
        .header("Host", &addr)
        .bearer_auth(&root_token)
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let payload: serde_json::Value = resp.json().await?;
    if !status.is_success() {
        let msg = payload["error"]
            .as_str()
            .map(|e| {
                if let Some(sc) = payload["scope"].as_str() {
                    format!("{e}: {sc}")
                } else {
                    e.to_string()
                }
            })
            .unwrap_or_else(|| payload.to_string());
        return Err(format!("pairing failed (HTTP {}): {msg}", status.as_u16()).into());
    }

    output_pair_result(&payload, as_json)?;
    Ok(())
}

fn is_loopback_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .unwrap_or(&lower);
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn output_pair_result(
    payload: &serde_json::Value,
    as_json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if as_json {
        println!("{}", serde_json::to_string_pretty(payload)?);
        return Ok(());
    }
    let uri = payload["pairing_uri"].as_str().unwrap_or_default();
    let node_name = payload["node_name"]
        .as_str()
        .or_else(|| payload["host_name"].as_str())
        .unwrap_or("Hollow Node");
    let node_id = payload["node_id"].as_str().unwrap_or("—");
    let base_url = payload["base_url"].as_str().unwrap_or("—");
    let expires_at = payload["expires_at"].as_str().unwrap_or("—");
    let mailbox = payload["mailbox"].as_bool().unwrap_or(false);
    let mailbox_reason = payload["mailbox_reason"].as_str();
    let scopes: Vec<&str> = payload["scopes"]
        .as_array()
        .or_else(|| payload["granted_scopes"].as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();

    println!();
    println!("  Pair with Hollow — {node_name} ({node_id})");
    println!("  Endpoint : {base_url}");
    println!("  Scopes   : {}", scopes.join(", "));
    println!("  Expires  : {expires_at}");
    println!(
        "  Mailbox  : {}",
        if mailbox {
            "included (E2EE offline queue enabled)".to_string()
        } else if let Some(reason) = mailbox_reason {
            format!("not included ({reason})")
        } else {
            "not included".to_string()
        }
    );
    println!();
    if let Ok(qr) = render_terminal_qr(uri) {
        print!("{qr}");
    }
    println!();
    println!("  Pairing URI:");
    println!("  {uri}");
    println!();
    Ok(())
}

async fn cmd_status(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut data_root = default_node_data_dir();
    let mut as_json = false;
    let mut quiet = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                if let Some(v) = args.get(i + 1) {
                    data_root = PathBuf::from(v);
                    i += 2;
                    continue;
                }
            }
            "--json" => as_json = true,
            "--quiet" | "-q" => quiet = true,
            other => {
                if let Some(v) = other.strip_prefix("--data-dir=") {
                    data_root = PathBuf::from(v);
                }
            }
        }
        i += 1;
    }

    let meta = NodeMetadata::load_or_init(&data_root, NodeRole::Headless);
    let mailbox_status = MailboxWorkerStatus::load(&data_root);
    let browser_binary = launch::Launcher::new(&data_root)
        .resolve_engine(false)
        .ok()
        .map(|e| e.binary.display().to_string());
    let display = std::env::var("DISPLAY")
        .ok()
        .filter(|s| !s.trim().is_empty());

    let addr = std::fs::read_to_string(http::api_addr_path(&data_root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let root_token = std::fs::read_to_string(auth::token_path(&data_root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut api_up = false;
    let mut tunnel_url: Option<String> = None;
    let mut node_info = serde_json::Value::Null;

    if let (Some(ref a), Some(ref tok)) = (&addr, &root_token) {
        if let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
        {
            if let Ok(resp) = client
                .get(format!("http://{a}/node/info"))
                .header("Host", a)
                .bearer_auth(tok)
                .send()
                .await
            {
                if resp.status().is_success() {
                    api_up = true;
                    node_info = resp.json().await.unwrap_or(serde_json::Value::Null);
                    if let Ok(t_resp) = client
                        .get(format!("http://{a}/tunnel/status"))
                        .header("Host", a)
                        .bearer_auth(tok)
                        .send()
                        .await
                    {
                        if let Ok(t_json) = t_resp.json::<serde_json::Value>().await {
                            tunnel_url = t_json["public_url"].as_str().map(ToOwned::to_owned);
                        }
                    }
                }
            }
        }
    }

    if !quiet {
        let status_json = serde_json::json!({
            "node_id": meta.node_id,
            "node_name": meta.node_name,
            "version": env!("CARGO_PKG_VERSION"),
            "api_up": api_up,
            "listen_addr": addr,
            "tunnel_url": tunnel_url,
            "mailbox": mailbox_status,
            "wake_relay": meta.wake_relay,
            "browser_binary": browser_binary,
            "display": display,
            "node": node_info,
        });
        if as_json {
            println!("{}", serde_json::to_string_pretty(&status_json)?);
        } else {
            println!(
                "hollow-node v{} — {} ({}) [{}]",
                env!("CARGO_PKG_VERSION"),
                meta.node_name,
                meta.node_id,
                if api_up { "HEALTHY" } else { "STOPPED" }
            );
            println!(
                "  API            : {}",
                if api_up {
                    format!(
                        "up (http://{})",
                        addr.as_deref().unwrap_or("127.0.0.1:8787")
                    )
                } else {
                    "down".to_string()
                }
            );
            println!(
                "  Tunnel URL     : {}",
                tunnel_url.as_deref().unwrap_or("none")
            );
            if let Some(ref mbx) = mailbox_status {
                println!(
                    "  Mailbox        : enabled={} last_poll={} cursors={:?} last_error={}",
                    mbx.enabled,
                    mbx.last_poll_at.as_deref().unwrap_or("never"),
                    mbx.device_cursors,
                    mbx.last_error.as_deref().unwrap_or("none")
                );
            } else {
                println!("  Mailbox        : idle / not configured");
            }
            println!(
                "  Wake Relay     : {}",
                if meta.wake_relay { "on" } else { "off" }
            );
            println!(
                "  Browser Binary : {}",
                browser_binary.as_deref().unwrap_or("not found")
            );
            println!(
                "  Display        : {}",
                display.as_deref().unwrap_or("unset")
            );
        }
    }

    if !api_up {
        std::process::exit(1);
    }
    Ok(())
}

async fn cmd_doctor(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut data_root = default_node_data_dir();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                if let Some(v) = args.get(i + 1) {
                    data_root = PathBuf::from(v);
                    i += 2;
                    continue;
                }
            }
            other => {
                if let Some(v) = other.strip_prefix("--data-dir=") {
                    data_root = PathBuf::from(v);
                }
            }
        }
        i += 1;
    }

    let mut failed = false;

    // 1. Data directory writable
    match std::fs::create_dir_all(&data_root).and_then(|()| {
        let probe = data_root.join(".doctor-write-probe");
        std::fs::write(&probe, b"ok")?;
        std::fs::remove_file(&probe)
    }) {
        Ok(()) => println!("[OK]   data_dir       {} is writable", data_root.display()),
        Err(e) => {
            failed = true;
            println!(
                "[FAIL] data_dir       {} is not writable ({e}) — fix: chown the directory to the hollow user or set HOLLOW_DATA_DIR",
                data_root.display()
            );
        }
    }

    // 2. Master key loads
    let (sources, key_file) = default_key_sources(&data_root);
    let source_refs: Vec<&dyn KeySource> = sources.iter().map(|s| s.as_ref()).collect();
    match resolve_key_with_source(&source_refs, &key_file) {
        Ok(resolved) => println!("[OK]   master_key     loaded via {}", resolved.source),
        Err(e) => {
            failed = true;
            println!(
                "[FAIL] master_key     {e} — fix: provide 64-hex key in HOLLOW_MASTER_KEY_FILE or check permissions on master.key"
            );
        }
    }

    // 3. Browser binary + quick `about:blank` smoke launch
    let launcher = launch::Launcher::new(&data_root);
    match launcher.resolve_engine(false) {
        Ok(engine) => {
            let smoke_dir =
                std::env::temp_dir().join(format!("hollow-doctor-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&smoke_dir);
            let mut cmd = tokio::process::Command::new(&engine.binary);
            cmd.arg("--headless=new")
                .arg(format!("--user-data-dir={}", smoke_dir.display()))
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .arg("--dump-dom")
                .arg("about:blank")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            match tokio::time::timeout(Duration::from_secs(10), cmd.output()).await {
                Ok(Ok(out)) if out.status.success() => {
                    println!(
                        "[OK]   browser        {} launched about:blank",
                        engine.binary.display()
                    );
                }
                Ok(Ok(out)) => {
                    failed = true;
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let first_line = stderr.lines().next().unwrap_or("non-zero exit");
                    println!(
                        "[FAIL] browser        {} exited with {} ({first_line}) — fix: check Chromium sandbox / shared memory settings",
                        engine.binary.display(),
                        out.status
                    );
                }
                Ok(Err(e)) => {
                    failed = true;
                    println!(
                        "[FAIL] browser        failed to spawn {} ({e}) — fix: install chromium or Google Chrome",
                        engine.binary.display()
                    );
                }
                Err(_) => {
                    failed = true;
                    println!(
                        "[FAIL] browser        {} timed out opening about:blank — fix: verify Xvfb/DISPLAY and /dev/shm size",
                        engine.binary.display()
                    );
                }
            }
            let _ = std::fs::remove_dir_all(&smoke_dir);
        }
        Err(e) => {
            failed = true;
            println!(
                "[FAIL] browser        {e} — fix: install `chromium` (Linux) or Google Chrome / Hollow Engine"
            );
        }
    }

    // 4. `/dev/shm` >= 1 GiB (Linux)
    check_dev_shm(&mut failed);

    // 5. User namespace availability for Chromium sandbox (Linux)
    check_user_namespaces(&mut failed).await;

    // 6. Tunnel binary exists
    check_tunnel_binary();

    // 7. Hollow Cloud reachability (if configured)
    check_hollow_cloud(&data_root, &mut failed).await;

    // 8. UDP broadcast when wake relay is enabled
    let meta = NodeMetadata::load_or_init(&data_root, NodeRole::Headless);
    if meta.wake_relay {
        match std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.set_broadcast(true)) {
            Ok(()) => println!("[OK]   wake_relay     UDP broadcast socket verified"),
            Err(e) => {
                failed = true;
                println!(
                    "[FAIL] wake_relay     UDP broadcast failed ({e}) — fix: use `network_mode: host` on LAN or set `--wake-relay off`"
                );
            }
        }
    } else {
        println!("[OK]   wake_relay     disabled (no LAN broadcast required)");
    }

    if failed {
        return Err("one or more doctor checks failed".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn check_dev_shm(failed: &mut bool) {
    use std::ffi::CString;
    let c_path = CString::new("/dev/shm").unwrap();
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } == 0 {
        let total_bytes = (stat.f_blocks as u64).saturating_mul(stat.f_frsize as u64);
        let one_gib = 1024 * 1024 * 1024u64;
        if total_bytes >= one_gib {
            println!(
                "[OK]   shm            /dev/shm is {} MiB (>= 1024 MiB)",
                total_bytes / (1024 * 1024)
            );
        } else {
            *failed = true;
            println!(
                "[FAIL] shm            /dev/shm is {} MiB (< 1024 MiB) — fix: set `shm_size: \"2gb\"` in docker-compose.yml",
                total_bytes / (1024 * 1024)
            );
        }
    } else {
        println!(
            "[WARN] shm            could not stat /dev/shm — ensure at least 1 GB shared memory"
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn check_dev_shm(_failed: &mut bool) {
    println!("[OK]   shm            host OS manages shared memory natively");
}

#[cfg(target_os = "linux")]
async fn check_user_namespaces(failed: &mut bool) {
    if let Ok(raw) = std::fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone") {
        if raw.trim() == "0" {
            *failed = true;
            println!(
                "[FAIL] userns         kernel.unprivileged_userns_clone=0 — fix: run `sudo sysctl -w kernel.unprivileged_userns_clone=1` on the host"
            );
            return;
        }
    }
    match tokio::process::Command::new("unshare")
        .args(["-Ur", "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
    {
        Ok(st) if st.success() => {
            println!(
                "[OK]   userns         unprivileged user namespaces available for Chromium sandbox"
            );
        }
        Ok(_) => {
            *failed = true;
            println!(
                "[FAIL] userns         unprivileged user namespace blocked — fix: enable `kernel.unprivileged_userns_clone=1` or configure an AppArmor userns profile on Ubuntu 24.04+"
            );
        }
        Err(_) => {
            println!("[OK]   userns         kernel userns sysctl permitted");
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn check_user_namespaces(_failed: &mut bool) {
    println!("[OK]   userns         native platform sandbox available");
}

fn check_tunnel_binary() {
    let cf_bin = std::env::var("HOLLOW_CLOUDFLARED_BIN").unwrap_or_else(|_| "cloudflared".into());
    let ts_bin = std::env::var("HOLLOW_TAILSCALE_BIN").unwrap_or_else(|_| "tailscale".into());
    let has_cf = std::process::Command::new(&cf_bin)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let has_ts = std::process::Command::new(&ts_bin)
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if has_cf || has_ts {
        println!(
            "[OK]   tunnel_bin     found (cloudflared={}, tailscale={})",
            has_cf, has_ts
        );
    } else {
        println!(
            "[WARN] tunnel_bin     neither `cloudflared` nor `tailscale` found — fix: install `cloudflared`, `tailscale`, or front loopback with an HTTPS proxy (`custom_https`)"
        );
    }
}

async fn check_hollow_cloud(data_root: &Path, failed: &mut bool) {
    let cfg_path = data_root.join("cloud-sync.json");
    let Ok(raw) = std::fs::read_to_string(&cfg_path) else {
        println!("[OK]   hollow_cloud   not configured (direct / tunnel mode only; sign in to Hollow Cloud to enable Encrypted Mailbox)");
        return;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        println!("[WARN] hollow_cloud   cloud-sync.json unreadable");
        return;
    };
    if !val["enabled"].as_bool().unwrap_or(false) {
        println!("[OK]   hollow_cloud   disabled in cloud-sync.json");
        return;
    }
    let endpoint = val["endpoint_url"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("https://hollowbrowser.com/api/vault/v1")
        .trim_end_matches('/');
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            *failed = true;
            println!("[FAIL] hollow_cloud   HTTP client init failed ({e})");
            return;
        }
    };
    match client.get(format!("{endpoint}/health")).send().await {
        Ok(resp) if resp.status().is_success() || resp.status().as_u16() == 404 => {
            println!("[OK]   hollow_cloud   reachable ({endpoint})");
        }
        Ok(resp) => {
            *failed = true;
            println!(
                "[FAIL] hollow_cloud   {endpoint} answered HTTP {} — fix: check outbound HTTPS connectivity or custom endpoint URL",
                resp.status().as_u16()
            );
        }
        Err(e) => {
            *failed = true;
            println!(
                "[FAIL] hollow_cloud   unreachable ({endpoint}: {e}) — fix: check DNS / outbound port 443"
            );
        }
    }
}
