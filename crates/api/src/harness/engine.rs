//! Discovery, SHA-256 & schema validation, per-profile Seatbelt sandboxing, and
//! ACP canary verification for the bundled/pinned `grok-build` (`grok`) harness.

use hollow_core::{ExternalAcpPreset, ProfileHarness, ProfileId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// Marker file placed next to a verified `grok` binary.
pub const HOLLOW_HARNESS_MARKER: &str = "hollow-harness.json";

/// ACP wire schema version expected by this build of Hollow.
pub const EXPECTED_ACP_SCHEMA: u32 = 1;

/// Built-in Grok Build host tools explicitly disabled inside worker sessions.
pub const DISALLOWED_HOST_TOOLS: &[&str] = &[
    "run_terminal_command",
    "write",
    "search_replace",
    "web_search",
    "scheduler_create",
    "scheduler_delete",
    "image_gen",
    "image_edit",
    "image_to_video",
    "reference_to_video",
];

/// Metadata stored inside [`HOLLOW_HARNESS_MARKER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HollowHarnessManifest {
    /// Harness family identifier (`"grok-build"`).
    pub harness: String,
    /// Upstream Grok Build semantic version (e.g. `"1.0.100"`).
    pub version: String,
    /// ACP JSON-RPC contract version (`1`).
    pub acp_schema: u32,
    /// Whether custom OpenAI-compatible base URLs are supported.
    #[serde(default)]
    pub supports_custom_endpoint: bool,
    /// Lowercase hex SHA-256 digest of the companion `grok` binary.
    pub sha256: String,
}

/// Where a verified Grok Build binary was discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HarnessSource {
    /// Packaged inside `Hollow.app/Contents/Resources/grok`.
    Bundled,
    /// Pinned inside `<data_root>/harnesses/<unit>/grok`.
    Pinned,
}

impl HarnessSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::Pinned => "pinned",
        }
    }
}

/// Discovered Grok Build binary and validated companion manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessEngine {
    pub source: HarnessSource,
    pub binary: PathBuf,
    pub manifest_path: PathBuf,
    pub manifest: HollowHarnessManifest,
}

/// Successful ACP canary verification snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HarnessVerification {
    pub protocol_version: u32,
    pub reported_version: Option<String>,
    pub grok_shell: bool,
    pub sha256: String,
}

/// State of an interactive or persisted Grok xAI OAuth sign-in.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum GrokAuthFlowState {
    #[default]
    SignedOut,
    AwaitingBrowser,
    SignedIn,
    Failed,
}

/// Non-secret status snapshot for Grok Build's native xAI (`grok.com`) sign-in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GrokAuthStatusView {
    pub signed_in: bool,
    #[serde(default)]
    pub state: GrokAuthFlowState,
    /// `"oauth"` (PKCE browser callback) or `"device_code"` while signing in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// Verification URL opened in the operator's browser during sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_url: Option<String>,
    /// 8-character device verification code (`XXXX-XXXX`) when `method == "device_code"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    /// Masked account label/email extracted from OIDC metadata if present (never exposes tokens).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Operator-facing status summary returned by `/harnesses/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HarnessStatusView {
    pub installed: bool,
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<HarnessSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub external_acp_available: Vec<String>,
    pub active_tier: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    #[serde(default)]
    pub grok_auth: GrokAuthStatusView,
}

/// Per-profile isolated workspace paths materialized prior to spawning an ACP child.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileWorkspaceLayout {
    pub root: PathBuf,
    pub grok_dot_dir: PathBuf,
    pub config_toml: PathBuf,
    pub requirements_toml: PathBuf,
    pub skills_dir: PathBuf,
    pub seatbelt_profile: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum HarnessEngineError {
    #[error("no Grok Build harness installed (searched {searched:?})")]
    NotInstalled { searched: Vec<PathBuf> },

    #[error("harness marker at {path} is unreadable: {reason}")]
    InvalidManifest { path: PathBuf, reason: String },

    #[error("harness at {path} declares acp_schema v{found}, but this build requires v{expected}")]
    UnsupportedAcpSchema {
        path: PathBuf,
        found: u32,
        expected: u32,
    },

    #[error("harness binary at {path} is missing or not executable")]
    NotExecutable { path: PathBuf },

    #[error("harness binary at {path} is not a compiled native Mach-O/ELF executable ({reason})")]
    NonNativeBinary { path: PathBuf, reason: String },

    #[error("harness binary SHA-256 mismatch at {path}: expected {expected}, computed {computed}")]
    DigestMismatch {
        path: PathBuf,
        expected: String,
        computed: String,
    },

    #[error("harness canary handshake failed for {path}: {reason}")]
    CanaryFailed { path: PathBuf, reason: String },

    #[error("workspace preparation failed at {path}: {reason}")]
    WorkspaceIo { path: PathBuf, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CanaryCacheKey {
    binary: PathBuf,
    mtime_nanos: u128,
    sha256: String,
}

static CANARY_CACHE: LazyLock<Mutex<HashMap<CanaryCacheKey, HarnessVerification>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl HarnessEngine {
    /// Discovers a verified Grok Build installation, preferring the bundled copy
    /// adjacent to `hollow-api` (`Hollow.app/Contents/Resources/`) and falling
    /// back to `<data_root>/harnesses/`.
    pub fn discover(data_root: &Path) -> Result<Self, HarnessEngineError> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        Self::discover_with_bundle_dir(data_root, exe_dir.as_deref())
    }

    /// Testable discovery entrypoint with an explicit optional app-bundle resource directory.
    pub fn discover_with_bundle_dir(
        data_root: &Path,
        bundle_resources_dir: Option<&Path>,
    ) -> Result<Self, HarnessEngineError> {
        let mut searched = Vec::new();

        if let Some(bundle_dir) = bundle_resources_dir {
            let bin = bundle_dir.join(grok_exe_name());
            let marker = bundle_dir.join(HOLLOW_HARNESS_MARKER);
            if bin.exists() && marker.exists() {
                return Self::load_candidate(HarnessSource::Bundled, bin, marker);
            }
            searched.push(bin);
        }

        let harnesses_dir = data_root.join("harnesses");
        let current_ptr = harnesses_dir.join("current");
        if let Ok(raw) = std::fs::read_to_string(&current_ptr) {
            let unit = raw.trim();
            if !unit.is_empty() && !unit.contains('/') && !unit.contains('\\') {
                let unit_dir = harnesses_dir.join(unit);
                let bin = unit_dir.join(grok_exe_name());
                let marker = unit_dir.join(HOLLOW_HARNESS_MARKER);
                if bin.exists() || marker.exists() {
                    return Self::load_candidate(HarnessSource::Pinned, bin, marker);
                }
                searched.push(bin);
            }
        }

        if let Ok(entries) = std::fs::read_dir(&harnesses_dir) {
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|d| d.path()))
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("grok-build-"))
                })
                .collect();
            dirs.sort();
            if let Some(best) = dirs.pop() {
                let bin = best.join(grok_exe_name());
                let marker = best.join(HOLLOW_HARNESS_MARKER);
                return Self::load_candidate(HarnessSource::Pinned, bin, marker);
            }
        }

        searched.push(harnesses_dir);
        Err(HarnessEngineError::NotInstalled { searched })
    }

    pub fn load_candidate(
        source: HarnessSource,
        binary: PathBuf,
        manifest_path: PathBuf,
    ) -> Result<Self, HarnessEngineError> {
        let raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
            HarnessEngineError::InvalidManifest {
                path: manifest_path.clone(),
                reason: e.to_string(),
            }
        })?;
        let manifest: HollowHarnessManifest =
            serde_json::from_str(&raw).map_err(|e| HarnessEngineError::InvalidManifest {
                path: manifest_path.clone(),
                reason: e.to_string(),
            })?;

        if manifest.harness.trim() != "grok-build" || manifest.version.trim().is_empty() {
            return Err(HarnessEngineError::InvalidManifest {
                path: manifest_path,
                reason: "manifest must declare harness=\"grok-build\" and a non-empty version"
                    .into(),
            });
        }
        if manifest.acp_schema != EXPECTED_ACP_SCHEMA {
            return Err(HarnessEngineError::UnsupportedAcpSchema {
                path: manifest_path,
                found: manifest.acp_schema,
                expected: EXPECTED_ACP_SCHEMA,
            });
        }
        if !is_executable(&binary) {
            return Err(HarnessEngineError::NotExecutable { path: binary });
        }
        let bytes = std::fs::read(&binary).map_err(|_| HarnessEngineError::NotExecutable {
            path: binary.clone(),
        })?;
        verify_native_binary_header(&binary, &bytes)?;

        let computed = hollow_store::sha256_hex(&bytes);
        let expected = manifest.sha256.trim().to_ascii_lowercase();
        if computed != expected {
            return Err(HarnessEngineError::DigestMismatch {
                path: binary,
                expected,
                computed,
            });
        }

        Ok(Self {
            source,
            binary,
            manifest_path,
            manifest,
        })
    }
}

fn grok_exe_name() -> &'static str {
    if cfg!(windows) {
        "grok.exe"
    } else {
        "grok"
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

/// Ensures `binary` is a compiled native executable (Mach-O, ELF, or PE) and
/// rejects `#!` script shims (for example unrelated Node CLIs named `grok`).
pub fn verify_native_binary_header(path: &Path, bytes: &[u8]) -> Result<(), HarnessEngineError> {
    if bytes.len() < 4 {
        return Err(HarnessEngineError::NonNativeBinary {
            path: path.to_path_buf(),
            reason: "file smaller than 4 bytes".into(),
        });
    }
    if bytes.starts_with(b"#!") {
        return Err(HarnessEngineError::NonNativeBinary {
            path: path.to_path_buf(),
            reason: "script interpreter header (#!) is not allowed for grok-build".into(),
        });
    }
    let magic: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
    let is_macho = matches!(
        magic,
        [0xcf, 0xfa, 0xed, 0xfe]
            | [0xfe, 0xed, 0xfa, 0xcf]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xbe, 0xba, 0xfe, 0xca]
    );
    let is_elf = magic == [0x7f, b'E', b'L', b'F'];
    let is_pe = magic[0] == b'M' && magic[1] == b'Z';
    if !(is_macho || is_elf || is_pe) {
        return Err(HarnessEngineError::NonNativeBinary {
            path: path.to_path_buf(),
            reason: format!("unrecognized executable header {:02x?}", magic),
        });
    }
    Ok(())
}

/// Renders the per-profile `requirements.toml` policy lock disabling host shell,
/// file-write, web-search, and scheduler tools.
pub fn render_requirements_toml() -> String {
    let quoted: Vec<String> = DISALLOWED_HOST_TOOLS
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect();
    format!(
        "# Generated by Hollow — locks Grok Build worker to hollow-mcp substrate tools.\n\
         [permissions]\n\
         disallowed_tools = [{}]\n",
        quoted.join(", ")
    )
}

fn escape_seatbelt_string(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Renders a macOS Seatbelt `(version 1)` sandbox profile confining writes to
/// `profiles/<profile_id>/grok_workspace` and denying reads/writes to `api.token`,
/// `hollow.db`, `agent.json`, sibling `profiles/*`, `~/.ssh`, and Keychains.
pub fn render_seatbelt_profile(
    data_root: &Path,
    profile_id: ProfileId,
    host_home: Option<&Path>,
) -> String {
    let canon_data = std::fs::canonicalize(data_root).unwrap_or_else(|_| data_root.to_path_buf());
    let profiles_dir = canon_data.join("profiles");
    let profile_dir = profiles_dir.join(profile_id.to_string());
    let workspace_dir = std::fs::canonicalize(profile_dir.join("grok_workspace"))
        .unwrap_or_else(|_| profile_dir.join("grok_workspace"));
    let uploads_dir = std::fs::canonicalize(profile_dir.join("task-uploads"))
        .unwrap_or_else(|_| profile_dir.join("task-uploads"));

    let data_esc = escape_seatbelt_string(&canon_data);
    let profiles_esc = escape_seatbelt_string(&profiles_dir);
    let workspace_esc = escape_seatbelt_string(&workspace_dir);
    let uploads_esc = escape_seatbelt_string(&uploads_dir);

    let mut home_denies = String::new();
    if let Some(home) = host_home {
        let canon_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        let ssh_esc = escape_seatbelt_string(&canon_home.join(".ssh"));
        let aws_esc = escape_seatbelt_string(&canon_home.join(".aws"));
        let gnupg_esc = escape_seatbelt_string(&canon_home.join(".gnupg"));
        let keychain_esc = escape_seatbelt_string(&canon_home.join("Library/Keychains"));
        home_denies = format!(
            "  (subpath \"{ssh_esc}\")\n\
             \x20 (subpath \"{aws_esc}\")\n\
             \x20 (subpath \"{gnupg_esc}\")\n\
             \x20 (subpath \"{keychain_esc}\")\n"
        );
    }

    format!(
        "(version 1)\n\
         (allow default)\n\
         (deny file-read* file-write*\n\
         \x20 (literal \"{data_esc}/api.token\")\n\
         \x20 (literal \"{data_esc}/hollow.db\")\n\
         \x20 (literal \"{data_esc}/hollow.db-wal\")\n\
         \x20 (literal \"{data_esc}/hollow.db-shm\")\n\
         \x20 (literal \"{data_esc}/agent.json\")\n\
         \x20 (literal \"{data_esc}/master.key\")\n\
         \x20 (literal \"{data_esc}/license-key.sealed\")\n\
         \x20 (subpath \"{data_esc}/grok-auth\")\n\
         {home_denies}\
         \x20 (subpath \"{profiles_esc}\"))\n\
         (allow file-read* file-write*\n\
         \x20 (subpath \"{workspace_esc}\"))\n\
         (allow file-read*\n\
         \x20 (subpath \"{uploads_esc}\"))\n"
    )
}

/// Creates and locks down `profiles/<profile_id>/grok_workspace/` (`0700` `.grok/`,
/// `requirements.toml`, `skills/`, and `hollow-grok.sb` on macOS).
pub fn prepare_profile_workspace(
    data_root: &Path,
    profile_id: ProfileId,
) -> Result<ProfileWorkspaceLayout, HarnessEngineError> {
    let profile_dir = data_root.join("profiles").join(profile_id.to_string());
    let root = profile_dir.join("grok_workspace");
    let grok_dot_dir = root.join(".grok");
    let skills_dir = root.join("skills");
    let uploads_dir = profile_dir.join("task-uploads");

    for dir in [&root, &grok_dot_dir, &skills_dir, &uploads_dir] {
        std::fs::create_dir_all(dir).map_err(|e| HarnessEngineError::WorkspaceIo {
            path: dir.clone(),
            reason: e.to_string(),
        })?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&grok_dot_dir, std::fs::Permissions::from_mode(0o700));
    }

    let requirements_toml = grok_dot_dir.join("requirements.toml");
    std::fs::write(&requirements_toml, render_requirements_toml()).map_err(|e| {
        HarnessEngineError::WorkspaceIo {
            path: requirements_toml.clone(),
            reason: e.to_string(),
        }
    })?;

    // Seed bundled Hollow browser micro-skills so Grok Build follows delta observation,
    // Set-of-Marks vision, JSON network capture, popup recovery, challenge escalation,
    // and G8-G10 checkout safety without bloating every task prompt.
    let _ = std::fs::write(
        skills_dir.join("hollow-browser-perception.md"),
        HOLLOW_BROWSER_PERCEPTION_SKILL,
    );
    let _ = std::fs::write(
        skills_dir.join("hollow-checkout-guardrails.md"),
        HOLLOW_CHECKOUT_GUARDRAILS_SKILL,
    );

    // Initialize isolated per-profile persistent memory (`GROK.md`) if absent,
    // never overwriting notes accumulated on prior runs of this profile.
    let grok_md = root.join("GROK.md");
    if !grok_md.exists() {
        let _ = std::fs::write(&grok_md, DEFAULT_PROFILE_GROK_MD);
    }

    let seatbelt_profile = if cfg!(target_os = "macos") {
        let host_home = std::env::var_os("HOME").map(PathBuf::from);
        let sb_path = root.join("hollow-grok.sb");
        let sb_body = render_seatbelt_profile(data_root, profile_id, host_home.as_deref());
        std::fs::write(&sb_path, sb_body).map_err(|e| HarnessEngineError::WorkspaceIo {
            path: sb_path.clone(),
            reason: e.to_string(),
        })?;
        Some(sb_path)
    } else {
        None
    };

    Ok(ProfileWorkspaceLayout {
        config_toml: grok_dot_dir.join("config.toml"),
        root,
        grok_dot_dir,
        requirements_toml,
        skills_dir,
        seatbelt_profile,
    })
}

pub const HOLLOW_BROWSER_PERCEPTION_SKILL: &str = r#"# Hollow Browser Perception & Efficiency Protocol
- After the initial `session_observe`, pass `compact_delta=true` on same-page steps to receive only mutated elements and save 60-80% of tokens.
- On canvas, icon-only, or dense visual UIs, pass `include_som=true` on `session_observe` to inspect numbered Set-of-Marks badges.
- Prefer `session_read_network` (`json_only=true`, `url_contains="/api/"`) after enabling `session_watch_network` to extract structured API JSON directly instead of paginating DOM tables.
- OAuth and 3DS popups are auto-followed by `session_observe`; use `session_act` `focus_popup` if you need to toggle between opener and popup manually, and `session_downloads` to inspect downloaded files and SHA-256 checksums.
- If `session_observe` returns a non-null `challenge` (`captcha`, `three_ds`, or `two_factor`), NEVER attempt to click, solve, bypass, or inspect the widget via JS — immediately call `request_human` so the operator can complete verification in the open browser window and click Resume.
"#;

pub const HOLLOW_CHECKOUT_GUARDRAILS_SKILL: &str = r#"# Hollow Vault, Card-Layer (G8-G10) & Checkout Safety
- Plaintext credentials and card numbers are never placed in prompts. Use `list_vault_secrets` (`{{secret:alias.field}}`) or `request_autofill` (`@vault:card:<alias>`).
- Before requesting a payment card fill, call `profile_coherence_audit` to verify Gate G8 (Billing-Egress Geo), Gate G9 (Attempt Velocity), Gate G10 (3DS/Human Cadence), and `CardTerm > 0`.
- Never click final payment/order/transfer submission buttons unless `auto_approve` is explicitly authorized for that action.
"#;

pub const DEFAULT_PROFILE_GROK_MD: &str = r#"# Profile Persistent Site Notes (GROK.md)
Isolated per-profile operational notes (site quirks, preferred selectors, dismissed banners, and account context). Never shared across profiles.
"#;

/// Reads the profile-isolated `GROK.md` persistent site notes (`""` if unset or default-only).
pub fn read_profile_agent_notes(data_root: &Path, profile_id: ProfileId) -> String {
    let path = data_root
        .join("profiles")
        .join(profile_id.to_string())
        .join("grok_workspace")
        .join("GROK.md");
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Writes updated per-profile persistent site notes to `<profile>/grok_workspace/GROK.md`.
pub fn write_profile_agent_notes(
    data_root: &Path,
    profile_id: ProfileId,
    notes: &str,
) -> Result<String, HarnessEngineError> {
    let layout = prepare_profile_workspace(data_root, profile_id)?;
    let path = layout.root.join("GROK.md");
    let capped: String = notes.chars().take(16_384).collect();
    std::fs::write(&path, &capped).map_err(|e| HarnessEngineError::WorkspaceIo {
        path,
        reason: e.to_string(),
    })?;
    Ok(capped)
}

/// Runs (and caches by `(path, mtime, sha256)`) a fast `<2s` ACP `initialize`
/// canary handshake against a discovered [`HarnessEngine`].
pub async fn verify_harness(
    data_root: &Path,
    engine: &HarnessEngine,
) -> Result<HarnessVerification, HarnessEngineError> {
    let meta =
        std::fs::metadata(&engine.binary).map_err(|_| HarnessEngineError::NotExecutable {
            path: engine.binary.clone(),
        })?;
    let mtime_nanos = meta
        .modified()
        .unwrap_or(SystemTime::UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let canon_bin = std::fs::canonicalize(&engine.binary).unwrap_or_else(|_| engine.binary.clone());
    let key = CanaryCacheKey {
        binary: canon_bin.clone(),
        mtime_nanos,
        sha256: engine.manifest.sha256.clone(),
    };
    if let Some(hit) = CANARY_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned()
    {
        return Ok(hit);
    }

    let canary_dir = data_root
        .join("harnesses")
        .join(format!(".canary-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(canary_dir.join(".grok")).map_err(|e| {
        HarnessEngineError::CanaryFailed {
            path: engine.binary.clone(),
            reason: format!("could not create canary workspace: {e}"),
        }
    })?;
    let _ = std::fs::write(
        canary_dir.join(".grok/requirements.toml"),
        render_requirements_toml(),
    );

    let result =
        run_acp_initialize_canary(&engine.binary, &canary_dir, &engine.manifest.sha256).await;
    let _ = std::fs::remove_dir_all(&canary_dir);

    let verified = result?;
    CANARY_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, verified.clone());
    Ok(verified)
}

async fn run_acp_initialize_canary(
    binary: &Path,
    canary_home: &Path,
    sha256: &str,
) -> Result<HarnessVerification, HarnessEngineError> {
    let mut cmd = if cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file() {
        let sb_path = canary_home.join("canary.sb");
        let canon_home =
            std::fs::canonicalize(canary_home).unwrap_or_else(|_| canary_home.to_path_buf());
        let esc = escape_seatbelt_string(&canon_home);
        let sb = format!(
            "(version 1)\n(allow default)\n(allow file-read* file-write* (subpath \"{esc}\"))\n"
        );
        let _ = std::fs::write(&sb_path, sb);
        let mut c = Command::new("/usr/bin/sandbox-exec");
        c.arg("-f").arg(&sb_path).arg(binary);
        c
    } else {
        Command::new(binary)
    };

    cmd.arg("--disable-web-search")
        .arg("agent")
        .arg("--no-leader")
        .arg("stdio")
        .current_dir(canary_home)
        .env("HOME", canary_home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| HarnessEngineError::CanaryFailed {
        path: binary.to_path_buf(),
        reason: format!("spawn failed: {e}"),
    })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| HarnessEngineError::CanaryFailed {
            path: binary.to_path_buf(),
            reason: "missing child stdin".into(),
        })?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| HarnessEngineError::CanaryFailed {
            path: binary.to_path_buf(),
            reason: "missing child stdout".into(),
        })?;

    let init_frame = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": EXPECTED_ACP_SCHEMA,
            "clientCapabilities": {},
            "clientInfo": {
                "name": "hollow-canary",
                "version": env!("CARGO_PKG_VERSION"),
            }
        }
    });
    let mut line_bytes = serde_json::to_vec(&init_frame).unwrap_or_default();
    line_bytes.push(b'\n');

    let handshake = tokio::time::timeout(Duration::from_secs(3), async {
        stdin
            .write_all(&line_bytes)
            .await
            .map_err(|e| format!("stdin write failed: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("stdin flush failed: {e}"))?;

        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines
            .next_line()
            .await
            .map_err(|e| format!("stdout read failed: {e}"))?
        {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let val: serde_json::Value = serde_json::from_str(trimmed)
                .map_err(|e| format!("invalid JSON-RPC frame: {e}"))?;
            if val.get("id").and_then(|v| v.as_u64()) != Some(1) {
                continue;
            }
            if let Some(err) = val.get("error") {
                return Err(format!("ACP initialize returned error: {err}"));
            }
            let Some(result) = val.get("result") else {
                return Err("ACP initialize frame missing result".into());
            };
            let proto = result
                .get("protocolVersion")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
            if proto != EXPECTED_ACP_SCHEMA {
                return Err(format!(
                    "unexpected ACP protocolVersion {proto} (expected {EXPECTED_ACP_SCHEMA})"
                ));
            }
            let meta = result.get("_meta");
            let grok_shell = meta
                .and_then(|m| m.get("grokShell"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let reported_version = meta
                .and_then(|m| m.get("agentVersion"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            return Ok(HarnessVerification {
                protocol_version: proto,
                reported_version,
                grok_shell,
                sha256: sha256.to_string(),
            });
        }
        Err("ACP child closed stdout before replying to initialize".into())
    })
    .await;

    drop(stdin);
    let _ = child.kill().await;

    match handshake {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(reason)) => Err(HarnessEngineError::CanaryFailed {
            path: binary.to_path_buf(),
            reason,
        }),
        Err(_) => Err(HarnessEngineError::CanaryFailed {
            path: binary.to_path_buf(),
            reason: "timed out waiting for ACP initialize response (3s)".into(),
        }),
    }
}

/// Lists external ACP CLI presets (`claude`, `codex`, `opencode`) present on `PATH`
/// or common macOS user binary directories.
pub fn discover_external_acp_presets() -> Vec<String> {
    let mut found = Vec::new();
    for preset in [
        ExternalAcpPreset::Claude,
        ExternalAcpPreset::Codex,
        ExternalAcpPreset::OpenCode,
    ] {
        if let Some(cmd) = preset.default_command() {
            if resolve_command_on_host(cmd).is_some() {
                found.push(preset.as_str().to_string());
            }
        }
    }
    found
}

/// Resolves an executable name against `PATH` and standard user CLI locations.
pub fn resolve_command_on_host(cmd: &str) -> Option<PathBuf> {
    let candidate = Path::new(cmd);
    if candidate.components().count() > 1 {
        return is_executable(candidate).then(|| candidate.to_path_buf());
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let full = dir.join(cmd);
            if is_executable(&full) {
                return Some(full);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for extra in [
            home.join(".local/bin").join(cmd),
            home.join(".opencode/bin").join(cmd),
            PathBuf::from("/opt/homebrew/bin").join(cmd),
            PathBuf::from("/usr/local/bin").join(cmd),
        ] {
            if is_executable(&extra) {
                return Some(extra);
            }
        }
    }
    None
}

/// Dedicated `HOME` directory holding Hollow's shared Grok xAI OAuth session (`<data_root>/grok-auth/.grok/auth.json`).
pub fn grok_auth_home(data_root: &Path) -> PathBuf {
    data_root.join("grok-auth")
}

/// Canonical `0600` OAuth session file written by `grok login`.
pub fn grok_auth_file(data_root: &Path) -> PathBuf {
    grok_auth_home(data_root).join(".grok/auth.json")
}

/// Ensures `<data_root>/grok-auth/.grok` exists with `0700` permissions.
pub fn ensure_grok_auth_home(data_root: &Path) -> std::io::Result<PathBuf> {
    let home = grok_auth_home(data_root);
    let dot_grok = home.join(".grok");
    std::fs::create_dir_all(&dot_grok)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::set_permissions(&dot_grok, std::fs::Permissions::from_mode(0o700));
    }
    Ok(home)
}

/// Inspects `<data_root>/grok-auth/.grok/auth.json` without ever exposing secret token material.
pub fn inspect_grok_auth_on_disk(data_root: &Path) -> GrokAuthStatusView {
    let path = grok_auth_file(data_root);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return GrokAuthStatusView::default();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return GrokAuthStatusView::default();
    };
    let Some(obj) = val.as_object() else {
        return GrokAuthStatusView::default();
    };
    let has_credentials = obj.values().any(|v| match v {
        serde_json::Value::String(s) => !s.trim().is_empty(),
        serde_json::Value::Object(m) => !m.is_empty(),
        _ => false,
    });
    if !has_credentials {
        return GrokAuthStatusView::default();
    }
    let account_label = extract_masked_account_label(&val).or_else(|| Some("xAI Account".into()));
    GrokAuthStatusView {
        signed_in: true,
        state: GrokAuthFlowState::SignedIn,
        method: None,
        auth_url: None,
        user_code: None,
        account_label,
        error: None,
    }
}

fn extract_masked_account_label(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::Object(map) => {
            for k in ["email", "user_email", "preferred_username", "name"] {
                if let Some(s) = map.get(k).and_then(|v| v.as_str()) {
                    if let Some(masked) = mask_identity_label(s) {
                        return Some(masked);
                    }
                }
            }
            for v in map.values() {
                if let Some(found) = extract_masked_account_label(v) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::String(s) => {
            // Check if string is a JWT whose middle payload carries `email` or `preferred_username`.
            let mut parts = s.split('.');
            let _hdr = parts.next()?;
            let payload_b64 = parts.next()?;
            let _sig = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            let decoded = base64_url_decode(payload_b64)?;
            let claims: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
            for k in ["email", "preferred_username", "name"] {
                if let Some(raw) = claims.get(k).and_then(|v| v.as_str()) {
                    if let Some(masked) = mask_identity_label(raw) {
                        return Some(masked);
                    }
                }
            }
            None
        }
        serde_json::Value::Array(arr) => arr.iter().find_map(extract_masked_account_label),
        _ => None,
    }
}

fn mask_identity_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return None;
    }
    if let Some((local, domain)) = trimmed.split_once('@') {
        if !local.is_empty() && domain.contains('.') {
            let first = local.chars().next().unwrap_or('*');
            return Some(format!("{first}***@{domain}"));
        }
    }
    Some(trimmed.chars().take(32).collect())
}

fn base64_url_decode(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|&b| b != b'=' && !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut i = 0;
    while i < clean.len() {
        let a = val(clean[i])?;
        let b = val(clean[i + 1])?;
        out.push((a << 2) | (b >> 4));
        if i + 2 < clean.len() {
            let c = val(clean[i + 2])?;
            out.push((b << 4) | (c >> 2));
            if i + 3 < clean.len() {
                let d = val(clean[i + 3])?;
                out.push((c << 6) | d);
            }
        }
        i += 4;
    }
    Some(out)
}

/// Copies the shared `0600` `auth.json` into a profile's isolated `.grok/` directory prior to a session.
pub fn sync_grok_auth_to_workspace(data_root: &Path, workspace_grok_dir: &Path) -> bool {
    let src = grok_auth_file(data_root);
    let Ok(bytes) = std::fs::read(&src) else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let dst = workspace_grok_dir.join("auth.json");
    write_private_auth_bytes(&dst, &bytes).is_ok()
}

/// Persists any newer OIDC-refreshed `auth.json` from a completed worker session back into `<data_root>/grok-auth`.
pub fn sync_grok_auth_from_workspace(data_root: &Path, workspace_grok_dir: &Path) {
    let ws_auth = workspace_grok_dir.join("auth.json");
    let Ok(ws_meta) = std::fs::metadata(&ws_auth) else {
        return;
    };
    let shared_auth = grok_auth_file(data_root);
    let is_newer = match (
        ws_meta.modified().ok(),
        std::fs::metadata(&shared_auth)
            .ok()
            .and_then(|m| m.modified().ok()),
    ) {
        (Some(w), Some(s)) => w > s,
        (Some(_), None) => true,
        _ => false,
    };
    if !is_newer {
        return;
    }
    let Ok(bytes) = std::fs::read(&ws_auth) else {
        return;
    };
    if serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .is_some_and(|m| !m.is_empty())
    {
        let _ = ensure_grok_auth_home(data_root);
        let _ = write_private_auth_bytes(&shared_auth, &bytes);
    }
}

/// Removes cached `auth.json` inside a profile workspace when running a custom BYOM model
/// so Grok Build's `SessionToken` precedence never shadows the operator's BYOM endpoint.
pub fn clear_workspace_grok_auth(workspace_grok_dir: &Path) {
    let _ = std::fs::remove_file(workspace_grok_dir.join("auth.json"));
    let _ = std::fs::remove_file(workspace_grok_dir.join("auth.json.lock"));
}

fn write_private_auth_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let tmp = path.with_extension("auth.tmp");
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

/// Builds a live [`HarnessStatusView`] for `HollowApp` Preferences and diagnostics.
pub async fn inspect_harness_status(
    data_root: &Path,
    policy: ProfileHarness,
    external_preset: ExternalAcpPreset,
    external_custom_cmd: Option<&str>,
) -> HarnessStatusView {
    let grok_auth = inspect_grok_auth_on_disk(data_root);
    let external_acp_available = discover_external_acp_presets();
    let external_ready = match external_preset {
        ExternalAcpPreset::Custom => external_custom_cmd
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| s.split_whitespace().next())
            .and_then(resolve_command_on_host)
            .is_some(),
        preset => preset
            .default_command()
            .and_then(resolve_command_on_host)
            .is_some(),
    };

    match HarnessEngine::discover(data_root) {
        Ok(engine) => match verify_harness(data_root, &engine).await {
            Ok(ver) => {
                let active_tier = match policy {
                    ProfileHarness::Vendored | ProfileHarness::GrokStrict => {
                        "tier1_grok_build".to_string()
                    }
                    ProfileHarness::ExternalAcp if external_ready => {
                        "tier2_external_acp".to_string()
                    }
                    _ => "tier3_minimal_builtin".to_string(),
                };
                HarnessStatusView {
                    installed: true,
                    verified: true,
                    source: Some(engine.source),
                    version: Some(ver.reported_version.unwrap_or(engine.manifest.version)),
                    binary_path: Some(engine.binary.display().to_string()),
                    sha256: Some(engine.manifest.sha256),
                    external_acp_available,
                    active_tier,
                    diagnostic: None,
                    grok_auth,
                }
            }
            Err(err) => {
                let active_tier = match policy {
                    ProfileHarness::GrokStrict => "blocked_strict_grok".to_string(),
                    ProfileHarness::Vendored | ProfileHarness::ExternalAcp if external_ready => {
                        "tier2_external_acp".to_string()
                    }
                    _ => "tier3_minimal_builtin".to_string(),
                };
                HarnessStatusView {
                    installed: true,
                    verified: false,
                    source: Some(engine.source),
                    version: Some(engine.manifest.version),
                    binary_path: Some(engine.binary.display().to_string()),
                    sha256: Some(engine.manifest.sha256),
                    external_acp_available,
                    active_tier,
                    diagnostic: Some(err.to_string()),
                    grok_auth,
                }
            }
        },
        Err(err) => {
            let active_tier = match policy {
                ProfileHarness::GrokStrict => "blocked_strict_grok".to_string(),
                ProfileHarness::Vendored | ProfileHarness::ExternalAcp if external_ready => {
                    "tier2_external_acp".to_string()
                }
                _ => "tier3_minimal_builtin".to_string(),
            };
            HarnessStatusView {
                installed: false,
                verified: false,
                source: None,
                version: None,
                binary_path: None,
                sha256: None,
                external_acp_available,
                active_tier,
                diagnostic: Some(err.to_string()),
                grok_auth,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_test_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hollow-harness-{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_native_bytes() -> Vec<u8> {
        let mut b = vec![0xcf, 0xfa, 0xed, 0xfe];
        b.extend_from_slice(b"hollow-fake-macho-payload");
        b
    }

    fn write_exec(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn missing_harness_returns_not_installed() {
        let root = temp_test_dir("missing");
        let err = HarnessEngine::discover_with_bundle_dir(&root, None).unwrap_err();
        assert!(matches!(err, HarnessEngineError::NotInstalled { .. }));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unsupported_acp_schema_is_refused() {
        let root = temp_test_dir("bad-schema");
        let unit = root.join("harnesses/grok-build-1.0.100");
        std::fs::create_dir_all(&unit).unwrap();
        let bin = unit.join(grok_exe_name());
        let bytes = fake_native_bytes();
        write_exec(&bin, &bytes);
        let sha = hollow_store::sha256_hex(&bytes);
        std::fs::write(
            unit.join(HOLLOW_HARNESS_MARKER),
            serde_json::json!({
                "harness": "grok-build",
                "version": "1.0.100",
                "acp_schema": 999,
                "supports_custom_endpoint": true,
                "sha256": sha,
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(root.join("harnesses/current"), "grok-build-1.0.100\n").unwrap();

        let err = HarnessEngine::discover_with_bundle_dir(&root, None).unwrap_err();
        assert!(matches!(
            err,
            HarnessEngineError::UnsupportedAcpSchema {
                found: 999,
                expected: EXPECTED_ACP_SCHEMA,
                ..
            }
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupted_sha256_is_refused() {
        let root = temp_test_dir("bad-sha");
        let unit = root.join("harnesses/grok-build-1.0.100");
        std::fs::create_dir_all(&unit).unwrap();
        let bin = unit.join(grok_exe_name());
        write_exec(&bin, &fake_native_bytes());
        std::fs::write(
            unit.join(HOLLOW_HARNESS_MARKER),
            serde_json::json!({
                "harness": "grok-build",
                "version": "1.0.100",
                "acp_schema": 1,
                "supports_custom_endpoint": true,
                "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
            })
            .to_string(),
        )
        .unwrap();

        let err = HarnessEngine::discover_with_bundle_dir(&root, None).unwrap_err();
        assert!(matches!(err, HarnessEngineError::DigestMismatch { .. }));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn script_shim_named_grok_is_refused() {
        let root = temp_test_dir("node-shim");
        let unit = root.join("harnesses/grok-build-1.0.1");
        std::fs::create_dir_all(&unit).unwrap();
        let bin = unit.join(grok_exe_name());
        let shim = b"#!/usr/bin/env node\nconsole.log('old community cli');\n";
        write_exec(&bin, shim);
        let sha = hollow_store::sha256_hex(shim);
        std::fs::write(
            unit.join(HOLLOW_HARNESS_MARKER),
            serde_json::json!({
                "harness": "grok-build",
                "version": "1.0.1",
                "acp_schema": 1,
                "supports_custom_endpoint": true,
                "sha256": sha,
            })
            .to_string(),
        )
        .unwrap();

        let err = HarnessEngine::discover_with_bundle_dir(&root, None).unwrap_err();
        assert!(matches!(err, HarnessEngineError::NonNativeBinary { .. }));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bundled_harness_takes_precedence_over_pinned_data_dir() {
        let root = temp_test_dir("precedence");
        let bundle_dir = root.join("bundle-res");
        let pinned_dir = root.join("harnesses/grok-build-1.0.99");
        std::fs::create_dir_all(&bundle_dir).unwrap();
        std::fs::create_dir_all(&pinned_dir).unwrap();

        let b_bytes = fake_native_bytes();
        let b_sha = hollow_store::sha256_hex(&b_bytes);
        write_exec(&bundle_dir.join(grok_exe_name()), &b_bytes);
        std::fs::write(
            bundle_dir.join(HOLLOW_HARNESS_MARKER),
            serde_json::json!({
                "harness": "grok-build",
                "version": "1.0.100",
                "acp_schema": 1,
                "supports_custom_endpoint": true,
                "sha256": b_sha,
            })
            .to_string(),
        )
        .unwrap();

        write_exec(&pinned_dir.join(grok_exe_name()), &b_bytes);
        std::fs::write(
            pinned_dir.join(HOLLOW_HARNESS_MARKER),
            serde_json::json!({
                "harness": "grok-build",
                "version": "1.0.99",
                "acp_schema": 1,
                "supports_custom_endpoint": true,
                "sha256": b_sha,
            })
            .to_string(),
        )
        .unwrap();

        let found = HarnessEngine::discover_with_bundle_dir(&root, Some(&bundle_dir)).unwrap();
        assert_eq!(found.source, HarnessSource::Bundled);
        assert_eq!(found.manifest.version, "1.0.100");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn seatbelt_profile_blocks_api_token_and_sibling_profiles_while_allowing_workspace() {
        let root = temp_test_dir("seatbelt");
        let p1 = ProfileId::new();
        let p2 = ProfileId::new();
        let sibling_dir = root.join("profiles").join(p2.to_string()).join("data");
        std::fs::create_dir_all(&sibling_dir).unwrap();
        std::fs::write(root.join("api.token"), "super-secret-token").unwrap();
        std::fs::write(sibling_dir.join("Cookies"), "sibling-cookie-jar").unwrap();

        let layout = prepare_profile_workspace(&root, p1).unwrap();
        assert!(layout.requirements_toml.is_file());
        let sb = layout.seatbelt_profile.expect("macOS seatbelt profile");

        // Writing inside p1's grok_workspace succeeds.
        let ok_status = std::process::Command::new("/usr/bin/sandbox-exec")
            .arg("-f")
            .arg(&sb)
            .arg("/bin/sh")
            .arg("-c")
            .arg(format!(
                "echo ok > '{}' && test -f '{}'",
                layout.root.join("probe.txt").display(),
                layout.root.join("probe.txt").display()
            ))
            .status()
            .unwrap();
        assert!(ok_status.success(), "grok_workspace write must succeed");

        // Reading api.token is denied by Seatbelt.
        let token_out = std::process::Command::new("/usr/bin/sandbox-exec")
            .arg("-f")
            .arg(&sb)
            .arg("/bin/cat")
            .arg(root.join("api.token"))
            .output()
            .unwrap();
        assert!(
            !token_out.status.success(),
            "Seatbelt must deny reading api.token"
        );

        // Reading sibling profile data is denied by Seatbelt.
        let sib_out = std::process::Command::new("/usr/bin/sandbox-exec")
            .arg("-f")
            .arg(&sb)
            .arg("/bin/cat")
            .arg(sibling_dir.join("Cookies"))
            .output()
            .unwrap();
        assert!(
            !sib_out.status.success(),
            "Seatbelt must deny reading sibling profile directory"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn verify_harness_succeeds_on_installed_grok_build_if_present() {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let real_data = home.join("Library/Application Support/Hollow");
        let Ok(engine) = HarnessEngine::discover_with_bundle_dir(&real_data, None) else {
            return;
        };
        let tmp_data = temp_test_dir("canary-real");
        let ver = verify_harness(&tmp_data, &engine)
            .await
            .expect("installed Grok Build binary should pass ACP canary handshake");
        assert_eq!(ver.protocol_version, EXPECTED_ACP_SCHEMA);
        assert!(ver.grok_shell);
        let _ = std::fs::remove_dir_all(&tmp_data);
    }
}
