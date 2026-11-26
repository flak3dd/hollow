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
    let handle = http::serve(service, &data_root, port, launcher, agents).await?;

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
