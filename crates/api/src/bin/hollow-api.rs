//! `hollow-api` - serves the Hollow HTTP API on loopback.
//!
//! The listener is bound to `127.0.0.1` and the address is not configurable.
//! That is the security model, not a default: a rebinding attack is aimed at a
//! loopback listener, so making the bind address a setting would only offer a
//! way to remove the property that makes the token check sufficient.
//!
//! The data directory and master key come from the environment. The bearer
//! token does not - see [`hollow_api::auth`] for why putting it in argv or the
//! environment would defeat it.

use std::sync::Arc;

use hollow_api::appearance::Appearance;
use hollow_api::auth;
use hollow_api::launch;
use hollow_api::{http, Service};
use hollow_store::{default_key_sources, resolve_key_with_source, KeySource};
use tracing_subscriber::EnvFilter;

/// Raises the soft open-file descriptor limit (`RLIMIT_NOFILE`) above macOS
/// LaunchServices' 256-FD GUI default so proxied browser profiles can hold
/// hundreds of concurrent TCP tunnels without hitting `EMFILE`.
#[cfg(unix)]
fn raise_nofile_limit() {
    let mut rl = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `rl` is a valid initialized `libc::rlimit` pointer.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl) } != 0 {
        return;
    }
    const TARGETS: &[libc::rlim_t] = &[65_536, 10_240, 4_096];
    let old = rl.rlim_cur;
    for &wanted in TARGETS {
        let cap = if rl.rlim_max == libc::RLIM_INFINITY {
            wanted
        } else {
            wanted.min(rl.rlim_max)
        };
        if cap <= old {
            return;
        }
        let next = libc::rlimit {
            rlim_cur: cap,
            rlim_max: rl.rlim_max,
        };
        // SAFETY: `next` is a valid `libc::rlimit` with `rlim_cur <= rlim_max`.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) } == 0 {
            tracing::info!(from = old, to = cap, "raised open-file descriptor limit");
            return;
        }
    }
}

#[cfg(not(unix))]
fn raise_nofile_limit() {}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();

    raise_nofile_limit();

    let data_root = std::env::var_os("HOLLOW_DATA_DIR")
        .map(std::path::PathBuf::from)
        .ok_or("HOLLOW_DATA_DIR must point at the Hollow data directory")?;

    // Shared with `hollow-mcp`: on macOS with an unlocked login keychain,
    // Keychain → file → env; otherwise file → env. The file is always the
    // persist target so headless / portable installs keep working. Preferring
    // env would let a stray shell variable shadow the real key and strand
    // every sealed credential.
    let (sources, key_file) = default_key_sources(&data_root);
    let source_refs: Vec<&dyn KeySource> = sources.iter().map(|s| s.as_ref()).collect();
    let resolved = resolve_key_with_source(&source_refs, &key_file)?;
    // Named at startup because this is the line that explains both
    // "the keychain stopped answering, so the file key is in use" and
    // "the key changed, so sealed credentials will not open". App launches set
    // RUST_LOG=info, so it lands in server.log rather than nowhere.
    tracing::info!(source = %resolved.source, "master key resolved");
    let secrets = Arc::new(hollow_store::SecretBox::new(&resolved.key));

    if std::env::args().any(|a| a == "--rebind-master-key") {
        let (backup_path, cleared) =
            hollow_store::rebind_master_key(&data_root.join("hollow.db"), &secrets)?;
        eprintln!(
            "rebound master key cleanly (backup: {}, cleared unreadable credential/vault rows: {})",
            backup_path.display(),
            cleared
        );
        return Ok(());
    }

    let conn = hollow_store::open(&data_root.join("hollow.db"), &secrets)?;
    let appearance = Arc::new(Appearance::load(&data_root));
    let service = Arc::new(Service::new(conn, secrets, appearance));

    // `--scrub-task-history [--dry-run]`: remove vault secret values from
    // stored task history, then exit. The same cleanup also runs once, on its
    // own, at the first normal start after the upgrade (below).
    if std::env::args().any(|a| a == "--scrub-task-history") {
        let dry_run = std::env::args().any(|a| a == "--dry-run");
        let report = service.scrub_task_history(dry_run).await?;
        eprintln!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    match service.scrub_task_history_once().await {
        Ok(Some(report)) => tracing::info!(?report, "scrubbed vault secrets from task history"),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "task history scrub failed; will retry next start"),
    }
    let launcher = std::sync::Arc::new(launch::Launcher::new(&data_root));
    let agents = std::sync::Arc::new(hollow_api::AgentRunner::new(
        launcher.clone(),
        service.clone(),
        &data_root,
    ));

    // Page-world agent bar (`__hollowRun`) is disabled so visited pages cannot
    // invoke browser tasks; tasks are started exclusively via authenticated
    // HTTP routes, MCP tools, or HollowApp.
    let port: u16 = std::env::var("HOLLOW_API_PORT")
        .ok()
        .map(|p| p.parse())
        .transpose()?
        .unwrap_or(8787);
    let startup_launcher = launcher.clone();
    let handle = http::serve(service, &data_root, port, launcher, agents).await?;
    tokio::spawn(async move {
        startup_launcher.fit_running_windows_to_screen().await;
    });

    // Optional startup HTTPS tunnel (`--tunnel [provider]` or `HOLLOW_TUNNEL=...`)
    // so iPhone / iPad Companion can communicate over CA-trusted HTTPS while the
    // server stays strictly bound to 127.0.0.1.
    if let Some(tunnel_req) = parse_startup_tunnel_request()? {
        match handle.tunnel().start(tunnel_req).await {
            Ok(status) => {
                if let Some(url) = status.public_url {
                    eprintln!("  tunnel     {url} (scoped hlw_tok_ only)");
                }
            }
            Err(e) => {
                eprintln!("  tunnel     failed to start: {e}");
                tracing::error!(error = %e, "startup HTTPS tunnel failed");
            }
        }
    }

    // The token itself is never printed or embedded in `/` responses.
    eprintln!(
        "  panel      http://{}/ (unlock with api.token or HollowApp)",
        handle.local_addr()
    );
    eprintln!("  api        http://{}", handle.local_addr());
    eprintln!("  token file {}", auth::token_path(&data_root).display());
    eprintln!("  header     Authorization: Bearer <contents of that file>");

    tokio::signal::ctrl_c().await?;
    handle.shutdown().await;
    Ok(())
}

fn parse_startup_tunnel_request(
) -> Result<Option<hollow_api::StartTunnelRequest>, Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut provider_raw: Option<String> = None;
    let mut public_url: Option<String> = std::env::var("HOLLOW_TUNNEL_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--tunnel" {
            if let Some(next) = args.get(i + 1) {
                if !next.starts_with('-') {
                    provider_raw = Some(next.clone());
                    i += 2;
                    continue;
                }
            }
            provider_raw = Some("cloudflared_quick".to_string());
        } else if let Some(val) = a.strip_prefix("--tunnel=") {
            provider_raw = Some(val.to_string());
        } else if a == "--tunnel-url" {
            if let Some(next) = args.get(i + 1) {
                public_url = Some(next.clone());
                i += 2;
                continue;
            }
        } else if let Some(val) = a.strip_prefix("--tunnel-url=") {
            public_url = Some(val.to_string());
        }
        i += 1;
    }

    if provider_raw.is_none() {
        if let Ok(env_val) = std::env::var("HOLLOW_TUNNEL") {
            let trimmed = env_val.trim();
            if !trimmed.is_empty()
                && !matches!(trimmed.to_ascii_lowercase().as_str(), "0" | "false" | "off")
            {
                provider_raw = Some(
                    if matches!(trimmed.to_ascii_lowercase().as_str(), "1" | "true") {
                        "cloudflared_quick".to_string()
                    } else {
                        trimmed.to_string()
                    },
                );
            }
        }
    }

    let Some(raw) = provider_raw else {
        return Ok(None);
    };
    let provider = hollow_api::TunnelProvider::from_cli_str(&raw)?;
    let tunnel_token = std::env::var("HOLLOW_TUNNEL_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(Some(hollow_api::StartTunnelRequest {
        provider,
        public_url,
        tunnel_token,
    }))
}
