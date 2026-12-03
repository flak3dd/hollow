//! `hollow-node` — standalone headless Hollow execution node for always-on
//! deployments (Mac mini, Linux mini-PC, NAS container, Windows box, or VPS).
//!
//! Subcommands:
//! - `hollow-node [run]`: Start the headless node daemon, schedule ticker,
//!   proactive watchers, and Encrypted Mailbox poller.
//! - `hollow-node pair`: Mint a scoped `hlw_tok_` companion token and print
//!   a scannable QR code + `hollow://pair` URI in the terminal.
//! - `hollow-node status`: Inspect live or stored node status, scopes, and tunnel.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hollow_api::appearance::Appearance;
use hollow_api::{
    auth, capabilities_to_scope_list, http, launch, parse_companion_scopes, render_terminal_qr,
    NodeMetadata, NodeRole, ScopedTokenInput, Service, StartTunnelRequest, TunnelProvider,
};
use hollow_store::{default_key_sources, resolve_key_with_source, KeySource};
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
  hollow-node pair [OPTIONS]
  hollow-node status [OPTIONS]

RUN OPTIONS:
  --data-dir <PATH>          Node state directory (or env HOLLOW_DATA_DIR)
  --port <PORT>              Loopback HTTP port (default: 8787, or env HOLLOW_API_PORT)
  --name <NAME>              Node display name (or env HOLLOW_NODE_NAME)
  --companion-host <HOST>    Allowed external TLS Host header (comma-separated)
  --tunnel [PROVIDER]        Start HTTPS tunnel (`cloudflared_quick`, `cloudflared_named`, `tailscale`)
  --tunnel-url <URL>         Public URL for named/Tailscale tunnel

PAIR OPTIONS:
  --device <LABEL>           Companion label (default: \"Hollow Carry iPhone\")
  --name <NAME>              Node display name embedded in QR code
  --url <HTTPS_URL>          Explicit public base URL (defaults to active tunnel URL)
  --scopes <SCOPES>          Preset (`full`, `tasks_only`, `readonly`) or CSV of scopes
  --mailbox                  Include write-only XChaCha20-Poly1305 Encrypted Mailbox grant
  --ttl <SECONDS>            Token lifetime in seconds (default: 2592000 = 30 days)
  --json                     Print pairing payload as JSON instead of terminal QR

STATUS OPTIONS:
  --data-dir <PATH>          Node state directory
  --json                     Print status as JSON
",
        env!("CARGO_PKG_VERSION")
    );
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    raise_nofile_limit();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|a| a == "-h" || a == "--help" || a == "help") {
        print_help();
        return Ok(());
    }

    match raw_args.first().map(String::as_str) {
        Some("pair") => cmd_pair(&raw_args[1..]).await,
        Some("status") => cmd_status(&raw_args[1..]).await,
        Some("run") => cmd_run(&raw_args[1..]).await,
        _ => cmd_run(&raw_args).await,
    }
}

fn open_service(data_root: &Path) -> Result<Arc<Service>, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(data_root)?;
    let (sources, key_file) = default_key_sources(data_root);
    let source_refs: Vec<&dyn KeySource> = sources.iter().map(|s| s.as_ref()).collect();
    let resolved = resolve_key_with_source(&source_refs, &key_file)?;
    let secrets = Arc::new(hollow_store::SecretBox::new(&resolved.key));
    let conn = hollow_store::open(&data_root.join("hollow.db"), &secrets)?;
    let appearance = Arc::new(Appearance::load(data_root));
    Ok(Arc::new(Service::new(conn, secrets, appearance)))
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
                    tunnel_url = Some(v.clone());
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
                    tunnel_url = Some(v.to_string());
                }
            }
        }
        i += 1;
    }

    if let Some(ref hosts) = companion_hosts {
        std::env::set_var("HOLLOW_COMPANION_HOSTS", hosts);
    }

    std::fs::create_dir_all(&data_root)?;
    let mut meta = NodeMetadata::load_or_init(&data_root, NodeRole::Headless);
    if let Some(name) = node_name.filter(|s| !s.is_empty()) {
        meta.node_name = name;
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

    let handle =
        http::serve_with_role(service, &data_root, port, launcher, agents, NodeRole::Headless)
            .await?;

    if tunnel_provider.is_none() {
        if let Ok(env_val) = std::env::var("HOLLOW_TUNNEL") {
            let t = env_val.trim();
            if !t.is_empty() && !matches!(t.to_ascii_lowercase().as_str(), "0" | "false" | "off") {
                tunnel_provider = Some(
                    if matches!(t.to_ascii_lowercase().as_str(), "1" | "true") {
                        "cloudflared_quick".into()
                    } else {
                        t.to_string()
                    },
                );
            }
        }
    }

    let mut active_public_url: Option<String> = None;
    if let Some(raw_prov) = tunnel_provider {
        let provider = TunnelProvider::from_cli_str(&raw_prov)?;
        let tunnel_token = std::env::var("HOLLOW_TUNNEL_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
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
            Err(e) => eprintln!("  tunnel     failed to start: {e}"),
        }
    }

    eprintln!("  hollow-node v{} online", env!("CARGO_PKG_VERSION"));
    eprintln!("  node       {} ({})", meta.node_name, meta.node_id);
    eprintln!("  data dir   {}", data_root.display());
    eprintln!("  loopback   http://{}", handle.local_addr());
    if let Some(ref pub_url) = active_public_url {
        eprintln!("  tunnel     {pub_url} (scoped hlw_tok_ only)");
    }
    eprintln!("  pair       hollow-node pair --data-dir \"{}\"", data_root.display());

    tokio::signal::ctrl_c().await?;
    handle.shutdown().await;
    Ok(())
}

async fn cmd_pair(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut data_root = default_node_data_dir();
    let mut device_name = "Hollow Carry iPhone".to_string();
    let mut node_name: Option<String> = None;
    let mut explicit_url: Option<String> = None;
    let mut scopes: Vec<String> = vec!["full".into()];
    let mut include_mailbox = false;
    let mut ttl_seconds: u64 = 86_400 * 30;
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
            "--device" => {
                if let Some(v) = args.get(i + 1) {
                    device_name = v.clone();
                    i += 2;
                    continue;
                }
            }
            "--name" => {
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
                    scopes = vec![v.clone()];
                    i += 2;
                    continue;
                }
            }
            "--ttl" => {
                if let Some(v) = args.get(i + 1) {
                    ttl_seconds = v.parse()?;
                    i += 2;
                    continue;
                }
            }
            "--mailbox" => include_mailbox = true,
            "--json" => as_json = true,
            other => {
                if let Some(v) = other.strip_prefix("--data-dir=") {
                    data_root = PathBuf::from(v);
                } else if let Some(v) = other.strip_prefix("--device=") {
                    device_name = v.to_string();
                } else if let Some(v) = other.strip_prefix("--name=") {
                    node_name = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--url=") {
                    explicit_url = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--scopes=") {
                    scopes = vec![v.to_string()];
                } else if let Some(v) = other.strip_prefix("--ttl=") {
                    ttl_seconds = v.parse()?;
                }
            }
        }
        i += 1;
    }

    // Try live daemon first so an active Cloudflare/Tailscale tunnel URL is auto-detected.
    if let Some(live_resp) = try_live_pair(
        &data_root,
        &device_name,
        node_name.as_deref(),
        explicit_url.as_deref(),
        &scopes,
        include_mailbox,
        ttl_seconds,
    )
    .await
    {
        output_pair_result(&live_resp, as_json)?;
        return Ok(());
    }

    // Offline fallback: mint directly against `<data_root>/hollow.db`.
    let mut meta = NodeMetadata::load_or_init(&data_root, NodeRole::Headless);
    if let Some(ref custom) = node_name {
        if !custom.trim().is_empty() {
            meta.node_name = custom.trim().to_string();
            meta.save(&data_root)?;
        }
    }
    let service = open_service(&data_root)?;
    let caps = parse_companion_scopes(Some(&scopes));
    let granted_scopes = capabilities_to_scope_list(&caps);
    let minted = service
        .mint_scoped_token(ScopedTokenInput {
            name: format!("ios-companion:{}", device_name.trim()),
            capabilities: caps,
            allowed_profiles: Vec::new(),
            rate_limit_per_min: Some(180),
            ttl_seconds: Some(ttl_seconds.clamp(300, 86_400 * 90)),
        })
        .await?;

    let base_url = explicit_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| std::env::var("HOLLOW_TUNNEL_URL").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| "http://127.0.0.1:8787".into());
    let scopes_csv = granted_scopes.join(",");
    let pairing_uri = format!(
        "hollow://pair?v=1&url={}&token={}&host={}&node_name={}&node_id={}&role={}&scopes={}",
        pct_enc(&base_url),
        pct_enc(&minted.token),
        pct_enc(&meta.node_name),
        pct_enc(&meta.node_name),
        pct_enc(&meta.node_id),
        pct_enc(meta.role.as_str()),
        pct_enc(&scopes_csv),
    );

    let payload = serde_json::json!({
        "v": 1,
        "token_id": minted.record.id,
        "token": minted.token,
        "device_name": device_name,
        "base_url": base_url,
        "host_name": meta.node_name,
        "node_id": meta.node_id,
        "node_name": meta.node_name,
        "role": meta.role,
        "granted_scopes": granted_scopes,
        "pairing_uri": pairing_uri,
        "expires_at": minted.record.expires_at,
        "tunnel_active": false,
    });
    output_pair_result(&payload, as_json)?;
    Ok(())
}

async fn try_live_pair(
    data_root: &Path,
    device_name: &str,
    node_name: Option<&str>,
    base_url: Option<&str>,
    scopes: &[String],
    include_mailbox: bool,
    ttl_seconds: u64,
) -> Option<serde_json::Value> {
    let addr = std::fs::read_to_string(http::api_addr_path(data_root))
        .ok()?
        .trim()
        .to_string();
    let root_token = std::fs::read_to_string(auth::token_path(data_root))
        .ok()?
        .trim()
        .to_string();
    if addr.is_empty() || root_token.is_empty() {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .ok()?;
    let body = serde_json::json!({
        "device_name": device_name,
        "node_name": node_name,
        "base_url": base_url,
        "scopes": scopes,
        "include_mailbox_grant": include_mailbox,
        "ttl_seconds": ttl_seconds,
    });
    let resp = client
        .post(format!("http://{addr}/companion/pair"))
        .header("Host", &addr)
        .bearer_auth(root_token)
        .json(&body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<serde_json::Value>().await.ok()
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
    let scopes: Vec<&str> = payload["granted_scopes"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();

    println!();
    println!("  Pair with Hollow Carry — {node_name} ({node_id})");
    println!("  Endpoint : {base_url}");
    println!("  Scopes   : {}", scopes.join(", "));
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
            other => {
                if let Some(v) = other.strip_prefix("--data-dir=") {
                    data_root = PathBuf::from(v);
                }
            }
        }
        i += 1;
    }

    let addr = std::fs::read_to_string(http::api_addr_path(&data_root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let root_token = std::fs::read_to_string(auth::token_path(&data_root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let (Some(addr), Some(tok)) = (addr, root_token) {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()?;
        if let Ok(resp) = client
            .get(format!("http://{addr}/node/info"))
            .header("Host", &addr)
            .bearer_auth(&tok)
            .send()
            .await
        {
            if resp.status().is_success() {
                let info: serde_json::Value = resp.json().await?;
                let tunnel: serde_json::Value = client
                    .get(format!("http://{addr}/tunnel/status"))
                    .header("Host", &addr)
                    .bearer_auth(&tok)
                    .send()
                    .await
                    .ok()
                    .and_then(|r| futures_util::FutureExt::now_or_never(r.json()))
                    .and_then(Result::ok)
                    .unwrap_or_else(|| serde_json::json!({}));

                let combined = serde_json::json!({
                    "online": true,
                    "listen_addr": addr,
                    "node": info,
                    "tunnel": tunnel,
                });
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&combined)?);
                } else {
                    println!(
                        "Hollow Node ONLINE — {} ({})",
                        info["node_name"].as_str().unwrap_or("—"),
                        info["node_id"].as_str().unwrap_or("—")
                    );
                    println!("  Listen           : http://{addr}");
                    println!(
                        "  Role / Platform  : {} ({}/{})",
                        info["role"].as_str().unwrap_or("headless"),
                        info["os"].as_str().unwrap_or("—"),
                        info["arch"].as_str().unwrap_or("—")
                    );
                    println!(
                        "  Running Browsers : {}",
                        info["running_profiles"].as_u64().unwrap_or(0)
                    );
                    println!(
                        "  Active Tasks     : {}",
                        info["active_tasks"].as_u64().unwrap_or(0)
                    );
                    println!(
                        "  Cloud Mailbox    : {}",
                        if info["cloud_mailbox_enabled"].as_bool().unwrap_or(false) {
                            "enabled"
                        } else {
                            "disabled"
                        }
                    );
                }
                return Ok(());
            }
        }
    }

    let meta = NodeMetadata::load_or_init(&data_root, NodeRole::Headless);
    let offline = serde_json::json!({
        "online": false,
        "data_dir": data_root,
        "node_id": meta.node_id,
        "node_name": meta.node_name,
        "role": meta.role,
    });
    if as_json {
        println!("{}", serde_json::to_string_pretty(&offline)?);
    } else {
        println!(
            "Hollow Node STOPPED — {} ({}) [{}]",
            meta.node_name,
            meta.node_id,
            data_root.display()
        );
    }
    Ok(())
}

fn pct_enc(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
