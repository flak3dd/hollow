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
use hollow_store::{resolve_key, EnvKeySource, FileKeySource};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();

    let data_root = std::env::var_os("HOLLOW_DATA_DIR")
        .map(std::path::PathBuf::from)
        .ok_or("HOLLOW_DATA_DIR must point at the Hollow data directory")?;

    // The key file is consulted first, for the reason given in `hollow-mcp`:
    // preferring the environment would let a stray variable shadow the real
    // key and strand every sealed credential.
    let key_file = FileKeySource::new(data_root.join("master.key"));
    let env = EnvKeySource::new(EnvKeySource::DEFAULT_VAR);
    let key = resolve_key(&[&key_file, &env], &key_file)?;
    let secrets = Arc::new(hollow_store::SecretBox::new(&key));

    let conn = hollow_store::open(&data_root.join("hollow.db"), &secrets)?;
    let appearance = Arc::new(Appearance::load(&data_root));
    let service = Arc::new(Service::new(conn, secrets, appearance));
    let launcher = std::sync::Arc::new(launch::Launcher::new(&data_root));
    let agents = std::sync::Arc::new(hollow_api::AgentRunner::new(
        launcher.clone(),
        service.clone(),
        &data_root,
    ));

    // The port is chosen first because the token is validated against the exact
    // `Host` the server answers on, which includes the port. Binding to 0 and
    // learning the port afterwards would mean accepting a second, wrong value.
    let port: u16 = std::env::var("HOLLOW_API_PORT")
        .ok()
        .map(|p| p.parse())
        .transpose()?
        .unwrap_or(8787);

    let handle = http::serve(service, &data_root, port, launcher, agents).await?;

    // The token itself is not printed. Saying where it lives is enough, and
    // printing a credential into a terminal that may be in a scrollback buffer
    // or a screen share is how it usually ends up somewhere it should not be.
    //
    // The panel is the way in for a person, and it does not need the token
    // pasted into anything: it is served with it already in the body. The token
    // path is still printed, because the API is a real interface that scripts
    // and other front ends talk to.
    eprintln!("  panel      http://{}/", handle.local_addr());
    eprintln!("  api        http://{}", handle.local_addr());
    eprintln!("  token file {}", auth::token_path(&data_root).display());
    eprintln!("  header     Authorization: Bearer <contents of that file>");

    tokio::signal::ctrl_c().await?;
    handle.shutdown().await;
    Ok(())
}
