//! SQLite persistence with a forward-only migration harness.
//!
//! Migrations are applied in order and recorded in `schema_version`. There is
//! deliberately no down-migration path: a profile database is a cache of
//! reconstructible state, so the safe recovery from a bad migration is to
//! rebuild, not to roll back.

use hollow_core::{Profile, ProfileId};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use time::OffsetDateTime;

mod autofill;
mod automation;
pub mod card_layer;
mod cloud_crypto;
mod cookies;
mod crypto;
mod diagnostics;
mod identity;
mod keys;
mod proxy;
mod workflow;

pub use cloud_crypto::{
    derive_cloud_vault_keys, derive_mailbox_key, generate_vault_secret_key, hkdf_sha256,
    hmac_sha256, hmac_sha256_hex, normalize_vault_secret_key, pbkdf2_hmac_sha256,
    DEFAULT_KDF_ITERATIONS,
};

pub use autofill::{
    AutofillPresetKind, AutofillPresetMetadata, AutofillPresetRecord, AutofillReceiptRecord,
    AutofillStore, SealedAutofillPayload,
};
pub use automation::{
    decode_totp_secret, generate_totp_at, is_ugc_or_multitenant_origin, normalize_strict_origin,
    now_rfc3339, sha256_bytes, sha256_hex, totp_from_key_bytes, validate_vault_alias, BatchStore,
    CompanionDeviceRow, CompanionMailboxStore, HistoryScrubReport, OriginAutonomyTier,
    OriginTrustStore, PendingSelectorHeal, PlaybookStore, ProfileOriginTrustRow, ScheduleStore,
    ScopedTokenRecord, ScopedTokenStore, SealedVaultMaterial, StoredBatchRow, StoredPlaybookRow,
    StoredScheduleRow, StoredStepRow, StoredTaskRow, StoredTaskWorkspaceRow, TaskJournalStore,
    TaskWorkspaceStore, TokenCapabilities, VaultSecretRecord, VaultStore, WorkspaceEntityFact,
    WorkspaceMilestone,
};
pub use card_layer::{
    is_attempt_outcome, is_decline_outcome, is_hard_decline, list_card_transactions,
    record_card_cooldown_reset, record_card_transaction, summarize_card_velocity,
    CardTransactionRecord, CardVelocitySummary, MIN_HUMAN_CADENCE_MS,
};
pub use cookies::{CookieStagingStore, StagedCookieImport};
pub use crypto::{CryptoError, MasterKey, SecretBox};
pub use diagnostics::{
    clear_profile_velocity_events, get_proxy_probe, list_matrix_runs, list_proxy_probes,
    record_matrix_run, record_velocity_event, summarize_profile_velocity, upsert_proxy_probe,
    MatrixRunRow, ProfileVelocitySummary, StoredProxyProbeRow,
};
pub use identity::IdentityStore;
pub use keys::{
    default_key_sources, resolve_key, resolve_key_with_source, EnvKeySource, FileKeySource,
    KeySource, MemoryKeySource, ResolvedKey, NO_KEYCHAIN, USE_KEYCHAIN,
};
pub use proxy::{ProxyStore, ProxySummary, StoredProxy};
pub use workflow::{ActivityStore, StoredActivity};

#[cfg(all(target_os = "macos", feature = "keychain"))]
pub use keys::KeychainKeySource;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("migration {index} failed: {message}")]
    Migration { index: usize, message: String },

    #[error("corrupt row for profile {id}: {message}")]
    Corrupt { id: ProfileId, message: String },

    #[error("profile {0} not found")]
    NotFound(ProfileId),

    /// A row named by a string id that is not in the table. Separate from
    /// `NotFound` so the id survives the round trip without being re-parsed.
    #[error("row not found: {0}")]
    RowNotFound(String),

    #[error(transparent)]
    Domain(#[from] hollow_core::DomainError),

    /// Input validation failure on a store record (vault alias/origin, token spec, etc.).
    #[error("{0}")]
    Validation(String),

    #[error(transparent)]
    Crypto(#[from] CryptoError),

    #[error("proxy {id}: {message}")]
    Proxy { id: String, message: String },

    /// A non-profile row whose stored bytes cannot be decoded. Prefer this over
    /// abusing `Proxy` for identity corruption.
    #[error("corrupt row {id}: {message}")]
    CorruptRow { id: String, message: String },

    /// Delete refused because profiles still point at this row.
    #[error("{kind} {id} is still referenced by {count} profile(s)")]
    StillReferenced {
        kind: &'static str,
        id: String,
        count: usize,
    },

    /// Database was created by a newer release than this binary understands.
    #[error("database schema version {found} is newer than max supported version {max_supported}")]
    UnsupportedSchemaVersion { found: i64, max_supported: i64 },

    /// Supplied master key does not match the key that sealed this database.
    #[error(
        "master key mismatch: this database was sealed with a different master key; \
         refusing to open or modify it so existing credentials and key proof remain intact"
    )]
    MasterKeyMismatch,
}

/// The Rust half of a migration: reads and rewrites rows that SQL cannot
/// express, such as sealing a credential.
pub type DataStep = fn(&Connection, &SecretBox) -> Result<(), StoreError>;

/// A migration: a version bump, the SQL to reach it, and optionally a Rust
/// step that has to run inside the same transaction.
///
/// The Rust step exists because sealing a credential is a crypto operation and
/// crypto cannot be expressed in SQL. It runs between the SQL and the version
/// bump, so a failure rolls the schema change back with it.
pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    /// Runs first. Creates whatever the data step needs.
    pub sql: &'static str,
    /// Runs between the two SQL blocks. Needed whenever the data has to be read
    /// out of a column that `sql_after` is about to drop.
    pub data: Option<DataStep>,
    /// Runs last. Drops the columns the data step has emptied.
    pub sql_after: &'static str,
}

impl Migration {
    const fn sql_only(version: i64, name: &'static str, sql: &'static str) -> Self {
        Self {
            version,
            name,
            sql,
            data: None,
            sql_after: "",
        }
    }

    const fn with_data(
        version: i64,
        name: &'static str,
        sql: &'static str,
        data: DataStep,
        sql_after: &'static str,
    ) -> Self {
        Self {
            version,
            name,
            sql,
            data: Some(data),
            sql_after,
        }
    }
}

/// Opens (creating if absent) the database at `path` and applies migrations.
///
/// `secrets` is not optional and not defaulted. Once credentials are sealed, a
/// database opened under a different key is not "empty", it is unreadable, and
/// the difference shows up as every proxy failing to authenticate rather than
/// as an error at the point where the wrong key was supplied. Making the caller
/// pass the key turns that into a startup failure.
pub fn open(path: &Path, secrets: &SecretBox) -> Result<Connection, StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| StoreError::Migration {
            index: 0,
            message: format!("cannot create {}: {e}", parent.display()),
        })?;
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // Verify schema version and master key compatibility BEFORE enabling WAL or
    // running migrations so an incompatible or wrong-key open never mutates a
    // single byte of an existing database.
    preflight_compatibility(&conn, secrets)?;
    // WAL keeps readers from blocking the supervisor's writes. Avoid issuing a
    // redundant mode-switch pragma when WAL is already active so secondary
    // processes (`hollow-mcp` alongside `hollow-api`) do not contend for an
    // exclusive header lock on startup.
    let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        conn.pragma_update(None, "journal_mode", "WAL")?;
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    migrate::apply(&conn, secrets)?;
    prove_the_key(&conn, secrets)?;
    Ok(conn)
}

/// Opens an in-memory database. Used by tests.
pub fn open_in_memory(secrets: &SecretBox) -> Result<Connection, StoreError> {
    let conn = Connection::open_in_memory()?;
    preflight_compatibility(&conn, secrets)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    migrate::apply(&conn, secrets)?;
    prove_the_key(&conn, secrets)?;
    Ok(conn)
}

/// Highest schema version supported by this binary.
pub fn latest_schema_version() -> i64 {
    MIGRATIONS.last().map(|m| m.version).unwrap_or(0)
}

/// Read-only compatibility gate executed before any pragma write or migration.
fn preflight_compatibility(conn: &Connection, secrets: &SecretBox) -> Result<(), StoreError> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let max_supported = latest_schema_version();
    if current < 0 || current > max_supported {
        return Err(StoreError::UnsupportedSchemaVersion {
            found: current,
            max_supported,
        });
    }
    if current >= 5 {
        if key_proof(conn, secrets)? == KeyProof::Changed {
            return Err(StoreError::MasterKeyMismatch);
        }
    } else if current >= 2 {
        let sample: Option<(String, String)> = conn
            .query_row(
                "SELECT id, credentials FROM proxies WHERE credentials IS NOT NULL LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, sealed)) = sample {
            if matches!(
                proxy::open_credentials(secrets, &id, &sealed),
                Err(StoreError::Crypto(CryptoError::Open))
            ) {
                return Err(StoreError::MasterKeyMismatch);
            }
        }
    }
    Ok(())
}

/// The `store_meta` row that proves which key this database belongs to.
const KEY_PROOF: &str = "master-key-proof";

/// The plaintext inside that row. Not a secret: the ciphertext is.
const KEY_PROOF_PLAINTEXT: &str = "hollow master key proof";

/// Whether the key opening this database is the one that opened it last time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProof {
    /// No proof row yet: the first open under this schema.
    FirstOpen,
    /// The stored proof opens, so this is the same master key.
    Same,
    /// The stored proof does not open. Either the key changed or the row is
    /// corrupt, and the caller cannot tell the difference - nor can anything
    /// else, because both mean every sealed value is now unreadable.
    Changed,
}

/// Opens the proof row and reports whether this key is the database's key.
///
/// Read-only: [`prove_the_key`] is what rewrites the row after a change.
pub fn key_proof(conn: &Connection, secrets: &SecretBox) -> Result<KeyProof, StoreError> {
    let sealed: Option<String> = conn
        .query_row(
            "SELECT value FROM store_meta WHERE key = ?1",
            [KEY_PROOF],
            |r| r.get(0),
        )
        .optional()?;
    let Some(sealed) = sealed else {
        return Ok(KeyProof::FirstOpen);
    };
    match secrets.open(KEY_PROOF, &sealed) {
        Ok(text) if text == KEY_PROOF_PLAINTEXT => Ok(KeyProof::Same),
        // A failed decryption and an unexpected plaintext are the same verdict
        // for the caller: this key is not the one the row was written with.
        Ok(_) => Ok(KeyProof::Changed),
        Err(_) => Ok(KeyProof::Changed),
    }
}

/// Verifies (or initializes on first open) the master-key proof row.
///
/// Fails closed with [`StoreError::MasterKeyMismatch`] if an existing proof row
/// does not open under `secrets`, preserving the original proof untouched. To
/// intentionally rebind after losing a key, call [`rebind_master_key`].
fn prove_the_key(conn: &Connection, secrets: &SecretBox) -> Result<(), StoreError> {
    match key_proof(conn, secrets)? {
        KeyProof::Same => Ok(()),
        KeyProof::FirstOpen => write_key_proof(conn, secrets),
        KeyProof::Changed => Err(StoreError::MasterKeyMismatch),
    }
}

/// Explicitly rebinds a database at `path` to `new_secrets` after creating a
/// verified backup copy alongside it (`<filename>.bak-<unix_ts>`).
///
/// Unreadable proxy credential blobs sealed under the lost key are cleared to
/// `NULL` inside a single transaction (preserving proxy host/port rows so
/// profiles stay wired and prompt for password re-entry), and the proof row is
/// updated to `new_secrets`. Returns `(backup_path, cleared_credentials_count)`.
pub fn rebind_master_key(
    path: &Path,
    new_secrets: &SecretBox,
) -> Result<(std::path::PathBuf, usize), StoreError> {
    let conn_check = Connection::open(path)?;
    let current: i64 = conn_check.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let max_supported = latest_schema_version();
    if current < 0 || current > max_supported {
        return Err(StoreError::UnsupportedSchemaVersion {
            found: current,
            max_supported,
        });
    }
    // Checkpoint WAL if present so the single-file backup is self-consistent.
    let _ = conn_check.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    drop(conn_check);

    let stamp = OffsetDateTime::now_utc().unix_timestamp();
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("hollow.db");
    let backup_path = path.with_file_name(format!("{file_name}.bak-{stamp}"));
    std::fs::copy(path, &backup_path).map_err(|e| StoreError::Migration {
        index: 0,
        message: format!(
            "failed to create pre-rekey backup {}: {e}",
            backup_path.display()
        ),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&backup_path, std::fs::Permissions::from_mode(0o600));
    }
    let orig_len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let bak_len = std::fs::metadata(&backup_path)
        .map(|m| m.len())
        .unwrap_or(0);
    if bak_len != orig_len {
        return Err(StoreError::Migration {
            index: 0,
            message: "pre-rekey backup size verification failed".into(),
        });
    }

    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    migrate::apply(&conn, new_secrets)?;

    conn.execute_batch("BEGIN IMMEDIATE")?;
    let rekey_res = (|| -> Result<usize, StoreError> {
        let mut stmt =
            conn.prepare("SELECT id, credentials FROM proxies WHERE credentials IS NOT NULL")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut unreadable_ids = Vec::new();
        for row in rows {
            let (id, sealed) = row?;
            if proxy::open_credentials(new_secrets, &id, &sealed).is_err() {
                unreadable_ids.push(id);
            }
        }
        drop(stmt);
        for id in &unreadable_ids {
            conn.execute("UPDATE proxies SET credentials = NULL WHERE id = ?1", [id])?;
        }
        let mut cleared_total = unreadable_ids.len();

        // Also clear vault_secrets rows whose sealed_payload cannot open under the new key.
        let has_vault: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'vault_secrets'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if has_vault {
            let mut vstmt = conn.prepare("SELECT id FROM vault_secrets")?;
            let vault_ids: Vec<String> = vstmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            drop(vstmt);
            let vault_store = VaultStore::new(&conn, new_secrets);
            for vid in vault_ids {
                if vault_store.get_by_id(&vid).is_err() {
                    conn.execute("DELETE FROM vault_secrets WHERE id = ?1", [&vid])?;
                    cleared_total += 1;
                }
            }
        }

        // Also clear unreadable encrypted autofill_presets rows under the new key.
        let has_autofill: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'autofill_presets'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if has_autofill {
            let mut astmt = conn.prepare("SELECT id FROM autofill_presets")?;
            let preset_ids: Vec<String> = astmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<_, _>>()?;
            drop(astmt);
            let autofill_store = AutofillStore::new(&conn, new_secrets);
            for pid in preset_ids {
                if autofill_store.open_payload(&pid).is_err() {
                    conn.execute("DELETE FROM autofill_presets WHERE id = ?1", [&pid])?;
                    cleared_total += 1;
                }
            }
        }

        write_key_proof(&conn, new_secrets)?;
        Ok(cleared_total)
    })();

    match rekey_res {
        Ok(cleared) => {
            conn.execute_batch("COMMIT")?;
            Ok((backup_path, cleared))
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

fn write_key_proof(conn: &Connection, secrets: &SecretBox) -> Result<(), StoreError> {
    let sealed = secrets.seal(KEY_PROOF, KEY_PROOF_PLAINTEXT)?;
    conn.execute(
        "INSERT INTO store_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![KEY_PROOF, sealed],
    )?;
    Ok(())
}

/// A `SecretBox` under a fixed key, for this crate's tests.
///
/// Fixed rather than random so a failure is reproducible: with a random key a
/// broken test tells you nothing about whether the key or the data is at fault.
#[cfg(test)]
pub(crate) fn test_secrets() -> SecretBox {
    SecretBox::new(&MasterKey::from_bytes([42u8; 32]))
}

/// Current schema version.
pub fn schema_version(conn: &Connection) -> Result<i64, StoreError> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(v)
}

// Timestamps are stored as RFC3339 strings rather than unix integers so the
// value stays readable in `sqlite3` during debugging.
fn ts(t: OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn parse_ts(s: &str) -> OffsetDateTime {
    OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS profiles (
    id                TEXT PRIMARY KEY NOT NULL,
    name              TEXT NOT NULL,
    identity_id       TEXT,
    persona_id        TEXT,
    proxy_id          TEXT,
    color             TEXT NOT NULL,
    max_width         INTEGER NOT NULL,
    max_height        INTEGER NOT NULL,
    min_width         INTEGER,
    min_height        INTEGER,
    observed_egress_ip TEXT,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_profiles_name ON profiles(name);

CREATE TABLE IF NOT EXISTS identities (
    id                   TEXT PRIMARY KEY NOT NULL,
    timezone             TEXT NOT NULL,
    timezone_offset_minutes INTEGER NOT NULL,
    language             TEXT NOT NULL,
    languages            TEXT NOT NULL,
    latitude             REAL NOT NULL,
    longitude            REAL NOT NULL,
    accuracy_metres      INTEGER NOT NULL,
    claimed_os           TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS personas (
    id      TEXT PRIMARY KEY NOT NULL,
    fields  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS proxies (
    id                TEXT PRIMARY KEY NOT NULL,
    name              TEXT NOT NULL,
    kind              TEXT NOT NULL,
    host              TEXT NOT NULL,
    port              INTEGER NOT NULL,
    username          TEXT,
    password          TEXT,
    socks_remote_dns  INTEGER NOT NULL DEFAULT 0,
    expected_country  TEXT,
    expected_ip       TEXT
);

CREATE TABLE IF NOT EXISTS profile_locks (
    profile_id     TEXT PRIMARY KEY NOT NULL,
    pid            INTEGER NOT NULL,
    pid_start_time TEXT NOT NULL,
    acquired_at    TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);
"#;

/// v2 replaces the plaintext `username`/`password` columns with a single
/// `credentials` column holding a sealed blob.
///
/// Split around the data step on purpose: `V2_ADD` creates the destination,
/// `seal_existing_credentials` moves the data, and only then does
/// `V2_DROP` remove the plaintext columns. Reordering those would either read a
/// column that no longer exists or drop a column whose contents were never
/// copied.
const V2_ADD: &str = "ALTER TABLE proxies ADD COLUMN credentials TEXT;";

const V2_DROP: &str = r#"
ALTER TABLE proxies DROP COLUMN username;
ALTER TABLE proxies DROP COLUMN password;
"#;

/// v4 adds the cookie staging table: parsed imports parked for a profile that
/// is not running, applied over CDP the next time its browser launches.
/// Deleting a profile takes its staged imports with it — a letter box for a
/// profile that no longer exists is the dangling-reference bug foreign keys
/// exist to prevent.
const V4_COOKIE_STAGING: &str = r#"
CREATE TABLE IF NOT EXISTS cookie_staging (
    id         INTEGER PRIMARY KEY,
    profile_id TEXT NOT NULL,
    cookies    TEXT NOT NULL,
    skipped    TEXT NOT NULL,
    staged_at  TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_cookie_staging_profile ON cookie_staging(profile_id);
"#;

/// v5 adds a key/value table, currently holding one row: a value sealed under
/// the master key that first opened this database.
///
/// The row exists to make a key change *observable*. Sealing is silent on the
/// way out and only fails on the way back in, so a master key that moved - a
/// keychain that stopped answering, a regenerated `master.key`, a key supplied
/// by `HOLLOW_MASTER_KEY` for one run - turned into "my proxy passwords don't
/// work" days later, with nothing anywhere naming the cause. Opening the
/// database now proves the key by opening this row.
const V5_STORE_META: &str = r#"
CREATE TABLE IF NOT EXISTS store_meta (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
"#;

/// v6 removes the personas feature: the `personas` table and the
/// `profiles.persona_id` column. A forward-only migration, per the crate rule.
///
/// `SCHEMA` still creates both, deliberately: it is pinned to what v1 actually
/// shipped, and every database - fresh or old - reaches the current shape by
/// walking the same migration chain. That is the same pattern v2 uses with the
/// plaintext proxy columns it creates only to seal and drop. Dropping rather
/// than merely ignoring the column also keeps the schema from drifting between
/// installs that ran this migration and databases built from `SCHEMA` alone.
const V6_DROP_PERSONAS: &str = r#"
ALTER TABLE profiles DROP COLUMN persona_id;
DROP TABLE IF EXISTS personas;
"#;

/// v7 persists a non-secret `proxy_required` policy flag on profiles so a
/// profile that was proxied (including across archive export/import where
/// `proxy_id` is cleared) never silently launches direct without explicit
/// user approval.
const V7_PROXY_REQUIRED: &str = r#"
ALTER TABLE profiles ADD COLUMN proxy_required INTEGER NOT NULL DEFAULT 0;
UPDATE profiles SET proxy_required = 1 WHERE proxy_id IS NOT NULL;
"#;

/// v8 adds durable persistence for Hollow's expanded automation plane:
/// - `vault_secrets`: `SecretBox`-sealed site credentials & RFC 6238 TOTP seeds
///   with strict `scheme://host[:port]` origin pinning.
/// - `scoped_tokens`: SHA-256 hashed revocable automation tokens with profile
///   ACLs, capability flags, rate limits, and optional expiry.
/// - `automation_tasks` + `automation_steps`: crash-honest task records and
///   two-phase step journals (`intent_logged` -> `completed` | `failed`).
/// - `automation_playbooks`: hybrid deterministic + `agent_step` workflows with
///   quarantined selector self-healing (`pending_heals_json`).
/// - `automation_batches`: multi-profile fleet batch runs with idempotency keys.
const V8_AUTOMATION_EXPANSION: &str = r#"
CREATE TABLE IF NOT EXISTS vault_secrets (
    id                       TEXT PRIMARY KEY NOT NULL,
    alias                    TEXT NOT NULL UNIQUE,
    primary_origin           TEXT NOT NULL,
    allowed_origins          TEXT NOT NULL DEFAULT '[]',
    profile_id               TEXT,
    allow_non_password_input INTEGER NOT NULL DEFAULT 0,
    sealed_payload           TEXT NOT NULL,
    created_at               TEXT NOT NULL,
    updated_at               TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_vault_secrets_profile ON vault_secrets(profile_id);

CREATE TABLE IF NOT EXISTS scoped_tokens (
    id                 TEXT PRIMARY KEY NOT NULL,
    name               TEXT NOT NULL,
    token_prefix       TEXT NOT NULL,
    token_sha256       TEXT NOT NULL UNIQUE,
    allowed_profiles   TEXT NOT NULL DEFAULT '[]',
    capabilities       TEXT NOT NULL,
    rate_limit_per_min INTEGER NOT NULL DEFAULT 120,
    expires_at         TEXT,
    created_at         TEXT NOT NULL,
    last_used_at       TEXT
);

CREATE TABLE IF NOT EXISTS automation_tasks (
    id                 TEXT PRIMARY KEY NOT NULL,
    profile_id         TEXT NOT NULL,
    batch_id           TEXT,
    playbook_id        TEXT,
    idempotency_key    TEXT UNIQUE,
    state              TEXT NOT NULL,
    task               TEXT NOT NULL,
    spec_json          TEXT NOT NULL,
    closure_tier       TEXT NOT NULL DEFAULT 'auto',
    human_gate_json    TEXT,
    proof_results_json TEXT NOT NULL DEFAULT '[]',
    result             TEXT,
    error              TEXT,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_automation_tasks_profile ON automation_tasks(profile_id);
CREATE INDEX IF NOT EXISTS idx_automation_tasks_state ON automation_tasks(state);

CREATE TABLE IF NOT EXISTS automation_steps (
    task_id    TEXT NOT NULL,
    step_index INTEGER NOT NULL,
    phase      TEXT NOT NULL,
    action_json TEXT NOT NULL,
    outcome    TEXT NOT NULL DEFAULT '',
    url_before TEXT,
    url_after  TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (task_id, step_index),
    FOREIGN KEY (task_id) REFERENCES automation_tasks(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS automation_playbooks (
    id                 TEXT PRIMARY KEY NOT NULL,
    name               TEXT NOT NULL,
    description        TEXT NOT NULL DEFAULT '',
    version            INTEGER NOT NULL DEFAULT 1,
    parameters_json    TEXT NOT NULL DEFAULT '[]',
    steps_json         TEXT NOT NULL,
    proofs_json        TEXT NOT NULL DEFAULT '[]',
    on_locator_miss    TEXT NOT NULL DEFAULT 'quarantine_heal',
    pending_heals_json TEXT NOT NULL DEFAULT '[]',
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS automation_batches (
    id              TEXT PRIMARY KEY NOT NULL,
    name            TEXT NOT NULL,
    idempotency_key TEXT UNIQUE,
    state           TEXT NOT NULL,
    spec_json       TEXT NOT NULL,
    partitions_json TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
"#;

const MIGRATIONS: &[Migration] = &[
    Migration::sql_only(1, "initial", SCHEMA),
    Migration::with_data(
        2,
        "seal_proxy_credentials",
        V2_ADD,
        seal_existing_credentials,
        V2_DROP,
    ),
    Migration::sql_only(3, "browser_settings", V3_SETTINGS),
    Migration::sql_only(4, "cookie_staging", V4_COOKIE_STAGING),
    Migration::sql_only(5, "store_meta", V5_STORE_META),
    Migration::sql_only(6, "drop_personas", V6_DROP_PERSONAS),
    Migration::sql_only(7, "proxy_required", V7_PROXY_REQUIRED),
    Migration::sql_only(8, "automation_expansion", V8_AUTOMATION_EXPANSION),
    Migration::sql_only(9, "automation_schedules", V9_AUTOMATION_SCHEDULES),
    Migration::sql_only(
        10,
        "diagnostics_and_lifecycle",
        V10_DIAGNOSTICS_AND_LIFECYCLE,
    ),
    Migration::sql_only(
        11,
        "calm_agent_workspaces_and_trust",
        V11_CALM_AGENT_WORKSPACES_AND_TRUST,
    ),
    Migration::sql_only(12, "agent_memories", V12_AGENT_MEMORIES),
    Migration::sql_only(13, "profile_engine", V13_PROFILE_ENGINE),
    Migration::sql_only(
        14,
        "autofill_vault_and_receipts",
        V14_AUTOFILL_VAULT_AND_RECEIPTS,
    ),
    Migration::with_data(
        15,
        "profile_tags_folders",
        "",
        ensure_v15_tags_folders_and_backfill,
        "CREATE INDEX IF NOT EXISTS idx_profiles_folder ON profiles(folder);",
    ),
    Migration::with_data(
        16,
        "agent_workflow",
        V16_AGENT_WORKFLOW_TABLES,
        ensure_v16_step_presentation_columns,
        "",
    ),
    Migration::sql_only(
        17,
        "cognitive_autonomy_collaboration",
        V17_COGNITIVE_AUTONOMY_COLLABORATION,
    ),
    Migration::sql_only(18, "companion_mailbox_worker", V18_COMPANION_MAILBOX),
    Migration::sql_only(
        19,
        "drop_retired_automation_tables",
        V19_DROP_RETIRED_AUTOMATION_TABLES,
    ),
    Migration::sql_only(20, "card_transactions_ledger", V20_CARD_TRANSACTIONS),
];

const V20_CARD_TRANSACTIONS: &str = r#"
CREATE TABLE IF NOT EXISTS card_transactions (
    id                  TEXT PRIMARY KEY NOT NULL,
    card_preset_id      TEXT,
    card_alias          TEXT NOT NULL DEFAULT '',
    card_label          TEXT NOT NULL DEFAULT '',
    card_last4          TEXT,
    profile_id          TEXT,
    task_id             TEXT,
    receipt_id          TEXT,
    merchant_origin     TEXT NOT NULL,
    amount_cents        INTEGER,
    currency            TEXT,
    billing_country     TEXT,
    billing_region      TEXT,
    egress_country      TEXT,
    egress_region       TEXT,
    outcome             TEXT NOT NULL,
    decline_code        TEXT,
    three_ds_status     TEXT NOT NULL DEFAULT 'none',
    fill_to_submit_ms   INTEGER,
    submitted_by_human  INTEGER NOT NULL DEFAULT 0,
    matrix_score        REAL,
    matrix_band         TEXT,
    created_at          TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_card_tx_card_created
    ON card_transactions(card_preset_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_card_tx_profile_created
    ON card_transactions(profile_id, created_at DESC);
"#;

const V17_COGNITIVE_AUTONOMY_COLLABORATION: &str = r#"
CREATE TABLE IF NOT EXISTS agent_episodic_logs (
    id              TEXT PRIMARY KEY NOT NULL,
    created_at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_skills (
    id              TEXT PRIMARY KEY NOT NULL,
    name            TEXT NOT NULL UNIQUE,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_task_checkpoints (
    task_id         TEXT PRIMARY KEY NOT NULL,
    profile_id      TEXT NOT NULL,
    goal            TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_event_triggers (
    id              TEXT PRIMARY KEY NOT NULL,
    name            TEXT NOT NULL,
    profile_id      TEXT NOT NULL,
    kind            TEXT NOT NULL,
    goal_template   TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_initiative_budget (
    date_utc        TEXT PRIMARY KEY NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_orchestration_runs (
    id              TEXT PRIMARY KEY NOT NULL,
    goal            TEXT NOT NULL,
    done_criteria   TEXT NOT NULL,
    state           TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_blackboard_entries (
    run_id          TEXT NOT NULL,
    key             TEXT NOT NULL,
    value_json      TEXT NOT NULL,
    author_role     TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    PRIMARY KEY (run_id, key)
);
CREATE TABLE IF NOT EXISTS agent_worker_messages (
    id              TEXT PRIMARY KEY NOT NULL,
    run_id          TEXT NOT NULL,
    seq             INTEGER NOT NULL,
    from_role       TEXT NOT NULL,
    to_role         TEXT NOT NULL,
    artifact_json   TEXT NOT NULL,
    created_at      TEXT NOT NULL
);
"#;

/// v19 drops retired bespoke orchestrator, cognitive memory, skill, recipe, and
/// task-command SQLite tables superseded by Grok Build + `hollow-mcp`.
const V19_DROP_RETIRED_AUTOMATION_TABLES: &str = r#"
DROP TABLE IF EXISTS agent_worker_messages;
DROP TABLE IF EXISTS agent_blackboard_entries;
DROP TABLE IF EXISTS agent_orchestration_runs;
DROP TABLE IF EXISTS agent_episodic_logs;
DROP TABLE IF EXISTS agent_skills;
DROP TABLE IF EXISTS agent_task_checkpoints;
DROP TABLE IF EXISTS agent_event_triggers;
DROP TABLE IF EXISTS agent_initiative_budget;
DROP TABLE IF EXISTS agent_memories;
DROP TABLE IF EXISTS agent_recipes;
DROP TABLE IF EXISTS task_commands;
DROP TABLE IF EXISTS orchestration_runs;
DROP TABLE IF EXISTS worker_messages;
DROP TABLE IF EXISTS blackboard_entries;
DROP TABLE IF EXISTS episodic_logs;
DROP TABLE IF EXISTS stored_skills;
DROP TABLE IF EXISTS task_ledgers;
DROP TABLE IF EXISTS event_triggers;
"#;

const V18_COMPANION_MAILBOX: &str = r#"
CREATE TABLE IF NOT EXISTS companion_devices (
    device_id  TEXT PRIMARY KEY NOT NULL,
    token_id   TEXT NOT NULL,
    name       TEXT NOT NULL,
    created_at TEXT NOT NULL,
    revoked    INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_companion_devices_token ON companion_devices(token_id);

CREATE TABLE IF NOT EXISTS mailbox_cursors (
    device_id  TEXT PRIMARY KEY NOT NULL REFERENCES companion_devices(device_id),
    cursor     INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS mailbox_done (
    action_id   TEXT PRIMARY KEY NOT NULL,
    device_id   TEXT NOT NULL,
    http_status INTEGER NOT NULL DEFAULT 200,
    done_at     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mailbox_done_done_at ON mailbox_done(done_at);
"#;

fn has_column(conn: &Connection, table: &str, col: &str) -> Result<bool, StoreError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for n in names {
        if n? == col {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Idempotent v15 migration: adds `tags` and `folder` to `profiles`, and
/// reconciles any missing v10..v14 tables/columns if a database previously
/// opened under `release-1.0-prep` (which wrote `user_version = 11` before
/// `atlas` added `lifecycle_state`, `engine`, `agent_memories`, and `autofill_presets`).
fn ensure_v15_tags_folders_and_backfill(
    conn: &Connection,
    _secrets: &SecretBox,
) -> Result<(), StoreError> {
    if !has_column(conn, "profiles", "lifecycle_state")? {
        conn.execute_batch(
            "ALTER TABLE profiles ADD COLUMN lifecycle_state TEXT NOT NULL DEFAULT 'quarantined';",
        )?;
    }
    if !has_column(conn, "profiles", "cooldown_until")? {
        conn.execute_batch("ALTER TABLE profiles ADD COLUMN cooldown_until TEXT;")?;
    }
    if !has_column(conn, "profiles", "engine")? {
        conn.execute_batch(
            "ALTER TABLE profiles ADD COLUMN engine TEXT NOT NULL DEFAULT 'vendored';",
        )?;
    }
    if !has_column(conn, "profiles", "tags")? {
        conn.execute_batch("ALTER TABLE profiles ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';")?;
    }
    if !has_column(conn, "profiles", "folder")? {
        conn.execute_batch("ALTER TABLE profiles ADD COLUMN folder TEXT;")?;
    }

    // All CREATE TABLE / CREATE INDEX blocks in V10..V14 use IF NOT EXISTS,
    // except V10's two ALTER TABLE lines handled above.
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS matrix_runs (
            id              TEXT PRIMARY KEY NOT NULL,
            profile_id      TEXT NOT NULL,
            created_at      TEXT NOT NULL,
            mode            TEXT NOT NULL,
            score           REAL NOT NULL,
            band            TEXT NOT NULL,
            l1              REAL NOT NULL,
            l2              REAL NOT NULL,
            l3              REAL NOT NULL,
            l4              REAL NOT NULL,
            gate_multiplier REAL NOT NULL,
            card_term       REAL NOT NULL,
            short_report    TEXT NOT NULL,
            report_json     TEXT NOT NULL,
            FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_matrix_runs_profile_created
            ON matrix_runs(profile_id, created_at DESC);
        CREATE TABLE IF NOT EXISTS proxy_probes (
            proxy_id       TEXT PRIMARY KEY NOT NULL,
            tested_at      TEXT NOT NULL,
            ok             INTEGER NOT NULL,
            stage          TEXT NOT NULL,
            tcp_ms         INTEGER,
            total_ms       INTEGER NOT NULL,
            egress_ip      TEXT,
            egress_country TEXT,
            egress_city    TEXT,
            egress_asn     TEXT,
            ip_class       TEXT,
            message        TEXT NOT NULL,
            report_json    TEXT NOT NULL,
            FOREIGN KEY (proxy_id) REFERENCES proxies(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS profile_velocity_events (
            id         TEXT PRIMARY KEY NOT NULL,
            profile_id TEXT NOT NULL,
            kind       TEXT NOT NULL,
            outcome    TEXT NOT NULL,
            created_at TEXT NOT NULL,
            FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_profile_velocity_profile_created
            ON profile_velocity_events(profile_id, created_at DESC);
        "#,
    )?;
    conn.execute_batch(V11_CALM_AGENT_WORKSPACES_AND_TRUST)?;
    conn.execute_batch(V12_AGENT_MEMORIES)?;
    conn.execute_batch(V14_AUTOFILL_VAULT_AND_RECEIPTS)?;
    Ok(())
}

const V16_AGENT_WORKFLOW_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS agent_recipes (
    id               TEXT PRIMARY KEY NOT NULL,
    name             TEXT NOT NULL,
    prompt           TEXT NOT NULL,
    variables_json   TEXT NOT NULL DEFAULT '[]',
    guardrails_json  TEXT,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_activity (
    id          TEXT PRIMARY KEY NOT NULL,
    source      TEXT NOT NULL,
    profile_id  TEXT,
    task_id     TEXT,
    action      TEXT NOT NULL,
    page        TEXT,
    detail      TEXT,
    created_at  TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_activity_created ON agent_activity(created_at);
CREATE INDEX IF NOT EXISTS idx_agent_activity_profile ON agent_activity(profile_id);
CREATE INDEX IF NOT EXISTS idx_agent_activity_source ON agent_activity(source);

CREATE TABLE IF NOT EXISTS task_commands (
    id           TEXT PRIMARY KEY NOT NULL,
    task_id      TEXT NOT NULL,
    command      TEXT NOT NULL,
    payload_json TEXT,
    created_at   TEXT NOT NULL,
    consumed_at  TEXT
);

CREATE INDEX IF NOT EXISTS idx_task_commands_pending
    ON task_commands(task_id, consumed_at);
"#;

fn ensure_v16_step_presentation_columns(
    conn: &Connection,
    _secrets: &SecretBox,
) -> Result<(), StoreError> {
    if !has_column(conn, "automation_steps", "label")? {
        conn.execute_batch("ALTER TABLE automation_steps ADD COLUMN label TEXT;")?;
    }
    if !has_column(conn, "automation_steps", "screenshot")? {
        conn.execute_batch("ALTER TABLE automation_steps ADD COLUMN screenshot TEXT;")?;
    }
    if !has_column(conn, "automation_steps", "elapsed_ms")? {
        conn.execute_batch("ALTER TABLE automation_steps ADD COLUMN elapsed_ms INTEGER;")?;
    }
    Ok(())
}

/// v14 adds encrypted Saved Cards, Personal Detail Presets, Business/Tax Entity
/// packs, Blind Document presets (`autofill_presets`), and immutable
/// metadata-only Fill Audit Receipts (`autofill_receipts`).
const V14_AUTOFILL_VAULT_AND_RECEIPTS: &str = r#"
CREATE TABLE IF NOT EXISTS autofill_presets (
    id              TEXT PRIMARY KEY NOT NULL,
    kind            TEXT NOT NULL,
    alias           TEXT NOT NULL UNIQUE,
    label           TEXT NOT NULL,
    tier            INTEGER NOT NULL DEFAULT 1,
    profile_id      TEXT,
    country_code    TEXT,
    metadata_json   TEXT NOT NULL DEFAULT '{}',
    sealed_payload  TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS idx_autofill_presets_kind
    ON autofill_presets(kind);
CREATE INDEX IF NOT EXISTS idx_autofill_presets_profile
    ON autofill_presets(profile_id);

CREATE TABLE IF NOT EXISTS autofill_receipts (
    id                 TEXT PRIMARY KEY NOT NULL,
    task_id            TEXT,
    profile_id         TEXT,
    origin             TEXT NOT NULL,
    preset_id          TEXT NOT NULL,
    preset_alias       TEXT NOT NULL,
    preset_kind        TEXT NOT NULL,
    preset_label       TEXT NOT NULL,
    fields_filled_json TEXT NOT NULL DEFAULT '[]',
    approval_source    TEXT NOT NULL,
    visible_total      TEXT,
    status             TEXT NOT NULL DEFAULT 'filled',
    submitted_by_human INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_autofill_receipts_created
    ON autofill_receipts(created_at DESC);
"#;

/// v13 persists the per-profile browser engine preference (`vendored` default,
/// `hollow` opt-in for Hollow's native fingerprinting Chromium fork).
const V13_PROFILE_ENGINE: &str = r#"
ALTER TABLE profiles ADD COLUMN engine TEXT NOT NULL DEFAULT 'vendored';
"#;

const V12_AGENT_MEMORIES: &str = r#"
CREATE TABLE IF NOT EXISTS agent_memories (
    id                    TEXT PRIMARY KEY NOT NULL,
    account_id            TEXT NOT NULL DEFAULT 'local-default',
    profile_id            TEXT,
    origin                TEXT NOT NULL DEFAULT '*',
    kind                  TEXT NOT NULL,
    trigger_keywords      TEXT NOT NULL DEFAULT '',
    title                 TEXT NOT NULL,
    content               TEXT NOT NULL,
    confidence            REAL NOT NULL DEFAULT 0.78,
    recall_count          INTEGER NOT NULL DEFAULT 0,
    success_count         INTEGER NOT NULL DEFAULT 0,
    fail_count            INTEGER NOT NULL DEFAULT 0,
    avg_steps_to_complete REAL,
    source_task_id        TEXT,
    created_at            TEXT NOT NULL,
    updated_at            TEXT NOT NULL,
    last_recalled_at      TEXT,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_memories_account_origin
    ON agent_memories(account_id, origin, confidence DESC, recall_count DESC);
CREATE INDEX IF NOT EXISTS idx_agent_memories_account_updated
    ON agent_memories(account_id, updated_at DESC);
"#;

const V11_CALM_AGENT_WORKSPACES_AND_TRUST: &str = r#"
CREATE TABLE IF NOT EXISTS task_workspaces (
    task_id         TEXT PRIMARY KEY NOT NULL,
    profile_id      TEXT NOT NULL,
    goal            TEXT NOT NULL,
    milestones_json TEXT NOT NULL DEFAULT '[]',
    entities_json   TEXT NOT NULL DEFAULT '[]',
    updated_at      TEXT NOT NULL,
    FOREIGN KEY (task_id) REFERENCES automation_tasks(id) ON DELETE CASCADE,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_task_workspaces_profile
    ON task_workspaces(profile_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS profile_origin_trust (
    profile_id          TEXT NOT NULL,
    origin              TEXT NOT NULL,
    clean_runs          INTEGER NOT NULL DEFAULT 0,
    undo_or_yield_count INTEGER NOT NULL DEFAULT 0,
    trust_tier          TEXT NOT NULL DEFAULT 'stage',
    muted_triggers_json TEXT NOT NULL DEFAULT '[]',
    updated_at          TEXT NOT NULL,
    PRIMARY KEY (profile_id, origin),
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);
"#;

const V10_DIAGNOSTICS_AND_LIFECYCLE: &str = r#"
ALTER TABLE profiles ADD COLUMN lifecycle_state TEXT NOT NULL DEFAULT 'quarantined';
ALTER TABLE profiles ADD COLUMN cooldown_until TEXT;

CREATE TABLE IF NOT EXISTS matrix_runs (
    id              TEXT PRIMARY KEY NOT NULL,
    profile_id      TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    mode            TEXT NOT NULL,
    score           REAL NOT NULL,
    band            TEXT NOT NULL,
    l1              REAL NOT NULL,
    l2              REAL NOT NULL,
    l3              REAL NOT NULL,
    l4              REAL NOT NULL,
    gate_multiplier REAL NOT NULL,
    card_term       REAL NOT NULL,
    short_report    TEXT NOT NULL,
    report_json     TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_matrix_runs_profile_created
    ON matrix_runs(profile_id, created_at DESC);

CREATE TABLE IF NOT EXISTS proxy_probes (
    proxy_id       TEXT PRIMARY KEY NOT NULL,
    tested_at      TEXT NOT NULL,
    ok             INTEGER NOT NULL,
    stage          TEXT NOT NULL,
    tcp_ms         INTEGER,
    total_ms       INTEGER NOT NULL,
    egress_ip      TEXT,
    egress_country TEXT,
    egress_city    TEXT,
    egress_asn     TEXT,
    ip_class       TEXT,
    message        TEXT NOT NULL,
    report_json    TEXT NOT NULL,
    FOREIGN KEY (proxy_id) REFERENCES proxies(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS profile_velocity_events (
    id         TEXT PRIMARY KEY NOT NULL,
    profile_id TEXT NOT NULL,
    kind       TEXT NOT NULL,
    outcome    TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_profile_velocity_profile_created
    ON profile_velocity_events(profile_id, created_at DESC);
"#;

/// Recurring schedule rows. The full [`crate::automation::ScheduleSpec`] is
/// kept as JSON in one column rather than flattened: a schedule is read and
/// written whole by the scheduler, and nothing filters on the inner fields,
/// so a column per knob would buy nothing. `active` is the one exception
/// because activation is the only field a dedicated endpoint toggles.
const V9_AUTOMATION_SCHEDULES: &str = r#"
CREATE TABLE IF NOT EXISTS automation_schedules (
    id                 TEXT PRIMARY KEY NOT NULL,
    name               TEXT NOT NULL,
    profile_id         TEXT NOT NULL,
    active             INTEGER NOT NULL DEFAULT 0,
    idempotency_key    TEXT UNIQUE,
    spec_json          TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL,
    FOREIGN KEY (profile_id) REFERENCES profiles(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_automation_schedules_profile
    ON automation_schedules(profile_id);
CREATE INDEX IF NOT EXISTS idx_automation_schedules_active
    ON automation_schedules(active);
"#;

/// Adds a JSON column rather than a column per setting: the set of knobs a
/// browser grows over time, and a migration per knob would not scale. The cost
/// is that SQLite cannot filter on a setting, which nothing needs to do.
const V3_SETTINGS: &str = r#"
ALTER TABLE profiles ADD COLUMN browser_settings TEXT NOT NULL DEFAULT '{}';
"#;

/// Moves plaintext credentials already on disk into the sealed column.
///
/// Runs as part of the v2 migration, before the old columns are dropped, so
/// there is no window in which a credential exists in neither place.
fn seal_existing_credentials(conn: &Connection, secrets: &SecretBox) -> Result<(), StoreError> {
    // Note this reads the plaintext columns directly. It is the one place in
    // the crate that is allowed to, and it exists solely to empty them.
    let mut stmt = conn.prepare(
        "SELECT id, username, password FROM proxies
         WHERE username IS NOT NULL OR password IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;

    let mut pending = Vec::new();
    for row in rows {
        pending.push(row?);
    }
    drop(stmt);

    for (id, username, password) in pending {
        let creds = hollow_core::ProxyCredentials {
            username: username.unwrap_or_default(),
            password: password.unwrap_or_default(),
        };
        let sealed = proxy::seal_credentials(secrets, &id, &creds)?;
        conn.execute(
            "UPDATE proxies SET credentials = ?1 WHERE id = ?2",
            params![sealed, id],
        )?;
    }
    Ok(())
}

mod migrate {
    use super::{SecretBox, StoreError};
    use rusqlite::Connection;

    pub(super) fn apply(conn: &Connection, secrets: &SecretBox) -> Result<(), StoreError> {
        let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (index, m) in super::MIGRATIONS.iter().enumerate() {
            if m.version <= current {
                continue;
            }
            conn.execute_batch("BEGIN")
                .and_then(|_| conn.execute_batch(m.sql))
                .map_err(|e| StoreError::Migration {
                    index,
                    message: format!("{} (v{}): {e}", m.name, m.version),
                })?;
            // Inside the same transaction as the schema change, so a failure to
            // seal rolls the column add and drop back with it.
            if let Some(data) = m.data {
                data(conn, secrets).map_err(|e| StoreError::Migration {
                    index,
                    message: format!("{} (v{}): {e}", m.name, m.version),
                })?;
            }
            if !m.sql_after.is_empty() {
                conn.execute_batch(m.sql_after)
                    .map_err(|e| StoreError::Migration {
                        index,
                        message: format!("{} (v{}, finalising): {e}", m.name, m.version),
                    })?;
            }
            // PRAGMA cannot be parameterised, and the value is an integer we
            // control, so interpolation is safe here.
            conn.execute_batch(&format!("PRAGMA user_version = {}", m.version))
                .and_then(|_| conn.execute_batch("COMMIT"))
                .map_err(|e| StoreError::Migration {
                    index,
                    message: format!("finalising {}: {e}", m.name),
                })?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn latest_version() -> i64 {
        super::MIGRATIONS.last().map(|m| m.version).unwrap_or(0)
    }
}

/// Inserts or updates a profile.
pub fn upsert_profile(conn: &Connection, p: &Profile) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO profiles (id, name, identity_id, proxy_id, color,
                               max_width, max_height, min_width, min_height,
                               observed_egress_ip, created_at, updated_at,
                               browser_settings, proxy_required,
                               lifecycle_state, cooldown_until, engine,
                               tags, folder)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
         ON CONFLICT(id) DO UPDATE SET
             name=excluded.name, identity_id=excluded.identity_id,
             proxy_id=excluded.proxy_id,
             color=excluded.color, max_width=excluded.max_width,
             max_height=excluded.max_height, min_width=excluded.min_width,
             min_height=excluded.min_height,
             observed_egress_ip=excluded.observed_egress_ip,
             browser_settings=excluded.browser_settings,
             proxy_required=excluded.proxy_required,
             lifecycle_state=excluded.lifecycle_state,
             cooldown_until=excluded.cooldown_until,
             engine=excluded.engine,
             tags=excluded.tags,
             folder=excluded.folder,
             updated_at=excluded.updated_at",
        params![
            p.id.to_string(),
            p.name,
            p.identity_id.map(|i| i.to_string()),
            p.proxy_id.map(|i| i.to_string()),
            p.color.as_str(),
            p.geometry.max_width,
            p.geometry.max_height,
            p.geometry.min_width,
            p.geometry.min_height,
            p.observed_egress_ip,
            ts(p.created_at),
            ts(p.updated_at),
            // Serialised, not normalised. The settings type owns its own
            // validation and its own defaults, so storing it verbatim keeps one
            // definition of what a setting means.
            serde_json::to_string(&p.settings).unwrap_or_else(|_| "{}".to_string()),
            i64::from(p.proxy_required),
            p.lifecycle_state.as_str(),
            p.cooldown_until,
            p.engine.as_str(),
            serde_json::to_string(&p.tags).unwrap_or_else(|_| "[]".to_string()),
            p.folder,
        ],
    )?;
    Ok(())
}

/// The current time, in the format the store writes timestamps in.
///
/// Exposed so a caller that amends a row can stamp `updated_at` without taking
/// its own dependency on `time`, and so every write in the system agrees on what
/// "now" means and how it is serialised. Timestamps are storage metadata, so
/// the layer that persists them is the layer that should hand them out.
pub fn now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc()
}

pub fn get_profile(conn: &Connection, id: &ProfileId) -> Result<Profile, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, name, identity_id, proxy_id, color,
                max_width, max_height, min_width, min_height,
                observed_egress_ip, created_at, updated_at, browser_settings,
                proxy_required, lifecycle_state, cooldown_until, engine,
                tags, folder
         FROM profiles WHERE id = ?1",
    )?;
    let row = stmt
        .query_row([id.to_string()], row_to_profile)
        .optional()?;
    row.ok_or(StoreError::NotFound(*id))
}

/// Deletes a profile.
///
/// Reports a miss rather than succeeding quietly: a caller that deleted the
/// same id twice has a bug or a stale view, and telling it so is worth more than
/// the convenience of an idempotent-looking success.
pub fn delete_profile(conn: &Connection, id: &ProfileId) -> Result<(), StoreError> {
    let gone = conn.execute("DELETE FROM profiles WHERE id = ?1", [id.to_string()])?;
    if gone == 0 {
        return Err(StoreError::NotFound(*id));
    }
    Ok(())
}

/// All profiles, ordered by name for stable presentation.
pub fn list_profiles(conn: &Connection) -> Result<Vec<Profile>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, name, identity_id, proxy_id, color,
                max_width, max_height, min_width, min_height,
                observed_egress_ip, created_at, updated_at, browser_settings,
                proxy_required, lifecycle_state, cooldown_until, engine,
                tags, folder
         FROM profiles ORDER BY name COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], row_to_profile)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn count_profiles(conn: &Connection) -> Result<i64, StoreError> {
    Ok(conn.query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get(0))?)
}

/// Reads the settings blob, tolerating one this version cannot understand.
///
/// A settings blob that fails to parse falls back to the defaults rather than
/// failing the read. The alternative is that a profile written by a newer
/// Hollow becomes unreadable, and a profile the user cannot list is a profile
/// they cannot delete - a downgrade that strands data instead of degrading.
fn parse_settings(raw: &str) -> rusqlite::Result<hollow_core::BrowserSettings> {
    if raw.trim().is_empty() {
        return Ok(hollow_core::BrowserSettings::default());
    }
    Ok(serde_json::from_str(raw).unwrap_or_default())
}

fn row_to_profile(row: &rusqlite::Row<'_>) -> rusqlite::Result<Profile> {
    use hollow_core::profile::WindowColor;
    use hollow_core::{ProxyId, WindowGeometry};

    let id_str: String = row.get(0)?;
    let id = ProfileId::from_uuid(uuid::Uuid::parse_str(&id_str).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e.into())
    })?);

    let opt_id = |i: usize| -> rusqlite::Result<Option<uuid::Uuid>> {
        match row.get::<_, Option<String>>(i)? {
            None => Ok(None),
            Some(s) => Ok(Some(uuid::Uuid::parse_str(&s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
            })?)),
        }
    };

    Ok(Profile {
        id,
        name: row.get(1)?,
        identity_id: opt_id(2)?.map(hollow_core::IdentityId::from_uuid),
        proxy_id: opt_id(3)?.map(ProxyId::from_uuid),
        proxy_required: row.get::<_, i64>(13)? != 0,
        engine: hollow_core::ProfileEngine::from_str_lossy(&row.get::<_, String>(16)?),
        color: WindowColor::parse(row.get::<_, String>(4)?),
        geometry: WindowGeometry {
            max_width: row.get(5)?,
            max_height: row.get(6)?,
            min_width: row.get(7)?,
            min_height: row.get(8)?,
        },
        settings: parse_settings(&row.get::<_, String>(12)?)?,
        observed_egress_ip: row.get(9)?,
        lifecycle_state: hollow_core::ProfileLifecycleState::from_str_lossy(
            &row.get::<_, String>(14)?,
        ),
        cooldown_until: row.get(15)?,
        created_at: parse_ts(&row.get::<_, String>(10)?),
        updated_at: parse_ts(&row.get::<_, String>(11)?),
        tags: serde_json::from_str(&row.get::<_, String>(17)?).unwrap_or_default(),
        folder: row.get(18)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::{Profile, ProxyConfig, ProxyKind};

    /// A throwaway directory that cleans itself up.
    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!(
                "hollow-{tag}-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        fn join(&self, n: &str) -> std::path::PathBuf {
            self.0.join(n)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Every byte on disk for this database, including the WAL.
    ///
    /// The WAL matters. A write can sit in `hollow.db-wal` rather than the main
    /// file, so scanning only the main file would happily pass while the
    /// plaintext sat in the sidecar.
    fn bytes_on_disk(db: &std::path::Path) -> Vec<u8> {
        let mut all = Vec::new();
        for suffix in ["", "-wal", "-shm"] {
            let mut p = db.as_os_str().to_os_string();
            p.push(suffix);
            if let Ok(b) = std::fs::read(std::path::Path::new(&p)) {
                all.extend_from_slice(&b);
            }
        }
        all
    }

    fn proxy_with_password(password: &str) -> ProxyConfig {
        ProxyConfig::new("residential", ProxyKind::Socks5, "proxy.example", 1080)
            .with_credentials("alice", password)
    }

    /// The headline guarantee of this phase: a password written through the
    /// store does not appear anywhere in the database files.
    #[test]
    fn a_password_never_reaches_disk_in_the_clear() {
        let dir = TempDir::new("sealed");
        let db = dir.join("hollow.db");
        let secrets = test_secrets();
        let conn = open(&db, &secrets).unwrap();

        let secret = "correct-horse-battery-staple";
        ProxyStore::new(&conn, &secrets)
            .upsert(&proxy_with_password(secret))
            .unwrap();
        drop(conn);

        let on_disk = bytes_on_disk(&db);
        assert!(
            !on_disk
                .windows(secret.len())
                .any(|w| w == secret.as_bytes()),
            "the password was found verbatim in the database files"
        );
        // The username too: it is half of a shared secret often, and it was
        // sitting in the same plaintext column.
        assert!(
            !on_disk.windows(5).any(|w| w == b"alice"),
            "the username was found verbatim in the database files"
        );
        // Sanity check that the scan can actually find a string when there is
        // one. Without this, a scan that silently reads nothing would make every
        // assertion above vacuously true.
        assert!(on_disk.windows(7).any(|w| w == b"proxies"));
    }

    /// Builds a v1 database the way an older build would have left it: plaintext
    /// credential columns, `user_version` at 1.
    fn write_legacy_v1_db(path: &std::path::Path, id: &str, password: &str) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch("PRAGMA user_version = 1").unwrap();
        conn.execute(
            "INSERT INTO proxies (id, name, kind, host, port, username, password,
                                  socks_remote_dns, expected_country, expected_ip)
             VALUES (?1,'legacy','socks5','proxy.example',1080,'bob',?2,1,NULL,NULL)",
            rusqlite::params![id, password],
        )
        .unwrap();
        conn.close().unwrap();
    }

    /// A database written by the previous schema must come out the other side
    /// with its credential still readable and its plaintext gone.
    #[test]
    fn a_legacy_plaintext_row_is_sealed_on_open() {
        let dir = TempDir::new("legacy");
        let db = dir.join("hollow.db");
        let id = hollow_core::ProxyId::new();
        let secret = "legacy-secret-value";
        write_legacy_v1_db(&db, &id.to_string(), secret);

        let before = bytes_on_disk(&db);
        assert!(
            before.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "the fixture must start out genuinely plaintext, or this test proves nothing"
        );

        let secrets = test_secrets();
        let conn = open(&db, &secrets).unwrap();

        // Still readable, byte for byte.
        let got = ProxyStore::new(&conn, &secrets)
            .get_with_credentials(&id)
            .unwrap();
        assert!(got.has_credentials);
        let creds = got.config.credentials.unwrap();
        assert_eq!(creds.username, "bob");
        assert_eq!(creds.password, secret);

        drop(conn);
        let after = bytes_on_disk(&db);
        assert!(
            !after.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "the migrated database still contains the plaintext password"
        );
    }

    /// The plaintext columns are not just unused, they are gone, so nothing can
    /// write to them by accident later.
    #[test]
    fn the_plaintext_columns_are_dropped_after_migration() {
        let dir = TempDir::new("cols");
        let db = dir.join("hollow.db");
        let id = hollow_core::ProxyId::new();
        write_legacy_v1_db(&db, &id.to_string(), "x");

        let secrets = test_secrets();
        let conn = open(&db, &secrets).unwrap();

        let has = |col: &str| -> bool {
            conn.prepare(&format!("SELECT {col} FROM proxies LIMIT 1"))
                .is_ok()
        };
        assert!(has("credentials"), "credentials column must exist");
        assert!(!has("username"), "username column must be gone");
        assert!(!has("password"), "password column must be gone");
    }

    /// A v1 database with no credentials at all must migrate without inventing
    /// any. Sealing an empty pair would look like a proxy that has a password.
    #[test]
    fn a_legacy_row_without_credentials_stays_without() {
        let dir = TempDir::new("nocreds");
        let db = dir.join("hollow.db");
        let id = hollow_core::ProxyId::new();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch("PRAGMA user_version = 1").unwrap();
        conn.execute(
            "INSERT INTO proxies (id, name, kind, host, port, username, password,
                                  socks_remote_dns, expected_country, expected_ip)
             VALUES (?1,'no-creds','socks5','proxy.example',1080,NULL,NULL,1,NULL,NULL)",
            [id.to_string()],
        )
        .unwrap();
        conn.close().unwrap();

        let secrets = test_secrets();
        let conn = open(&db, &secrets).unwrap();
        let got = ProxyStore::new(&conn, &secrets)
            .get_with_credentials(&id)
            .unwrap();
        assert!(!got.has_credentials);
        assert!(got.config.credentials.is_none());
    }

    #[test]
    fn round_trip_preserves_all_fields() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let mut p = Profile::new("alpha".into()).unwrap();
        p.observed_egress_ip = Some("203.0.113.9".into());
        p.geometry.min_width = Some(400);
        upsert_profile(&conn, &p).unwrap();

        let got = get_profile(&conn, &p.id).unwrap();
        assert_eq!(got.name, "alpha");
        assert_eq!(got.color, p.color);
        assert_eq!(got.observed_egress_ip.as_deref(), Some("203.0.113.9"));
        assert_eq!(got.geometry.min_width, Some(400));
        assert_eq!(got.created_at, p.created_at);
    }

    #[test]
    fn upsert_updates_in_place() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let mut p = Profile::new("alpha".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();
        p.name = "renamed".into();
        p.touch();
        upsert_profile(&conn, &p).unwrap();

        assert_eq!(count_profiles(&conn).unwrap(), 1);
        assert_eq!(get_profile(&conn, &p.id).unwrap().name, "renamed");
    }

    #[test]
    fn missing_profile_is_an_error() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        assert!(matches!(
            get_profile(&conn, &ProfileId::new()),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn list_is_sorted_case_insensitively() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        for n in ["Zebra", "apple", "Mango"] {
            upsert_profile(&conn, &Profile::new(n.into()).unwrap()).unwrap();
        }
        let names: Vec<String> = list_profiles(&conn)
            .unwrap()
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, vec!["apple", "Mango", "Zebra"]);
    }

    #[test]
    fn deleting_a_profile_cascades_to_locks() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let p = Profile::new("alpha".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();
        conn.execute(
            "INSERT INTO profile_locks (profile_id, pid, pid_start_time, acquired_at)
             VALUES (?1, 1, 'x', 'now')",
            [p.id.to_string()],
        )
        .unwrap();
        delete_profile(&conn, &p.id).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM profile_locks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn migrations_set_user_version() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), migrate::latest_version());
    }

    /// The first open writes the proof; the second open under the same key
    /// agrees with it. Without this the "key changed" verdict below would be
    /// indistinguishable from "never checked".
    #[test]
    fn the_same_key_proves_itself_on_reopen() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        assert_eq!(key_proof(&conn, &secrets).unwrap(), KeyProof::Same);
    }

    /// Opening with a wrong master key or an unsupported newer schema must fail
    /// closed BEFORE modifying any schema version, proof row, or credentials,
    /// while explicit [`rebind_master_key`] creates a verified restorable backup
    /// and rebinds cleanly.
    #[test]
    fn wrong_key_and_newer_schema_fail_closed_without_mutating_the_store() {
        let dir = TempDir::new("keyproof-failclosed");
        let path = dir.0.join("hollow.db");

        let old = SecretBox::new(&MasterKey::from_bytes([1u8; 32]));
        let id = {
            let conn = open(&path, &old).unwrap();
            let proxy = hollow_core::ProxyConfig::new(
                "residential",
                hollow_core::ProxyKind::Socks5,
                "proxy.example",
                1080,
            )
            .with_credentials("user", "hunter2");
            ProxyStore::new(&conn, &old).upsert(&proxy).unwrap();
            proxy.id
        };

        // 1. Opening with a wrong key fails closed and preserves original proof & data.
        let wrong = SecretBox::new(&MasterKey::from_bytes([2u8; 32]));
        let err = match open(&path, &wrong) {
            Ok(_) => panic!("wrong key should have been refused"),
            Err(e) => e,
        };
        assert!(matches!(err, StoreError::MasterKeyMismatch), "got {err:?}");

        // Reopening with the original key still works and decrypts "hunter2".
        {
            let conn = open(&path, &old).unwrap();
            assert_eq!(key_proof(&conn, &old).unwrap(), KeyProof::Same);
            let stored = ProxyStore::new(&conn, &old)
                .get_with_credentials(&id)
                .unwrap();
            assert_eq!(
                stored.config.credentials.as_ref().unwrap().password,
                "hunter2"
            );
        }

        // 2. Unsupported newer schema version fails closed without touching user_version.
        let future_path = dir.0.join("future.db");
        std::fs::copy(&path, &future_path).unwrap();
        {
            let raw = Connection::open(&future_path).unwrap();
            raw.execute_batch(&format!(
                "PRAGMA user_version = {}",
                latest_schema_version() + 5
            ))
            .unwrap();
        }
        let future_err = match open(&future_path, &old) {
            Ok(_) => panic!("future schema should have been refused"),
            Err(e) => e,
        };
        assert!(
            matches!(future_err, StoreError::UnsupportedSchemaVersion { .. }),
            "got {future_err:?}"
        );
        {
            let raw = Connection::open(&future_path).unwrap();
            assert_eq!(schema_version(&raw).unwrap(), latest_schema_version() + 5);
        }

        // 3. Explicit rebind_master_key writes a verified restorable backup and rebinds.
        let (backup_path, cleared) = rebind_master_key(&path, &wrong).unwrap();
        assert_eq!(cleared, 1);
        assert!(backup_path.is_file());

        // Rebound DB opens under `wrong` with summary intact and unreadable secret cleared.
        {
            let conn = open(&path, &wrong).unwrap();
            assert_eq!(key_proof(&conn, &wrong).unwrap(), KeyProof::Same);
            let summary = ProxyStore::new(&conn, &wrong).get_summary(&id).unwrap();
            assert_eq!(summary.name, "residential");
        }

        // Backup still opens under `old` with "hunter2" intact!
        {
            let bak_conn = open(&backup_path, &old).unwrap();
            let stored = ProxyStore::new(&bak_conn, &old)
                .get_with_credentials(&id)
                .unwrap();
            assert_eq!(
                stored.config.credentials.as_ref().unwrap().password,
                "hunter2"
            );
        }
    }

    /// Reading the proof must not create it: `key_proof` is the question,
    /// `prove_the_key` is the write. A database opened read-only for a
    /// diagnostic still has to answer.
    #[test]
    fn reading_the_proof_does_not_write_one() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        conn.execute("DELETE FROM store_meta WHERE key = ?1", [KEY_PROOF])
            .unwrap();
        assert_eq!(key_proof(&conn, &secrets).unwrap(), KeyProof::FirstOpen);
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM store_meta", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "asking is not writing");
    }

    #[test]
    fn reopening_is_idempotent() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        let p = Profile::new("alpha".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();
        migrate::apply(&conn, &secrets).unwrap();
        assert_eq!(count_profiles(&conn).unwrap(), 1);
    }

    #[test]
    fn open_creates_parent_directories() {
        let dir = std::env::temp_dir().join(format!("hollow-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("nested").join("hollow.db");
        let conn = open(&path, &test_secrets()).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), migrate::latest_version());
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unparseable_uuid_column_is_an_error() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        conn.execute(
            "INSERT INTO profiles (id, name, color, max_width, max_height, created_at, updated_at)
             VALUES ('not-a-uuid', 'x', '#fff', 1, 1, 'now', 'now')",
            [],
        )
        .unwrap();
        // Enumerate rather than look up by id: the stored id is the corrupt one.
        let err = list_profiles(&conn).unwrap_err();
        assert!(matches!(err, StoreError::Sqlite(_)), "got {err:?}");
    }

    #[test]
    fn corrupt_colour_falls_back_to_default() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        conn.execute(
            "INSERT INTO profiles (id, name, color, max_width, max_height, created_at, updated_at)
             VALUES (?1, 'x', 'not-a-colour', 1, 1, 'now', 'now')",
            [ProfileId::new().to_string()],
        )
        .unwrap();
        let p = list_profiles(&conn).unwrap().pop().unwrap();
        assert_eq!(p.color.as_str(), "#adb1eb");
    }

    #[test]
    fn browser_settings_survive_a_write_and_read() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let mut p = Profile::new("configured".into()).unwrap();
        p.settings = hollow_core::BrowserSettings {
            headless: true,
            user_agent: Some("Hollow/1.0".into()),
            timezone: Some("Europe/London".into()),
            hide_automation: true,
            extra_args: vec!["--mute-audio".into()],
            ..Default::default()
        };
        upsert_profile(&conn, &p).unwrap();

        let back = get_profile(&conn, &p.id).unwrap();
        assert_eq!(back.settings, p.settings, "settings did not round-trip");
    }

    /// The point of the JSON column: a profile written before this feature has
    /// no settings, and must come back as the shipped defaults.
    #[test]
    fn a_profile_with_no_settings_reads_as_the_defaults() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let p = Profile::new("legacy".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();

        let back = get_profile(&conn, &p.id).unwrap();
        assert_eq!(
            back.settings,
            hollow_core::BrowserSettings::default(),
            "an unconfigured profile should not invent settings"
        );
    }

    /// A blob this version cannot parse must not make the profile unreadable. A
    /// profile you cannot list is a profile you cannot delete.
    #[test]
    fn an_unparseable_settings_blob_degrades_rather_than_failing() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let p = Profile::new("future".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();
        conn.execute(
            "UPDATE profiles SET browser_settings = ?1 WHERE id = ?2",
            params!["{\"invented_by_a_newer_version\": true}", p.id.to_string()],
        )
        .unwrap();

        let back = get_profile(&conn, &p.id).unwrap();
        // A blob from a newer version degrades to the per-field serde defaults,
        // not to `BrowserSettings::default()`. The two deliberately differ on
        // `homepage`: a stored blob that omits it keeps `None` on upgrade (no
        // surprise redirect for an existing profile), while only *new* profiles
        // get `DEFAULT_HOMEPAGE` via `Default`.
        let degraded = serde_json::from_str::<hollow_core::BrowserSettings>("{}").unwrap();
        assert_eq!(back.settings, degraded);
    }

    #[test]
    fn updating_settings_leaves_the_rest_of_the_profile_alone() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        let mut p = Profile::new("edit".into()).unwrap();
        upsert_profile(&conn, &p).unwrap();

        p.settings.headless = true;
        p.settings.extra_args = vec!["--lang=de".into()];
        p.updated_at = time::OffsetDateTime::now_utc();
        upsert_profile(&conn, &p).unwrap();

        let back = get_profile(&conn, &p.id).unwrap();
        assert!(back.settings.headless);
        assert_eq!(back.settings.extra_args, vec!["--lang=de"]);
        assert_eq!(back.name, "edit", "editing settings renamed the profile");
    }

    #[test]
    fn the_schema_advanced_to_the_settings_migration() {
        let conn = open_in_memory(&test_secrets()).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), migrate::latest_version());
        assert!(migrate::latest_version() >= 3);
    }

    #[test]
    fn populated_v5_personas_migrate_cleanly_to_v6() {
        let dir = TempDir::new("v5-to-v6");
        let db = dir.join("hollow.db");
        let profile_id = ProfileId::new();
        let persona_id = uuid::Uuid::new_v4().to_string();

        // Build a populated v5 database (with the legacy `personas` table and
        // `profiles.persona_id` column).
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(SCHEMA).unwrap();
            conn.execute_batch(V2_ADD).unwrap();
            conn.execute_batch(V2_DROP).unwrap();
            conn.execute_batch(V3_SETTINGS).unwrap();
            conn.execute_batch(V4_COOKIE_STAGING).unwrap();
            conn.execute_batch(V5_STORE_META).unwrap();
            conn.execute_batch("PRAGMA user_version = 5").unwrap();
            conn.execute(
                "INSERT INTO personas (id, fields) VALUES (?1, ?2)",
                params![
                    persona_id,
                    r#"{"email":"alice@example.com","phone":"+1-555-0100"}"#
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO profiles (id, name, persona_id, color, max_width, max_height, created_at, updated_at)
                 VALUES (?1, 'v5-user', ?2, '#adb1eb', 1512, 982, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                params![profile_id.to_string(), persona_id],
            )
            .unwrap();
        }

        let secrets = test_secrets();
        let conn = open(&db, &secrets).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), latest_schema_version());
        let profile = get_profile(&conn, &profile_id).unwrap();
        assert_eq!(profile.name, "v5-user");
        assert!(!profile.proxy_required);
        assert_eq!(profile.engine, hollow_core::ProfileEngine::Vendored);
        assert!(
            conn.prepare("SELECT * FROM personas LIMIT 1").is_err(),
            "personas table must be dropped at v6"
        );
        assert!(
            conn.prepare("SELECT persona_id FROM profiles LIMIT 1")
                .is_err(),
            "profiles.persona_id column must be dropped at v6"
        );
    }

    #[test]
    fn concurrent_open_sets_busy_timeout_and_allows_shared_wal_access() {
        let dir = TempDir::new("concurrent-wal-open");
        let db = dir.join("hollow.db");
        let secrets = test_secrets();

        let conn_api = open(&db, &secrets).unwrap();
        let timeout_ms: i64 = conn_api
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(timeout_ms, 5000);

        // Simulate `hollow-api` holding an active read cursor / WAL snapshot
        // while `hollow-mcp` opens the same database file concurrently.
        let mut stmt = conn_api.prepare("SELECT id FROM profiles").unwrap();
        let _rows = stmt.query([]).unwrap();

        let conn_mcp = open(&db, &secrets).unwrap();
        let mcp_timeout_ms: i64 = conn_mcp
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mcp_timeout_ms, 5000);
        assert_eq!(list_profiles(&conn_mcp).unwrap().len(), 0);
    }

    #[test]
    fn profile_engine_defaults_to_vendored_and_round_trips_hollow() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();

        let mut p = Profile::new("native-test".into()).unwrap();
        assert_eq!(p.engine, hollow_core::ProfileEngine::Vendored);
        upsert_profile(&conn, &p).unwrap();
        assert_eq!(
            get_profile(&conn, &p.id).unwrap().engine,
            hollow_core::ProfileEngine::Vendored
        );

        p.engine = hollow_core::ProfileEngine::Hollow;
        upsert_profile(&conn, &p).unwrap();
        assert_eq!(
            get_profile(&conn, &p.id).unwrap().engine,
            hollow_core::ProfileEngine::Hollow
        );
        let listed = list_profiles(&conn).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].engine, hollow_core::ProfileEngine::Hollow);
    }

    #[test]
    fn v9_v11_release_prep_and_v13_live_databases_all_upgrade_cleanly_to_v16() {
        let secrets = test_secrets();

        // 1. Live v13 database (`atlas` shape before autofill/tags/workflow)
        {
            let dir = TempDir::new("v13-live-upgrade");
            let db = dir.join("hollow.db");
            let id = ProfileId::new();
            {
                let conn = Connection::open(&db).unwrap();
                for sql in [
                    SCHEMA,
                    V2_ADD,
                    V2_DROP,
                    V3_SETTINGS,
                    V4_COOKIE_STAGING,
                    V5_STORE_META,
                    V6_DROP_PERSONAS,
                    V7_PROXY_REQUIRED,
                    V8_AUTOMATION_EXPANSION,
                    V9_AUTOMATION_SCHEDULES,
                    V10_DIAGNOSTICS_AND_LIFECYCLE,
                    V11_CALM_AGENT_WORKSPACES_AND_TRUST,
                    V12_AGENT_MEMORIES,
                    V13_PROFILE_ENGINE,
                ] {
                    conn.execute_batch(sql).unwrap();
                }
                conn.execute_batch("PRAGMA user_version = 13").unwrap();
                conn.execute(
                    "INSERT INTO profiles (id, name, color, max_width, max_height, created_at, updated_at)
                     VALUES (?1, 'Giftcard', '#adb1eb', 1512, 982, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                    params![id.to_string()],
                )
                .unwrap();
            }
            let conn = open(&db, &secrets).unwrap();
            assert_eq!(schema_version(&conn).unwrap(), migrate::latest_version());
            let mut p = get_profile(&conn, &id).unwrap();
            assert_eq!(p.name, "Giftcard");
            assert!(p.tags.is_empty());
            assert_eq!(p.folder, None);
            p.tags = vec!["VIP".into()];
            p.folder = Some("Shopping".into());
            upsert_profile(&conn, &p).unwrap();
            let back = get_profile(&conn, &id).unwrap();
            assert_eq!(back.tags, ["VIP"]);
            assert_eq!(back.folder.as_deref(), Some("Shopping"));
        }

        // 2. Diverged `release-1.0-prep` v11 database (already has `tags`, `folder`, `agent_recipes`,
        //    `automation_steps.label`, but lacks `lifecycle_state`, `engine`, `autofill_presets`)
        {
            let dir = TempDir::new("v11-prep-upgrade");
            let db = dir.join("hollow.db");
            let id = ProfileId::new();
            {
                let conn = Connection::open(&db).unwrap();
                for sql in [
                    SCHEMA,
                    V2_ADD,
                    V2_DROP,
                    V3_SETTINGS,
                    V4_COOKIE_STAGING,
                    V5_STORE_META,
                    V6_DROP_PERSONAS,
                    V7_PROXY_REQUIRED,
                    V8_AUTOMATION_EXPANSION,
                    V9_AUTOMATION_SCHEDULES,
                ] {
                    conn.execute_batch(sql).unwrap();
                }
                conn.execute_batch(
                    "ALTER TABLE profiles ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';
                     ALTER TABLE profiles ADD COLUMN folder TEXT;
                     ALTER TABLE automation_steps ADD COLUMN label TEXT;
                     ALTER TABLE automation_steps ADD COLUMN screenshot TEXT;
                     ALTER TABLE automation_steps ADD COLUMN elapsed_ms INTEGER;
                     PRAGMA user_version = 11;",
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO profiles (id, name, color, max_width, max_height, tags, folder, created_at, updated_at)
                     VALUES (?1, 'PrepUser', '#adb1eb', 1512, 982, '[\"Work\"]', 'Clients', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                    params![id.to_string()],
                )
                .unwrap();
            }
            let conn = open(&db, &secrets).unwrap();
            assert_eq!(schema_version(&conn).unwrap(), migrate::latest_version());
            let p = get_profile(&conn, &id).unwrap();
            assert_eq!(p.tags, ["Work"]);
            assert_eq!(p.folder.as_deref(), Some("Clients"));
            assert_eq!(p.engine, hollow_core::ProfileEngine::Vendored);
        }
    }

    #[test]
    fn v19_drops_retired_cognitive_and_orchestrator_tables_while_preserving_substrate() {
        let secrets = test_secrets();
        let conn = open_in_memory(&secrets).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), migrate::latest_version());

        for retired in [
            "agent_worker_messages",
            "agent_blackboard_entries",
            "agent_orchestration_runs",
            "agent_episodic_logs",
            "agent_skills",
            "agent_task_checkpoints",
            "agent_event_triggers",
            "agent_initiative_budget",
            "agent_memories",
            "agent_recipes",
            "task_commands",
        ] {
            assert!(
                conn.prepare(&format!("SELECT * FROM {retired} LIMIT 1"))
                    .is_err(),
                "retired table `{retired}` must be dropped by v19"
            );
        }

        for preserved in [
            "profiles",
            "proxies",
            "identities",
            "vault_secrets",
            "autofill_presets",
            "autofill_receipts",
            "card_transactions",
            "automation_playbooks",
            "automation_schedules",
            "automation_batches",
            "automation_tasks",
            "matrix_runs",
        ] {
            assert!(
                conn.prepare(&format!("SELECT * FROM {preserved} LIMIT 1"))
                    .is_ok(),
                "substrate table `{preserved}` must remain intact"
            );
        }
    }
}
