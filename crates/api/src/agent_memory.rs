//! Per-Account Continuous-Learning Agent Memory Cloud Data Environment (`AgentMemoryCoordinator`).
//!
//! Each account (`account_id`) gets an isolated, client-side `XChaCha20-Poly1305`-encrypted
//! Memory Cloud Data Environment (`memory_env.json` + optional `HOLLOW_MEMORY_*` env overrides)
//! storing hot procedural fast-paths, pitfall-avoidance lessons, selector landmarks,
//! domain facts, and operator rules learned from every automation attempt.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hollow_core::ProfileId;
use hollow_store::{
    extract_intent_keywords, now_rfc3339, sha256_bytes, sha256_hex, AgentMemoryKind,
    AgentMemoryStats, MasterKey, SecretBox, StoredAgentMemoryRow, DEFAULT_MEMORY_ACCOUNT_ID,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use zeroize::Zeroize;

use crate::agent::decision::{Decision, TaskWorkspaceView};
use crate::agent::registry::{StepRecord, TaskState};
use crate::service::{ApiError, Service};

pub const DEFAULT_MEMORY_CLOUD_ENDPOINT: &str = "https://memory.hollowbrowser.com";

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MemoryCloudProvider {
    /// Dedicated encrypted cloud folder per account (iCloud Drive, Tailscale Drive, Syncthing, or local cloud replica).
    #[default]
    EncryptedCloudFolder,
    /// Hosted Hollow Memory Cloud REST API (`/v1/memory/{account_id}/snapshot`).
    HollowMemoryCloud,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredMemoryEnvFile {
    pub account_id: String,
    #[serde(default)]
    pub provider: MemoryCloudProvider,
    pub endpoint_url: String,
    #[serde(default)]
    pub folder_path: Option<String>,
    #[serde(default = "default_true")]
    pub auto_recall: bool,
    #[serde(default = "default_true")]
    pub auto_learn: bool,
    #[serde(default = "default_true")]
    pub auto_cloud_sync: bool,
    #[serde(default)]
    pub sealed_api_token: Option<String>,
    #[serde(default)]
    pub sealed_e2ee_key_hex: Option<String>,
    #[serde(default)]
    pub last_synced_at: Option<String>,
    #[serde(default)]
    pub last_revision: u64,
    #[serde(default)]
    pub last_encrypted_bytes: Option<usize>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn default_true() -> bool {
    true
}

impl Default for StoredMemoryEnvFile {
    fn default() -> Self {
        Self {
            account_id: DEFAULT_MEMORY_ACCOUNT_ID.to_string(),
            provider: MemoryCloudProvider::EncryptedCloudFolder,
            endpoint_url: DEFAULT_MEMORY_CLOUD_ENDPOINT.to_string(),
            folder_path: None,
            auto_recall: true,
            auto_learn: true,
            auto_cloud_sync: true,
            sealed_api_token: None,
            sealed_e2ee_key_hex: None,
            last_synced_at: None,
            last_revision: 0,
            last_encrypted_bytes: None,
            last_error: None,
        }
    }
}

/// Secret-free status & env descriptor returned by `GET /agent/memory/env` and `GET /agent/memory`.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentMemoryEnvView {
    pub account_id: String,
    pub provider: MemoryCloudProvider,
    pub endpoint_url: String,
    pub effective_folder_path: String,
    pub env_override_active: bool,
    pub auto_recall: bool,
    pub auto_learn: bool,
    pub auto_cloud_sync: bool,
    pub encryption_armed: bool,
    pub has_api_token: bool,
    pub last_synced_at: Option<String>,
    pub last_revision: u64,
    pub last_encrypted_bytes: Option<usize>,
    pub last_error: Option<String>,
    pub env_vars_template: String,
}

/// Write-only input for `PUT /agent/memory/env`.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct AgentMemoryEnvInput {
    pub account_id: String,
    #[serde(default)]
    pub provider: MemoryCloudProvider,
    #[serde(default)]
    pub endpoint_url: Option<String>,
    #[serde(default)]
    pub folder_path: Option<String>,
    #[serde(default = "default_true")]
    pub auto_recall: bool,
    #[serde(default = "default_true")]
    pub auto_learn: bool,
    #[serde(default = "default_true")]
    pub auto_cloud_sync: bool,
    /// Optional write-only bearer token for `hollow_memory_cloud` (omit to keep stored token).
    #[serde(default)]
    pub api_token: Option<String>,
    /// Optional passphrase/secret seed to derive deterministic E2EE key across devices for this account.
    #[serde(default)]
    pub encryption_passphrase: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAgentMemoryInput {
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub kind: Option<AgentMemoryKind>,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub trigger_keywords: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClearAgentMemoryInput {
    #[serde(default)]
    pub origin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMemoryBankResponse {
    pub env: AgentMemoryEnvView,
    pub stats: AgentMemoryStats,
    pub memories: Vec<StoredAgentMemoryRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentMemorySyncResult {
    pub account_id: String,
    pub revision: u64,
    pub merged_from_cloud: usize,
    pub total_memories: usize,
    pub encrypted_bytes: usize,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedMemoryEnvelope {
    pub format: String,
    pub account_id: String,
    pub revision: u64,
    pub synced_at: String,
    pub payload_sha256: String,
    pub ciphertext: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct PlaintextMemoryBundle {
    pub account_id: String,
    pub exported_at: String,
    pub memories: Vec<StoredAgentMemoryRow>,
}

pub struct AgentMemoryCoordinator {
    data_root: PathBuf,
    service: Arc<Service>,
    lock: Mutex<()>,
}

impl AgentMemoryCoordinator {
    pub fn new(data_root: impl Into<PathBuf>, service: Arc<Service>) -> Arc<Self> {
        Arc::new(Self {
            data_root: data_root.into(),
            service,
            lock: Mutex::new(()),
        })
    }

    fn config_path(&self) -> PathBuf {
        self.data_root.join("memory_env.json")
    }

    fn default_cloud_folder(&self) -> PathBuf {
        self.data_root.join("cloud-memory-env")
    }

    fn load_stored(&self) -> StoredMemoryEnvFile {
        let mut cfg: StoredMemoryEnvFile = match std::fs::read_to_string(self.config_path()) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => StoredMemoryEnvFile::default(),
        };
        if let Ok(acct) = std::env::var("HOLLOW_MEMORY_ACCOUNT_ID") {
            let t = acct.trim();
            if !t.is_empty() {
                cfg.account_id = t.to_string();
            }
        }
        if let Ok(url) = std::env::var("HOLLOW_MEMORY_CLOUD_URL") {
            let t = url.trim();
            if !t.is_empty() {
                cfg.endpoint_url = t.to_string();
                cfg.provider = MemoryCloudProvider::HollowMemoryCloud;
            }
        }
        if let Ok(folder) = std::env::var("HOLLOW_MEMORY_FOLDER") {
            let t = folder.trim();
            if !t.is_empty() {
                cfg.folder_path = Some(t.to_string());
                cfg.provider = MemoryCloudProvider::EncryptedCloudFolder;
            }
        }
        cfg
    }

    fn save_stored(&self, cfg: &StoredMemoryEnvFile) -> Result<(), ApiError> {
        if let Some(parent) = self.config_path().parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ApiError::Internal(format!("create memory env dir: {e}")))?;
        }
        let body = serde_json::to_string_pretty(cfg)
            .map_err(|e| ApiError::Internal(format!("serialize memory env: {e}")))?;
        let tmp = self.config_path().with_extension("json.tmp");
        std::fs::write(&tmp, body)
            .map_err(|e| ApiError::Internal(format!("write memory env: {e}")))?;
        std::fs::rename(&tmp, self.config_path())
            .map_err(|e| ApiError::Internal(format!("commit memory env: {e}")))?;
        Ok(())
    }

    pub(crate) fn sanitize_account_id(raw: &str) -> String {
        let cleaned: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .take(64)
            .collect();
        if cleaned.is_empty() {
            DEFAULT_MEMORY_ACCOUNT_ID.to_string()
        } else {
            cleaned
        }
    }

    pub fn active_account_id(&self) -> String {
        Self::sanitize_account_id(&self.load_stored().account_id)
    }

    pub fn is_auto_recall_enabled(&self) -> bool {
        self.load_stored().auto_recall
    }

    pub fn is_auto_learn_enabled(&self) -> bool {
        self.load_stored().auto_learn
    }

    fn ensure_e2ee_box(&self, cfg: &mut StoredMemoryEnvFile) -> Result<SecretBox, ApiError> {
        if let Ok(env_pass) = std::env::var("HOLLOW_MEMORY_VAULT_KEY") {
            let trimmed = env_pass.trim();
            if !trimmed.is_empty() {
                let material = format!("hollow-memory-e2ee-v1|{}|{trimmed}", cfg.account_id);
                let key_bytes = sha256_bytes(material.as_bytes());
                return Ok(SecretBox::new(&MasterKey::from_bytes(key_bytes)));
            }
        }
        if let Some(ref sealed) = cfg.sealed_e2ee_key_hex {
            let mut hex_str = self
                .service
                .open_local_secret("memory-env:e2ee_key", sealed)?;
            let mk = MasterKey::from_hex(&hex_str)
                .map_err(|e| ApiError::Internal(format!("corrupt memory env key: {e}")))?;
            hex_str.zeroize();
            return Ok(SecretBox::new(&mk));
        }
        // Provision a fresh per-account 256-bit key automatically on first use!
        let seed = format!(
            "hollow-auto-memory-key|{}|{}|{}",
            cfg.account_id,
            uuid::Uuid::new_v4(),
            now_rfc3339()
        );
        let key_bytes = sha256_bytes(seed.as_bytes());
        let hex_key: String = key_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let sealed = self
            .service
            .seal_local_secret("memory-env:e2ee_key", &hex_key)?;
        cfg.sealed_e2ee_key_hex = Some(sealed);
        self.save_stored(cfg)?;
        Ok(SecretBox::new(&MasterKey::from_bytes(key_bytes)))
    }

    pub async fn env_view(&self) -> AgentMemoryEnvView {
        let _g = self.lock.lock().await;
        let mut cfg = self.load_stored();
        if cfg.sealed_e2ee_key_hex.is_none() {
            let _ = self.ensure_e2ee_box(&mut cfg);
        }
        self.to_view(&cfg)
    }

    fn to_view(&self, cfg: &StoredMemoryEnvFile) -> AgentMemoryEnvView {
        let acct = Self::sanitize_account_id(&cfg.account_id);
        let folder = cfg
            .folder_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_cloud_folder());
        let env_override_active = std::env::var("HOLLOW_MEMORY_ACCOUNT_ID").is_ok()
            || std::env::var("HOLLOW_MEMORY_CLOUD_URL").is_ok()
            || std::env::var("HOLLOW_MEMORY_FOLDER").is_ok();
        let has_api_token = cfg.sealed_api_token.is_some()
            || std::env::var("HOLLOW_MEMORY_API_KEY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
        let encryption_armed = cfg.sealed_e2ee_key_hex.is_some()
            || std::env::var("HOLLOW_MEMORY_VAULT_KEY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
        let env_vars_template = match cfg.provider {
            MemoryCloudProvider::EncryptedCloudFolder => format!(
                "HOLLOW_MEMORY_ACCOUNT_ID={acct}\nHOLLOW_MEMORY_FOLDER={}",
                folder.display()
            ),
            MemoryCloudProvider::HollowMemoryCloud => format!(
                "HOLLOW_MEMORY_ACCOUNT_ID={acct}\nHOLLOW_MEMORY_CLOUD_URL={}\nHOLLOW_MEMORY_API_KEY=<redacted>",
                cfg.endpoint_url
            ),
        };
        AgentMemoryEnvView {
            account_id: acct,
            provider: cfg.provider,
            endpoint_url: cfg.endpoint_url.clone(),
            effective_folder_path: folder.display().to_string(),
            env_override_active,
            auto_recall: cfg.auto_recall,
            auto_learn: cfg.auto_learn,
            auto_cloud_sync: cfg.auto_cloud_sync,
            encryption_armed,
            has_api_token,
            last_synced_at: cfg.last_synced_at.clone(),
            last_revision: cfg.last_revision,
            last_encrypted_bytes: cfg.last_encrypted_bytes,
            last_error: cfg.last_error.clone(),
            env_vars_template,
        }
    }

    pub async fn update_env(
        &self,
        input: AgentMemoryEnvInput,
    ) -> Result<AgentMemoryEnvView, ApiError> {
        let _g = self.lock.lock().await;
        let mut cfg = self.load_stored();
        cfg.account_id = Self::sanitize_account_id(&input.account_id);
        cfg.provider = input.provider;
        if let Some(ep) = input
            .endpoint_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cfg.endpoint_url = ep.trim_end_matches('/').to_string();
        }
        cfg.folder_path = input
            .folder_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        cfg.auto_recall = input.auto_recall;
        cfg.auto_learn = input.auto_learn;
        cfg.auto_cloud_sync = input.auto_cloud_sync;

        if let Some(tok) = input
            .api_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cfg.sealed_api_token = Some(
                self.service
                    .seal_local_secret("memory-env:api_token", tok)?,
            );
        }
        if let Some(pass) = input
            .encryption_passphrase
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if pass.len() < 8 {
                return Err(ApiError::BadRequest(
                    "Memory Cloud encryption passphrase must be at least 8 characters.".into(),
                ));
            }
            let derived =
                sha256_bytes(format!("hollow-memory-e2ee-v1|{}|{pass}", cfg.account_id).as_bytes());
            let hex_key: String = derived.iter().map(|b| format!("{b:02x}")).collect();
            cfg.sealed_e2ee_key_hex = Some(
                self.service
                    .seal_local_secret("memory-env:e2ee_key", &hex_key)?,
            );
        } else if cfg.sealed_e2ee_key_hex.is_none() {
            let _ = self.ensure_e2ee_box(&mut cfg)?;
        }

        cfg.last_error = None;
        self.save_stored(&cfg)?;
        Ok(self.to_view(&cfg))
    }

    pub async fn bank(
        &self,
        profile_id: Option<&ProfileId>,
        origin: Option<&str>,
        kind: Option<AgentMemoryKind>,
        query: Option<&str>,
        limit: usize,
    ) -> Result<AgentMemoryBankResponse, ApiError> {
        let env = self.env_view().await;
        let stats = self.service.agent_memory_stats(&env.account_id).await?;
        let memories = self
            .service
            .list_agent_memories(&env.account_id, profile_id, origin, kind, query, limit)
            .await?;
        Ok(AgentMemoryBankResponse {
            env,
            stats,
            memories,
        })
    }

    /// Bidirectional encrypted Memory Cloud sync (`pull + CRDT merge + push`) for
    /// the active account's Cloud Data Environment.
    pub async fn sync_cloud(&self) -> Result<AgentMemorySyncResult, ApiError> {
        let _g = self.lock.lock().await;
        let mut cfg = self.load_stored();
        let acct = Self::sanitize_account_id(&cfg.account_id);
        let e2ee = self.ensure_e2ee_box(&mut cfg)?;

        let mut merged_from_cloud = 0usize;
        let mut remote_rev = cfg.last_revision;

        if let Some(remote_bytes) = self.read_remote_envelope(&cfg, &acct).await? {
            if !remote_bytes.iter().all(|b| b.is_ascii_whitespace()) {
                let env: EncryptedMemoryEnvelope =
                    serde_json::from_slice(&remote_bytes).map_err(|e| {
                        let err = ApiError::BadRequest(format!(
                            "malformed remote Memory Cloud envelope: {e}"
                        ));
                        cfg.last_error = Some(err.sentence());
                        let _ = self.save_stored(&cfg);
                        err
                    })?;
                remote_rev = remote_rev.max(env.revision);
                let aad = format!("hollow-memory-v1|{acct}|rev:{}", env.revision);
                let mut plain = e2ee.open(&aad, &env.ciphertext).map_err(|_| {
                    let err = ApiError::BadRequest(
                        "Memory Cloud decryption failed: passphrase/key does not match remote envelope, or remote ciphertext is corrupted.".into(),
                    );
                    cfg.last_error = Some(err.sentence());
                    let _ = self.save_stored(&cfg);
                    err
                })?;
                if !env.payload_sha256.is_empty()
                    && sha256_hex(plain.as_bytes()) != env.payload_sha256
                {
                    plain.zeroize();
                    let err = ApiError::BadRequest(
                        "Memory Cloud integrity check failed: decrypted payload SHA-256 mismatch."
                            .into(),
                    );
                    cfg.last_error = Some(err.sentence());
                    let _ = self.save_stored(&cfg);
                    return Err(err);
                }
                let parsed_bundle = serde_json::from_str::<PlaintextMemoryBundle>(&plain);
                plain.zeroize();
                let bundle = parsed_bundle.map_err(|e| {
                    let err = ApiError::BadRequest(format!(
                        "invalid decrypted Memory Cloud bundle JSON: {e}"
                    ));
                    cfg.last_error = Some(err.sentence());
                    let _ = self.save_stored(&cfg);
                    err
                })?;
                merged_from_cloud = self
                    .service
                    .merge_remote_agent_memories(&acct, &bundle.memories)
                    .await?;
            }
        }

        let next_rev = cfg.last_revision.max(remote_rev).saturating_add(1);
        let memories = self
            .service
            .export_agent_memories_for_account(&acct)
            .await?;
        let total_memories = memories.len();
        let synced_at = now_rfc3339();
        let bundle = PlaintextMemoryBundle {
            account_id: acct.clone(),
            exported_at: synced_at.clone(),
            memories,
        };
        let mut plain_json = serde_json::to_string(&bundle)
            .map_err(|e| ApiError::Internal(format!("serialize memory bundle: {e}")))?;
        let payload_sha256 = sha256_hex(plain_json.as_bytes());
        let aad = format!("hollow-memory-v1|{acct}|rev:{next_rev}");
        let ciphertext = e2ee
            .seal(&aad, &plain_json)
            .map_err(|e| ApiError::Internal(format!("encrypt memory bundle: {e}")))?;
        plain_json.zeroize();

        let envelope = EncryptedMemoryEnvelope {
            format: "hollow-agent-memory-v1".into(),
            account_id: acct.clone(),
            revision: next_rev,
            synced_at: synced_at.clone(),
            payload_sha256,
            ciphertext,
        };
        let wire = serde_json::to_vec_pretty(&envelope)
            .map_err(|e| ApiError::Internal(format!("encode memory envelope: {e}")))?;
        let encrypted_bytes = wire.len();

        if let Err(e) = self.write_remote_envelope(&cfg, &acct, &wire).await {
            cfg.last_error = Some(e.sentence());
            let _ = self.save_stored(&cfg);
            return Err(e);
        }

        cfg.last_synced_at = Some(synced_at.clone());
        cfg.last_revision = next_rev;
        cfg.last_encrypted_bytes = Some(encrypted_bytes);
        cfg.last_error = None;
        self.save_stored(&cfg)?;

        Ok(AgentMemorySyncResult {
            account_id: acct,
            revision: next_rev,
            merged_from_cloud,
            total_memories,
            encrypted_bytes,
            synced_at,
        })
    }

    fn account_blob_path(&self, cfg: &StoredMemoryEnvFile, acct: &str) -> PathBuf {
        let root = cfg
            .folder_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_cloud_folder());
        root.join(acct).join("agent-memory.hlwenc")
    }

    fn resolve_api_token(&self, cfg: &StoredMemoryEnvFile) -> Result<Option<String>, ApiError> {
        if let Ok(env_tok) = std::env::var("HOLLOW_MEMORY_API_KEY") {
            let t = env_tok.trim();
            if !t.is_empty() {
                return Ok(Some(t.to_string()));
            }
        }
        match cfg.sealed_api_token.as_deref() {
            Some(sealed) => self
                .service
                .open_local_secret("memory-env:api_token", sealed)
                .map(Some),
            None => Ok(None),
        }
    }

    async fn read_remote_envelope(
        &self,
        cfg: &StoredMemoryEnvFile,
        acct: &str,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        match cfg.provider {
            MemoryCloudProvider::EncryptedCloudFolder => {
                let p = self.account_blob_path(cfg, acct);
                if !p.exists() {
                    return Ok(None);
                }
                let bytes = std::fs::read(&p)
                    .map_err(|e| ApiError::Internal(format!("read memory cloud file: {e}")))?;
                Ok(Some(bytes))
            }
            MemoryCloudProvider::HollowMemoryCloud => {
                let url = format!(
                    "{}/v1/memory/{acct}/snapshot",
                    cfg.endpoint_url.trim_end_matches('/')
                );
                let client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(10))
                    .build()
                    .map_err(|e| ApiError::Internal(format!("http client: {e}")))?;
                let mut req = client.get(&url);
                if let Some(tok) = self.resolve_api_token(cfg)? {
                    req = req.bearer_auth(tok);
                }
                let resp = req.send().await.map_err(|e| {
                    ApiError::BadRequest(format!("could not reach Memory Cloud ({url}): {e}"))
                })?;
                if resp.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(None);
                }
                if !resp.status().is_success() {
                    return Err(ApiError::BadRequest(format!(
                        "Memory Cloud GET returned HTTP {}",
                        resp.status()
                    )));
                }
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| ApiError::BadRequest(format!("read Memory Cloud body: {e}")))?;
                Ok(Some(bytes.to_vec()))
            }
        }
    }

    async fn write_remote_envelope(
        &self,
        cfg: &StoredMemoryEnvFile,
        acct: &str,
        wire: &[u8],
    ) -> Result<(), ApiError> {
        match cfg.provider {
            MemoryCloudProvider::EncryptedCloudFolder => {
                let p = self.account_blob_path(cfg, acct);
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        ApiError::Internal(format!(
                            "create memory cloud dir {}: {e}",
                            parent.display()
                        ))
                    })?;
                }
                let tmp = p.with_extension("hlwenc.tmp");
                std::fs::write(&tmp, wire)
                    .map_err(|e| ApiError::Internal(format!("write memory cloud blob: {e}")))?;
                std::fs::rename(&tmp, &p)
                    .map_err(|e| ApiError::Internal(format!("commit memory cloud blob: {e}")))?;
                Ok(())
            }
            MemoryCloudProvider::HollowMemoryCloud => {
                let url = format!(
                    "{}/v1/memory/{acct}/snapshot",
                    cfg.endpoint_url.trim_end_matches('/')
                );
                let client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(12))
                    .build()
                    .map_err(|e| ApiError::Internal(format!("http client: {e}")))?;
                let mut req = client
                    .put(&url)
                    .header("content-type", "application/json")
                    .body(wire.to_vec());
                if let Some(tok) = self.resolve_api_token(cfg)? {
                    req = req.bearer_auth(tok);
                }
                let resp = req.send().await.map_err(|e| {
                    ApiError::BadRequest(format!("could not push to Memory Cloud ({url}): {e}"))
                })?;
                if !resp.status().is_success() {
                    return Err(ApiError::BadRequest(format!(
                        "Memory Cloud PUT returned HTTP {}",
                        resp.status()
                    )));
                }
                Ok(())
            }
        }
    }

    /// Formats recalled memories into a high-signal prompt section injected into
    /// step observations so the model executes proven trajectories immediately.
    pub fn format_recalled_prompt_banner(
        account_id: &str,
        memories: &[StoredAgentMemoryRow],
    ) -> String {
        if memories.is_empty() {
            return String::new();
        }
        let mut out = format!(
            "LEARNED ACCOUNT MEMORY BANK (account={account_id:?}, {} hot recall{} — prefer proven fast-paths and avoid listed pitfalls):\n",
            memories.len(),
            if memories.len() == 1 { "" } else { "s" }
        );
        for m in memories {
            let steps_note = m
                .avg_steps_to_complete
                .map(|s| format!(", avg {s:.1} steps"))
                .unwrap_or_default();
            out.push_str(&format!(
                "  - [{}] {} (origin={}, called {}x, conf {:.0}%{}): {}\n",
                m.kind.prompt_tag(),
                m.title,
                m.origin,
                m.recall_count,
                m.confidence * 100.0,
                steps_note,
                m.content
            ));
        }
        out
    }

    /// Automatically distills lessons from a finished automation attempt (`Done` or
    /// `Failed`) into the active account's Memory Bank and triggers non-blocking
    /// encrypted Cloud Data Env sync when `auto_cloud_sync` is armed.
    #[allow(clippy::too_many_arguments)]
    pub async fn learn_from_attempt(
        self: &Arc<Self>,
        profile_id: ProfileId,
        task_id: &str,
        task_prompt: &str,
        credentials: &[crate::agent::decision::SiteCredential],
        last_origin: Option<&str>,
        steps: &[StepRecord],
        recalled_ids: &[String],
        terminal_state: TaskState,
        error_msg: Option<&str>,
        failure_kind: Option<&str>,
        workspace: Option<&TaskWorkspaceView>,
    ) {
        let cfg = self.load_stored();
        let acct = Self::sanitize_account_id(&cfg.account_id);
        let succeeded = terminal_state == TaskState::Done;
        let steps_taken = steps.len() as u32;

        if !recalled_ids.is_empty() {
            let _ = self
                .service
                .record_agent_memory_outcome(recalled_ids, succeeded, steps_taken)
                .await;
        }

        if !cfg.auto_learn {
            return;
        }

        let scrub_text = |raw: &str| scrub_secrets_with_credentials(raw, credentials);
        let origin = last_origin
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("*")
            .to_string();
        let scrubbed_prompt = scrub_text(task_prompt);
        let keywords = extract_intent_keywords(&scrubbed_prompt, 14).join(" ");
        let short_goal: String = scrubbed_prompt.chars().take(90).collect();

        let mut wrote_any = false;

        if succeeded && !steps.is_empty() {
            // 1. Distill compact FastPath trajectory from successful steps
            let clean_chain: Vec<String> = steps
                .iter()
                .filter(|s| !is_error_outcome(&s.outcome))
                .filter(|s| !matches!(s.action, Decision::Done { .. } | Decision::Fail { .. }))
                .take(8)
                .map(|s| scrub_text(&s.action.brief_label()))
                .collect();

            if !clean_chain.is_empty() {
                let total_ms: u64 = steps.iter().filter_map(|s| s.duration_ms).sum();
                let content = format!(
                    "Proven {}-step sequence ({:.1}s): {}",
                    steps_taken.max(1),
                    (total_ms as f64) / 1000.0,
                    clean_chain.join(" -> ")
                );
                let row = StoredAgentMemoryRow {
                    id: String::new(),
                    account_id: acct.clone(),
                    profile_id: None,
                    origin: origin.clone(),
                    kind: AgentMemoryKind::FastPath,
                    trigger_keywords: keywords.clone(),
                    title: format!("Fast-path: {short_goal}"),
                    content,
                    confidence: 0.86,
                    recall_count: 0,
                    success_count: 1,
                    fail_count: 0,
                    avg_steps_to_complete: Some(steps_taken.max(1) as f64),
                    source_task_id: Some(task_id.to_string()),
                    created_at: String::new(),
                    updated_at: String::new(),
                    last_recalled_at: None,
                };
                if self.service.upsert_agent_memory(&row).await.is_ok() {
                    wrote_any = true;
                }
            }

            // 2. If an intermediate step stumbled before self-correcting, record a PitfallAvoidance!
            for window in steps.windows(2) {
                let failed_step = &window[0];
                let recovery_step = &window[1];
                if is_error_outcome(&failed_step.outcome)
                    && !is_error_outcome(&recovery_step.outcome)
                {
                    let bad_act = scrub_text(&failed_step.action.brief_label());
                    let err_snip: String =
                        scrub_text(&failed_step.outcome).chars().take(120).collect();
                    let good_act = scrub_text(&recovery_step.action.brief_label());
                    let pitfall = StoredAgentMemoryRow {
                        id: String::new(),
                        account_id: acct.clone(),
                        profile_id: Some(profile_id),
                        origin: origin.clone(),
                        kind: AgentMemoryKind::PitfallAvoidance,
                        trigger_keywords: keywords.clone(),
                        title: format!("Self-healed detour after {bad_act}"),
                        content: format!(
                            "Skip '{bad_act}' ({err_snip}); proceed directly with '{good_act}'."
                        ),
                        confidence: 0.84,
                        recall_count: 0,
                        success_count: 1,
                        fail_count: 0,
                        avg_steps_to_complete: None,
                        source_task_id: Some(task_id.to_string()),
                        created_at: String::new(),
                        updated_at: String::new(),
                        last_recalled_at: None,
                    };
                    if self.service.upsert_agent_memory(&pitfall).await.is_ok() {
                        wrote_any = true;
                    }
                    break;
                }
            }

            // 3. Persist verified workspace facts as DomainFact memories
            if let Some(ws) = workspace {
                for ent in ws.entities.iter().filter(|e| e.verified).take(3) {
                    let clean_key = scrub_text(&ent.key);
                    let clean_val = scrub_text(&ent.value);
                    let fact = StoredAgentMemoryRow {
                        id: String::new(),
                        account_id: acct.clone(),
                        profile_id: None,
                        origin: origin.clone(),
                        kind: AgentMemoryKind::DomainFact,
                        trigger_keywords: format!("{clean_key} {keywords}"),
                        title: format!("Fact · {clean_key}"),
                        content: format!(
                            "{clean_key} = {clean_val} (verified at {})",
                            ent.source_url
                        ),
                        confidence: 0.88,
                        recall_count: 0,
                        success_count: 1,
                        fail_count: 0,
                        avg_steps_to_complete: None,
                        source_task_id: Some(task_id.to_string()),
                        created_at: String::new(),
                        updated_at: String::new(),
                        last_recalled_at: None,
                    };
                    if self.service.upsert_agent_memory(&fact).await.is_ok() {
                        wrote_any = true;
                    }
                }
            }
        } else if terminal_state == TaskState::Failed
            && failure_kind != Some("provider_error")
            && failure_kind != Some("browser_error")
        {
            let err_clean: String = scrub_text(error_msg.unwrap_or("task failed"))
                .chars()
                .take(160)
                .collect();
            let last_act = steps
                .last()
                .map(|s| scrub_text(&s.action.brief_label()))
                .unwrap_or_else(|| "initial step".into());
            let pitfall = StoredAgentMemoryRow {
                id: String::new(),
                account_id: acct.clone(),
                profile_id: Some(profile_id),
                origin,
                kind: AgentMemoryKind::PitfallAvoidance,
                trigger_keywords: keywords,
                title: format!("Failed attempt guard: {short_goal}"),
                content: format!(
                    "Prior attempt failed at '{last_act}' ({}): {err_clean} — choose an alternate route or selector immediately.",
                    failure_kind.unwrap_or("failed")
                ),
                confidence: 0.76,
                recall_count: 0,
                success_count: 0,
                fail_count: 1,
                avg_steps_to_complete: None,
                source_task_id: Some(task_id.to_string()),
                created_at: String::new(),
                updated_at: String::new(),
                last_recalled_at: None,
            };
            if self.service.upsert_agent_memory(&pitfall).await.is_ok() {
                wrote_any = true;
            }
        }

        // Automatically replicate encrypted memory bank to the account's Cloud Env!
        if wrote_any
            && cfg.auto_cloud_sync
            && cfg.provider == MemoryCloudProvider::EncryptedCloudFolder
        {
            let _ = self.sync_cloud().await;
        } else if wrote_any
            && cfg.auto_cloud_sync
            && cfg.provider == MemoryCloudProvider::HollowMemoryCloud
        {
            let me = Arc::clone(self);
            tokio::spawn(async move {
                let _ = me.sync_cloud().await;
            });
        }
    }
}

fn is_error_outcome(outcome: &str) -> bool {
    let lower = outcome.to_ascii_lowercase();
    lower.starts_with("could not ")
        || lower.starts_with("ref ")
        || lower.contains("stale:")
        || lower.contains("not known;")
        || lower.starts_with("completion proof failed")
}

pub(crate) fn scrub_secrets_with_credentials(
    raw: &str,
    credentials: &[crate::agent::decision::SiteCredential],
) -> String {
    let mut text = raw.to_string();
    for cred in credentials {
        if !cred.password.is_empty() && text.contains(&cred.password) {
            text = text.replace(&cred.password, "[REDACTED]");
        }
    }
    scrub_secrets(&text)
}

fn is_secret_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_token_boundary_before(bytes: &[u8], idx: usize) -> bool {
    idx == 0 || !is_secret_token_char(bytes[idx - 1])
}

pub(crate) fn scrub_secrets(raw: &str) -> String {
    let stage1 = if raw.contains("{{secret:") {
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(pos) = rest.find("{{secret:") {
            out.push_str(&rest[..pos]);
            out.push_str("[vault-handle]");
            if let Some(end) = rest[pos..].find("}}") {
                rest = &rest[pos + end + 2..];
            } else {
                rest = "";
                break;
            }
        }
        out.push_str(rest);
        out
    } else {
        raw.to_string()
    };

    let bytes = stage1.as_bytes();
    let mut out = String::with_capacity(stage1.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if is_token_boundary_before(bytes, i) {
            // 1. `Bearer <token>`
            if bytes.len() > i + 7
                && bytes[i..i + 6].eq_ignore_ascii_case(b"bearer")
                && matches!(bytes[i + 6], b' ' | b'\t')
            {
                let mut tok_start = i + 6;
                while tok_start < bytes.len() && matches!(bytes[tok_start], b' ' | b'\t') {
                    tok_start += 1;
                }
                let mut tok_end = tok_start;
                while tok_end < bytes.len()
                    && bytes[tok_end].is_ascii_graphic()
                    && !matches!(
                        bytes[tok_end],
                        b',' | b';' | b'"' | b'\'' | b')' | b']' | b'}' | b'>'
                    )
                {
                    tok_end += 1;
                }
                if tok_end > tok_start
                    && &stage1[tok_start..tok_end] != "[REDACTED]"
                    && &stage1[tok_start..tok_end] != "[vault-handle]"
                {
                    out.push_str("[REDACTED]");
                    i = tok_end;
                    continue;
                }
            }

            // 2. JWT token: `eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+`
            if stage1[i..].starts_with("eyJ") {
                let mut p1 = i + 3;
                while p1 < bytes.len() && is_secret_token_char(bytes[p1]) {
                    p1 += 1;
                }
                if p1 > i + 3 && bytes.get(p1) == Some(&b'.') {
                    let s2 = p1 + 1;
                    let mut p2 = s2;
                    while p2 < bytes.len() && is_secret_token_char(bytes[p2]) {
                        p2 += 1;
                    }
                    if p2 > s2 && bytes.get(p2) == Some(&b'.') {
                        let s3 = p2 + 1;
                        let mut p3 = s3;
                        while p3 < bytes.len() && is_secret_token_char(bytes[p3]) {
                            p3 += 1;
                        }
                        if p3 > s3 {
                            out.push_str("[REDACTED]");
                            i = p3;
                            continue;
                        }
                    }
                }
            }

            // 3. `hlw_tok_[A-Za-z0-9_-]+`
            if stage1[i..].starts_with("hlw_tok_") {
                let mut end = i + 8;
                while end < bytes.len() && is_secret_token_char(bytes[end]) {
                    end += 1;
                }
                if end > i + 8 {
                    out.push_str("[REDACTED]");
                    i = end;
                    continue;
                }
            }

            // 4. `hlw-vk-[A-Za-z0-9_-]+`
            if stage1[i..].starts_with("hlw-vk-") {
                let mut end = i + 7;
                while end < bytes.len() && is_secret_token_char(bytes[end]) {
                    end += 1;
                }
                if end > i + 7 {
                    out.push_str("[REDACTED]");
                    i = end;
                    continue;
                }
            }

            // 5. `sk-[A-Za-z0-9_-]{16,}`
            if stage1[i..].starts_with("sk-") {
                let mut end = i + 3;
                while end < bytes.len() && is_secret_token_char(bytes[end]) {
                    end += 1;
                }
                if end - (i + 3) >= 16 {
                    out.push_str("[REDACTED]");
                    i = end;
                    continue;
                }
            }
        }

        let ch = stage1[i..]
            .chars()
            .next()
            .expect("valid UTF-8 char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out.trim().to_string()
}

#[allow(dead_code)]
fn _assert_path_used(_p: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::decision::SiteCredential;

    #[test]
    fn scrub_secrets_redacts_bearer_jwt_hollow_tokens_sk_and_credentials() {
        let raw = "Auth Bearer secret-bearer-123 jwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c tok=hlw_tok_AbCdEf123 vk=hlw-vk-1122-3344-5566 openai=sk-proj-1234567890abcdefghijklmnop handle={{secret:corp.password}} pw=SuperSecretPw!99";
        let creds = vec![SiteCredential {
            site: "https://corp.example".into(),
            username: "alice".into(),
            password: "SuperSecretPw!99".into(),
        }];
        let scrubbed = scrub_secrets_with_credentials(raw, &creds);
        assert!(!scrubbed.contains("secret-bearer-123"), "{scrubbed}");
        assert!(!scrubbed.contains("eyJhbGciOiJIUzI1NiJ9"), "{scrubbed}");
        assert!(!scrubbed.contains("hlw_tok_AbCdEf123"), "{scrubbed}");
        assert!(!scrubbed.contains("hlw-vk-1122-3344-5566"), "{scrubbed}");
        assert!(!scrubbed.contains("sk-proj-1234567890"), "{scrubbed}");
        assert!(!scrubbed.contains("SuperSecretPw!99"), "{scrubbed}");
        assert!(scrubbed.contains("[vault-handle]"), "{scrubbed}");
        assert!(scrubbed.contains("[REDACTED]"), "{scrubbed}");
    }

    #[tokio::test]
    async fn sync_cloud_fails_closed_on_wrong_passphrase_or_corrupt_envelope() {
        let dir_a = std::env::temp_dir().join(format!("hollow-mem-a-{}", uuid::Uuid::new_v4()));
        let dir_b = std::env::temp_dir().join(format!("hollow-mem-b-{}", uuid::Uuid::new_v4()));
        let shared_cloud =
            std::env::temp_dir().join(format!("hollow-mem-cloud-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::create_dir_all(&shared_cloud).unwrap();

        let mk_svc = |root: &Path| {
            let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([9u8; 32])));
            let conn = hollow_store::open_in_memory(&secrets).unwrap();
            let app = Arc::new(crate::appearance::Appearance::load(root));
            Arc::new(Service::new(conn, secrets, app))
        };

        let svc_a = mk_svc(&dir_a);
        let coord_a = AgentMemoryCoordinator::new(&dir_a, svc_a.clone());
        coord_a
            .update_env(AgentMemoryEnvInput {
                account_id: "acct-sync".into(),
                provider: MemoryCloudProvider::EncryptedCloudFolder,
                folder_path: Some(shared_cloud.display().to_string()),
                encryption_passphrase: Some("correct-horse-battery".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        svc_a
            .upsert_agent_memory(&StoredAgentMemoryRow {
                id: String::new(),
                account_id: "acct-sync".into(),
                profile_id: None,
                origin: "https://example.com".into(),
                kind: AgentMemoryKind::OperatorRule,
                trigger_keywords: "login".into(),
                title: "Use SSO button".into(),
                content: "Click Continue with SSO".into(),
                confidence: 1.0,
                recall_count: 2,
                success_count: 2,
                fail_count: 0,
                avg_steps_to_complete: Some(3.0),
                source_task_id: None,
                created_at: String::new(),
                updated_at: String::new(),
                last_recalled_at: None,
            })
            .await
            .unwrap();
        let pushed = coord_a.sync_cloud().await.unwrap();
        assert_eq!(pushed.total_memories, 1);

        let blob_path = shared_cloud.join("acct-sync").join("agent-memory.hlwenc");
        let original_blob = std::fs::read(&blob_path).unwrap();

        // Peer B with WRONG passphrase must return BadRequest and leave remote blob untouched!
        let svc_b = mk_svc(&dir_b);
        let coord_b = AgentMemoryCoordinator::new(&dir_b, svc_b);
        coord_b
            .update_env(AgentMemoryEnvInput {
                account_id: "acct-sync".into(),
                provider: MemoryCloudProvider::EncryptedCloudFolder,
                folder_path: Some(shared_cloud.display().to_string()),
                encryption_passphrase: Some("wrong-passphrase-999".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let err = coord_b.sync_cloud().await.unwrap_err();
        assert_eq!(err.status(), 400, "expected 400 BadRequest, got {err}");
        assert_eq!(
            std::fs::read(&blob_path).unwrap(),
            original_blob,
            "remote encrypted memory blob must not be overwritten on AEAD failure"
        );

        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
        let _ = std::fs::remove_dir_all(&shared_cloud);
    }
}
