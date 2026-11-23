//! Profile locks and pid liveness.

use hollow_core::ProfileId;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

/// The state of a profile's lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockState {
    /// No lock row. Safe to launch.
    Vacant,
    /// A live process holds the lock.
    Running,
    /// A lock row exists but its process is gone. Clear it and relaunch.
    Stale,
}

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("no free debug port in range")]
    NoFreePort,

    #[error("failed to spawn {binary}: {source}")]
    Spawn {
        binary: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to wait on child: {source}")]
    Wait {
        #[source]
        source: std::io::Error,
    },

    #[error("profile {id} is already running")]
    AlreadyRunning { id: ProfileId },

    #[error("profile {id} is not running")]
    NotRunning { id: ProfileId },

    #[error("profile {id} is locked")]
    ProfileLocked { id: ProfileId },

    #[error("database error: {0}")]
    Store(#[from] hollow_store::StoreError),
}

/// A lock row.
///
/// `pid_start_time` is recorded so a recycled pid is not mistaken for the
/// original process. See the module docs on the stale-lock problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLock {
    pub profile_id: ProfileId,
    pub pid: u32,
    pub pid_start_time: String,
    pub acquired_at: String,
}

impl ProfileLock {
    pub fn new(profile_id: ProfileId, pid: u32, pid_start_time: String) -> Self {
        Self {
            profile_id,
            pid,
            pid_start_time,
            acquired_at: now_rfc3339(),
        }
    }
}

pub fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// Converts a stored/provided PID to a safe positive POSIX `pid_t`.
///
/// Rejects `0` (current process group), `1` (launchd/init), and values above
/// `i32::MAX` (which wrap to negative PIDs like `-1`, broadcasting signals to
/// every process owned by the current UID).
#[cfg(unix)]
pub(crate) fn valid_posix_pid(pid: u32) -> Option<libc::pid_t> {
    if pid <= 1 {
        return None;
    }
    libc::pid_t::try_from(pid).ok()
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;

    pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    pub const PROCESS_TERMINATE: u32 = 0x0001;
    pub const STILL_ACTIVE: u32 = 259;
    pub const LOCKFILE_FAIL_IMMEDIATELY: u32 = 0x00000001;
    pub const LOCKFILE_EXCLUSIVE_LOCK: u32 = 0x00000002;
    pub const ERROR_LOCK_VIOLATION: i32 = 33;

    #[repr(C)]
    pub struct Overlapped {
        pub internal: usize,
        pub internal_high: usize,
        pub offset: u32,
        pub offset_high: u32,
        pub h_event: *mut c_void,
    }

    extern "system" {
        pub fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        pub fn GetExitCodeProcess(h_process: *mut c_void, lp_exit_code: *mut u32) -> i32;
        pub fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        pub fn CloseHandle(h_object: *mut c_void) -> i32;
        pub fn LockFileEx(
            h_file: *mut c_void,
            dw_flags: u32,
            dw_reserved: u32,
            n_number_of_bytes_to_lock_low: u32,
            n_number_of_bytes_to_lock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
        pub fn UnlockFileEx(
            h_file: *mut c_void,
            dw_reserved: u32,
            n_number_of_bytes_to_unlock_low: u32,
            n_number_of_bytes_to_unlock_high: u32,
            lp_overlapped: *mut Overlapped,
        ) -> i32;
    }
}

/// True if `pid` names a live process.
#[cfg(unix)]
pub fn pid_is_alive(pid: u32) -> bool {
    let Some(raw) = valid_posix_pid(pid) else {
        return false;
    };
    let rc = unsafe { libc::kill(raw, 0) };
    if rc == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(windows)]
pub fn pid_is_alive(pid: u32) -> bool {
    if pid <= 4 || pid == u32::MAX {
        return false;
    }
    unsafe {
        let h = win32::OpenProcess(win32::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = win32::GetExitCodeProcess(h, &mut code) != 0;
        win32::CloseHandle(h);
        ok && code == win32::STILL_ACTIVE
    }
}

/// Signals a single process with SIGTERM (or terminates on Windows).
#[cfg(unix)]
pub fn terminate_pid(pid: u32) -> std::io::Result<()> {
    let raw = valid_posix_pid(pid).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid POSIX pid")
    })?;
    let rc = unsafe { libc::kill(raw, libc::SIGTERM) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub fn terminate_pid(pid: u32) -> std::io::Result<()> {
    kill_pid(pid)
}

#[cfg(unix)]
pub fn kill_pid(pid: u32) -> std::io::Result<()> {
    let raw = valid_posix_pid(pid).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid POSIX pid")
    })?;
    let rc = unsafe { libc::kill(raw, libc::SIGKILL) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(windows)]
pub fn kill_pid(pid: u32) -> std::io::Result<()> {
    if pid <= 4 || pid == u32::MAX {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid Windows pid",
        ));
    }
    unsafe {
        let h = win32::OpenProcess(win32::PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let ok = win32::TerminateProcess(h, 1) != 0;
        let err = std::io::Error::last_os_error();
        win32::CloseHandle(h);
        if ok {
            Ok(())
        } else {
            Err(err)
        }
    }
}

/// Reads a profile's lock row.
pub fn read_lock(
    conn: &Connection,
    id: &ProfileId,
) -> Result<Option<ProfileLock>, hollow_store::StoreError> {
    let mut stmt = conn.prepare(
        "SELECT profile_id, pid, pid_start_time, acquired_at FROM profile_locks WHERE profile_id = ?1",
    )?;
    let mut rows = stmt.query([id.to_string()])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let raw_pid = row.get::<_, i64>(1)?;
    let pid = u32::try_from(raw_pid).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Integer, e.into())
    })?;
    Ok(Some(ProfileLock {
        profile_id: ProfileId::from_uuid(
            uuid::Uuid::parse_str(&row.get::<_, String>(0)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
            })?,
        ),
        pid,
        pid_start_time: row.get(2)?,
        acquired_at: row.get(3)?,
    }))
}

/// Writes a lock row, replacing any existing one.
pub fn write_lock(conn: &Connection, lock: &ProfileLock) -> Result<(), hollow_store::StoreError> {
    conn.execute(
        "INSERT INTO profile_locks (profile_id, pid, pid_start_time, acquired_at)
         VALUES (?1,?2,?3,?4)
         ON CONFLICT(profile_id) DO UPDATE SET
             pid=excluded.pid, pid_start_time=excluded.pid_start_time,
             acquired_at=excluded.acquired_at",
        params![
            lock.profile_id.to_string(),
            lock.pid as i64,
            lock.pid_start_time,
            lock.acquired_at,
        ],
    )?;
    Ok(())
}

pub fn clear_lock(conn: &Connection, id: &ProfileId) -> Result<(), hollow_store::StoreError> {
    conn.execute(
        "DELETE FROM profile_locks WHERE profile_id = ?1",
        [id.to_string()],
    )?;
    Ok(())
}

/// Clears the lock if and only if it still names `pid`.
///
/// Guards against a slow shutdown clearing a lock that a *newer* launch has
/// already written for the same profile.
pub fn clear_lock_if_owner(
    conn: &Connection,
    id: &ProfileId,
    pid: u32,
) -> Result<bool, hollow_store::StoreError> {
    let n = conn.execute(
        "DELETE FROM profile_locks WHERE profile_id = ?1 AND pid = ?2",
        params![id.to_string(), pid as i64],
    )?;
    Ok(n > 0)
}

/// On-disk JSON payload inside `<data_root>/locks/<profile_id>.lease`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseRecord {
    pub profile_id: ProfileId,
    pub owner_pid: u32,
    pub browser_pid: Option<u32>,
    pub debug_port: Option<u16>,
    pub state: String,
    pub user_data_dir: Option<String>,
    pub acquired_at: String,
}

/// Exclusive cross-process profile lease backed by an OS `flock(LOCK_EX | LOCK_NB)`.
///
/// Kernel advisory locks release automatically if the owning process crashes,
/// while the recorded `browser_pid` + `user_data_dir` let the next owner safely
/// reap any stranded browser process before starting a new one.
#[derive(Debug)]
pub struct CrossProcessLease {
    file: std::fs::File,
    path: std::path::PathBuf,
    profile_id: ProfileId,
}

impl CrossProcessLease {
    /// Attempts to acquire an exclusive cross-process lease for `profile_id`.
    ///
    /// Returns `Ok(None)` immediately when another live process currently holds
    /// `LOCK_EX` on `<data_root>/locks/<profile_id>.lease`.
    pub fn try_acquire(
        data_root: &std::path::Path,
        profile_id: ProfileId,
    ) -> std::io::Result<Option<Self>> {
        let locks_dir = data_root.join("locks");
        if !locks_dir.exists() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&locks_dir)?;
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir_all(&locks_dir)?;
            }
        }
        let path = locks_dir.join(format!("{profile_id}.lease"));
        let file = {
            let mut opts = std::fs::OpenOptions::new();
            opts.read(true).write(true).create(true).truncate(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            opts.open(&path)?
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }

        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock {
                    return Ok(None);
                }
                return Err(err);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            let mut ov = win32::Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: std::ptr::null_mut(),
            };
            let ok = unsafe {
                win32::LockFileEx(
                    file.as_raw_handle(),
                    win32::LOCKFILE_EXCLUSIVE_LOCK | win32::LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut ov,
                )
            };
            if ok == 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(win32::ERROR_LOCK_VIOLATION)
                    || err.kind() == std::io::ErrorKind::WouldBlock
                {
                    return Ok(None);
                }
                return Err(err);
            }
        }

        let mut lease = Self {
            file,
            path,
            profile_id,
        };
        lease.recover_crashed_browser();
        lease.write_record(None, None, "starting", None)?;
        Ok(Some(lease))
    }

    fn recover_crashed_browser(&mut self) {
        use std::io::{Read, Seek, SeekFrom};
        if self.file.seek(SeekFrom::Start(0)).is_err() {
            return;
        }
        let mut raw = String::new();
        if self.file.read_to_string(&mut raw).is_err() || raw.trim().is_empty() {
            return;
        }
        let Ok(prev) = serde_json::from_str::<LeaseRecord>(&raw) else {
            return;
        };
        let Some(bpid) = prev.browser_pid else {
            return;
        };
        let Some(expected_dir) = prev.user_data_dir.as_deref() else {
            return;
        };
        if bpid == std::process::id() || !pid_is_alive(bpid) {
            return;
        }
        #[cfg(unix)]
        let matches_dir = std::process::Command::new("/bin/ps")
            .args(["-p", &bpid.to_string(), "-o", "args="])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(expected_dir))
            .unwrap_or(false);
        #[cfg(windows)]
        let matches_dir = {
            let _ = expected_dir;
            false
        };
        if matches_dir {
            let _ = terminate_pid(bpid);
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
            while std::time::Instant::now() < deadline && pid_is_alive(bpid) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if pid_is_alive(bpid) {
                let _ = kill_pid(bpid);
            }
        }
    }

    pub fn record_running(
        &mut self,
        browser_pid: Option<u32>,
        debug_port: u16,
        user_data_dir: &std::path::Path,
    ) -> std::io::Result<()> {
        let dir_str = user_data_dir.to_string_lossy().into_owned();
        self.write_record(browser_pid, Some(debug_port), "running", Some(&dir_str))
    }

    pub fn record_stopping(&mut self, browser_pid: Option<u32>) -> std::io::Result<()> {
        self.write_record(browser_pid, None, "stopping", None)
    }

    fn write_record(
        &mut self,
        browser_pid: Option<u32>,
        debug_port: Option<u16>,
        state: &str,
        user_data_dir: Option<&str>,
    ) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        let record = LeaseRecord {
            profile_id: self.profile_id,
            owner_pid: std::process::id(),
            browser_pid,
            debug_port,
            state: state.to_string(),
            user_data_dir: user_data_dir.map(str::to_string),
            acquired_at: now_rfc3339(),
        };
        let bytes = serde_json::to_vec(&record)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&bytes)?;
        self.file.sync_data()
    }
}

impl Drop for CrossProcessLease {
    fn drop(&mut self) {
        // Deliberately do NOT unlink `self.path`: unlinking an flock-backed
        // lease file creates a classic inode race where a concurrent process
        // opens a fresh inode and acquires LOCK_EX while this descriptor is
        // still releasing. Truncating to 0 bytes + unlocking keeps one stable
        // inode per profile.
        let _ = &self.path;
        let _ = self.file.set_len(0);
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            unsafe {
                let _ = libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            let mut ov = win32::Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: std::ptr::null_mut(),
            };
            unsafe {
                let _ = win32::UnlockFileEx(self.file.as_raw_handle(), 0, 1, 0, &mut ov);
            }
        }
    }
}

/// Inspects active leases held by other OS processes under `<data_root>/locks`.
///
/// Only files currently locked exclusively by another process are reported as active.
pub fn inspect_active_leases(
    data_root: &std::path::Path,
) -> std::collections::HashMap<ProfileId, LeaseRecord> {
    use std::io::Read;

    let mut active = std::collections::HashMap::new();
    let locks_dir = data_root.join("locks");
    let Ok(entries) = std::fs::read_dir(&locks_dir) else {
        return active;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("lease") {
            continue;
        }
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
            if rc == 0 {
                // Nobody holds LOCK_EX; release our shared probe immediately.
                unsafe {
                    let _ = libc::flock(file.as_raw_fd(), libc::LOCK_UN);
                }
                continue;
            }
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock {
                continue;
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            let mut ov = win32::Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: std::ptr::null_mut(),
            };
            let ok = unsafe {
                win32::LockFileEx(
                    file.as_raw_handle(),
                    win32::LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut ov,
                )
            };
            if ok != 0 {
                unsafe {
                    let _ = win32::UnlockFileEx(file.as_raw_handle(), 0, 1, 0, &mut ov);
                }
                continue;
            }
        }
        let mut raw = String::new();
        if file.read_to_string(&mut raw).is_ok() {
            if let Ok(record) = serde_json::from_str::<LeaseRecord>(&raw) {
                active.insert(record.profile_id, record);
            }
        }
    }
    active
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_zero_is_never_alive() {
        assert!(!pid_is_alive(0));
        assert!(!pid_is_alive(1));
        assert!(!pid_is_alive(u32::MAX));
        assert!(terminate_pid(0).is_err());
        assert!(terminate_pid(u32::MAX).is_err());
        assert!(kill_pid(0).is_err());
        assert!(kill_pid(u32::MAX).is_err());
    }

    #[test]
    fn own_process_is_alive() {
        assert!(pid_is_alive(std::process::id()));
    }

    #[test]
    fn pid_is_reported_alive_while_the_child_runs() {
        let child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(pid_is_alive(pid));
        let mut child = child;
        let _ = child.kill();
        let _ = child.wait();
    }

    /// A profile row, since `profile_locks.profile_id` is a foreign key.
    fn seeded_conn() -> (Connection, ProfileId) {
        let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let p = hollow_core::Profile::new("lock-test".into()).unwrap();
        hollow_store::upsert_profile(&conn, &p).unwrap();
        (conn, p.id)
    }

    #[test]
    fn lock_round_trips() {
        let (conn, id) = seeded_conn();
        let l = ProfileLock::new(id, 4242, "t0".into());
        write_lock(&conn, &l).unwrap();
        assert_eq!(read_lock(&conn, &id).unwrap(), Some(l));
    }

    #[test]
    fn lock_upsert_replaces() {
        let (conn, id) = seeded_conn();
        write_lock(&conn, &ProfileLock::new(id, 1, "a".into())).unwrap();
        write_lock(&conn, &ProfileLock::new(id, 2, "b".into())).unwrap();
        assert_eq!(read_lock(&conn, &id).unwrap().unwrap().pid, 2);
    }

    #[test]
    fn clear_removes_row() {
        let (conn, id) = seeded_conn();
        write_lock(&conn, &ProfileLock::new(id, 1, "t".into())).unwrap();
        clear_lock(&conn, &id).unwrap();
        assert!(read_lock(&conn, &id).unwrap().is_none());
    }

    #[test]
    fn clear_if_owner_is_pid_specific() {
        let (conn, id) = seeded_conn();
        write_lock(&conn, &ProfileLock::new(id, 100, "t".into())).unwrap();

        // Wrong pid: must not clear.
        assert!(!clear_lock_if_owner(&conn, &id, 999).unwrap());
        assert!(read_lock(&conn, &id).unwrap().is_some());

        // Right pid: clears.
        assert!(clear_lock_if_owner(&conn, &id, 100).unwrap());
    }

    #[test]
    fn missing_lock_is_none_not_an_error() {
        let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        assert!(read_lock(&conn, &ProfileId::new()).unwrap().is_none());
    }

    #[test]
    fn lock_for_unknown_profile_is_refused() {
        let secrets = hollow_store::SecretBox::new(&hollow_store::MasterKey::generate());
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let ghost = ProfileId::new();
        let l = ProfileLock::new(ghost, 1, "t".into());
        assert!(write_lock(&conn, &l).is_err());
    }

    #[test]
    fn terminate_and_kill_a_real_process() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(pid_is_alive(pid));
        terminate_pid(pid).unwrap();
        let _ = child.wait();
        assert!(!pid_is_alive(pid));
    }
}
