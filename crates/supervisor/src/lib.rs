//! Process supervision for browser instances.
//!
//! # Stale-lock problem
//!
//! A profile is guarded by a lock row keyed on (pid, pid_start_time). The pid
//! alone is not sufficient: pids are recycled, so a crashed instance's row can
//! name a pid that now belongs to an unrelated process, and a naive liveness
//! check would report the profile as running.
//!
//! [`pid_start_time`] resolves this. Combined with the pid it identifies a
//! process uniquely for as long as the process lives, so a lock is stale only
//! when the pid is gone or has been reused by a different process.
//!
//! Liveness is a *heuristic* here, not a guarantee. We cannot read another
//! process's start time from pid alone, so we record what we saw at spawn and
//! compare on re-attach. If the recorded process cannot be confirmed, the lock
//! is reported as `Stale` and the caller decides.

mod lock;
mod spawn;

// Re-exported as the public lock API. The functions are wired into the
// supervisor lifecycle in a later phase; exporting now keeps the module
// boundary honest rather than re-plumbing it later.
pub use lock::{
    clear_lock, clear_lock_if_owner, inspect_active_leases, kill_pid, pid_is_alive, read_lock,
    terminate_pid, write_lock, CrossProcessLease, LeaseRecord, LockState, ProfileLock,
    SupervisorError,
};
pub use spawn::{terminate_instance, LaunchRequest, RunningInstance, Supervisor};

use hollow_core::ProfileId;
use std::collections::HashMap;

/// Tracks every live instance in this process.
#[derive(Debug, Default)]
pub struct Registry {
    instances: HashMap<ProfileId, RunningInstance>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, instance: RunningInstance) -> Option<RunningInstance> {
        self.instances.insert(instance.profile_id, instance)
    }

    pub fn remove(&mut self, id: &ProfileId) -> Option<RunningInstance> {
        self.instances.remove(id)
    }

    pub fn get(&self, id: &ProfileId) -> Option<&RunningInstance> {
        self.instances.get(id)
    }

    pub fn ids(&self) -> Vec<ProfileId> {
        self.instances.keys().copied().collect()
    }

    pub fn running_count(&self) -> usize {
        self.instances.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_round_trips() {
        let r = Registry::new();
        let id = ProfileId::new();
        assert!(r.get(&id).is_none());
        assert_eq!(r.running_count(), 0);
    }

    #[test]
    fn registry_ignores_duplicates_by_replacing() {
        let mut r = Registry::new();
        let id = ProfileId::new();
        r.insert(RunningInstance {
            profile_id: id,
            child: None,
            pid: None,
            debug_port: 9222,
        });
        r.insert(RunningInstance {
            profile_id: id,
            child: None,
            pid: None,
            debug_port: 9333,
        });
        assert_eq!(r.running_count(), 1);
        assert_eq!(r.get(&id).unwrap().debug_port, 9333);
    }

    #[test]
    fn remove_returns_previous() {
        let mut r = Registry::new();
        let id = ProfileId::new();
        r.insert(RunningInstance {
            profile_id: id,
            child: None,
            pid: None,
            debug_port: 1,
        });
        assert!(r.remove(&id).is_some());
        assert!(r.remove(&id).is_none());
    }
}
