//! The live session map: launching, attaching, acting, stopping.
//!
//! # Order of operations, and why it is that order
//!
//! A launch does six things, and the order is the design:
//!
//! 1. check the profile is not already running
//! 2. bring the proxy up, **if** the profile has one
//! 3. allocate a debug port
//! 4. spawn the browser
//! 5. attach and apply the post-launch overrides
//! 6. write the lock row
//!
//! The proxy comes first because it is the only step that can fail for a
//! reason the user cannot fix by retrying, and because a browser started
//! against an endpoint that does not exist will come up happily and browse
//! direct. Starting the proxy first means the browser only ever sees an
//! endpoint that is already verified.
//!
//! # Unwinding
//!
//! Every step after the first that can fail has a cleanup registered against
//! the point where it succeeded. A failure at step 5 kills the browser and
//! stops the proxy rather than leaving either behind, because a leaked Chrome
//! process holding a profile's data directory is invisible until the next
//! launch fails for an unrelated-looking reason.
//!
//! # One profile, one session
//!
//! [`SessionManager::launch`] refuses a profile that already has a live
//! session, and refuses to exceed [`MAX_CONCURRENT_SESSIONS`]. Both limits exist
//! for the same reason: two browsers on one data directory corrupt each
//! other's profile, and a request to launch fifty browsers is a request to
//! make the machine unusable.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hollow_cdp::{CdpClient, DialogPolicy, DialogWatcher, PageTarget, RefTable};
use hollow_core::{FingerprintAppliedBy, FingerprintSpec, PostLaunchOverrides, ProfileId};
use hollow_profile::ProfileManager;
use hollow_proxy::geo::Expectations;
use hollow_proxy::manager::StartOptions;
use hollow_proxy::{ProxyHandle, ProxyManager};
use hollow_store::ProxyStore;
use hollow_supervisor::{LaunchRequest, RunningInstance, Supervisor};

use crate::budget::ActionBudget;
use crate::overrides::{apply_overrides_with_mode, verify_native, OverrideMode};
use crate::{
    LaunchOptions, WindowSpec, DEFAULT_ACTION_BUDGET, DEFAULT_RESPONSE_BYTES,
    DEFAULT_SESSION_TTL_SECS, MAX_CONCURRENT_SESSIONS,
};

/// Identifies a live session.
///
/// A separate id from the profile id on purpose. A profile can be stopped and
/// relaunched while an agent still holds the old session id, and the useful
/// answer then is "that session is gone, start a new one" rather than silently
/// addressing the new browser as though it were the old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SessionId(pub uuid::Uuid);

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl SessionId {
    fn new() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

/// A live browser, attached.
pub struct Session {
    pub id: SessionId,
    pub profile_id: ProfileId,
    /// The connected client. Cloning is cheap and shares one socket, so a
    /// request may hold this across an await without monopolising it.
    pub client: CdpClient,
    /// The page attached at launch. The CDP connection is per-target, so this
    /// is what identifies what the session is looking at.
    pub target: PageTarget,
    /// Refs from the most recent observation, for the model to act on.
    pub refs: RefTable,
    /// Dialogs have been handled this session, for the model to see.
    pub dialogs: DialogWatcher,
    /// The remaining action allowance.
    pub budget: ActionBudget,
    /// How long this session may sit idle before it is reaped.
    pub ttl: Duration,
    /// Held so the proxy endpoint outlives the browser, and stops when this is
    /// dropped. See the note in `hollow-proxy`: a proxy that outlives its
    /// profile is a listener that outlives it.
    _proxy: Option<ProxyHandle>,
    /// The spawned process, so stopping does not have to find it by pid.
    _instance: Mutex<RunningInstance>,
    /// When this session was last used, for the idle TTL.
    last_used: Mutex<Instant>,
    /// Cap on a single reply.
    pub response_bytes: usize,
    /// What the overrides applied, for a status reply.
    pub overrides_applied: PostLaunchOverrides,
    /// Keeps the overrides following every target the browser opens later.
    ///
    /// Held here so the watch lives exactly as long as the browser it
    /// supervises: dropping it with the session stops the watcher, and a tab
    /// opened after a stop reports the host's identity again.
    _overrides: Option<crate::OverrideWatch>,
    /// The browser's CDP port, for callers that need to reach other targets.
    pub debug_port: u16,
    /// Which layer applied this session's fingerprint (`"engine"`, `"cdp"`, or `"none"`).
    pub fingerprint_applied_by: FingerprintAppliedBy,
}

/// What a caller may see about a live session.
///
/// A view type rather than the session itself: it carries no `CdpClient`, no
/// child handle, and nothing that a serialiser could turn into something
/// sensitive or impossible to send.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SessionStatus {
    pub id: SessionId,
    pub profile_id: ProfileId,
    /// The URL attached at launch.
    pub url: String,
    /// Actions spent and total, so a caller can see the budget closing.
    pub actions_used: u32,
    pub action_budget: u32,
    /// Seconds since the session was last used.
    pub idle_secs: u64,
    /// Whether the profile has a proxy up.
    pub proxied: bool,
    /// Refs from the last observation, still live.
    pub refs_held: usize,
    /// Which layer applied this session's fingerprint (`"engine"`, `"cdp"`, or `"none"`).
    #[serde(default)]
    pub fingerprint_applied_by: FingerprintAppliedBy,
}

/// Why a launch or an action failed.
#[derive(Debug, thiserror::Error)]
pub enum SessionManagerError {
    #[error("profile {id} already has a live session ({session}); stop it first")]
    AlreadyRunning { id: ProfileId, session: SessionId },

    #[error("no live session {0}")]
    NoSuchSession(SessionId),

    #[error(
        "this profile has no session, but a lock row claims it is running; \
             the previous process is gone and the lock can be cleared"
    )]
    StaleLock { id: ProfileId },

    #[error(transparent)]
    Store(#[from] hollow_store::StoreError),

    #[error(transparent)]
    Profile(#[from] hollow_profile::ProfileError),

    #[error(transparent)]
    Proxy(#[from] hollow_proxy::ProxyError),

    #[error(transparent)]
    Supervisor(#[from] hollow_supervisor::SupervisorError),

    #[error(transparent)]
    Cdp(#[from] hollow_cdp::CdpError),

    #[error(transparent)]
    Budget(#[from] crate::BudgetError),

    #[error("a launch is in progress for {0}; retry once it finishes")]
    Launching(ProfileId),

    #[error("all {MAX_CONCURRENT_SESSIONS} session slots are in use; stop one first")]
    TooManySessions,

    #[error("the browser process exited before it could be attached: {0}")]
    BrowserExited(String),

    #[error(transparent)]
    Override(#[from] crate::OverrideError),
}

/// Owns every live session in this process.
pub struct SessionManager {
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
    /// The database, for profile and proxy lookups. Held behind the manager's
    /// own lock because a launch needs several reads in sequence and a
    /// concurrent launch must not see a half-configured profile.
    conn: Mutex<rusqlite::Connection>,
    data_root: std::path::PathBuf,
    supervisor: Mutex<Supervisor>,
    proxies: ProxyManager,
    secrets: Arc<hollow_store::SecretBox>,
}

impl SessionManager {
    /// A manager with no live sessions.
    pub fn new(
        conn: rusqlite::Connection,
        data_root: impl Into<std::path::PathBuf>,
        secrets: Arc<hollow_store::SecretBox>,
    ) -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            conn: Mutex::new(conn),
            data_root: data_root.into(),
            supervisor: Mutex::new(Supervisor::new()),
            proxies: ProxyManager::new(),
            secrets,
        }
    }

    /// Launches a profile and attaches to it.
    ///
    /// On any failure after the proxy has started, everything started so far is
    /// torn down before the error is returned. The alternative - a partial
    /// launch left for someone to clean up - is how a proxy endpoint outlives
    /// the browser that was using it.
    pub async fn launch(
        &self,
        profile_id: ProfileId,
        opts: &LaunchOptions,
    ) -> Result<SessionStatus, SessionManagerError> {
        self.launch_with_overrides(profile_id, opts, &PostLaunchOverrides::default())
            .await
    }

    /// The same, with the profile's own overrides applied on attach.
    pub async fn launch_profile(
        &self,
        profile_id: ProfileId,
        opts: &LaunchOptions,
    ) -> Result<SessionStatus, SessionManagerError> {
        let overrides = {
            let conn = self.conn.lock().expect("conn poisoned");
            let profile = hollow_store::get_profile(&conn, &profile_id)?;
            let identity = match profile.identity_id.as_ref() {
                Some(id) => hollow_store::IdentityStore::new(&conn).get(id).ok(),
                None => None,
            };
            let proxy_country = match profile.proxy_id.as_ref() {
                Some(pid) => ProxyStore::new(&conn, &self.secrets)
                    .get_summary(pid)
                    .ok()
                    .and_then(|s| s.expected_country),
                None => None,
            };
            hollow_core::resolve_post_launch_overrides(
                &profile.settings,
                identity.as_ref(),
                proxy_country.as_deref(),
            )
        };
        self.launch_with_overrides_inner(profile_id, opts, &overrides, true)
            .await
    }

    async fn launch_with_overrides(
        &self,
        profile_id: ProfileId,
        opts: &LaunchOptions,
        overrides: &PostLaunchOverrides,
    ) -> Result<SessionStatus, SessionManagerError> {
        self.launch_with_overrides_inner(profile_id, opts, overrides, false)
            .await
    }

    async fn launch_with_overrides_inner(
        &self,
        profile_id: ProfileId,
        opts: &LaunchOptions,
        overrides: &PostLaunchOverrides,
        refine_with_proxy_egress: bool,
    ) -> Result<SessionStatus, SessionManagerError> {
        // 1. Refuse a second session for this profile, and clear a lock whose
        //    process is gone.
        self.assert_launchable(profile_id)?;

        {
            let sessions = self.sessions.lock().expect("sessions poisoned");
            if sessions.len() >= MAX_CONCURRENT_SESSIONS {
                return Err(SessionManagerError::TooManySessions);
            }
        }

        let (profile, identity, engine, user_data_dir) = {
            let conn = self.conn.lock().expect("conn poisoned");
            let profile = hollow_store::get_profile(&conn, &profile_id)?;
            let identity = match profile.identity_id.as_ref() {
                Some(id) => hollow_store::IdentityStore::new(&conn).get(id).ok(),
                None => None,
            };
            let mgr = ProfileManager::new(&conn, &self.data_root);
            let engine = mgr.resolve_engine_for(profile.engine, None)?;
            let udd = mgr.user_data_dir(&profile_id);
            (profile, identity, engine, udd)
        };
        let override_mode = OverrideMode::from_engine_kind(engine.kind);

        // 2. The proxy, first, and only when the profile has one. There is no
        //    path here that starts a browser without it.
        let mut expected_country_hint: Option<String> = None;
        let proxy_handle = match profile.proxy_id {
            Some(proxy_id) => {
                let upstream = {
                    let conn = self.conn.lock().expect("conn poisoned");
                    let store = ProxyStore::new(&conn, &self.secrets);
                    store.get_with_credentials(&proxy_id)?.config
                };
                expected_country_hint = upstream.expected_country.clone();
                // Expectations decide whether verification is worth its round
                // trips. Reusing the proxy layer's own reading of the config
                // rather than re-deciding it here, so the two cannot disagree
                // about what a config means.
                let start_opts = if Expectations::from_config(&upstream).is_empty() {
                    StartOptions::unverified()
                } else {
                    StartOptions::default()
                };
                let (handle, _) = self.proxies.start(profile_id, &upstream, &start_opts)?;
                Some(handle)
            }
            None => None,
        };

        // Effective overrides after proxy-geo hints resolve so the launch-time
        // `fingerprint.json` contract always matches what the gateway would inject.
        let effective_overrides = if refine_with_proxy_egress {
            let live_egress = proxy_handle.as_ref().and_then(|h| h.egress());
            let proxy_geo = hollow_core::ProxyGeoHint {
                country: live_egress
                    .as_ref()
                    .and_then(|e| e.country.as_deref())
                    .or(expected_country_hint.as_deref()),
                timezone: live_egress.as_ref().and_then(|e| e.timezone.as_deref()),
                region: live_egress.as_ref().and_then(|e| e.region.as_deref()),
                city: live_egress.as_ref().and_then(|e| e.city.as_deref()),
            };
            hollow_core::resolve_post_launch_overrides_with_geo(
                &profile.settings,
                identity.as_ref(),
                proxy_geo,
            )
        } else {
            overrides.clone()
        };

        // From here on, anything that fails must unwind. Kept as explicit
        // steps rather than a closure so each failure point is visible.
        let port = match self
            .supervisor
            .lock()
            .expect("supervisor poisoned")
            .allocate_port(9222)
        {
            Ok(p) => p,
            Err(e) => {
                drop(proxy_handle);
                return Err(e.into());
            }
        };

        // 4a. Write `fingerprint.json` atomically (mode 0600) right before spawn
        //     for every engine kind: stock engines ignore it, and switching a
        //     profile to the Hollow engine later requires no migration.
        let spec_path = {
            let spec = FingerprintSpec::from_overrides(&effective_overrides);
            let write_res = {
                let conn = self.conn.lock().expect("conn poisoned");
                let mgr = ProfileManager::new(&conn, &self.data_root);
                mgr.write_fingerprint_spec(&profile_id, &spec)
                    .map(|()| mgr.fingerprint_spec_path(&profile_id))
            };
            match write_res {
                Ok(p) => p,
                Err(e) => {
                    self.supervisor
                        .lock()
                        .expect("supervisor poisoned")
                        .release_port(port);
                    drop(proxy_handle);
                    return Err(e.into());
                }
            }
        };

        let mut settings = profile.settings.clone();
        if let Some(h) = opts.headless {
            settings.headless = h;
        }
        // The proxy's own local endpoint, never the upstream. Chrome cannot
        // attach credentials and the upstream's are in the store, not here.
        let proxy_server = proxy_handle.as_ref().map(|h| h.proxy_server_arg());
        let proxy_arg_ref = proxy_server.as_deref();

        let raw_window = match opts.window {
            Some(WindowSpec { width, height }) => (width, height),
            None => (profile.geometry.max_width, profile.geometry.max_height),
        };
        let window = if settings.headless {
            Some(raw_window)
        } else {
            Some(hollow_profile::fit_profile_window_size(
                &user_data_dir,
                raw_window.0,
                raw_window.1,
            ))
        };

        let request = LaunchRequest {
            profile_id,
            engine,
            user_data_dir,
            debug_port: port,
            initial_url: opts.url.clone(),
            window,
            proxy_server: proxy_arg_ref.map(str::to_string),
            settings,
            // No extension source here yet, and deliberately not one that could
            // be: extensions are Hollow's own, not a profile setting, because
            // `--load-extension` runs whatever `manifest.json` a path contains.
            extensions: Vec::new(),
            fingerprint_spec: Some(spec_path),
        };

        let mut instance = match self
            .supervisor
            .lock()
            .expect("supervisor poisoned")
            .spawn(&request)
        {
            Ok(i) => i,
            Err(e) => {
                self.supervisor
                    .lock()
                    .expect("supervisor poisoned")
                    .release_port(port);
                drop(proxy_handle);
                return Err(e.into());
            }
        };

        // 5. Attach. Everything after this point is post-launch setup, and every
        //    failure in it has to unwind the browser just as carefully as a
        //    failure in the attach itself - a leaked Chrome process holding a
        //    profile's data directory is invisible until the next launch fails
        //    for an unrelated-looking reason.
        let (target, client) = self.attach(port, &mut instance).await?;

        if let Err(e) = self
            .finish_setup(&client, &effective_overrides, override_mode)
            .await
        {
            client.close().await;
            self.unwind(port, &mut instance);
            return Err(e);
        }

        // 5b. A CDP override is per-target, so the page attached above is the
        //     only one `apply_overrides` reached. A tab the user or the page
        //     opens later would report the host's identity while the first
        //     reports the profile's - a cross-tab contradiction a
        //     fingerprinting page does not have to look hard to find - so a
        //     browser-level watcher applies the same set to each new target.
        //     In `OverrideMode::Native`, the Hollow engine applies the spec to
        //     every target natively and gateway sessions carry no overlay tap,
        //     so no browser-level watcher is needed.
        let overrides_watch = if override_mode == OverrideMode::Injected
            && crate::has_any(&effective_overrides)
        {
            match crate::supervise_overrides_with_mode(port, &effective_overrides, override_mode)
                .await
            {
                Ok(w) => Some(w),
                Err(e) => {
                    client.close().await;
                    self.unwind(port, &mut instance);
                    return Err(e.into());
                }
            }
        } else {
            None
        };

        // The dialog watcher subscribes as part of spawn, so it is running
        // before any action can be taken. A session that misses the first
        // dialog is worse than no session, because it looks fine.
        let dialogs =
            DialogWatcher::spawn(&client, DialogPolicy::Accept, Some(String::new())).await;

        // 6. The lock row, last: a lock written before the browser exists would
        //    report a profile as running that never came up.
        if let Some(child_pid) = instance_child_pid(&instance) {
            let conn = self.conn.lock().expect("conn poisoned");
            hollow_supervisor::write_lock(
                &conn,
                &hollow_supervisor::ProfileLock::new(profile_id, child_pid, String::new()),
            )?;
        }

        let total = opts.action_budget.unwrap_or(DEFAULT_ACTION_BUDGET);
        let ttl = Duration::from_secs(opts.ttl_secs.unwrap_or(DEFAULT_SESSION_TTL_SECS));
        let fingerprint_applied_by = override_mode.applied_by(&effective_overrides);

        let status = SessionStatus {
            id: SessionId::new(),
            profile_id,
            url: target.info.url.clone(),
            actions_used: 0,
            action_budget: total,
            idle_secs: 0,
            proxied: proxy_handle.is_some(),
            refs_held: 0,
            fingerprint_applied_by,
        };

        let session = Session {
            id: status.id,
            profile_id,
            client,
            target,
            refs: RefTable::default(),
            dialogs,
            budget: ActionBudget::new(total),
            ttl,
            _proxy: proxy_handle,
            _instance: Mutex::new(instance),
            last_used: Mutex::new(Instant::now()),
            response_bytes: DEFAULT_RESPONSE_BYTES,
            overrides_applied: effective_overrides,
            _overrides: overrides_watch,
            debug_port: port,
            fingerprint_applied_by,
        };
        self.sessions
            .lock()
            .expect("sessions poisoned")
            .insert(session.id, Arc::new(session));
        tracing::info!(profile = %profile_id, session = %status.id, "profile launched");
        Ok(status)
    }

    /// Attaches to the browser already listening on `port`.
    ///
    /// Takes the instance by mutable reference and unwinds it on failure, so
    /// the caller keeps ownership and cannot end up with a half-live launch.
    async fn attach(
        &self,
        port: u16,
        instance: &mut RunningInstance,
    ) -> Result<(PageTarget, CdpClient), SessionManagerError> {
        // A browser that exited before the port answered is the common failure
        // here, and it needs to be reported as such rather than as a bare
        // timeout, because the two have very different fixes.
        let target = match hollow_cdp::attach_first_page(port, Duration::from_secs(20)).await {
            Ok(t) => t,
            Err(e) => {
                self.unwind(port, instance);
                return Err(SessionManagerError::BrowserExited(e.to_string()));
            }
        };
        let client = match CdpClient::connect(&target.ws_url).await {
            Ok(c) => c,
            Err(e) => {
                self.unwind(port, instance);
                return Err(e.into());
            }
        };
        Ok((target, client))
    }

    /// Enables the CDP domains and applies or verifies the profile's overrides.
    async fn finish_setup(
        &self,
        client: &CdpClient,
        overrides: &PostLaunchOverrides,
        mode: OverrideMode,
    ) -> Result<(), SessionManagerError> {
        client.setup().await?;
        match mode {
            OverrideMode::Injected => apply_overrides_with_mode(client, overrides, mode).await?,
            OverrideMode::Native => verify_native(client, overrides).await?,
        }
        Ok(())
    }

    /// Kills the browser and frees its port, leaving nothing running.
    ///
    /// Best effort on both counts: the caller is already propagating an error,
    /// and replacing it with a cleanup failure would bury the reason the launch
    /// failed at all.
    fn unwind(&self, port: u16, instance: &mut RunningInstance) {
        let _ = self
            .supervisor
            .lock()
            .expect("supervisor poisoned")
            .terminate(instance, 2000);
        self.supervisor
            .lock()
            .expect("supervisor poisoned")
            .release_port(port);
    }

    /// Checks the profile is not already running, clearing a stale lock.
    fn assert_launchable(&self, profile_id: ProfileId) -> Result<(), SessionManagerError> {
        let existing = {
            let sessions = self.sessions.lock().expect("sessions poisoned");
            sessions
                .values()
                .find(|s| s.profile_id == profile_id)
                .map(|s| s.id)
        };
        if let Some(session) = existing {
            return Err(SessionManagerError::AlreadyRunning {
                id: profile_id,
                session,
            });
        }

        let conn = self.conn.lock().expect("conn poisoned");
        let lock = hollow_supervisor::read_lock(&conn, &profile_id)?;
        match self
            .supervisor
            .lock()
            .expect("supervisor poisoned")
            .check(lock.as_ref())
        {
            hollow_supervisor::LockState::Vacant => Ok(()),
            hollow_supervisor::LockState::Running => {
                Err(SessionManagerError::StaleLock { id: profile_id })
            }
            // The process is gone, so the row is debris from a crash. Clearing it
            // is the documented recovery; refusing would need a human to do it
            // by hand for a state the system can reason about.
            hollow_supervisor::LockState::Stale => {
                hollow_supervisor::clear_lock(&conn, &profile_id)?;
                Ok(())
            }
        }
    }

    /// Looks up a live session.
    pub fn get(&self, id: SessionId) -> Result<Arc<Session>, SessionManagerError> {
        let sessions = self.sessions.lock().expect("sessions poisoned");
        sessions
            .get(&id)
            .cloned()
            .ok_or(SessionManagerError::NoSuchSession(id))
    }

    /// Every live session.
    pub fn status(&self) -> Vec<SessionStatus> {
        self.sessions
            .lock()
            .expect("sessions poisoned")
            .values()
            .map(|s| s.status())
            .collect()
    }

    /// Stops a session and everything it holds: browser, port, proxy, lock.
    ///
    /// The session is removed from the map *before* teardown, so a second
    /// `stop` for the same id fails rather than terminating twice, and so a
    /// caller that retries after a slow stop is not told it worked when the
    /// browser is still going down.
    pub async fn stop(&self, id: SessionId) -> Result<(), SessionManagerError> {
        let session = {
            let mut sessions = self.sessions.lock().expect("sessions poisoned");
            sessions
                .remove(&id)
                .ok_or(SessionManagerError::NoSuchSession(id))?
        };
        self.teardown(&session).await;
        Ok(())
    }

    /// Stops every session. Called on shutdown so no browser is orphaned and no
    /// profile is left locked.
    pub async fn stop_all(&self) {
        let live: Vec<Arc<Session>> = self
            .sessions
            .lock()
            .expect("sessions poisoned")
            .values()
            .cloned()
            .collect();
        for s in live {
            self.teardown(&s).await;
        }
        self.sessions.lock().expect("sessions poisoned").clear();
    }

    /// Stops sessions idle past their own TTL.
    ///
    /// Returns how many it stopped, so a caller can log it. A session that has
    /// been idle long enough is one whose task is over, whether or not anyone
    /// said so. No argument: each session carries the limit it was launched
    /// with.
    pub async fn reap_idle(&self) -> usize {
        let stale: Vec<SessionId> = self
            .sessions
            .lock()
            .expect("sessions poisoned")
            .values()
            .filter(|s| s.is_expired())
            .map(|s| s.id)
            .collect();
        let count = stale.len();
        for id in stale {
            let _ = self.stop(id).await;
        }
        count
    }

    /// Stops a session: terminates the browser, releases the port, stops the
    /// proxy, and clears the lock.
    ///
    /// The order is deliberate. The browser goes first so nothing is still
    /// routing through the proxy when the endpoint goes away, and the lock is
    /// cleared last so a crash mid-teardown leaves a stale row that
    /// [`SessionManager::assert_launchable`] knows how to clear, rather than a
    /// clean row for a browser that is still running.
    async fn teardown(&self, session: &Arc<Session>) {
        session.client.close().await;
        let port = {
            let mut guard = session._instance.lock().expect("instance poisoned");
            let port = guard.debug_port;
            let _ = self
                .supervisor
                .lock()
                .expect("supervisor poisoned")
                .terminate(&mut guard, 3000);
            port
        };
        self.supervisor
            .lock()
            .expect("supervisor poisoned")
            .release_port(port);

        self.proxies.stop(session.profile_id);

        if let Ok(conn) = self.conn.lock() {
            let _ = hollow_supervisor::clear_lock(&conn, &session.profile_id);
        }
        tracing::info!(profile = %session.profile_id, session = %session.id, "profile stopped");
    }

    /// The proxy manager, for callers that need to inspect endpoints.
    pub fn proxies(&self) -> &ProxyManager {
        &self.proxies
    }

    /// A handle on the manager's own connection.
    ///
    /// Exists for the lock-recovery e2e test, which has to plant a stale lock
    /// row the way a crashed process would. It takes the lock the same way
    /// every other operation does, so a test that used it would not be testing a
    /// private back door.
    #[cfg(any(test, feature = "test-support"))]
    pub fn connection_for_test(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
        self.conn.lock().expect("conn poisoned")
    }
}

impl Session {
    /// Marks the session as used, for the idle TTL.
    pub fn touch(&self) {
        *self.last_used.lock().expect("last_used poisoned") = Instant::now();
    }

    /// How long this session has been idle.
    pub fn idle_for(&self) -> Duration {
        self.last_used.lock().expect("last_used poisoned").elapsed()
    }

    /// Whether this session has been idle past its own TTL.
    ///
    /// Per session rather than one global value, because a caller that asked
    /// for a short-lived session should get exactly that and not be told its
    /// session outlived the request.
    pub fn is_expired(&self) -> bool {
        self.idle_for() >= self.ttl
    }

    /// A caller-safe summary.
    pub fn status(&self) -> SessionStatus {
        SessionStatus {
            id: self.id,
            profile_id: self.profile_id,
            url: self.target.info.url.clone(),
            actions_used: self.budget.total() - self.budget.remaining(),
            action_budget: self.budget.total(),
            idle_secs: self.idle_for().as_secs(),
            proxied: self._proxy.is_some(),
            refs_held: self.refs.len(),
            fingerprint_applied_by: self.fingerprint_applied_by,
        }
    }
}

fn instance_child_pid(instance: &RunningInstance) -> Option<u32> {
    instance.child.as_ref().map(|c| c.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_are_distinct() {
        assert_ne!(SessionId::new(), SessionId::new());
    }

    /// A status reply must be serialisable and must not carry a client, a child
    /// handle, or anything else that is not data.
    #[test]
    fn a_status_is_plain_data() {
        let s = SessionStatus {
            id: SessionId::new(),
            profile_id: ProfileId::new(),
            url: "about:blank".into(),
            actions_used: 3,
            action_budget: 512,
            idle_secs: 1,
            proxied: true,
            refs_held: 2,
            fingerprint_applied_by: FingerprintAppliedBy::Engine,
        };
        let json = serde_json::to_string(&s).expect("serialize");
        assert!(json.contains("actions_used"));
        assert!(json.contains(r#""fingerprint_applied_by":"engine""#));
        let back: SessionStatus = serde_json::from_str(&json).expect("round trip");
        assert_eq!(back, s);
    }

    #[test]
    fn an_unknown_session_is_reported_rather_than_invented() {
        let err = SessionManagerError::NoSuchSession(SessionId::new());
        assert!(err.to_string().contains("no live session"));
    }
}
