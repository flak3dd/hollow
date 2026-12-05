//! Optional Zero-Knowledge Encrypted Cloud Sync & Dedicated Vault (`CloudSyncCoordinator`).
//!
//! # Security Architecture
//!
//! 1. **Zero-Knowledge Client-Side Encryption (`XChaCha20-Poly1305`):**
//!    All agent playbooks, selector self-heals, workspaces, origin trust, schedules,
//!    profile specs, re-wrapped `@vault` secrets, and WAF-stripped session cookies
//!    are encrypted locally before leaving the process. Neither Hollow's hosted
//!    vault server nor an S3/R2 storage provider ever receives the user's
//!    Vault Secret Key (`hlw-vk-...`), passphrase, or plaintext records.
//! 2. **AEAD Tenant & Revision Binding:**
//!    Every ciphertext envelope binds `hollow-cloud-v1|{tenant_id}|snapshot|rev:{revision}`
//!    as AEAD Additional Authenticated Data (AAD), preventing cross-tenant blob
//!    swaps or metadata tampering.
//! 3. **Zero Cloud Lock-In (3 Pluggable Backends):**
//!    - `hollow_cloud`: Dedicated per-user Hollow Cloud Vault REST service
//!    - `s3_compatible`: Bring-your-own Cloudflare R2 / AWS S3 / MinIO / B2 via pure-Rust SigV4
//!    - `local_folder`: Encrypted folder sync (iCloud Drive, Tailscale Drive, Syncthing, NAS)
//! 4. **Distributed Active-Profile Lease Guard:**
//!    Prevents split-brain / impossible-travel detection by warning or blocking
//!    concurrent launches of the same synced profile across two machines.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hollow_core::{Cookie, GeoIdentity, Profile, ProfileId, ProxyConfig};
use hollow_store::{
    derive_cloud_vault_keys, generate_vault_secret_key, hmac_sha256, hmac_sha256_hex, now_rfc3339,
    sha256_hex, MasterKey, ProfileOriginTrustRow, SealedVaultMaterial, SecretBox,
    StoredPlaybookRow, StoredScheduleRow, StoredTaskWorkspaceRow, VaultSecretRecord,
    DEFAULT_KDF_ITERATIONS,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tokio::sync::Mutex;
use zeroize::Zeroize;

use crate::service::{ActionableDetail, ApiError, Service};

pub const CLOUD_LEASE_CONFLICT_CODE: &str = "cloud_lease_conflict";
pub const DEFAULT_HOLLOW_CLOUD_ENDPOINT: &str = "https://vault.hollowbrowser.com";
const DEFAULT_LEASE_TTL_SECS: i64 = 900; // 15 minutes

/// Returns `true` for IP-bound WAF / bot-clearance cookies that must never be
/// replayed across machines or different egress IPs.
pub fn is_stale_waf_cookie_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "cf_clearance"
            | "__cf_bm"
            | "_cfuvid"
            | "_abck"
            | "bm_sz"
            | "ak_bmsc"
            | "datadome"
            | "reese84"
    ) || lower.starts_with("cf_chl_")
        || lower.starts_with("kp_uid")
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CloudSyncProvider {
    #[default]
    HollowCloud,
    S3Compatible,
    LocalFolder,
}

impl CloudSyncProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HollowCloud => "hollow_cloud",
            Self::S3Compatible => "s3_compatible",
            Self::LocalFolder => "local_folder",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CloudSyncScopes {
    #[serde(default = "default_true")]
    pub playbooks: bool,
    #[serde(default = "default_true")]
    pub workspaces_and_trust: bool,
    #[serde(default = "default_true")]
    pub schedules: bool,
    #[serde(default = "default_true")]
    pub profiles_and_routes: bool,
    #[serde(default = "default_true")]
    pub vault_secrets: bool,
    #[serde(default = "default_true")]
    pub agent_memories: bool,
    #[serde(default)]
    pub clean_cookies: bool,
}

fn default_true() -> bool {
    true
}

impl Default for CloudSyncScopes {
    fn default() -> Self {
        Self {
            playbooks: true,
            workspaces_and_trust: true,
            schedules: true,
            profiles_and_routes: true,
            vault_secrets: true,
            agent_memories: true,
            clean_cookies: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CloudSyncCounts {
    pub profiles: usize,
    pub proxies: usize,
    pub identities: usize,
    pub vault_secrets: usize,
    pub playbooks: usize,
    pub workspaces: usize,
    pub origin_trust: usize,
    pub schedules: usize,
    #[serde(default)]
    pub agent_memories: usize,
    pub cookie_jars: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SyncedVaultEntry {
    pub record: VaultSecretRecord,
    pub material: SealedVaultMaterial,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SyncedCookieJar {
    pub profile_id: ProfileId,
    pub cookies: Vec<Cookie>,
}

/// Plaintext structured agent & profile bundle that exists ONLY in volatile RAM
/// immediately prior to `XChaCha20-Poly1305` sealing or immediately after opening.
#[derive(Debug, Serialize, Deserialize)]
pub struct CloudVaultPayload {
    pub schema_version: u32,
    pub exported_at: String,
    pub identities: Vec<GeoIdentity>,
    pub proxies: Vec<ProxyConfig>,
    pub profiles: Vec<Profile>,
    pub vault_secrets: Vec<SyncedVaultEntry>,
    pub playbooks: Vec<StoredPlaybookRow>,
    pub workspaces: Vec<StoredTaskWorkspaceRow>,
    pub origin_trust: Vec<ProfileOriginTrustRow>,
    pub schedules: Vec<StoredScheduleRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_memories: Vec<serde_json::Value>,
    pub staged_cookies: Vec<SyncedCookieJar>,
}

impl CloudVaultPayload {
    pub fn counts(&self) -> CloudSyncCounts {
        CloudSyncCounts {
            profiles: self.profiles.len(),
            proxies: self.proxies.len(),
            identities: self.identities.len(),
            vault_secrets: self.vault_secrets.len(),
            playbooks: self.playbooks.len(),
            workspaces: self.workspaces.len(),
            origin_trust: self.origin_trust.len(),
            schedules: self.schedules.len(),
            agent_memories: self.agent_memories.len(),
            cookie_jars: self.staged_cookies.len(),
        }
    }
}

/// Wire envelope stored on Hollow Cloud, S3/R2, or encrypted local folder.
/// Contains zero plaintext customer data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedCloudEnvelope {
    pub format: String,
    pub tenant_id: String,
    pub revision: u64,
    pub pushed_at: String,
    pub device_id: String,
    pub payload_sha256: String,
    pub ciphertext: String,
}

/// Distributed active-profile lease stored under `{tenant}/leases/{profile_id}.json`.
/// `sealed_device_name` is encrypted under the user's E2EE key and `mac` authenticates
/// the lease under `lease_mac_key`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedProfileLease {
    pub profile_id: String,
    pub device_id: String,
    pub sealed_device_name: String,
    pub acquired_at: String,
    pub expires_at: String,
    pub mac: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CloudLeaseView {
    pub profile_id: String,
    pub device_id: String,
    pub device_name: String,
    pub is_this_device: bool,
    pub acquired_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct GeneratedVaultKeyView {
    pub secret_key: String,
}

/// Write-only command-sealing grant minted during QR pairing when Cloud Vault is
/// configured (`include_mailbox_grant = true`). Uses a domain-separated key
/// (`HMAC-SHA256(lease_mac_key, "hollow-mailbox-v1|<tenant_id>")`) that can
/// ONLY seal/open `hollow-mailbox-v1` command & receipt envelopes and can NEVER
/// decrypt `snapshot.hlwenc` `@vault` secrets or session cookies.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CompanionMailboxGrant {
    pub format: String,
    pub provider: CloudSyncProvider,
    pub tenant_id: String,
    pub endpoint_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3_bucket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s3_region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_folder_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_token: Option<String>,
    pub target_node_id: String,
    pub mailbox_key_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EncryptedMailboxEnvelope {
    pub format: String,
    pub tenant_id: String,
    pub target_node: String,
    pub action_id: String,
    pub created_at: String,
    pub expires_at: String,
    pub sender_device: String,
    pub payload_sha256: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedMailboxIndex {
    pub format: String,
    pub tenant_id: String,
    pub target_node: String,
    pub updated_at: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EncryptedMailboxReceipt {
    pub format: String,
    pub tenant_id: String,
    pub action_id: String,
    pub recorded_at: String,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MailboxEnqueueRequest {
    /// Target `node_id` (e.g. `"node_a1b2c3d4e5f6"`) or `"any"` for whichever
    /// paired node wakes up first.
    #[serde(default)]
    pub target_node: Option<String>,
    #[serde(default)]
    pub sender_device: Option<String>,
    /// Message lifetime in seconds (default 7 days, clamped `60..=2_592_000`).
    #[serde(default)]
    pub ttl_seconds: Option<i64>,
    pub action: crate::companion_sync::QueuedActionEnvelope,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MailboxEnqueueResult {
    pub tenant_id: String,
    pub target_node: String,
    pub action_id: String,
    pub expires_at: String,
    pub encrypted_bytes: usize,
}

/// Write-only configuration input for `PUT /cloud-sync/config`.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct CloudSyncConfigInput {
    pub enabled: bool,
    #[serde(default)]
    pub provider: CloudSyncProvider,
    pub tenant_id: String,
    #[serde(default)]
    pub device_name: Option<String>,
    /// Optional custom Hollow Cloud or S3 endpoint URL.
    #[serde(default)]
    pub endpoint_url: Option<String>,
    /// Write-only Hollow Cloud account bearer token. Omit to preserve stored token.
    #[serde(default)]
    pub account_token: Option<String>,
    /// S3 / Cloudflare R2 bucket name (`s3_compatible` provider).
    #[serde(default)]
    pub s3_bucket: Option<String>,
    /// S3 region (`auto` for Cloudflare R2, `us-east-1`, etc.).
    #[serde(default)]
    pub s3_region: Option<String>,
    /// S3 / R2 Access Key ID.
    #[serde(default)]
    pub s3_access_key_id: Option<String>,
    /// Write-only S3 / R2 Secret Access Key. Omit to preserve stored secret.
    #[serde(default)]
    pub s3_secret_access_key: Option<String>,
    /// Local / iCloud / NAS folder path (`local_folder` provider).
    #[serde(default)]
    pub local_folder_path: Option<String>,
    /// Write-only `hlw-vk-...` Vault Secret Key. Required on initial key setup or rotation.
    #[serde(default)]
    pub vault_secret_key: Option<String>,
    /// Write-only user passphrase (>= 8 chars). Required alongside `vault_secret_key`.
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default)]
    pub scopes: CloudSyncScopes,
    #[serde(default = "default_true")]
    pub enforce_lease_lock: bool,
    #[serde(default)]
    pub auto_sync_on_stop: bool,
}

/// Secret-free read view returned by `GET /cloud-sync/status`.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct CloudSyncStatusView {
    pub configured: bool,
    pub enabled: bool,
    pub provider: CloudSyncProvider,
    pub tenant_id: String,
    pub device_id: String,
    pub device_name: String,
    pub endpoint_url: String,
    pub s3_bucket: Option<String>,
    pub s3_region: Option<String>,
    pub s3_access_key_id: Option<String>,
    pub local_folder_path: Option<String>,
    pub has_encryption_key: bool,
    pub has_account_token: bool,
    pub has_s3_secret_key: bool,
    pub scopes: CloudSyncScopes,
    pub enforce_lease_lock: bool,
    pub auto_sync_on_stop: bool,
    pub last_synced_at: Option<String>,
    pub last_revision: u64,
    pub last_snapshot_bytes: Option<usize>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct CloudSyncRunResult {
    pub direction: String,
    pub revision: u64,
    pub encrypted_bytes: usize,
    pub payload_sha256: String,
    pub synced_at: String,
    pub counts: CloudSyncCounts,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredCloudSyncFile {
    pub enabled: bool,
    pub provider: CloudSyncProvider,
    pub tenant_id: String,
    pub device_id: String,
    pub device_name: String,
    pub endpoint_url: String,
    pub s3_bucket: Option<String>,
    pub s3_region: Option<String>,
    pub s3_access_key_id: Option<String>,
    pub local_folder_path: Option<String>,
    pub sealed_master_key_hex: Option<String>,
    pub sealed_lease_mac_hex: Option<String>,
    pub sealed_account_token: Option<String>,
    pub sealed_s3_secret_key: Option<String>,
    pub scopes: CloudSyncScopes,
    pub enforce_lease_lock: bool,
    pub auto_sync_on_stop: bool,
    pub last_synced_at: Option<String>,
    pub last_revision: u64,
    pub last_snapshot_bytes: Option<usize>,
    pub last_error: Option<String>,
}

impl Default for StoredCloudSyncFile {
    fn default() -> Self {
        let host = std::env::var("HOSTNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Mac".into());
        Self {
            enabled: false,
            provider: CloudSyncProvider::HollowCloud,
            tenant_id: String::new(),
            device_id: uuid::Uuid::new_v4().to_string(),
            device_name: host,
            endpoint_url: DEFAULT_HOLLOW_CLOUD_ENDPOINT.to_string(),
            s3_bucket: None,
            s3_region: Some("auto".into()),
            s3_access_key_id: None,
            local_folder_path: None,
            sealed_master_key_hex: None,
            sealed_lease_mac_hex: None,
            sealed_account_token: None,
            sealed_s3_secret_key: None,
            scopes: CloudSyncScopes::default(),
            enforce_lease_lock: true,
            auto_sync_on_stop: false,
            last_synced_at: None,
            last_revision: 0,
            last_snapshot_bytes: None,
            last_error: None,
        }
    }
}

impl StoredCloudSyncFile {
    fn view(&self) -> CloudSyncStatusView {
        CloudSyncStatusView {
            configured: !self.tenant_id.is_empty() && self.sealed_master_key_hex.is_some(),
            enabled: self.enabled,
            provider: self.provider,
            tenant_id: self.tenant_id.clone(),
            device_id: self.device_id.clone(),
            device_name: self.device_name.clone(),
            endpoint_url: self.endpoint_url.clone(),
            s3_bucket: self.s3_bucket.clone(),
            s3_region: self.s3_region.clone(),
            s3_access_key_id: self.s3_access_key_id.clone(),
            local_folder_path: self.local_folder_path.clone(),
            has_encryption_key: self.sealed_master_key_hex.is_some(),
            has_account_token: self.sealed_account_token.is_some(),
            has_s3_secret_key: self.sealed_s3_secret_key.is_some(),
            scopes: self.scopes.clone(),
            enforce_lease_lock: self.enforce_lease_lock,
            auto_sync_on_stop: self.auto_sync_on_stop,
            last_synced_at: self.last_synced_at.clone(),
            last_revision: self.last_revision,
            last_snapshot_bytes: self.last_snapshot_bytes,
            last_error: self.last_error.clone(),
        }
    }
}

pub struct CloudSyncCoordinator {
    service: Arc<Service>,
    data_root: PathBuf,
    lock: Mutex<()>,
    kdf_iterations: u32,
}

impl CloudSyncCoordinator {
    pub fn new(service: Arc<Service>, data_root: PathBuf) -> Self {
        Self {
            service,
            data_root,
            lock: Mutex::new(()),
            kdf_iterations: DEFAULT_KDF_ITERATIONS,
        }
    }

    #[cfg(test)]
    pub fn new_for_test(service: Arc<Service>, data_root: PathBuf) -> Self {
        Self {
            service,
            data_root,
            lock: Mutex::new(()),
            kdf_iterations: 1_200,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.data_root.join("cloud-sync.json")
    }

    fn load_stored(&self) -> StoredCloudSyncFile {
        let path = self.config_path();
        let mut stored = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<StoredCloudSyncFile>(&raw).ok())
            .unwrap_or_default();
        // Keep `device_id` unified with `<data_root>/node.json` (`§3.3`).
        let node_path = self.data_root.join("node.json");
        if let Ok(raw_node) = std::fs::read_to_string(&node_path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_node) {
                if let Some(nid) = val
                    .get("node_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    stored.device_id = nid.to_string();
                }
            }
        }
        stored
    }

    fn save_stored(&self, cfg: &StoredCloudSyncFile) -> Result<(), ApiError> {
        std::fs::create_dir_all(&self.data_root)
            .map_err(|e| ApiError::Internal(format!("create data_root failed: {e}")))?;
        let path = self.config_path();
        let tmp = self.data_root.join("cloud-sync.json.tmp");
        let raw = serde_json::to_string_pretty(cfg)
            .map_err(|e| ApiError::Internal(format!("serialize cloud-sync.json: {e}")))?;
        std::fs::write(&tmp, raw)
            .map_err(|e| ApiError::Internal(format!("write cloud-sync.json.tmp: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &path)
            .map_err(|e| ApiError::Internal(format!("rename cloud-sync.json: {e}")))?;
        Ok(())
    }

    pub fn generate_secret_key(&self) -> GeneratedVaultKeyView {
        GeneratedVaultKeyView {
            secret_key: generate_vault_secret_key(),
        }
    }

    pub async fn status(&self) -> CloudSyncStatusView {
        let _g = self.lock.lock().await;
        self.load_stored().view()
    }

    pub async fn disconnect(&self) -> Result<CloudSyncStatusView, ApiError> {
        let _g = self.lock.lock().await;
        let path = self.config_path();
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        Ok(StoredCloudSyncFile::default().view())
    }

    pub async fn update_config(
        &self,
        input: CloudSyncConfigInput,
    ) -> Result<CloudSyncStatusView, ApiError> {
        let _g = self.lock.lock().await;
        let mut cur = self.load_stored();

        let tenant = validate_tenant_slug(&input.tenant_id)?;
        let tenant_changed = !cur.tenant_id.is_empty() && cur.tenant_id != tenant;
        cur.tenant_id = tenant.clone();
        cur.enabled = input.enabled;
        cur.provider = input.provider;
        cur.scopes = input.scopes;
        cur.enforce_lease_lock = input.enforce_lease_lock;
        cur.auto_sync_on_stop = input.auto_sync_on_stop;

        if let Some(name) = input
            .device_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cur.device_name = name.to_string();
        }

        if let Some(ep) = input
            .endpoint_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cur.endpoint_url = ep.trim_end_matches('/').to_string();
        } else if cur.endpoint_url.is_empty() {
            cur.endpoint_url = DEFAULT_HOLLOW_CLOUD_ENDPOINT.to_string();
        }

        cur.s3_bucket = input
            .s3_bucket
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        cur.s3_region = input
            .s3_region
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| Some("auto".into()));
        cur.s3_access_key_id = input
            .s3_access_key_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        cur.local_folder_path = input
            .local_folder_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        if let Some(tok) = input
            .account_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cur.sealed_account_token = Some(
                self.service
                    .seal_local_secret("cloud-sync:account_token", tok)?,
            );
        }
        if let Some(s3_sec) = input
            .s3_secret_access_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cur.sealed_s3_secret_key = Some(
                self.service
                    .seal_local_secret("cloud-sync:s3_secret_key", s3_sec)?,
            );
        }

        let sk_opt = input
            .vault_secret_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let pw_opt = input.passphrase.as_deref().filter(|s| !s.is_empty());

        match (sk_opt, pw_opt) {
            (Some(sk), Some(pw)) => {
                let (master, mut lease_mac) =
                    derive_cloud_vault_keys(&tenant, sk, pw, self.kdf_iterations)
                        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
                let mut mk_hex = master.to_hex();
                let mut mac_hex = hex_bytes(&lease_mac);
                cur.sealed_master_key_hex = Some(
                    self.service
                        .seal_local_secret("cloud-sync:master_key", &mk_hex)?,
                );
                cur.sealed_lease_mac_hex = Some(
                    self.service
                        .seal_local_secret("cloud-sync:lease_mac", &mac_hex)?,
                );
                mk_hex.zeroize();
                mac_hex.zeroize();
                lease_mac.zeroize();
            }
            (None, None) => {
                if tenant_changed || cur.sealed_master_key_hex.is_none() {
                    return Err(ApiError::BadRequest(
                        "Provide both Vault Secret Key (hlw-vk-...) and Passphrase to initialize zero-knowledge encryption.".into(),
                    ));
                }
            }
            _ => {
                return Err(ApiError::BadRequest(
                    "Both Vault Secret Key and Passphrase must be supplied together when setting or rotating encryption keys.".into(),
                ));
            }
        }

        match cur.provider {
            CloudSyncProvider::HollowCloud => {
                if cur.endpoint_url.trim().is_empty() {
                    return Err(ApiError::BadRequest(
                        "Hollow Cloud Vault endpoint URL is required.".into(),
                    ));
                }
            }
            CloudSyncProvider::S3Compatible => {
                if cur.s3_bucket.is_none()
                    || cur.s3_access_key_id.is_none()
                    || cur.sealed_s3_secret_key.is_none()
                {
                    return Err(ApiError::BadRequest(
                        "S3 / R2 bucket, Access Key ID, and Secret Access Key are required for s3_compatible mode.".into(),
                    ));
                }
            }
            CloudSyncProvider::LocalFolder => {
                if cur.local_folder_path.is_none() {
                    return Err(ApiError::BadRequest(
                        "A target directory path is required for local_folder mode.".into(),
                    ));
                }
            }
        }

        cur.last_error = None;
        self.save_stored(&cur)?;
        Ok(cur.view())
    }

    fn unlock_cloud_master_key(&self, cfg: &StoredCloudSyncFile) -> Result<MasterKey, ApiError> {
        let sealed_mk = cfg.sealed_master_key_hex.as_deref().ok_or_else(|| {
            ApiError::BadRequest("Cloud Vault zero-knowledge key is not configured yet.".into())
        })?;
        let mut mk_hex = self
            .service
            .open_local_secret("cloud-sync:master_key", sealed_mk)?;
        let master = MasterKey::from_hex(&mk_hex)
            .map_err(|e| ApiError::Internal(format!("corrupt cloud master key: {e}")))?;
        mk_hex.zeroize();
        Ok(master)
    }

    fn unlock_keys(&self, cfg: &StoredCloudSyncFile) -> Result<(SecretBox, [u8; 32]), ApiError> {
        let master = self.unlock_cloud_master_key(cfg)?;
        let sealed_mac = cfg.sealed_lease_mac_hex.as_deref().ok_or_else(|| {
            ApiError::BadRequest("Cloud Vault lease authentication key is missing.".into())
        })?;
        let mut mac_hex = self
            .service
            .open_local_secret("cloud-sync:lease_mac", sealed_mac)?;
        let mac_vec = decode_hex(&mac_hex)
            .map_err(|e| ApiError::Internal(format!("corrupt cloud lease mac: {e}")))?;
        mac_hex.zeroize();
        let mac_arr: [u8; 32] = mac_vec
            .try_into()
            .map_err(|_| ApiError::Internal("bad lease mac length".into()))?;
        Ok((SecretBox::new(&master), mac_arr))
    }

    /// Snapshots local structured state, encrypts client-side with `XChaCha20-Poly1305`,
    /// and uploads the opaque envelope to the configured storage backend.
    pub async fn push(&self) -> Result<CloudSyncRunResult, ApiError> {
        let _g = self.lock.lock().await;
        let mut cfg = self.load_stored();
        if cfg.tenant_id.is_empty() {
            return Err(ApiError::BadRequest(
                "Configure Cloud Vault before pushing.".into(),
            ));
        }
        let (e2ee_box, _) = self.unlock_keys(&cfg)?;

        // Check remote revision first so we monotonically advance above any peer Mac.
        let remote_rev = match self.read_remote_object(&cfg, "snapshot.hlwenc").await {
            Ok(Some(bytes)) => serde_json::from_slice::<EncryptedCloudEnvelope>(&bytes)
                .map(|env| env.revision)
                .unwrap_or(cfg.last_revision),
            Ok(None) => cfg.last_revision,
            Err(e) => {
                cfg.last_error = Some(e.sentence());
                let _ = self.save_stored(&cfg);
                return Err(e);
            }
        };
        let next_rev = cfg.last_revision.max(remote_rev).saturating_add(1);

        let bundle = self.service.export_cloud_vault_bundle(&cfg.scopes).await?;
        let counts = bundle.counts();
        let mut plaintext_json = serde_json::to_string(&bundle)
            .map_err(|e| ApiError::Internal(format!("serialize cloud bundle: {e}")))?;
        drop(bundle);

        let payload_sha256 = sha256_hex(plaintext_json.as_bytes());
        let aad = snapshot_aad(&cfg.tenant_id, next_rev);
        let ciphertext = e2ee_box
            .seal(&aad, &plaintext_json)
            .map_err(|e| ApiError::Internal(format!("encrypt cloud bundle: {e}")))?;
        plaintext_json.zeroize();

        let pushed_at = now_rfc3339();
        let envelope = EncryptedCloudEnvelope {
            format: "hollow-cloud-vault-v1".into(),
            tenant_id: cfg.tenant_id.clone(),
            revision: next_rev,
            pushed_at: pushed_at.clone(),
            device_id: cfg.device_id.clone(),
            payload_sha256: payload_sha256.clone(),
            ciphertext,
        };
        let wire_bytes = serde_json::to_vec_pretty(&envelope)
            .map_err(|e| ApiError::Internal(format!("encode cloud envelope: {e}")))?;
        let encrypted_bytes = wire_bytes.len();

        if let Err(e) = self
            .write_remote_object(&cfg, "snapshot.hlwenc", &wire_bytes)
            .await
        {
            cfg.last_error = Some(e.sentence());
            let _ = self.save_stored(&cfg);
            return Err(e);
        }

        cfg.last_synced_at = Some(pushed_at.clone());
        cfg.last_revision = next_rev;
        cfg.last_snapshot_bytes = Some(encrypted_bytes);
        cfg.last_error = None;
        self.save_stored(&cfg)?;

        Ok(CloudSyncRunResult {
            direction: "push".into(),
            revision: next_rev,
            encrypted_bytes,
            payload_sha256,
            synced_at: pushed_at,
            counts,
        })
    }

    /// Downloads the encrypted envelope, verifies Poly1305 AAD (`tenant_id` + `revision`),
    /// decrypts in RAM, and imports into local `hollow.db` (re-sealing secrets locally).
    pub async fn pull(&self) -> Result<CloudSyncRunResult, ApiError> {
        let _g = self.lock.lock().await;
        let mut cfg = self.load_stored();
        if cfg.tenant_id.is_empty() {
            return Err(ApiError::BadRequest(
                "Configure Cloud Vault before pulling.".into(),
            ));
        }
        let (e2ee_box, _) = self.unlock_keys(&cfg)?;

        let Some(wire_bytes) = self.read_remote_object(&cfg, "snapshot.hlwenc").await? else {
            return Err(ApiError::NotFound(
                "No encrypted snapshot exists in this Cloud Vault yet — run Push from your primary Mac first.".into(),
            ));
        };
        let encrypted_bytes = wire_bytes.len();
        let envelope: EncryptedCloudEnvelope = serde_json::from_slice(&wire_bytes)
            .map_err(|e| ApiError::BadRequest(format!("malformed cloud envelope: {e}")))?;

        if envelope.format != "hollow-cloud-vault-v1" {
            return Err(ApiError::BadRequest(format!(
                "unsupported cloud envelope format: {}",
                envelope.format
            )));
        }
        if envelope.tenant_id != cfg.tenant_id {
            return Err(ApiError::BadRequest(format!(
                "tenant mismatch on encrypted envelope: expected '{}', got '{}'",
                cfg.tenant_id, envelope.tenant_id
            )));
        }

        let aad = snapshot_aad(&cfg.tenant_id, envelope.revision);
        let mut plaintext_json = e2ee_box.open(&aad, &envelope.ciphertext).map_err(|_| {
            ApiError::BadRequest(
                "Zero-knowledge decryption failed: Vault Secret Key or Passphrase does not match this vault, or ciphertext was tampered with.".into(),
            )
        })?;

        let actual_sha = sha256_hex(plaintext_json.as_bytes());
        if actual_sha != envelope.payload_sha256 {
            plaintext_json.zeroize();
            return Err(ApiError::BadRequest(
                "Decrypted payload SHA-256 mismatch.".into(),
            ));
        }

        let bundle: CloudVaultPayload = serde_json::from_str(&plaintext_json).map_err(|e| {
            plaintext_json.zeroize();
            ApiError::BadRequest(format!("invalid decrypted snapshot schema: {e}"))
        })?;
        plaintext_json.zeroize();

        let counts = self
            .service
            .import_cloud_vault_bundle(bundle, &cfg.scopes)
            .await?;

        let synced_at = now_rfc3339();
        cfg.last_synced_at = Some(synced_at.clone());
        cfg.last_revision = cfg.last_revision.max(envelope.revision);
        cfg.last_snapshot_bytes = Some(encrypted_bytes);
        cfg.last_error = None;
        self.save_stored(&cfg)?;

        Ok(CloudSyncRunResult {
            direction: "pull".into(),
            revision: envelope.revision,
            encrypted_bytes,
            payload_sha256: envelope.payload_sha256,
            synced_at,
            counts,
        })
    }

    // -----------------------------------------------------------------------
    // Distributed Active-Profile Lease Guard (Anti-Split-Brain)
    // -----------------------------------------------------------------------

    pub async fn acquire_launch_lease(
        &self,
        profile_id: &ProfileId,
        profile_name: &str,
    ) -> Result<(), ApiError> {
        let _g = self.lock.lock().await;
        let cfg = self.load_stored();
        if !cfg.enabled || !cfg.enforce_lease_lock || cfg.tenant_id.is_empty() {
            return Ok(());
        }
        let Ok((e2ee_box, lease_mac_key)) = self.unlock_keys(&cfg) else {
            return Ok(());
        };
        let key_path = format!("leases/{profile_id}.json");

        if let Ok(Some(existing_bytes)) = self.read_remote_object(&cfg, &key_path).await {
            if let Ok(existing) = serde_json::from_slice::<EncryptedProfileLease>(&existing_bytes) {
                if verify_lease_mac(&lease_mac_key, &cfg.tenant_id, &existing)
                    && existing.device_id != cfg.device_id
                    && !is_rfc3339_expired(&existing.expires_at)
                {
                    let peer_name = e2ee_box
                        .open(
                            &lease_name_aad(&cfg.tenant_id, &existing.profile_id),
                            &existing.sealed_device_name,
                        )
                        .unwrap_or_else(|_| format!("device {}", &existing.device_id[..8]));
                    return Err(ApiError::conflict_with_detail(
                        format!(
                            "profile '{profile_name}' is currently active on '{peer_name}' via Cloud Vault lease (until {}); stop it there first or force-release the lease in Cloud Vault to prevent split-brain session detection",
                            existing.expires_at
                        ),
                        ActionableDetail {
                            code: CLOUD_LEASE_CONFLICT_CODE.to_string(),
                            subject_id: profile_id.to_string(),
                            subject_name: profile_name.to_string(),
                        },
                    ));
                }
            }
        }

        let now = OffsetDateTime::now_utc();
        let exp = now + time::Duration::seconds(DEFAULT_LEASE_TTL_SECS);
        let fmt = &time::format_description::well_known::Rfc3339;
        let acquired_at = now.format(fmt).unwrap_or_default();
        let expires_at = exp.format(fmt).unwrap_or_default();
        let pid_str = profile_id.to_string();
        let sealed_device_name = e2ee_box
            .seal(&lease_name_aad(&cfg.tenant_id, &pid_str), &cfg.device_name)
            .map_err(|e| ApiError::Internal(format!("seal lease device: {e}")))?;
        let mac = compute_lease_mac(
            &lease_mac_key,
            &cfg.tenant_id,
            &pid_str,
            &cfg.device_id,
            &sealed_device_name,
            &expires_at,
        );
        let lease = EncryptedProfileLease {
            profile_id: pid_str,
            device_id: cfg.device_id.clone(),
            sealed_device_name,
            acquired_at,
            expires_at,
            mac,
        };
        if let Ok(raw) = serde_json::to_vec(&lease) {
            // Best-effort network write if offline, EXCEPT we already checked existing remote lease above.
            let _ = self.write_remote_object(&cfg, &key_path, &raw).await;
        }
        Ok(())
    }

    pub async fn on_profile_stopped(&self, profile_id: &ProfileId) {
        let should_auto_push = {
            let _g = self.lock.lock().await;
            let cfg = self.load_stored();
            if !cfg.enabled || cfg.tenant_id.is_empty() {
                return;
            }
            let key_path = format!("leases/{profile_id}.json");
            if let Ok(Some(existing_bytes)) = self.read_remote_object(&cfg, &key_path).await {
                if let Ok(existing) =
                    serde_json::from_slice::<EncryptedProfileLease>(&existing_bytes)
                {
                    if existing.device_id == cfg.device_id {
                        let _ = self.delete_remote_object(&cfg, &key_path).await;
                    }
                }
            }
            cfg.auto_sync_on_stop
        };
        if should_auto_push {
            let _ = self.push().await;
        }
    }

    pub async fn force_release_lease(&self, profile_id: &ProfileId) -> Result<(), ApiError> {
        let _g = self.lock.lock().await;
        let cfg = self.load_stored();
        if cfg.tenant_id.is_empty() {
            return Err(ApiError::BadRequest(
                "Cloud Vault is not configured.".into(),
            ));
        }
        let key_path = format!("leases/{profile_id}.json");
        self.delete_remote_object(&cfg, &key_path).await
    }

    pub async fn list_leases(&self) -> Result<Vec<CloudLeaseView>, ApiError> {
        let _g = self.lock.lock().await;
        let cfg = self.load_stored();
        if cfg.tenant_id.is_empty() || cfg.sealed_master_key_hex.is_none() {
            return Ok(Vec::new());
        }
        let (e2ee_box, lease_mac_key) = self.unlock_keys(&cfg)?;
        let profiles = self.service.list_profiles().await?;
        let mut out = Vec::new();
        for p in profiles {
            let key_path = format!("leases/{}.json", p.id);
            let Ok(Some(bytes)) = self.read_remote_object(&cfg, &key_path).await else {
                continue;
            };
            let Ok(lease) = serde_json::from_slice::<EncryptedProfileLease>(&bytes) else {
                continue;
            };
            if !verify_lease_mac(&lease_mac_key, &cfg.tenant_id, &lease)
                || is_rfc3339_expired(&lease.expires_at)
            {
                continue;
            }
            let device_name = e2ee_box
                .open(
                    &lease_name_aad(&cfg.tenant_id, &lease.profile_id),
                    &lease.sealed_device_name,
                )
                .unwrap_or_else(|_| "Encrypted Device".into());
            out.push(CloudLeaseView {
                profile_id: lease.profile_id,
                device_id: lease.device_id.clone(),
                device_name,
                is_this_device: lease.device_id == cfg.device_id,
                acquired_at: lease.acquired_at,
                expires_at: lease.expires_at,
            });
        }
        Ok(out)
    }

    // -----------------------------------------------------------------------
    // Zero-Knowledge `XChaCha20-Poly1305` Encrypted Node Mailbox (Phase 2)
    // -----------------------------------------------------------------------

    /// Returns `(enabled_and_ready, tenant_id)` for `/node/info` reporting.
    pub fn mailbox_summary(&self) -> (bool, Option<String>) {
        let cfg = self.load_stored();
        let ready = cfg.enabled
            && !cfg.tenant_id.is_empty()
            && cfg.sealed_master_key_hex.is_some()
            && cfg.sealed_lease_mac_hex.is_some();
        let tenant = (!cfg.tenant_id.is_empty()).then_some(cfg.tenant_id);
        (ready, tenant)
    }

    fn unlock_mailbox_box(&self, cfg: &StoredCloudSyncFile) -> Result<SecretBox, ApiError> {
        let master = self.unlock_cloud_master_key(cfg)?;
        let mbx_key = hollow_store::derive_mailbox_key(&master);
        Ok(SecretBox::new(&mbx_key))
    }

    /// Mints a domain-separated `CompanionMailboxGrant` so a paired companion can
    /// seal queued actions into `mailbox/<node_id>/` when every node is asleep,
    /// without ever receiving the vault master key that protects `@vault` secrets.
    pub fn mint_mailbox_grant(
        &self,
        target_node_id: &str,
    ) -> Result<Option<CompanionMailboxGrant>, ApiError> {
        let cfg = self.load_stored();
        if !cfg.enabled || cfg.tenant_id.is_empty() || cfg.sealed_master_key_hex.is_none() {
            return Ok(None);
        }
        let master = self.unlock_cloud_master_key(&cfg)?;
        let mbx_key = hollow_store::derive_mailbox_key(&master);
        let key_hex = mbx_key.to_hex();

        let account_token = if cfg.provider == CloudSyncProvider::HollowCloud {
            self.hollow_cloud_token(&cfg).ok().flatten()
        } else {
            None
        };

        Ok(Some(CompanionMailboxGrant {
            format: "hollow-mailbox-v1".into(),
            provider: cfg.provider,
            tenant_id: cfg.tenant_id,
            endpoint_url: cfg.endpoint_url,
            s3_bucket: cfg.s3_bucket,
            s3_region: cfg.s3_region,
            local_folder_path: cfg.local_folder_path,
            account_token,
            target_node_id: target_node_id.to_string(),
            mailbox_key_hex: key_hex,
        }))
    }

    /// Mints the exact §2.2 `mailbox=` JSON object embedded in `hollow://pair` QR links.
    pub fn mint_spec_mailbox_block(
        &self,
        meta: &crate::node::NodeMetadata,
        device_id: &str,
    ) -> Result<Option<serde_json::Value>, ApiError> {
        let cfg = self.load_stored();
        if !cfg.enabled || cfg.tenant_id.is_empty() || cfg.sealed_master_key_hex.is_none() {
            return Ok(None);
        }
        let token = match self.hollow_cloud_token(&cfg)? {
            Some(t) if !t.trim().is_empty() => t,
            _ if cfg.provider == CloudSyncProvider::LocalFolder => "local-folder".to_string(),
            _ => return Ok(None),
        };
        let master = self.unlock_cloud_master_key(&cfg)?;
        let mbx_key = hollow_store::derive_mailbox_key(&master);
        let endpoint = {
            let trimmed = cfg.endpoint_url.trim();
            if trimmed.is_empty() {
                DEFAULT_HOLLOW_CLOUD_ENDPOINT
            } else {
                trimmed
            }
        };
        let mut obj = serde_json::Map::new();
        obj.insert("v".into(), serde_json::json!(1));
        obj.insert("endpoint".into(), serde_json::json!(endpoint));
        obj.insert("tenant".into(), serde_json::json!(cfg.tenant_id));
        obj.insert("token".into(), serde_json::json!(token));
        obj.insert("key".into(), serde_json::json!(mbx_key.to_hex()));
        obj.insert("node".into(), serde_json::json!(meta.node_id));
        obj.insert("device".into(), serde_json::json!(device_id));
        if meta.always_on {
            obj.insert("always_on".into(), serde_json::json!(true));
        }
        if let Some(ref wake) = meta.wake {
            obj.insert(
                "wake".into(),
                serde_json::to_value(wake).unwrap_or_default(),
            );
        }
        Ok(Some(serde_json::Value::Object(obj)))
    }

    /// Unlocks `(tenant_id, mailbox SecretBox)` for the §2.4/§2.8 background mailbox worker.
    pub fn unlock_worker_mailbox(&self) -> Result<Option<(String, SecretBox)>, ApiError> {
        let cfg = self.load_stored();
        if !cfg.enabled || cfg.tenant_id.is_empty() || cfg.sealed_master_key_hex.is_none() {
            return Ok(None);
        }
        let box_ = self.unlock_mailbox_box(&cfg)?;
        Ok(Some((cfg.tenant_id, box_)))
    }

    pub async fn read_mailbox_raw(&self, rel_key: &str) -> Result<Option<Vec<u8>>, ApiError> {
        let cfg = self.load_stored();
        self.read_remote_object(&cfg, rel_key).await
    }

    pub async fn write_mailbox_raw(&self, rel_key: &str, body: &[u8]) -> Result<(), ApiError> {
        let cfg = self.load_stored();
        self.write_remote_object(&cfg, rel_key, body).await
    }

    pub async fn delete_mailbox_raw(&self, rel_key: &str) -> Result<(), ApiError> {
        let cfg = self.load_stored();
        self.delete_remote_object(&cfg, rel_key).await
    }

    /// Seals a queued action with `XChaCha20-Poly1305` and appends it to the
    /// target node's encrypted mailbox (`mailbox/<target_node>/`).
    pub async fn enqueue_mailbox_action(
        &self,
        req: MailboxEnqueueRequest,
    ) -> Result<MailboxEnqueueResult, ApiError> {
        let _g = self.lock.lock().await;
        let cfg = self.load_stored();
        if !cfg.enabled || cfg.tenant_id.is_empty() {
            return Err(ApiError::BadRequest(
                "Enable and configure Cloud Vault before using the Encrypted Node Mailbox.".into(),
            ));
        }
        let mbx_box = self.unlock_mailbox_box(&cfg)?;
        let target_node = sanitize_mailbox_bucket(req.target_node.as_deref().unwrap_or("any"))?;
        let action_id = sanitize_mailbox_id(&req.action.action_id)?;
        let ttl = req.ttl_seconds.unwrap_or(86_400 * 7).clamp(60, 86_400 * 30);
        let now = OffsetDateTime::now_utc();
        let fmt = &time::format_description::well_known::Rfc3339;
        let created_at = now.format(fmt).unwrap_or_else(|_| now_rfc3339());
        let expires_at = (now + time::Duration::seconds(ttl))
            .format(fmt)
            .unwrap_or_else(|_| now_rfc3339());

        let mut plaintext = serde_json::to_string(&req.action)
            .map_err(|e| ApiError::BadRequest(format!("serialize mailbox action: {e}")))?;
        let payload_sha256 = sha256_hex(plaintext.as_bytes());
        let aad = mailbox_cmd_aad(&cfg.tenant_id, &target_node, &action_id);
        let ciphertext = mbx_box
            .seal(&aad, &plaintext)
            .map_err(|e| ApiError::Internal(format!("seal mailbox action: {e}")))?;
        plaintext.zeroize();

        let env = EncryptedMailboxEnvelope {
            format: "hollow-mailbox-v1".into(),
            tenant_id: cfg.tenant_id.clone(),
            target_node: target_node.clone(),
            action_id: action_id.clone(),
            created_at,
            expires_at: expires_at.clone(),
            sender_device: req
                .sender_device
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| cfg.device_name.clone()),
            payload_sha256,
            ciphertext,
        };
        let env_bytes = serde_json::to_vec_pretty(&env)
            .map_err(|e| ApiError::Internal(format!("encode mailbox envelope: {e}")))?;
        let encrypted_bytes = env_bytes.len();
        let msg_key = format!("mailbox/{target_node}/msg_{action_id}.json");
        self.write_remote_object(&cfg, &msg_key, &env_bytes).await?;

        let mut ids = self
            .read_mailbox_index(&cfg, &mbx_box, &target_node)
            .await
            .unwrap_or_default();
        if !ids.iter().any(|x| x == &action_id) {
            ids.push(action_id.clone());
            if ids.len() > 128 {
                let excess = ids.len() - 128;
                ids.drain(0..excess);
            }
            self.write_mailbox_index(&cfg, &mbx_box, &target_node, &ids)
                .await?;
        }

        Ok(MailboxEnqueueResult {
            tenant_id: cfg.tenant_id,
            target_node,
            action_id,
            expires_at,
            encrypted_bytes,
        })
    }

    /// Polls, decrypts, verifies AEAD AAD + SHA-256 + TTL, executes queued
    /// commands for both `mailbox/<node_id>/` and `mailbox/any/`, writes
    /// encrypted receipts, and deletes processed envelopes.
    pub async fn drain_mailbox_for_node(
        &self,
        node_id: &str,
        node_name: &str,
        sync_coord: &crate::companion_sync::CompanionSyncCoordinator,
        launcher: &Arc<crate::launch::Launcher>,
        agents: &Arc<crate::agent::AgentRunner>,
    ) -> Result<crate::companion_sync::DrainQueueResponse, ApiError> {
        let cfg = {
            let _g = self.lock.lock().await;
            self.load_stored()
        };
        if !cfg.enabled || cfg.tenant_id.is_empty() || cfg.sealed_lease_mac_hex.is_none() {
            return Ok(crate::companion_sync::DrainQueueResponse {
                node_id: node_id.to_string(),
                node_name: node_name.to_string(),
                outcomes: Vec::new(),
                applied_count: 0,
                deduped_count: 0,
                failed_count: 0,
            });
        }
        let mbx_box = self.unlock_mailbox_box(&cfg)?;
        let clean_node = sanitize_mailbox_bucket(node_id)?;
        let mut buckets = vec![clean_node.clone()];
        if clean_node != "any" {
            buckets.push("any".to_string());
        }

        let mut all_outcomes = Vec::new();
        let mut applied_count = 0usize;
        let mut deduped_count = 0usize;
        let mut failed_count = 0usize;

        for bucket in buckets {
            let ids = match self.read_mailbox_index(&cfg, &mbx_box, &bucket).await {
                Ok(v) if !v.is_empty() => v,
                _ => continue,
            };
            let mut remaining_ids = Vec::new();
            for action_id in ids {
                let Ok(clean_id) = sanitize_mailbox_id(&action_id) else {
                    continue;
                };
                let msg_key = format!("mailbox/{bucket}/msg_{clean_id}.json");
                let raw = match self.read_remote_object(&cfg, &msg_key).await {
                    Ok(Some(b)) => b,
                    Ok(None) => continue,
                    Err(_) => {
                        remaining_ids.push(clean_id);
                        continue;
                    }
                };
                let Ok(env) = serde_json::from_slice::<EncryptedMailboxEnvelope>(&raw) else {
                    let _ = self.delete_remote_object(&cfg, &msg_key).await;
                    continue;
                };
                if env.format != "hollow-mailbox-v1"
                    || env.tenant_id != cfg.tenant_id
                    || env.target_node != bucket
                    || env.action_id != clean_id
                    || is_rfc3339_expired(&env.expires_at)
                {
                    let _ = self.delete_remote_object(&cfg, &msg_key).await;
                    continue;
                }
                let aad = mailbox_cmd_aad(&cfg.tenant_id, &bucket, &clean_id);
                let Ok(mut plaintext) = mbx_box.open(&aad, &env.ciphertext) else {
                    let _ = self.delete_remote_object(&cfg, &msg_key).await;
                    continue;
                };
                if sha256_hex(plaintext.as_bytes()) != env.payload_sha256 {
                    plaintext.zeroize();
                    let _ = self.delete_remote_object(&cfg, &msg_key).await;
                    continue;
                }
                let parsed =
                    serde_json::from_str::<crate::companion_sync::QueuedActionEnvelope>(&plaintext);
                plaintext.zeroize();
                let Ok(action_env) = parsed else {
                    let _ = self.delete_remote_object(&cfg, &msg_key).await;
                    continue;
                };

                let batch_res = sync_coord
                    .drain_actions(
                        node_id,
                        node_name,
                        vec![action_env],
                        &self.service,
                        launcher,
                        agents,
                        None,
                    )
                    .await;

                applied_count += batch_res.applied_count;
                deduped_count += batch_res.deduped_count;
                failed_count += batch_res.failed_count;

                if let Some(outcome) = batch_res.outcomes.into_iter().next() {
                    let _ = self.write_mailbox_receipt(&cfg, &mbx_box, &outcome).await;
                    all_outcomes.push(outcome);
                }
                let _ = self.delete_remote_object(&cfg, &msg_key).await;
            }

            let _ = self
                .write_mailbox_index(&cfg, &mbx_box, &bucket, &remaining_ids)
                .await;
        }

        Ok(crate::companion_sync::DrainQueueResponse {
            node_id: node_id.to_string(),
            node_name: node_name.to_string(),
            outcomes: all_outcomes,
            applied_count,
            deduped_count,
            failed_count,
        })
    }

    /// Reads and decrypts a previously written Encrypted Mailbox receipt.
    pub async fn read_mailbox_receipt(
        &self,
        action_id: &str,
    ) -> Result<Option<crate::companion_sync::ActionDrainOutcome>, ApiError> {
        let cfg = self.load_stored();
        if !cfg.enabled || cfg.tenant_id.is_empty() || cfg.sealed_lease_mac_hex.is_none() {
            return Ok(None);
        }
        let mbx_box = self.unlock_mailbox_box(&cfg)?;
        let clean_id = sanitize_mailbox_id(action_id)?;
        let key = format!("mailbox/receipts/{clean_id}.json");
        let Some(raw) = self.read_remote_object(&cfg, &key).await? else {
            return Ok(None);
        };
        let rcpt: EncryptedMailboxReceipt = serde_json::from_slice(&raw)
            .map_err(|e| ApiError::BadRequest(format!("malformed mailbox receipt: {e}")))?;
        if rcpt.format != "hollow-mailbox-v1" || rcpt.tenant_id != cfg.tenant_id {
            return Ok(None);
        }
        let aad = mailbox_rcpt_aad(&cfg.tenant_id, &clean_id);
        let mut pt = mbx_box
            .open(&aad, &rcpt.ciphertext)
            .map_err(|_| ApiError::BadRequest("mailbox receipt decryption failed".into()))?;
        let parsed = serde_json::from_str(&pt)
            .map_err(|e| ApiError::BadRequest(format!("invalid mailbox receipt payload: {e}")))?;
        pt.zeroize();
        Ok(Some(parsed))
    }

    /// Spawns a lightweight background loop that drains encrypted mailbox messages
    /// addressed to `node_id` or `"any"` while Cloud Vault is enabled.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_mailbox_poller(
        self: &Arc<Self>,
        node_id: String,
        node_name: String,
        sync_coord: Arc<crate::companion_sync::CompanionSyncCoordinator>,
        launcher: Arc<crate::launch::Launcher>,
        agents: Arc<crate::agent::AgentRunner>,
        interval_secs: u64,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) {
        let me = self.clone();
        let period = Duration::from_secs(interval_secs.max(5));
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(period) => {
                        let (ready, _) = me.mailbox_summary();
                        if ready {
                            if let Err(e) = me.drain_mailbox_for_node(&node_id, &node_name, &sync_coord, &launcher, &agents).await {
                                tracing::debug!(error = %e.sentence(), "background encrypted mailbox poll skipped");
                            }
                        }
                    }
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            break;
                        }
                    }
                }
            }
        });
    }

    async fn read_mailbox_index(
        &self,
        cfg: &StoredCloudSyncFile,
        mbx_box: &SecretBox,
        bucket: &str,
    ) -> Result<Vec<String>, ApiError> {
        let idx_key = format!("mailbox/{bucket}/index.json");
        let Some(raw) = self.read_remote_object(cfg, &idx_key).await? else {
            return Ok(Vec::new());
        };
        let Ok(idx) = serde_json::from_slice::<EncryptedMailboxIndex>(&raw) else {
            return Ok(Vec::new());
        };
        if idx.format != "hollow-mailbox-v1"
            || idx.tenant_id != cfg.tenant_id
            || idx.target_node != bucket
        {
            return Ok(Vec::new());
        }
        let aad = mailbox_idx_aad(&cfg.tenant_id, bucket);
        let Ok(mut pt) = mbx_box.open(&aad, &idx.ciphertext) else {
            return Ok(Vec::new());
        };
        let list = serde_json::from_str::<Vec<String>>(&pt).unwrap_or_default();
        pt.zeroize();
        Ok(list)
    }

    async fn write_mailbox_index(
        &self,
        cfg: &StoredCloudSyncFile,
        mbx_box: &SecretBox,
        bucket: &str,
        ids: &[String],
    ) -> Result<(), ApiError> {
        let idx_key = format!("mailbox/{bucket}/index.json");
        if ids.is_empty() {
            let _ = self.delete_remote_object(cfg, &idx_key).await;
            return Ok(());
        }
        let mut pt = serde_json::to_string(ids)
            .map_err(|e| ApiError::Internal(format!("serialize mailbox index: {e}")))?;
        let aad = mailbox_idx_aad(&cfg.tenant_id, bucket);
        let ciphertext = mbx_box
            .seal(&aad, &pt)
            .map_err(|e| ApiError::Internal(format!("seal mailbox index: {e}")))?;
        pt.zeroize();
        let idx = EncryptedMailboxIndex {
            format: "hollow-mailbox-v1".into(),
            tenant_id: cfg.tenant_id.clone(),
            target_node: bucket.to_string(),
            updated_at: now_rfc3339(),
            ciphertext,
        };
        let wire = serde_json::to_vec_pretty(&idx)
            .map_err(|e| ApiError::Internal(format!("encode mailbox index: {e}")))?;
        self.write_remote_object(cfg, &idx_key, &wire).await
    }

    async fn write_mailbox_receipt(
        &self,
        cfg: &StoredCloudSyncFile,
        mbx_box: &SecretBox,
        outcome: &crate::companion_sync::ActionDrainOutcome,
    ) -> Result<(), ApiError> {
        let clean_id = sanitize_mailbox_id(&outcome.action_id)?;
        let mut pt = serde_json::to_string(outcome)
            .map_err(|e| ApiError::Internal(format!("serialize mailbox receipt: {e}")))?;
        let aad = mailbox_rcpt_aad(&cfg.tenant_id, &clean_id);
        let ciphertext = mbx_box
            .seal(&aad, &pt)
            .map_err(|e| ApiError::Internal(format!("seal mailbox receipt: {e}")))?;
        pt.zeroize();
        let rcpt = EncryptedMailboxReceipt {
            format: "hollow-mailbox-v1".into(),
            tenant_id: cfg.tenant_id.clone(),
            action_id: clean_id.clone(),
            recorded_at: now_rfc3339(),
            ciphertext,
        };
        let wire = serde_json::to_vec_pretty(&rcpt)
            .map_err(|e| ApiError::Internal(format!("encode mailbox receipt: {e}")))?;
        let key = format!("mailbox/receipts/{clean_id}.json");
        self.write_remote_object(cfg, &key, &wire).await
    }

    // -----------------------------------------------------------------------
    // Pluggable Storage Drivers (Hollow Cloud REST · S3/R2 SigV4 · Local Folder)
    // -----------------------------------------------------------------------

    async fn read_remote_object(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        match cfg.provider {
            CloudSyncProvider::LocalFolder => {
                let path = local_object_path(cfg, rel_key)?;
                if !path.exists() {
                    return Ok(None);
                }
                std::fs::read(&path)
                    .map(Some)
                    .map_err(|e| ApiError::Internal(format!("read {}: {e}", path.display())))
            }
            CloudSyncProvider::HollowCloud => self.hollow_cloud_get(cfg, rel_key).await,
            CloudSyncProvider::S3Compatible => self.s3_get(cfg, rel_key).await,
        }
    }

    async fn write_remote_object(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
        body: &[u8],
    ) -> Result<(), ApiError> {
        match cfg.provider {
            CloudSyncProvider::LocalFolder => {
                let path = local_object_path(cfg, rel_key)?;
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        ApiError::BadRequest(format!("cannot create {}: {e}", parent.display()))
                    })?;
                }
                let tmp = path.with_extension("tmp");
                std::fs::write(&tmp, body)
                    .map_err(|e| ApiError::Internal(format!("write {}: {e}", tmp.display())))?;
                std::fs::rename(&tmp, &path)
                    .map_err(|e| ApiError::Internal(format!("commit {}: {e}", path.display())))?;
                Ok(())
            }
            CloudSyncProvider::HollowCloud => self.hollow_cloud_put(cfg, rel_key, body).await,
            CloudSyncProvider::S3Compatible => self.s3_put(cfg, rel_key, body).await,
        }
    }

    async fn delete_remote_object(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
    ) -> Result<(), ApiError> {
        match cfg.provider {
            CloudSyncProvider::LocalFolder => {
                let path = local_object_path(cfg, rel_key)?;
                if path.exists() {
                    let _ = std::fs::remove_file(path);
                }
                Ok(())
            }
            CloudSyncProvider::HollowCloud => self.hollow_cloud_delete(cfg, rel_key).await,
            CloudSyncProvider::S3Compatible => self.s3_delete(cfg, rel_key).await,
        }
    }

    fn http_client() -> Result<reqwest::Client, ApiError> {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| ApiError::Internal(format!("http client build failed: {e}")))
    }

    fn hollow_cloud_url(cfg: &StoredCloudSyncFile, rel_key: &str) -> String {
        let base = cfg.endpoint_url.trim_end_matches('/');
        if rel_key == "snapshot.hlwenc" {
            format!("{base}/v1/vaults/{}/snapshot", cfg.tenant_id)
        } else {
            let trimmed = rel_key.trim_end_matches(".json");
            format!("{base}/v1/vaults/{}/{trimmed}", cfg.tenant_id)
        }
    }

    fn hollow_cloud_token(&self, cfg: &StoredCloudSyncFile) -> Result<Option<String>, ApiError> {
        match cfg.sealed_account_token.as_deref() {
            Some(sealed) => self
                .service
                .open_local_secret("cloud-sync:account_token", sealed)
                .map(Some),
            None => Ok(None),
        }
    }

    async fn hollow_cloud_get(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        let url = Self::hollow_cloud_url(cfg, rel_key);
        let client = Self::http_client()?;
        let mut req = client.get(&url);
        if let Some(mut tok) = self.hollow_cloud_token(cfg)? {
            req = req.bearer_auth(&tok);
            tok.zeroize();
        }
        let resp = req.send().await.map_err(|e| {
            ApiError::BadRequest(format!("could not reach Hollow Cloud ({url}): {e}"))
        })?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(ApiError::BadRequest(format!(
                "Hollow Cloud GET returned HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ApiError::BadRequest(format!("Hollow Cloud read body failed: {e}")))?;
        Ok(Some(bytes.to_vec()))
    }

    async fn hollow_cloud_put(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
        body: &[u8],
    ) -> Result<(), ApiError> {
        let url = Self::hollow_cloud_url(cfg, rel_key);
        let client = Self::http_client()?;
        let mut req = client
            .put(&url)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(body.to_vec());
        if let Some(mut tok) = self.hollow_cloud_token(cfg)? {
            req = req.bearer_auth(&tok);
            tok.zeroize();
        }
        let resp = req.send().await.map_err(|e| {
            ApiError::BadRequest(format!("could not reach Hollow Cloud ({url}): {e}"))
        })?;
        if !resp.status().is_success() {
            return Err(ApiError::BadRequest(format!(
                "Hollow Cloud PUT returned HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn hollow_cloud_delete(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
    ) -> Result<(), ApiError> {
        let url = Self::hollow_cloud_url(cfg, rel_key);
        let client = Self::http_client()?;
        let mut req = client.delete(&url);
        if let Some(mut tok) = self.hollow_cloud_token(cfg)? {
            req = req.bearer_auth(&tok);
            tok.zeroize();
        }
        let resp = req.send().await.map_err(|e| {
            ApiError::BadRequest(format!("could not reach Hollow Cloud ({url}): {e}"))
        })?;
        if resp.status() != reqwest::StatusCode::NOT_FOUND && !resp.status().is_success() {
            return Err(ApiError::BadRequest(format!(
                "Hollow Cloud DELETE returned HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    // ---- Pure-Rust S3 / Cloudflare R2 AWS Signature v4 ----

    fn s3_credentials(
        &self,
        cfg: &StoredCloudSyncFile,
    ) -> Result<(String, String, String, String), ApiError> {
        let bucket = cfg
            .s3_bucket
            .clone()
            .ok_or_else(|| ApiError::BadRequest("S3 bucket is not configured.".into()))?;
        let region = cfg.s3_region.clone().unwrap_or_else(|| "auto".into());
        let ak = cfg
            .s3_access_key_id
            .clone()
            .ok_or_else(|| ApiError::BadRequest("S3 access key ID is not configured.".into()))?;
        let sealed_sk = cfg
            .sealed_s3_secret_key
            .as_deref()
            .ok_or_else(|| ApiError::BadRequest("S3 secret key is not configured.".into()))?;
        let sk = self
            .service
            .open_local_secret("cloud-sync:s3_secret_key", sealed_sk)?;
        Ok((bucket, region, ak, sk))
    }

    async fn s3_request(
        &self,
        cfg: &StoredCloudSyncFile,
        method: &str,
        rel_key: &str,
        body: &[u8],
    ) -> Result<reqwest::Response, ApiError> {
        let (bucket, region, access_key, mut secret_key) = self.s3_credentials(cfg)?;
        let base = cfg.endpoint_url.trim_end_matches('/');
        let object_url = format!("{base}/{bucket}/hollow-vault/{}/{rel_key}", cfg.tenant_id);
        let parsed = reqwest::Url::parse(&object_url)
            .map_err(|e| ApiError::BadRequest(format!("invalid S3 endpoint URL: {e}")))?;
        let host = match parsed.port() {
            Some(port) => format!("{}:{port}", parsed.host_str().unwrap_or_default()),
            None => parsed.host_str().unwrap_or_default().to_string(),
        };
        let uri_path = parsed.path().to_string();

        let now = OffsetDateTime::now_utc();
        let amz_date = format!(
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        let date_stamp = &amz_date[..8];
        let payload_hash = sha256_hex(body);

        let auth_header = sign_aws_sigv4(
            method,
            &uri_path,
            &host,
            &region,
            &access_key,
            &secret_key,
            &amz_date,
            date_stamp,
            &payload_hash,
        );
        secret_key.zeroize();

        let client = Self::http_client()?;
        let req_method = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|e| ApiError::Internal(e.to_string()))?;
        let mut req = client
            .request(req_method, parsed)
            .header("Host", host)
            .header("x-amz-date", amz_date)
            .header("x-amz-content-sha256", payload_hash)
            .header("Authorization", auth_header);
        if !body.is_empty() {
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(body.to_vec());
        }
        req.send()
            .await
            .map_err(|e| ApiError::BadRequest(format!("S3/R2 request failed: {e}")))
    }

    async fn s3_get(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
    ) -> Result<Option<Vec<u8>>, ApiError> {
        let resp = self.s3_request(cfg, "GET", rel_key, b"").await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(ApiError::BadRequest(format!(
                "S3/R2 GET returned HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ApiError::BadRequest(format!("S3/R2 body read failed: {e}")))?;
        Ok(Some(bytes.to_vec()))
    }

    async fn s3_put(
        &self,
        cfg: &StoredCloudSyncFile,
        rel_key: &str,
        body: &[u8],
    ) -> Result<(), ApiError> {
        let resp = self.s3_request(cfg, "PUT", rel_key, body).await?;
        if !resp.status().is_success() {
            return Err(ApiError::BadRequest(format!(
                "S3/R2 PUT returned HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn s3_delete(&self, cfg: &StoredCloudSyncFile, rel_key: &str) -> Result<(), ApiError> {
        let resp = self.s3_request(cfg, "DELETE", rel_key, b"").await?;
        if resp.status() != reqwest::StatusCode::NOT_FOUND && !resp.status().is_success() {
            return Err(ApiError::BadRequest(format!(
                "S3/R2 DELETE returned HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn sign_aws_sigv4(
    method: &str,
    canonical_uri: &str,
    host: &str,
    region: &str,
    access_key: &str,
    secret_key: &str,
    amz_date: &str,
    date_stamp: &str,
    payload_hash: &str,
) -> String {
    let canonical_headers =
        format!("host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n");
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let credential_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let mut k_secret = format!("AWS4{secret_key}");
    let k_date = hmac_sha256(k_secret.as_bytes(), date_stamp.as_bytes());
    k_secret.zeroize();
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hmac_sha256_hex(&k_signing, string_to_sign.as_bytes());

    format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
    )
}

fn validate_tenant_slug(raw: &str) -> Result<String, ApiError> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() < 3 || s.len() > 64 {
        return Err(ApiError::BadRequest(
            "Vault Account / Tenant ID must be 3–64 characters (letters, digits, '-', '_').".into(),
        ));
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(ApiError::BadRequest(
            "Vault Account / Tenant ID may only contain lowercase letters, digits, '-', and '_'."
                .into(),
        ));
    }
    Ok(s)
}

fn local_object_path(cfg: &StoredCloudSyncFile, rel_key: &str) -> Result<PathBuf, ApiError> {
    let base = cfg
        .local_folder_path
        .as_deref()
        .ok_or_else(|| ApiError::BadRequest("Local Vault folder path is not configured.".into()))?;
    if rel_key.contains("..") {
        return Err(ApiError::BadRequest("invalid object key".into()));
    }
    let root = Path::new(base).join(&cfg.tenant_id);
    Ok(root.join(rel_key))
}

fn snapshot_aad(tenant_id: &str, revision: u64) -> String {
    format!("hollow-cloud-v1|{tenant_id}|snapshot|rev:{revision}")
}

fn lease_name_aad(tenant_id: &str, profile_id: &str) -> String {
    format!("hollow-cloud-v1|{tenant_id}|lease_device|{profile_id}")
}

fn mailbox_cmd_aad(tenant_id: &str, target_node: &str, action_id: &str) -> String {
    format!("hollow-mailbox-v1|{tenant_id}|cmd|{target_node}|{action_id}")
}

fn mailbox_idx_aad(tenant_id: &str, target_node: &str) -> String {
    format!("hollow-mailbox-v1|{tenant_id}|idx|{target_node}")
}

fn mailbox_rcpt_aad(tenant_id: &str, action_id: &str) -> String {
    format!("hollow-mailbox-v1|{tenant_id}|rcpt|{action_id}")
}

fn sanitize_mailbox_bucket(raw: &str) -> Result<String, ApiError> {
    let s = raw.trim();
    if s.is_empty()
        || s.len() > 64
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ApiError::BadRequest(
            "target_node must be 'any' or a valid node_id (letters, digits, '-', '_')".into(),
        ));
    }
    Ok(s.to_string())
}

fn sanitize_mailbox_id(raw: &str) -> Result<String, ApiError> {
    let s = raw.trim();
    if s.is_empty()
        || s.len() > 96
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ApiError::BadRequest(
            "action_id may only contain letters, digits, '-', and '_' (1..=96 chars)".into(),
        ));
    }
    Ok(s.to_string())
}

fn compute_lease_mac(
    mac_key: &[u8; 32],
    tenant_id: &str,
    profile_id: &str,
    device_id: &str,
    sealed_device_name: &str,
    expires_at: &str,
) -> String {
    let msg = format!("{tenant_id}|{profile_id}|{device_id}|{sealed_device_name}|{expires_at}");
    hmac_sha256_hex(mac_key, msg.as_bytes())
}

fn verify_lease_mac(mac_key: &[u8; 32], tenant_id: &str, lease: &EncryptedProfileLease) -> bool {
    let expected = compute_lease_mac(
        mac_key,
        tenant_id,
        &lease.profile_id,
        &lease.device_id,
        &lease.sealed_device_name,
        &lease.expires_at,
    );
    subtle::ConstantTimeEq::ct_eq(expected.as_bytes(), lease.mac.as_bytes()).into()
}

fn is_rfc3339_expired(ts: &str) -> bool {
    let fmt = &time::format_description::well_known::Rfc3339;
    match OffsetDateTime::parse(ts, fmt) {
        Ok(exp) => exp <= OffsetDateTime::now_utc(),
        Err(_) => true,
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(HEX[usize::from(b >> 4)]));
        s.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    s
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in s.as_bytes().chunks(2) {
        let hi = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| "bad hex".to_string())?;
        let lo = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| "bad hex".to_string())?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::Appearance;
    use axum::extract::Path as AxPath;
    use axum::http::StatusCode;
    use axum::routing::put;
    use axum::Router;
    use std::collections::HashMap;

    fn make_service(seed_byte: u8) -> (Arc<Service>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hollow-cloud-sync-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([seed_byte; 32])));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = Arc::new(Appearance::load(&dir));
        (Arc::new(Service::new(conn, secrets, appearance)), dir)
    }

    #[tokio::test]
    async fn zero_knowledge_push_pull_across_distinct_mac_master_keys_and_lease_guard() {
        // Spin up a blind in-memory Hosted Hollow Cloud Vault server: stores ONLY raw bytes.
        let blind_store: Arc<std::sync::Mutex<HashMap<String, Vec<u8>>>> =
            Arc::new(std::sync::Mutex::new(HashMap::new()));

        let app = Router::new()
            .route(
                "/v1/vaults/{tenant}/snapshot",
                put({
                    let st = blind_store.clone();
                    move |AxPath(tenant): AxPath<String>, body: axum::body::Bytes| {
                        let st = st.clone();
                        async move {
                            st.lock()
                                .unwrap()
                                .insert(format!("{tenant}/snapshot"), body.to_vec());
                            StatusCode::OK
                        }
                    }
                })
                .get({
                    let st = blind_store.clone();
                    move |AxPath(tenant): AxPath<String>| {
                        let st = st.clone();
                        async move {
                            match st.lock().unwrap().get(&format!("{tenant}/snapshot")) {
                                Some(b) => (StatusCode::OK, b.clone()),
                                None => (StatusCode::NOT_FOUND, Vec::new()),
                            }
                        }
                    }
                }),
            )
            .route(
                "/v1/vaults/{tenant}/leases/{pid}",
                put({
                    let st = blind_store.clone();
                    move |AxPath((tenant, pid)): AxPath<(String, String)>,
                          body: axum::body::Bytes| {
                        let st = st.clone();
                        async move {
                            st.lock()
                                .unwrap()
                                .insert(format!("{tenant}/leases/{pid}"), body.to_vec());
                            StatusCode::OK
                        }
                    }
                })
                .get({
                    let st = blind_store.clone();
                    move |AxPath((tenant, pid)): AxPath<(String, String)>| {
                        let st = st.clone();
                        async move {
                            match st.lock().unwrap().get(&format!("{tenant}/leases/{pid}")) {
                                Some(b) => (StatusCode::OK, b.clone()),
                                None => (StatusCode::NOT_FOUND, Vec::new()),
                            }
                        }
                    }
                })
                .delete({
                    let st = blind_store.clone();
                    move |AxPath((tenant, pid)): AxPath<(String, String)>| {
                        let st = st.clone();
                        async move {
                            st.lock().unwrap().remove(&format!("{tenant}/leases/{pid}"));
                            StatusCode::NO_CONTENT
                        }
                    }
                }),
            )
            .with_state(());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let endpoint = format!("http://{addr}");

        // Machine A (local Keychain key = [0xAA; 32])
        let (svc_a, root_a) = make_service(0xAA);
        let sync_a = CloudSyncCoordinator::new_for_test(svc_a.clone(), root_a.clone());
        let generated = sync_a.generate_secret_key();

        let prof = svc_a.create_profile("Zurich Ops".into()).await.unwrap();
        svc_a
            .create_vault_secret(crate::vault::VaultSecretInput {
                alias: "swiss-bank".into(),
                primary_origin: "https://portal.swiss.example".into(),
                allowed_origins: vec![],
                profile_id: None,
                allow_non_password_input: false,
                username: Some("treasurer".into()),
                password: Some("UltraSecretVaultPassword!99".into()),
                totp_secret: None,
                api_token: None,
            })
            .await
            .unwrap();
        svc_a
            .create_playbook(crate::playbooks::PlaybookInput {
                name: "Daily Balance Check".into(),
                description: "Checks treasury balance".into(),
                parameters: vec![],
                steps: vec![crate::playbooks::PlaybookStep::Navigate {
                    url: "https://portal.swiss.example/balances".into(),
                }],
                proofs: vec![],
                on_locator_miss: crate::playbooks::LocatorMissPolicy::default(),
            })
            .await
            .unwrap();

        sync_a
            .update_config(CloudSyncConfigInput {
                enabled: true,
                provider: CloudSyncProvider::HollowCloud,
                tenant_id: "customer-zurich-01".into(),
                device_name: Some("MacBook-Pro-Road".into()),
                endpoint_url: Some(endpoint.clone()),
                account_token: Some("acct_live_token_123".into()),
                vault_secret_key: Some(generated.secret_key.clone()),
                passphrase: Some("horse-staple-zurich-99".into()),
                enforce_lease_lock: true,
                auto_sync_on_stop: true,
                ..Default::default()
            })
            .await
            .unwrap();

        let pushed = sync_a.push().await.unwrap();
        assert_eq!(pushed.revision, 1);
        assert_eq!(pushed.counts.profiles, 1);
        assert_eq!(pushed.counts.vault_secrets, 1);
        assert_eq!(pushed.counts.playbooks, 1);

        // Verify the blind cloud server holds ZERO plaintext secrets, profile names, or playbooks!
        let raw_cloud_blob = String::from_utf8(
            blind_store
                .lock()
                .unwrap()
                .get("customer-zurich-01/snapshot")
                .unwrap()
                .clone(),
        )
        .unwrap();
        assert!(!raw_cloud_blob.contains("UltraSecretVaultPassword!99"));
        assert!(!raw_cloud_blob.contains("Zurich Ops"));
        assert!(!raw_cloud_blob.contains("Daily Balance Check"));
        assert!(raw_cloud_blob.contains("hollow-cloud-vault-v1"));

        // Machine B (completely different local Keychain key = [0xBB; 32]!)
        let (svc_b, root_b) = make_service(0xBB);
        let sync_b = CloudSyncCoordinator::new_for_test(svc_b.clone(), root_b.clone());
        sync_b
            .update_config(CloudSyncConfigInput {
                enabled: true,
                provider: CloudSyncProvider::HollowCloud,
                tenant_id: "customer-zurich-01".into(),
                device_name: Some("Mac-Studio-Desk".into()),
                endpoint_url: Some(endpoint.clone()),
                account_token: Some("acct_live_token_123".into()),
                vault_secret_key: Some(generated.secret_key.clone()),
                passphrase: Some("horse-staple-zurich-99".into()),
                enforce_lease_lock: true,
                auto_sync_on_stop: false,
                ..Default::default()
            })
            .await
            .unwrap();

        let pulled = sync_b.pull().await.unwrap();
        assert_eq!(pulled.revision, 1);
        assert_eq!(pulled.counts.profiles, 1);
        assert_eq!(pulled.counts.vault_secrets, 1);
        assert_eq!(pulled.counts.playbooks, 1);

        // Verify Machine B re-sealed the Vault secret under its OWN local [0xBB; 32] SecretBox!
        let reopened_on_b = svc_b
            .export_cloud_vault_bundle(&CloudSyncScopes::default())
            .await
            .unwrap();
        assert_eq!(reopened_on_b.vault_secrets.len(), 1);
        assert_eq!(
            reopened_on_b.vault_secrets[0].material.password.as_deref(),
            Some("UltraSecretVaultPassword!99")
        );

        // Distributed Active-Profile Lease Guard: Machine A acquires launch lease -> Machine B is blocked with 409!
        sync_a
            .acquire_launch_lease(&prof.id, &prof.name)
            .await
            .unwrap();
        let conflict = sync_b
            .acquire_launch_lease(&prof.id, &prof.name)
            .await
            .unwrap_err();
        assert_eq!(conflict.status(), 409);
        assert!(conflict.sentence().contains("MacBook-Pro-Road"));

        // Machine A stops -> releases lease -> Machine B can now launch!
        sync_a.on_profile_stopped(&prof.id).await;
        sync_b
            .acquire_launch_lease(&prof.id, &prof.name)
            .await
            .unwrap();

        let _ = std::fs::remove_dir_all(&root_a);
        let _ = std::fs::remove_dir_all(&root_b);
    }

    #[test]
    fn aws_sigv4_produces_deterministic_authorization_header() {
        let hdr = sign_aws_sigv4(
            "PUT",
            "/my-bucket/hollow-vault/alice/snapshot.hlwenc",
            "s3.us-east-1.amazonaws.com",
            "us-east-1",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "20261129T000000Z",
            "20261129",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        );
        assert!(hdr.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261129/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        assert_eq!(hdr.split("Signature=").nth(1).unwrap().len(), 64);
    }

    #[tokio::test]
    async fn zero_knowledge_encrypted_mailbox_queues_while_node_asleep_and_drains_with_receipt() {
        let shared_vault =
            std::env::temp_dir().join(format!("hollow-mbx-vault-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&shared_vault).unwrap();

        let (svc_sender, root_sender) = make_service(0x33);
        let sync_sender =
            CloudSyncCoordinator::new_for_test(svc_sender.clone(), root_sender.clone());
        let generated = sync_sender.generate_secret_key();

        sync_sender
            .update_config(CloudSyncConfigInput {
                enabled: true,
                provider: CloudSyncProvider::LocalFolder,
                tenant_id: "carry-team-01".into(),
                device_name: Some("Road iPhone Relay".into()),
                local_folder_path: Some(shared_vault.to_string_lossy().into_owned()),
                vault_secret_key: Some(generated.secret_key.clone()),
                passphrase: Some("carry-passphrase-88".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        // Grant is domain-separated from vault master key:
        let grant = sync_sender
            .mint_mailbox_grant("node_home_mini")
            .unwrap()
            .expect("grant");
        assert_eq!(grant.format, "hollow-mailbox-v1");
        assert_eq!(grant.mailbox_key_hex.len(), 64);

        // Enqueue a CreateProfile command addressed to `node_home_mini` while Node B is offline.
        let enq = sync_sender
            .enqueue_mailbox_action(MailboxEnqueueRequest {
                target_node: Some("node_home_mini".into()),
                sender_device: Some("Hayden iPhone".into()),
                ttl_seconds: Some(3600),
                action: crate::companion_sync::QueuedActionEnvelope {
                    action_id: "act_offline_001".into(),
                    created_at: None,
                    payload: crate::companion_sync::QueuedActionPayload::CreateProfile {
                        spec: crate::service::ProfileSpec {
                            name: "Sleeping Mac Queued Profile".into(),
                            ..Default::default()
                        },
                    },
                },
            })
            .await
            .unwrap();
        assert_eq!(enq.action_id, "act_offline_001");

        // Verify stored envelope on disk contains ZERO plaintext profile names!
        let msg_file = shared_vault
            .join("carry-team-01")
            .join("mailbox")
            .join("node_home_mini")
            .join("msg_act_offline_001.json");
        let raw_on_disk = std::fs::read_to_string(&msg_file).unwrap();
        assert!(!raw_on_disk.contains("Sleeping Mac Queued Profile"));
        assert!(raw_on_disk.contains("hollow-mailbox-v1"));

        // Node B (`node_home_mini`, distinct Keychain master key `[0x77; 32]`) wakes up and drains!
        let (svc_node, root_node) = make_service(0x77);
        let sync_node = CloudSyncCoordinator::new_for_test(svc_node.clone(), root_node.clone());
        sync_node
            .update_config(CloudSyncConfigInput {
                enabled: true,
                provider: CloudSyncProvider::LocalFolder,
                tenant_id: "carry-team-01".into(),
                device_name: Some("Home Mini-PC".into()),
                local_folder_path: Some(shared_vault.to_string_lossy().into_owned()),
                vault_secret_key: Some(generated.secret_key.clone()),
                passphrase: Some("carry-passphrase-88".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let launcher = Arc::new(crate::launch::Launcher::new(&root_node));
        let agents = Arc::new(crate::agent::AgentRunner::new(
            launcher.clone(),
            svc_node.clone(),
            &root_node,
        ));
        let sync_coord = crate::companion_sync::CompanionSyncCoordinator::new(&root_node);

        let drained = sync_node
            .drain_mailbox_for_node(
                "node_home_mini",
                "Home Mini-PC",
                &sync_coord,
                &launcher,
                &agents,
            )
            .await
            .unwrap();
        assert_eq!(drained.applied_count, 1);
        assert!(
            !msg_file.exists(),
            "processed mailbox envelope must be deleted"
        );

        let profiles = svc_node.list_profiles().await.unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Sleeping Mac Queued Profile");

        // Sender can read and decrypt the execution receipt!
        let receipt = sync_sender
            .read_mailbox_receipt("act_offline_001")
            .await
            .unwrap()
            .expect("encrypted receipt exists");
        assert_eq!(receipt.status, "applied");

        let _ = std::fs::remove_dir_all(&shared_vault);
        let _ = std::fs::remove_dir_all(&root_sender);
        let _ = std::fs::remove_dir_all(&root_node);
    }
}
