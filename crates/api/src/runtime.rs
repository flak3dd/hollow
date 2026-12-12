//! Shared non-AI runtime for the local HTTP API.
//!
//! CDP sessions, playbook batches, encrypted cloud sync, and autofill live here.
//! Model harnesses, natural-language tasks, and the MCP server do not.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::autofill::{AutofillCoordinator, RedactionShield};
use crate::batches::BatchCoordinator;
use crate::cloud_sync::CloudSyncCoordinator;
use crate::launch::Launcher;
use crate::service::Service;
use crate::sessions::SessionHub;

/// Process-wide handles the HTTP server and companion mailbox share.
pub struct Runtime {
    data_root: PathBuf,
    sessions: Arc<SessionHub>,
    batches: Arc<BatchCoordinator>,
    cloud_sync: Arc<CloudSyncCoordinator>,
    autofill: Arc<AutofillCoordinator>,
}

impl Runtime {
    pub fn new(
        launcher: Arc<Launcher>,
        service: Arc<Service>,
        data_root: impl Into<PathBuf>,
    ) -> Self {
        let data_root = data_root.into();
        let sessions = Arc::new(SessionHub::new(launcher.clone(), service.clone()));
        let batches = Arc::new(BatchCoordinator::new(service.clone(), launcher.clone()));
        let cloud_sync = Arc::new(CloudSyncCoordinator::new(
            service.clone(),
            data_root.clone(),
        ));
        let autofill = Arc::new(AutofillCoordinator::new(
            service,
            launcher,
            data_root.clone(),
            RedactionShield::new(),
        ));
        Self {
            data_root,
            sessions,
            batches,
            cloud_sync,
            autofill,
        }
    }

    pub fn sessions(&self) -> &Arc<SessionHub> {
        &self.sessions
    }

    pub fn batches(&self) -> &Arc<BatchCoordinator> {
        &self.batches
    }

    pub fn cloud_sync(&self) -> &Arc<CloudSyncCoordinator> {
        &self.cloud_sync
    }

    pub fn autofill(&self) -> &Arc<AutofillCoordinator> {
        &self.autofill
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }
}
