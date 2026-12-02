//! Launch records and process lifecycle.

use crate::lock::{LockState, ProfileLock, SupervisorError};
use hollow_core::{BrowserSettings, ProfileId};
use hollow_profile::{Engine, LaunchOptions};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Everything needed to spawn one profile.
#[derive(Debug, Clone)]
pub struct LaunchRequest {
    pub profile_id: ProfileId,
    pub engine: Engine,
    /// The profile's `--user-data-dir`. Each profile must get its own.
    pub user_data_dir: PathBuf,
    pub debug_port: u16,
    pub initial_url: Option<String>,
    pub window: Option<(u32, u32)>,
    /// Local SOCKS5 endpoint from `hollow-proxy`, e.g. `socks5://127.0.0.1:41234`.
    ///
    /// `None` means the profile browses directly, which is only correct for a
    /// profile with no proxy configured. It is never a fallback: a profile that
    /// has a proxy cannot reach this field as `None`, because the endpoint is
    /// only absent when the upstream was never started.
    pub proxy_server: Option<String>,
    /// The profile's browser settings, already validated by the service that
    /// accepted them.
    ///
    /// Concrete rather than `Option`, so "no settings" cannot be confused with
    /// "settings I forgot to pass". The defaults are cheap and well defined, and
    /// a launch that silently dropped them would be a launch that did not do
    /// what the profile says.
    pub settings: BrowserSettings,
    /// Unpacked extensions to load, including the generated theme if there is
    /// one. Empty means load nothing.
    ///
    /// Owned rather than borrowed because it is built per launch from the
    /// current skin, and a launch outliving the thing that described it is
    /// normal - the process keeps running after this struct is dropped.
    pub extensions: Vec<PathBuf>,
    /// Path to the profile's launch-time `fingerprint.json` contract.
    ///
    /// Passed to `launch_args()` which emits `--hollow-fingerprint=<path>`
    /// only when `engine.kind == EngineKind::Hollow` (stock engines ignore it).
    pub fingerprint_spec: Option<PathBuf>,
}

impl LaunchRequest {
    fn launch_options(&self) -> LaunchOptions<'_> {
        LaunchOptions {
            user_data_dir: &self.user_data_dir,
            debug_port: self.debug_port,
            initial_url: self.initial_url.as_deref(),
            window: self.window,
            proxy_server: self.proxy_server.as_deref(),
            settings: Some(&self.settings),
            extensions: &self.extensions,
            fingerprint_spec: self.fingerprint_spec.as_deref(),
        }
    }

    /// The full command line, for logging and for reproducing a launch.
    pub fn command_line(&self) -> Vec<String> {
        let mut v = vec![self.engine.binary.display().to_string()];
        v.extend(self.engine.launch_args(&self.launch_options()));
        v
    }
}

/// A profile that has been spawned.
#[derive(Debug)]
pub struct RunningInstance {
    pub profile_id: ProfileId,
    /// `None` in tests and for instances adopted from a lock row.
    pub child: Option<Child>,
    /// The process id, held separately from `child` so a pid probe still works
    /// once there is no handle to ask — which is the whole point of an adopted
    /// instance. `None` when the instance never had a process (tests).
    pub pid: Option<u32>,
    pub debug_port: u16,
}

impl RunningInstance {
    /// True when the process has exited.
    ///
    /// A `Child` handle answers this exactly. An adopted instance has no
    /// handle, so this falls back to the pid probe; an instance with neither
    /// counts as exited, because nothing is known to be alive.
    pub fn has_exited(&mut self) -> bool {
        if let Some(c) = self.child.as_mut() {
            return matches!(c.try_wait(), Ok(Some(_)));
        }
        match self.pid_hint() {
            Some(pid) => !crate::lock::pid_is_alive(pid),
            None => true,
        }
    }

    fn pid_hint(&self) -> Option<u32> {
        self.child.as_ref().map(|c| c.id()).or(self.pid)
    }
}

/// Spawns profiles and enforces one-instance-per-profile.
pub struct Supervisor {
    ports: BTreeSet<u16>,
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Supervisor {
    pub fn new() -> Self {
        Self {
            ports: BTreeSet::new(),
        }
    }

    /// Picks an unused debug port at or above `preferred`.
    ///
    /// CDP ports must be distinct per profile: two instances sharing a port
    /// would make `/json/version` ambiguous and automation would drive the
    /// wrong one.
    pub fn allocate_port(&mut self, preferred: u16) -> Result<u16, SupervisorError> {
        let first = preferred.max(1024);
        for candidate in first..first.saturating_add(512) {
            if !self.ports.contains(&candidate) && !port_in_use(candidate) {
                self.ports.insert(candidate);
                return Ok(candidate);
            }
        }
        Err(SupervisorError::NoFreePort)
    }

    /// How many debug ports are currently reserved.
    ///
    /// Reservations are the part of a launch that leaks quietly. A port that is
    /// taken but has no process behind it is skipped forever by
    /// [`allocate_port`](Self::allocate_port), so a caller that fails to release
    /// one slowly loses the range without anything reporting a port problem. This
    /// makes the count observable, which is the only way a caller can notice it
    /// happening to them.
    pub fn reserved_port_count(&self) -> usize {
        self.ports.len()
    }

    pub fn release_port(&mut self, port: u16) {
        self.ports.remove(&port);
    }

    /// Checks whether a profile is already running.
    ///
    /// Returns `Vacant`, `Running`, or `Stale`. `Stale` means a lock row exists
    /// but its process is gone; the caller should clear it and relaunch.
    pub fn check(&self, lock: Option<&ProfileLock>) -> LockState {
        match lock {
            None => LockState::Vacant,
            Some(l) => {
                if crate::lock::pid_is_alive(l.pid) {
                    LockState::Running
                } else {
                    LockState::Stale
                }
            }
        }
    }

    /// Spawns a profile.
    ///
    /// The child is not waited on by this function. The caller owns the
    /// `Child` handle via [`RunningInstance`] and is responsible for reaping it
    /// to avoid zombies.
    pub fn spawn(&mut self, req: &LaunchRequest) -> Result<RunningInstance, SupervisorError> {
        let args = req.engine.launch_args(&req.launch_options());

        let child = Command::new(&req.engine.binary)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| SupervisorError::Spawn {
                binary: req.engine.binary.clone(),
                source,
            })?;

        self.ports.insert(req.debug_port);
        let pid = Some(child.id());
        Ok(RunningInstance {
            profile_id: req.profile_id,
            child: Some(child),
            pid,
            debug_port: req.debug_port,
        })
    }

    /// Requests a graceful shutdown, escalating to a kill if it does not exit.
    pub fn terminate(
        &mut self,
        instance: &mut RunningInstance,
        grace_ms: u64,
    ) -> Result<(), SupervisorError> {
        self.release_port(instance.debug_port);
        terminate_instance(instance, grace_ms)
    }
}

/// Requests a graceful shutdown of `instance`, escalating to a kill after
/// `grace_ms`. Safe to call from a blocking worker without holding locks.
pub fn terminate_instance(
    instance: &mut RunningInstance,
    grace_ms: u64,
) -> Result<(), SupervisorError> {
    let Some(child) = instance.child.as_mut() else {
        // Adopted instance: signal by validated PID with grace period before SIGKILL.
        if let Some(pid) = instance.pid {
            if crate::lock::pid_is_alive(pid) {
                let _ = crate::lock::terminate_pid(pid);
                let deadline =
                    std::time::Instant::now() + std::time::Duration::from_millis(grace_ms);
                while std::time::Instant::now() < deadline && crate::lock::pid_is_alive(pid) {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                if crate::lock::pid_is_alive(pid) {
                    let _ = crate::lock::kill_pid(pid);
                }
            }
        }
        return Ok(());
    };
    // SIGTERM first on Unix so the engine can flush its profile to disk. A hard
    // kill can leave a profile's cookies and history truncated.
    #[cfg(unix)]
    if let Some(raw_pid) = crate::lock::valid_posix_pid(child.id()) {
        unsafe {
            libc::kill(raw_pid, libc::SIGTERM);
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(grace_ms);
    while std::time::Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(source) => return Err(SupervisorError::Wait { source }),
        }
    }
    child
        .kill()
        .map_err(|source| SupervisorError::Wait { source })?;
    let _ = child.wait();
    Ok(())
}

/// True when something is already listening on `port`.
fn port_in_use(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_profile::EngineKind;

    fn engine() -> Engine {
        Engine {
            kind: EngineKind::System,
            name: "test".into(),
            binary: PathBuf::from("/bin/sleep"),
        }
    }

    fn req(port: u16) -> LaunchRequest {
        LaunchRequest {
            profile_id: ProfileId::new(),
            engine: engine(),
            user_data_dir: std::env::temp_dir()
                .join(format!("hollow-udd-{}", uuid::Uuid::new_v4())),
            debug_port: port,
            initial_url: None,
            window: None,
            proxy_server: None,
            settings: BrowserSettings::default(),
            extensions: Vec::new(),
            fingerprint_spec: None,
        }
    }

    #[test]
    fn ports_are_allocated_uniquely() {
        let mut s = Supervisor::new();
        let a = s.allocate_port(9300).unwrap();
        let b = s.allocate_port(9300).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn released_port_is_reusable() {
        let mut s = Supervisor::new();
        let a = s.allocate_port(9400).unwrap();
        s.release_port(a);
        assert_eq!(s.allocate_port(9400).unwrap(), a);
    }

    #[test]
    fn allocation_skips_busy_ports() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let mut s = Supervisor::new();
        let got = s.allocate_port(port).unwrap();
        assert_ne!(got, port, "must not hand out an occupied port");
    }

    #[test]
    fn command_line_includes_isolation_flags() {
        let cl = req(9222).command_line();
        assert_eq!(cl[0], "/bin/sleep");
        assert!(cl.iter().any(|a| a.starts_with("--user-data-dir=")));
        assert!(cl.contains(&"--remote-debugging-port=9222".to_string()));
    }

    /// The endpoint has to survive all the way into the command line, or the
    /// browser launches unproxied while the caller believes it is proxied.
    #[test]
    fn command_line_carries_the_proxy_endpoint() {
        let mut r = req(9223);
        r.proxy_server = Some("socks5://127.0.0.1:45001".into());
        let cl = r.command_line();
        assert!(cl.contains(&"--proxy-server=socks5://127.0.0.1:45001".to_string()));
        assert!(cl.iter().any(|a| a.starts_with("--host-resolver-rules=")));
    }

    /// A profile with no proxy must not get the resolver rule either - it would
    /// break all name resolution for a browser that is meant to browse directly.
    #[test]
    fn command_line_without_a_proxy_has_no_proxy_flags() {
        let cl = req(9224).command_line();
        assert!(!cl.iter().any(|a| a.starts_with("--proxy-server=")));
        assert!(!cl.iter().any(|a| a.starts_with("--host-resolver-rules=")));
    }

    #[test]
    fn check_reports_vacant_without_a_lock() {
        assert_eq!(Supervisor::new().check(None), LockState::Vacant);
    }

    #[test]
    fn check_reports_stale_for_dead_pid() {
        // Pid 0 is never a normal user process.
        let l = ProfileLock {
            profile_id: ProfileId::new(),
            pid: 0,
            pid_start_time: String::new(),
            acquired_at: String::new(),
        };
        assert_eq!(Supervisor::new().check(Some(&l)), LockState::Stale);
    }

    #[test]
    fn check_reports_running_for_own_process() {
        let child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let l = ProfileLock {
            profile_id: ProfileId::new(),
            pid: child.id(),
            pid_start_time: String::new(),
            acquired_at: String::new(),
        };
        assert_eq!(Supervisor::new().check(Some(&l)), LockState::Running);
        let mut c = child;
        let _ = c.kill();
        let _ = c.wait();
    }

    #[test]
    fn spawn_starts_a_process() {
        let mut s = Supervisor::new();
        let mut r = req(9500);
        r.engine.binary = PathBuf::from("/bin/sleep");
        // sleep needs an argument; use a harmless one via initial_url slot.
        r.initial_url = Some("0".into());
        let mut inst = s.spawn(&r).unwrap();
        assert!(!inst.has_exited());
        s.terminate(&mut inst, 2000).unwrap();
    }

    #[test]
    fn spawn_of_missing_binary_is_an_error() {
        let mut s = Supervisor::new();
        let mut r = req(9600);
        r.engine.binary = PathBuf::from("/nonexistent/binary");
        assert!(matches!(s.spawn(&r), Err(SupervisorError::Spawn { .. })));
    }

    #[test]
    fn terminate_releases_the_port() {
        let mut s = Supervisor::new();
        let mut r = req(9700);
        r.engine.binary = PathBuf::from("/bin/sleep");
        r.initial_url = Some("30".into());
        let mut inst = s.spawn(&r).unwrap();
        let port = inst.debug_port;
        s.terminate(&mut inst, 2000).unwrap();
        // Free for reuse after termination.
        assert_eq!(s.allocate_port(port).unwrap(), port);
    }
}
