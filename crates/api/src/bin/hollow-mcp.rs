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
use hollow_store::{resolve_key, EnvKeySource, FileKeySource, KeySource};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // stderr, and only stderr: see the module docs.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();

    let data_root = std::env::var_os("HOLLOW_DATA_DIR")
        .map(std::path::PathBuf::from)
        .ok_or("HOLLOW_DATA_DIR must point at the Hollow data directory")?;

    // The key is resolved before the database is opened, because opening the
    // store requires it. A wrong key surfaces as a decryption failure on the
    // first credential read rather than here, so this only catches a missing
    // or unparseable key.
    //
    // The file is consulted *first*, and the environment second. That order is
    // the safe one: the file is where `resolve_key` persisted the generated
    // key, so preferring it means the same key is used on every run. Were the
    // environment first, a `HOLLOW_MASTER_KEY` left in a shell profile would
    // silently shadow the real key and make every already-sealed credential
    // undecryptable - the failure would look like data loss rather than a
    // misconfiguration.
    let key_file = FileKeySource::new(data_root.join("master.key"));
    let env = EnvKeySource::new(EnvKeySource::DEFAULT_VAR);
    let key = resolve_key(&[&key_file, &env], &key_file)?;
    if key_file.load()?.is_some() && env.load()?.is_some() {
        // Both are set and they may differ. Say so, because the symptom
        // otherwise shows up much later as a decryption failure.
        tracing::warn!(
            "both {} and the master key file are set; using the file",
            EnvKeySource::DEFAULT_VAR
        );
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
