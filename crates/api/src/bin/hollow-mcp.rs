//! `hollow-mcp` - serves the Hollow tools over MCP stdio.
//!
//! An MCP client launches this as a child process and speaks to it over stdin
//! and stdout. That means the process boundary *is* the trust boundary: there is
//! no token and no listener, so there is nothing to authenticate. See
//! [`hollow_api::mcp`] for the reasoning.
//!
//! Two rules follow from stdio being the protocol channel, and both are easy to
//! get wrong:
//!
//! * Nothing but protocol frames may reach stdout. All logging goes to stderr.
//! * The data directory and the master key come from the environment, because
//!   the client controls the command line and anything on it is visible in `ps`.

use std::sync::Arc;

use hollow_api::appearance::Appearance;
use hollow_api::launch;
use hollow_api::{mcp, Service};
use hollow_store::{default_key_sources, resolve_key_with_source, EnvKeySource, KeySource};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // stderr, and only stderr: see the module docs.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();

    let mut mode = "operator".to_string();
    let mut worker_profile_id: Option<String> = None;
    let mut worker_session_id: Option<String> = None;
    let mut worker_lease_id: Option<String> = None;

    let mut argv = std::env::args().skip(1);
    while let Some(arg) = argv.next() {
        if let Some(v) = arg.strip_prefix("--mode=") {
            mode = v.to_string();
        } else if arg == "--mode" {
            mode = argv.next().unwrap_or_default();
        } else if let Some(v) = arg.strip_prefix("--profile-id=") {
            worker_profile_id = Some(v.to_string());
        } else if arg == "--profile-id" {
            worker_profile_id = argv.next();
        } else if let Some(v) = arg.strip_prefix("--session-id=") {
            worker_session_id = Some(v.to_string());
        } else if arg == "--session-id" {
            worker_session_id = argv.next();
        } else if let Some(v) = arg.strip_prefix("--lease-id=") {
            worker_lease_id = Some(v.to_string());
        } else if arg == "--lease-id" {
            worker_lease_id = argv.next();
        }
    }

    if mode == "worker" {
        let raw_pid = worker_profile_id
            .ok_or("--profile-id=<uuid> is required when running hollow-mcp --mode=worker")?;
        let pid = raw_pid
            .parse::<uuid::Uuid>()
            .map(hollow_core::ProfileId::from_uuid)
            .map_err(|_| format!("invalid --profile-id {raw_pid:?}"))?;
        let api = hollow_api::mcp_forward::ApiForward::from_worker_env(worker_lease_id.clone())?;
        let scope = mcp::WorkerScope {
            profile_id: pid,
            default_session_id: worker_session_id.filter(|s| !s.trim().is_empty()),
            lease_id: worker_lease_id.filter(|s| !s.trim().is_empty()),
        };
        mcp::serve_worker_stdio(scope, api).await?;
        return Ok(());
    }

    let data_root = std::env::var_os("HOLLOW_DATA_DIR")
        .map(std::path::PathBuf::from)
        .ok_or("HOLLOW_DATA_DIR must point at the Hollow data directory")?;

    // The key is resolved before the database is opened, because opening the
    // store requires it. A wrong key surfaces as a decryption failure on the
    // first credential read rather than here, so this only catches a missing
    // or unparseable key.
    //
    // Shared with `hollow-api` via `default_key_sources`: on macOS with an
    // unlocked login keychain, Keychain → file → env; otherwise file → env.
    // The file is the persist target. Env stays last on purpose: a
    // `HOLLOW_MASTER_KEY` left in a shell profile would otherwise silently
    // shadow the real key and make every already-sealed credential
    // undecryptable - the failure would look like data loss rather than a
    // misconfiguration.
    let (sources, key_file) = default_key_sources(&data_root);
    let source_refs: Vec<&dyn KeySource> = sources.iter().map(|s| s.as_ref()).collect();
    let resolved = resolve_key_with_source(&source_refs, &key_file)?;
    tracing::info!(source = %resolved.source, "master key resolved");
    let key = resolved.key;
    let env = EnvKeySource::new(EnvKeySource::DEFAULT_VAR);
    if env.load()?.is_some() {
        // Env is set but a higher-priority source may have won. Say so, because
        // the symptom otherwise shows up much later as a decryption failure.
        let env_shadowed = sources
            .iter()
            .any(|s| s.name() != "environment" && s.load().ok().flatten().is_some());
        if env_shadowed {
            tracing::warn!(
                "{} is set but a higher-priority key source also has a key; ignoring the environment",
                EnvKeySource::DEFAULT_VAR
            );
        }
    }
    let secrets = Arc::new(hollow_store::SecretBox::new(&key));

    let conn = hollow_store::open(&data_root.join("hollow.db"), &secrets)?;
    // The same appearance the HTTP panel uses, so a skin set through either
    // front end is the skin both of them show.
    let appearance = Arc::new(Appearance::load(&data_root));
    let service = Arc::new(Service::new(conn, secrets, appearance));

    let launcher = std::sync::Arc::new(launch::Launcher::new(&data_root));
    let agents = std::sync::Arc::new(hollow_api::AgentRunner::new(
        launcher.clone(),
        service.clone(),
        &data_root,
    ));
    mcp::serve_stdio(service, launcher, agents).await?;
    Ok(())
}
