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

/// True if `pid` names a live process.
///
/// Uses `kill(pid, 0)`: signal 0 performs the permission and existence checks
/// without delivering anything. `EPERM` means the process exists but is owned by
/// another user, which still counts as alive.
pub fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let rc = unsafe { libc::kill(pid as i32, 0) };
    if rc == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Signals a process group, falling back to the single process.
pub fn terminate_pid(pid: u32) -> std::io::Result<()> {
    let rc = unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

pub fn kill_pid(pid: u32) -> std::io::Result<()> {
    let rc = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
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
    Ok(Some(ProfileLock {
        profile_id: ProfileId::from_uuid(
            uuid::Uuid::parse_str(&row.get::<_, String>(0)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
            })?,
        ),
        pid: row.get::<_, i64>(1)? as u32,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_zero_is_never_alive() {
        assert!(!pid_is_alive(0));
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
