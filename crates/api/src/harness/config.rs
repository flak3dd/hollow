//! Harness & BYOM model provider configuration (`agent.json`), preserving full
//! backward compatibility with sealed endpoint keys while adding 4-tier harness
//! policy and synthesized `.grok/config.toml` generation.

use hollow_core::{ExternalAcpPreset, ProfileHarness, ProfileId};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

pub(crate) const CONFIG_FILE: &str = "agent.json";
pub(crate) const SEALED_KEY_PREFIX: &str = "sealed:";
const SEALED_KEY_AAD: &str = "agent.json/api_key";

pub const MAX_LOCAL_ENDPOINTS: usize = 32;
pub const DEFAULT_LLM_TIMEOUT_SECS: u64 = 120;
pub const DEFAULT_CONTEXT_WINDOW_TOKENS: u32 = 128_000;
pub const DEFAULT_BASE_URL: &str = "";
pub const DEFAULT_MODEL: &str = "";
pub const DEFAULT_ENDPOINT_ID: &str = "default";
pub const DEFAULT_ENDPOINT_NAME: &str = "Default";

fn is_false(v: &bool) -> bool {
    !*v
}

pub fn is_local_or_tailscale_url(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    let after = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .unwrap_or(&lower);
    let host = after.split(&['/', ':', '?', '#'][..]).next().unwrap_or("");
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
        || host.ends_with(".local")
        || host.ends_with(".ts.net")
        || host.starts_with("100.")
}

/// Named OpenAI-compatible or xAI endpoint entry stored in `agent.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HarnessEndpoint {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub vision_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    #[serde(
        default,
        alias = "cost_per1m_input_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_input_usd: Option<f64>,
    #[serde(
        default,
        alias = "cost_per1m_output_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_output_usd: Option<f64>,
}

/// Global harness & BYOM configuration persisted in `<data_root>/agent.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessConfig {
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<HarnessEndpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_endpoint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub vision_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    #[serde(
        default,
        alias = "cost_per1m_input_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_input_usd: Option<f64>,
    #[serde(
        default,
        alias = "cost_per1m_output_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_output_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub default_headless: bool,
    /// Global default harness fallback policy (`vendored` default).
    #[serde(default)]
    pub default_harness: ProfileHarness,
    /// Selected 1-click preset for Tier 2 external ACP fallback (`claude`, `codex`, `opencode`, `custom`).
    #[serde(default)]
    pub external_acp_preset: ExternalAcpPreset,
    /// Custom command string when `external_acp_preset == Custom` (e.g. `"/usr/local/bin/my-acp stdio"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_acp_command: Option<String>,
    /// When `true`, Tier 1 Grok Build uses the signed-in xAI (`grok.com`) account (`SessionToken`)
    /// rather than a custom BYOM OpenAI-compatible endpoint.
    #[serde(default, skip_serializing_if = "is_false")]
    pub use_grok_login: bool,
    /// Native first-party Grok Build model ID when `use_grok_login` is active (`"grok-4.6"` default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grok_model: Option<String>,
}

impl Default for HarnessConfig {
    fn default() -> Self {
        let ep = HarnessEndpoint {
            id: DEFAULT_ENDPOINT_ID.into(),
            name: DEFAULT_ENDPOINT_NAME.into(),
            base_url: DEFAULT_BASE_URL.into(),
            model: DEFAULT_MODEL.into(),
            ..Default::default()
        };
        Self {
            base_url: ep.base_url.clone(),
            model: ep.model.clone(),
            api_key: None,
            endpoints: vec![ep],
            active_endpoint_id: Some(DEFAULT_ENDPOINT_ID.into()),
            timeout_secs: None,
            structured_outputs: None,
            vision_enabled: false,
            context_window_tokens: None,
            cost_per_1m_input_usd: None,
            cost_per_1m_output_usd: None,
            default_headless: false,
            default_harness: ProfileHarness::Vendored,
            external_acp_preset: ExternalAcpPreset::Claude,
            external_acp_command: None,
            use_grok_login: false,
            grok_model: None,
        }
    }
}

impl HarnessConfig {
    pub fn has_model(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }

    pub fn effective_grok_model(&self) -> &str {
        self.grok_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("grok-4.6")
    }

    /// True when Tier 1 should authenticate via `.grok/auth.json` (`SessionToken`)
    /// rather than a custom BYOM OpenAI-compatible endpoint.
    pub fn should_use_grok_oauth(&self, grok_signed_in: bool) -> bool {
        grok_signed_in && (self.use_grok_login || !self.has_model())
    }

    pub fn effective_timeout(&self) -> Duration {
        Duration::from_secs(
            self.timeout_secs
                .unwrap_or(DEFAULT_LLM_TIMEOUT_SECS)
                .clamp(5, 600),
        )
    }

    pub fn effective_context_window(&self) -> u32 {
        self.context_window_tokens
            .unwrap_or(DEFAULT_CONTEXT_WINDOW_TOKENS)
            .clamp(4_096, 2_000_000)
    }

    pub fn estimate_cost_usd(&self, prompt_tokens: u64, completion_tokens: u64) -> f64 {
        if self.cost_per_1m_input_usd.is_some() || self.cost_per_1m_output_usd.is_some() {
            let in_rate = self.cost_per_1m_input_usd.unwrap_or(0.0).max(0.0);
            let out_rate = self.cost_per_1m_output_usd.unwrap_or(0.0).max(0.0);
            return (prompt_tokens as f64 / 1_000_000.0) * in_rate
                + (completion_tokens as f64 / 1_000_000.0) * out_rate;
        }
        if self.base_url.trim().is_empty() || is_local_or_tailscale_url(&self.base_url) {
            return 0.0;
        }
        (prompt_tokens as f64 / 1_000_000.0) * 0.50
            + (completion_tokens as f64 / 1_000_000.0) * 1.50
    }

    /// Resolves the child-process API key value to inject via `HOLLOW_MODEL_API_KEY`.
    /// Local keyless endpoints (like Ollama) receive a harmless placeholder so
    /// `grok-build`'s `env_key` check passes without storing credentials on disk.
    pub fn effective_env_api_key(&self) -> String {
        self.api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "hollow-local-endpoint".to_string())
    }

    /// Synthesizes the ephemeral `0600` `.grok/config.toml` for a worker session.
    ///
    /// Security invariant:
    /// - Provider API keys are NEVER written into `config.toml`; `env_key = "HOLLOW_MODEL_API_KEY"`
    ///   resolves strictly from the child process environment.
    /// - Vault secrets (`{{secret:...}}`) NEVER appear here; `hollow-mcp` runs in
    ///   `--mode=worker` pinned to `profile_id` and `lease_id`.
    pub fn render_grok_config_toml(
        &self,
        mcp_bin: &Path,
        profile_id: ProfileId,
        session_id: Option<&str>,
        lease_id: &str,
        api_url: &str,
        worker_token: &str,
    ) -> String {
        let model_id = if self.model.trim().is_empty() {
            "grok-4.6"
        } else {
            self.model.trim()
        };
        let base_url = if self.base_url.trim().is_empty() {
            "https://api.x.ai/v1"
        } else {
            self.base_url.trim().trim_end_matches('/')
        };
        let ctx_win = self.effective_context_window();

        let mut args = vec![
            "--mode=worker".to_string(),
            format!("--profile-id={profile_id}"),
            format!("--lease-id={lease_id}"),
        ];
        if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
            args.push(format!("--session-id={sid}"));
        }
        let args_toml = args
            .iter()
            .map(|a| toml_quote(a))
            .collect::<Vec<_>>()
            .join(", ");

        format!(
            "# Ephemeral per-session Grok Build config generated by Hollow.\n\
             [models]\n\
             default = \"hollow-active\"\n\
             stream_tool_calls = true\n\
             max_retries = 2\n\n\
             [model.hollow-active]\n\
             name = \"Hollow Active Model\"\n\
             model = {model}\n\
             base_url = {base}\n\
             api_backend = \"chat_completions\"\n\
             env_key = \"HOLLOW_MODEL_API_KEY\"\n\
             context_window = {ctx_win}\n\n\
             [mcp_servers.hollow]\n\
             command = {cmd}\n\
             args = [{args_toml}]\n\
             enabled = true\n\n\
             [mcp_servers.hollow.env]\n\
             HOLLOW_API_URL = {api_url}\n\
             HOLLOW_API_TOKEN = {token}\n",
            model = toml_quote(model_id),
            base = toml_quote(base_url),
            cmd = toml_quote(&mcp_bin.to_string_lossy()),
            api_url = toml_quote(api_url),
            token = toml_quote(worker_token),
        )
    }

    /// Synthesizes `.grok/config.toml` when using Grok Build's native xAI OAuth sign-in
    /// (`auth.json` `SessionToken`), omitting custom `[model.hollow-active]` `env_key`
    /// overrides so first-party `grok-4.6` / `grok-4.5` models authenticate natively.
    pub fn render_grok_oauth_config_toml(
        &self,
        mcp_bin: &Path,
        profile_id: ProfileId,
        session_id: Option<&str>,
        lease_id: &str,
        api_url: &str,
        worker_token: &str,
    ) -> String {
        let model_id = self.effective_grok_model();
        let mut args = vec![
            "--mode=worker".to_string(),
            format!("--profile-id={profile_id}"),
            format!("--lease-id={lease_id}"),
        ];
        if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
            args.push(format!("--session-id={sid}"));
        }
        let args_toml = args
            .iter()
            .map(|a| toml_quote(a))
            .collect::<Vec<_>>()
            .join(", ");

        format!(
            "# Ephemeral per-session Grok Build config (xAI OAuth SessionToken mode).\n\
             [models]\n\
             default = {model}\n\
             stream_tool_calls = true\n\
             max_retries = 2\n\n\
             [mcp_servers.hollow]\n\
             command = {cmd}\n\
             args = [{args_toml}]\n\
             enabled = true\n\n\
             [mcp_servers.hollow.env]\n\
             HOLLOW_API_URL = {api_url}\n\
             HOLLOW_API_TOKEN = {token}\n",
            model = toml_quote(model_id),
            cmd = toml_quote(&mcp_bin.to_string_lossy()),
            api_url = toml_quote(api_url),
            token = toml_quote(worker_token),
        )
    }

    pub fn load_file(data_root: &Path) -> Self {
        let parsed: Option<Self> = std::fs::read_to_string(data_root.join(CONFIG_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let mut cfg = parsed.unwrap_or_default();
        cfg.normalize_endpoints();
        cfg
    }

    pub fn load(data_root: &Path) -> Self {
        let mut cfg = Self::load_file(data_root);
        cfg.apply_env_overrides();
        cfg
    }

    pub fn load_file_sealed(data_root: &Path, secrets: &hollow_store::SecretBox) -> Self {
        let mut cfg = Self::load_file(data_root);
        if cfg.open_keys(secrets) {
            let _ = cfg.save_sealed(data_root, secrets);
        }
        cfg
    }

    pub fn load_sealed(data_root: &Path, secrets: &hollow_store::SecretBox) -> Self {
        let mut cfg = Self::load_file_sealed(data_root, secrets);
        cfg.apply_env_overrides();
        cfg
    }

    pub fn save_sealed(
        &self,
        data_root: &Path,
        secrets: &hollow_store::SecretBox,
    ) -> std::io::Result<()> {
        self.sealed(secrets)?.save(data_root)
    }

    pub fn save(&self, data_root: &Path) -> std::io::Result<()> {
        let path = data_root.join(CONFIG_FILE);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_vec_pretty(self)?;
        let tmp = data_root.join(format!(".agent.{}.tmp", Uuid::new_v4()));
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(&body)?;
            f.sync_all()?;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        {
            std::fs::write(&tmp, &body)?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn view(&self) -> HarnessConfigView {
        HarnessConfigView {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_api_key: self
                .api_key
                .as_deref()
                .is_some_and(|k| !k.trim().is_empty()),
            endpoints: self
                .endpoints
                .iter()
                .map(|e| HarnessEndpointView {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    base_url: e.base_url.clone(),
                    model: e.model.clone(),
                    has_api_key: e.api_key.as_deref().is_some_and(|k| !k.trim().is_empty()),
                    timeout_secs: e.timeout_secs,
                    structured_outputs: e.structured_outputs,
                    vision_enabled: e.vision_enabled,
                    context_window_tokens: e.context_window_tokens,
                    cost_per_1m_input_usd: e.cost_per_1m_input_usd,
                    cost_per_1m_output_usd: e.cost_per_1m_output_usd,
                })
                .collect(),
            active_endpoint_id: self.active_endpoint_id.clone(),
            timeout_secs: self.timeout_secs,
            structured_outputs: self.structured_outputs,
            vision_enabled: self.vision_enabled,
            context_window_tokens: self.context_window_tokens,
            cost_per_1m_input_usd: self.cost_per_1m_input_usd,
            cost_per_1m_output_usd: self.cost_per_1m_output_usd,
            default_headless: self.default_headless,
            default_harness: self.default_harness,
            external_acp_preset: self.external_acp_preset,
            external_acp_command: self.external_acp_command.clone(),
            use_grok_login: self.use_grok_login,
            grok_model: self.grok_model.clone(),
        }
    }

    fn normalize_endpoints(&mut self) {
        if self.endpoints.is_empty() {
            self.endpoints.push(HarnessEndpoint {
                id: DEFAULT_ENDPOINT_ID.into(),
                name: DEFAULT_ENDPOINT_NAME.into(),
                base_url: self.base_url.clone(),
                model: self.model.clone(),
                api_key: self.api_key.clone(),
                timeout_secs: self.timeout_secs,
                structured_outputs: self.structured_outputs,
                vision_enabled: self.vision_enabled,
                context_window_tokens: self.context_window_tokens,
                cost_per_1m_input_usd: self.cost_per_1m_input_usd,
                cost_per_1m_output_usd: self.cost_per_1m_output_usd,
            });
            self.active_endpoint_id = Some(DEFAULT_ENDPOINT_ID.into());
        }
        self.endpoints.retain(|e| !e.id.trim().is_empty());
        if self.endpoints.is_empty() {
            let preserve_headless = self.default_headless;
            let preserve_harness = self.default_harness;
            let preserve_preset = self.external_acp_preset;
            let preserve_cmd = self.external_acp_command.clone();
            let preserve_grok_login = self.use_grok_login;
            let preserve_grok_model = self.grok_model.clone();
            *self = Self::default();
            self.default_headless = preserve_headless;
            self.default_harness = preserve_harness;
            self.external_acp_preset = preserve_preset;
            self.external_acp_command = preserve_cmd;
            self.use_grok_login = preserve_grok_login;
            self.grok_model = preserve_grok_model;
            return;
        }
        let active_ok = self
            .active_endpoint_id
            .as_deref()
            .is_some_and(|id| self.endpoints.iter().any(|e| e.id == id));
        if !active_ok {
            self.active_endpoint_id = Some(self.endpoints[0].id.clone());
        }
        self.sync_active_from_endpoint();
    }

    fn sync_active_from_endpoint(&mut self) {
        let Some(id) = self.active_endpoint_id.clone() else {
            return;
        };
        if let Some(ep) = self.endpoints.iter().find(|e| e.id == id) {
            self.base_url = ep.base_url.clone();
            self.model = ep.model.clone();
            self.api_key = ep.api_key.clone();
            self.timeout_secs = ep.timeout_secs;
            self.structured_outputs = ep.structured_outputs;
            self.vision_enabled = ep.vision_enabled;
            self.context_window_tokens = ep.context_window_tokens;
            self.cost_per_1m_input_usd = ep.cost_per_1m_input_usd;
            self.cost_per_1m_output_usd = ep.cost_per_1m_output_usd;
        }
    }

    fn sync_endpoint_from_active(&mut self) {
        let Some(id) = self.active_endpoint_id.clone() else {
            return;
        };
        if let Some(ep) = self.endpoints.iter_mut().find(|e| e.id == id) {
            ep.base_url = self.base_url.clone();
            ep.model = self.model.clone();
            ep.api_key = self.api_key.clone();
            ep.timeout_secs = self.timeout_secs;
            ep.structured_outputs = self.structured_outputs;
            ep.vision_enabled = self.vision_enabled;
            ep.context_window_tokens = self.context_window_tokens;
            ep.cost_per_1m_input_usd = self.cost_per_1m_input_usd;
            ep.cost_per_1m_output_usd = self.cost_per_1m_output_usd;
        }
    }

    fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("HOLLOW_AGENT_BASE_URL") {
            self.base_url = v;
        }
        if let Ok(v) = std::env::var("HOLLOW_AGENT_MODEL") {
            self.model = v;
        }
        if let Ok(v) = std::env::var("HOLLOW_AGENT_API_KEY") {
            self.api_key = (!v.trim().is_empty()).then(|| v.trim().to_string());
        }
        if let Ok(v) = std::env::var("HOLLOW_AGENT_HEADLESS") {
            if matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            ) {
                self.default_headless = true;
            }
        }
        if let Ok(v) = std::env::var("HOLLOW_DEFAULT_HARNESS") {
            self.default_harness = ProfileHarness::from_str_lossy(&v);
        }
    }

    fn open_keys(&mut self, secrets: &hollow_store::SecretBox) -> bool {
        let mut plaintext = false;
        let mut open = |k: &mut Option<String>| {
            let Some(v) = k.as_deref() else { return };
            if let Some(sealed) = v.strip_prefix(SEALED_KEY_PREFIX) {
                match secrets.open(SEALED_KEY_AAD, sealed) {
                    Ok(p) => *k = Some(p),
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "agent.json model key does not open under this master key"
                        );
                        *k = None;
                    }
                }
            } else if !v.is_empty() {
                plaintext = true;
            }
        };
        open(&mut self.api_key);
        for ep in &mut self.endpoints {
            open(&mut ep.api_key);
        }
        plaintext
    }

    fn sealed(&self, secrets: &hollow_store::SecretBox) -> std::io::Result<Self> {
        let mut out = self.clone();
        let seal = |k: &mut Option<String>| -> std::io::Result<()> {
            if let Some(v) = k.as_deref() {
                if !v.is_empty() && !v.starts_with(SEALED_KEY_PREFIX) {
                    let s = secrets
                        .seal(SEALED_KEY_AAD, v)
                        .map_err(|e| std::io::Error::other(e.to_string()))?;
                    *k = Some(format!("{SEALED_KEY_PREFIX}{s}"));
                }
            }
            Ok(())
        };
        seal(&mut out.api_key)?;
        for ep in &mut out.endpoints {
            seal(&mut ep.api_key)?;
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
pub struct HarnessEndpointView {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    #[serde(default)]
    pub vision_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_per_1m_input_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_per_1m_output_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
pub struct HarnessConfigView {
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    #[serde(default)]
    pub endpoints: Vec<HarnessEndpointView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_endpoint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    #[serde(default)]
    pub vision_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_per_1m_input_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_per_1m_output_usd: Option<f64>,
    #[serde(default)]
    pub default_headless: bool,
    #[serde(default)]
    pub default_harness: ProfileHarness,
    #[serde(default)]
    pub external_acp_preset: ExternalAcpPreset,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_acp_command: Option<String>,
    #[serde(default)]
    pub use_grok_login: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grok_model: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct HarnessEndpointInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub structured_outputs: Option<bool>,
    #[serde(default)]
    pub vision_enabled: Option<bool>,
    #[serde(default)]
    pub context_window_tokens: Option<u32>,
    #[serde(default, alias = "cost_per1m_input_usd")]
    pub cost_per_1m_input_usd: Option<Option<f64>>,
    #[serde(default, alias = "cost_per1m_output_usd")]
    pub cost_per_1m_output_usd: Option<Option<f64>>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct HarnessConfigInput {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub endpoints: Option<Vec<HarnessEndpointInput>>,
    #[serde(default)]
    pub active_endpoint_id: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub structured_outputs: Option<bool>,
    #[serde(default)]
    pub vision_enabled: Option<bool>,
    #[serde(default)]
    pub context_window_tokens: Option<u32>,
    #[serde(default, alias = "cost_per1m_input_usd")]
    pub cost_per_1m_input_usd: Option<Option<f64>>,
    #[serde(default, alias = "cost_per1m_output_usd")]
    pub cost_per_1m_output_usd: Option<Option<f64>>,
    #[serde(default)]
    pub default_headless: Option<bool>,
    #[serde(default)]
    pub default_harness: Option<ProfileHarness>,
    #[serde(default)]
    pub external_acp_preset: Option<ExternalAcpPreset>,
    #[serde(default)]
    pub external_acp_command: Option<Option<String>>,
    #[serde(default)]
    pub use_grok_login: Option<bool>,
    #[serde(default)]
    pub grok_model: Option<Option<String>>,
}

impl HarnessConfigInput {
    pub fn apply_to(self, cfg: &mut HarnessConfig) -> Result<(), String> {
        if let Some(inputs) = self.endpoints {
            if inputs.len() > MAX_LOCAL_ENDPOINTS {
                return Err(format!(
                    "at most {MAX_LOCAL_ENDPOINTS} endpoints are allowed"
                ));
            }
            if inputs.is_empty() {
                return Err("at least one endpoint is required".into());
            }
            let prev = cfg.endpoints.clone();
            let mut next = Vec::with_capacity(inputs.len());
            let mut seen = HashSet::new();
            for input in inputs {
                let name = validate_non_empty(&input.name, "endpoint name", 128)?;
                let base_url = validate_base_url(&input.base_url)?;
                let model = validate_non_empty(&input.model, "model", 128)?;
                let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(id) if id.len() <= 64 => id.to_string(),
                    Some(_) => return Err("endpoint id is too long".into()),
                    None => Uuid::new_v4().to_string(),
                };
                if !seen.insert(id.clone()) {
                    return Err(format!("duplicate endpoint id `{id}`"));
                }
                let old = prev.iter().find(|e| e.id == id);
                let api_key = match &input.api_key {
                    Some(k) => validate_api_key(k)?,
                    None => old.and_then(|e| e.api_key.clone()),
                };
                next.push(HarnessEndpoint {
                    id,
                    name,
                    base_url,
                    model,
                    api_key,
                    timeout_secs: match input.timeout_secs {
                        Some(t) => Some(validate_timeout(t)?),
                        None => old.and_then(|e| e.timeout_secs),
                    },
                    structured_outputs: input
                        .structured_outputs
                        .or_else(|| old.and_then(|e| e.structured_outputs)),
                    vision_enabled: input
                        .vision_enabled
                        .unwrap_or_else(|| old.is_some_and(|e| e.vision_enabled)),
                    context_window_tokens: match input.context_window_tokens {
                        Some(w) => Some(validate_ctx_window(w)?),
                        None => old.and_then(|e| e.context_window_tokens),
                    },
                    cost_per_1m_input_usd: match input.cost_per_1m_input_usd {
                        Some(r) => validate_rate(r)?,
                        None => old.and_then(|e| e.cost_per_1m_input_usd),
                    },
                    cost_per_1m_output_usd: match input.cost_per_1m_output_usd {
                        Some(r) => validate_rate(r)?,
                        None => old.and_then(|e| e.cost_per_1m_output_usd),
                    },
                });
            }
            cfg.endpoints = next;
            cfg.sync_active_from_endpoint();
        }
        if let Some(active) = &self.active_endpoint_id {
            let trimmed = active.trim();
            if !cfg.endpoints.iter().any(|e| e.id == trimmed) {
                return Err(format!("no endpoint with id `{trimmed}`"));
            }
            cfg.active_endpoint_id = Some(trimmed.to_string());
            cfg.sync_active_from_endpoint();
        }
        if let Some(base) = &self.base_url {
            cfg.base_url = validate_base_url(base)?;
        }
        if let Some(model) = &self.model {
            cfg.model = validate_non_empty(model, "model", 128)?;
        }
        if let Some(key) = &self.api_key {
            cfg.api_key = validate_api_key(key)?;
        }
        if let Some(t) = self.timeout_secs {
            cfg.timeout_secs = Some(validate_timeout(t)?);
        }
        if let Some(so) = self.structured_outputs {
            cfg.structured_outputs = Some(so);
        }
        if let Some(vis) = self.vision_enabled {
            cfg.vision_enabled = vis;
        }
        if let Some(win) = self.context_window_tokens {
            cfg.context_window_tokens = Some(validate_ctx_window(win)?);
        }
        if let Some(in_r) = self.cost_per_1m_input_usd {
            cfg.cost_per_1m_input_usd = validate_rate(in_r)?;
        }
        if let Some(out_r) = self.cost_per_1m_output_usd {
            cfg.cost_per_1m_output_usd = validate_rate(out_r)?;
        }
        if let Some(h) = self.default_headless {
            cfg.default_headless = h;
        }
        if let Some(policy) = self.default_harness {
            cfg.default_harness = policy;
        }
        if let Some(preset) = self.external_acp_preset {
            cfg.external_acp_preset = preset;
        }
        if let Some(cmd_opt) = self.external_acp_command {
            cfg.external_acp_command = match cmd_opt {
                None => None,
                Some(raw) => {
                    let t = raw.trim().to_string();
                    if t.len() > 512 || t.chars().any(|c| c.is_control()) {
                        return Err("external_acp_command is invalid or too long".into());
                    }
                    (!t.is_empty()).then_some(t)
                }
            };
        }
        if let Some(use_login) = self.use_grok_login {
            cfg.use_grok_login = use_login;
        }
        if let Some(gm_opt) = self.grok_model {
            cfg.grok_model = match gm_opt {
                None => None,
                Some(raw) => {
                    let t = raw.trim().to_string();
                    if t.len() > 128 || t.chars().any(|c| c.is_control()) {
                        return Err("grok_model is invalid or too long".into());
                    }
                    (!t.is_empty()).then_some(t)
                }
            };
        }
        cfg.sync_endpoint_from_active();
        cfg.normalize_endpoints();
        Ok(())
    }
}

fn validate_base_url(raw: &str) -> Result<String, String> {
    let t = raw.trim().trim_end_matches('/').to_string();
    if !(t.starts_with("http://") || t.starts_with("https://")) {
        return Err("base_url must be an http(s) URL".into());
    }
    if t.len() > 2048 {
        return Err("base_url is too long".into());
    }
    Ok(t)
}

fn validate_non_empty(raw: &str, label: &str, max_len: usize) -> Result<String, String> {
    let t = raw.trim().to_string();
    if t.is_empty() {
        return Err(format!("{label} must not be empty"));
    }
    if t.len() > max_len {
        return Err(format!("{label} is too long"));
    }
    Ok(t)
}

fn validate_api_key(raw: &str) -> Result<Option<String>, String> {
    let t = raw.trim().to_string();
    if t.len() > 4096 {
        return Err("the api key is too long".into());
    }
    Ok((!t.is_empty()).then_some(t))
}

fn validate_timeout(secs: u64) -> Result<u64, String> {
    if !(5..=600).contains(&secs) {
        return Err("timeout_secs must be between 5 and 600 seconds".into());
    }
    Ok(secs)
}

fn validate_ctx_window(tokens: u32) -> Result<u32, String> {
    if !(4_096..=2_000_000).contains(&tokens) {
        return Err("context_window_tokens must be between 4096 and 2000000".into());
    }
    Ok(tokens)
}

fn validate_rate(rate: Option<f64>) -> Result<Option<f64>, String> {
    match rate {
        None => Ok(None),
        Some(v) if !v.is_finite() || !(0.0..=1_000.0).contains(&v) => {
            Err("cost per 1M tokens must be between 0 and 1000 USD".into())
        }
        Some(v) => Ok(Some(v)),
    }
}

fn toml_quote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
