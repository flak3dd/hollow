//! Model provider configuration (`agent.json`), endpoint catalogue, timeouts,
//! structured-output capabilities, vision flags, context windows, and cost rates.

use super::decider::is_local_or_tailscale_endpoint;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

/// Where the agent's model configuration lives, inside the data root.
pub(crate) const CONFIG_FILE: &str = "agent.json";
/// Marks a model key in `agent.json` sealed under the master key.
pub(crate) const SEALED_KEY_PREFIX: &str = "sealed:";
/// Associated data binding a sealed value to this use.
const SEALED_KEY_AAD: &str = "agent.json/api_key";

/// Cap on how many named local endpoints a user may save.
pub const MAX_LOCAL_ENDPOINTS: usize = 32;

/// Default per-step model call timeout (seconds).
pub const DEFAULT_LLM_TIMEOUT_SECS: u64 = 120;

/// Default assumed context window size in tokens when unconfigured.
pub const DEFAULT_CONTEXT_WINDOW_TOKENS: u32 = 32_768;

/// Default endpoint configuration is intentionally blank so fresh installs
/// never dial a hardcoded developer host or leak page content over cleartext HTTP.
pub const DEFAULT_BASE_URL: &str = "";
pub const DEFAULT_MODEL: &str = "";
pub const DEFAULT_ENDPOINT_ID: &str = "default";
pub const DEFAULT_ENDPOINT_NAME: &str = "Default";

fn is_false(v: &bool) -> bool {
    !*v
}

/// One named OpenAI-compatible endpoint on the local network (or anywhere).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct LocalEndpoint {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    /// Write-only in practice: stored here, never returned by any view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Optional per-call timeout in seconds (`5..=600`, defaults to `120`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// Whether to request `response_format: {"type": "json_object"}` first (`true` by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    /// Whether this endpoint accepts multimodal vision screenshots on demand.
    #[serde(default, skip_serializing_if = "is_false")]
    pub vision_enabled: bool,
    /// Advertised context window in tokens (`4096..=2000000`, defaults to `32768`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    /// Optional input cost per 1M prompt tokens in USD.
    #[serde(
        default,
        alias = "cost_per1m_input_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_input_usd: Option<f64>,
    /// Optional output cost per 1M completion tokens in USD.
    #[serde(
        default,
        alias = "cost_per1m_output_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_output_usd: Option<f64>,
}

/// The model provider, as the runner needs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentConfig {
    pub base_url: String,
    pub model: String,
    /// Write-only in practice: loaded here, sent as a bearer header, never
    /// returned by any view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Saved local endpoints the user can switch between.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endpoints: Vec<LocalEndpoint>,
    /// Which endpoint is active.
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
    /// Launch agent browser tasks headlessly (`--headless=new`, no visible window) by default.
    #[serde(default, skip_serializing_if = "is_false")]
    pub default_headless: bool,
}

impl Default for AgentConfig {
    fn default() -> Self {
        let endpoint = LocalEndpoint {
            id: DEFAULT_ENDPOINT_ID.into(),
            name: DEFAULT_ENDPOINT_NAME.into(),
            base_url: DEFAULT_BASE_URL.into(),
            model: DEFAULT_MODEL.into(),
            api_key: None,
            timeout_secs: None,
            structured_outputs: None,
            vision_enabled: false,
            context_window_tokens: None,
            cost_per_1m_input_usd: None,
            cost_per_1m_output_usd: None,
        };
        Self {
            base_url: endpoint.base_url.clone(),
            model: endpoint.model.clone(),
            api_key: None,
            endpoints: vec![endpoint],
            active_endpoint_id: Some(DEFAULT_ENDPOINT_ID.into()),
            timeout_secs: None,
            structured_outputs: None,
            vision_enabled: false,
            context_window_tokens: None,
            cost_per_1m_input_usd: None,
            cost_per_1m_output_usd: None,
            default_headless: false,
        }
    }
}

impl AgentConfig {
    /// Whether a model endpoint is set up: the same test the first model call
    /// (`LlmDecider::chat`) and the health probe apply.
    pub fn has_model(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }

    /// Reads `agent.json` without applying env overrides.
    pub fn load_file(data_root: &Path) -> Self {
        let parsed: Option<Self> = std::fs::read_to_string(data_root.join(CONFIG_FILE))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let mut cfg = parsed.unwrap_or_default();
        cfg.normalize_endpoints();
        cfg
    }

    /// The file, then the environment over it, per field.
    pub fn load(data_root: &Path) -> Self {
        let mut cfg = Self::load_file(data_root);
        cfg.apply_env_overrides();
        cfg
    }

    pub fn effective_timeout(&self) -> Duration {
        Duration::from_secs(
            self.timeout_secs
                .unwrap_or(DEFAULT_LLM_TIMEOUT_SECS)
                .clamp(5, 600),
        )
    }

    pub fn effective_structured_outputs(&self) -> bool {
        self.structured_outputs.unwrap_or(true)
    }

    pub fn effective_context_window(&self) -> u32 {
        self.context_window_tokens
            .unwrap_or(DEFAULT_CONTEXT_WINDOW_TOKENS)
            .clamp(4_096, 2_000_000)
    }

    /// Estimates USD spend for a token pair using configured rates, `$0` for
    /// local/Tailscale endpoints, or conservative cloud defaults (`$0.50/$1.50` per 1M).
    pub fn estimate_cost_usd(&self, prompt_tokens: u64, completion_tokens: u64) -> f64 {
        if self.cost_per_1m_input_usd.is_some() || self.cost_per_1m_output_usd.is_some() {
            let in_rate = self.cost_per_1m_input_usd.unwrap_or(0.0).max(0.0);
            let out_rate = self.cost_per_1m_output_usd.unwrap_or(0.0).max(0.0);
            return (prompt_tokens as f64 / 1_000_000.0) * in_rate
                + (completion_tokens as f64 / 1_000_000.0) * out_rate;
        }
        if self.base_url.trim().is_empty() || is_local_or_tailscale_endpoint(&self.base_url) {
            return 0.0;
        }
        (prompt_tokens as f64 / 1_000_000.0) * 0.50
            + (completion_tokens as f64 / 1_000_000.0) * 1.50
    }

    fn normalize_endpoints(&mut self) {
        if self.endpoints.is_empty() {
            self.endpoints.push(LocalEndpoint {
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
            *self = Self::default();
            self.default_headless = preserve_headless;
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
            if matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on") {
                self.default_headless = true;
            }
        }
    }

    /// Opens sealed model keys after reading `agent.json`. Returns whether
    /// any key was still plaintext (a file from before keys were sealed), so
    /// the caller can rewrite it sealed. A key sealed under another master
    /// key cannot be opened and is dropped with a warning: the endpoint then
    /// reports `has_api_key: false` and the key must be re-entered.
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
                            "agent.json model key does not open under this master key; re-enter it"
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

    /// A copy with every model key sealed under the master key.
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

    /// [`Self::load_file`] with model keys opened; plaintext files are
    /// rewritten sealed on the spot (the one-time migration).
    pub fn load_file_sealed(data_root: &Path, secrets: &hollow_store::SecretBox) -> Self {
        let mut cfg = Self::load_file(data_root);
        if cfg.open_keys(secrets) {
            match cfg.save_sealed(data_root, secrets) {
                Ok(()) => tracing::info!("sealed plaintext model keys in agent.json"),
                Err(e) => tracing::warn!(error = %e, "could not seal agent.json model keys"),
            }
        }
        cfg
    }

    /// [`Self::load`] with model keys opened (see [`Self::load_file_sealed`]).
    pub fn load_sealed(data_root: &Path, secrets: &hollow_store::SecretBox) -> Self {
        let mut cfg = Self::load_file_sealed(data_root, secrets);
        cfg.apply_env_overrides();
        cfg
    }

    /// Saves with every model key sealed under the master key.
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

    pub fn view(&self) -> AgentConfigView {
        AgentConfigView {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_api_key: self
                .api_key
                .as_deref()
                .is_some_and(|k| !k.trim().is_empty()),
            endpoints: self
                .endpoints
                .iter()
                .map(|e| LocalEndpointView {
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
        }
    }
}

/// One endpoint as the outside world is allowed to see it.
#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
pub struct LocalEndpointView {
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

/// The config as the outside world is allowed to see it.
#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AgentConfigView {
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    #[serde(default)]
    pub endpoints: Vec<LocalEndpointView>,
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
}

/// Lightweight liveness probe result for the active OpenAI-compatible model endpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentConfigHealth {
    pub reachable: bool,
    pub configured: bool,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A named endpoint as supplied by a client when replacing the catalogue.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct LocalEndpointInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    #[serde(
        default,
        alias = "cost_per1m_input_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_input_usd: Option<Option<f64>>,
    #[serde(
        default,
        alias = "cost_per1m_output_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_output_usd: Option<Option<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_headless: Option<bool>,
}

/// A config replacement, as supplied by a client.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct AgentConfigInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoints: Option<Vec<LocalEndpointInput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_endpoint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_outputs: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u32>,
    #[serde(
        default,
        alias = "cost_per1m_input_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_input_usd: Option<Option<f64>>,
    #[serde(
        default,
        alias = "cost_per1m_output_usd",
        skip_serializing_if = "Option::is_none"
    )]
    pub cost_per_1m_output_usd: Option<Option<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_headless: Option<bool>,
}

fn validate_base_url(base: &str) -> Result<String, String> {
    let trimmed = base.trim().trim_end_matches('/').to_string();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("base_url must be an http(s) URL".into());
    }
    if trimmed.len() > 2048 {
        return Err("base_url is too long".into());
    }
    Ok(trimmed)
}

fn validate_model(model: &str) -> Result<String, String> {
    let trimmed = model.trim().to_string();
    if trimmed.is_empty() {
        return Err("model must not be empty".into());
    }
    if trimmed.len() > 128 {
        return Err("model name is too long".into());
    }
    Ok(trimmed)
}

fn validate_api_key(key: &str) -> Result<Option<String>, String> {
    let trimmed = key.trim().to_string();
    if trimmed.len() > 4096 {
        return Err("the api key is too long".into());
    }
    Ok((!trimmed.is_empty()).then_some(trimmed))
}

fn validate_endpoint_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim().to_string();
    if trimmed.is_empty() {
        return Err("endpoint name must not be empty".into());
    }
    if trimmed.len() > 128 {
        return Err("endpoint name is too long".into());
    }
    Ok(trimmed)
}

fn validate_timeout_secs(secs: u64) -> Result<u64, String> {
    if !(5..=600).contains(&secs) {
        return Err("timeout_secs must be between 5 and 600 seconds".into());
    }
    Ok(secs)
}

fn validate_context_window(tokens: u32) -> Result<u32, String> {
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

impl AgentConfigInput {
    pub fn apply_to(self, cfg: &mut AgentConfig) -> Result<(), String> {
        if let Some(inputs) = self.endpoints {
            if inputs.len() > MAX_LOCAL_ENDPOINTS {
                return Err(format!(
                    "at most {MAX_LOCAL_ENDPOINTS} local endpoints are allowed"
                ));
            }
            if inputs.is_empty() {
                return Err("at least one local endpoint is required".into());
            }
            let previous = cfg.endpoints.clone();
            let mut next = Vec::with_capacity(inputs.len());
            let mut seen_ids = std::collections::HashSet::new();
            for input in inputs {
                let name = validate_endpoint_name(&input.name)?;
                let base_url = validate_base_url(&input.base_url)?;
                let model = validate_model(&input.model)?;
                let id = match input.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(id) => {
                        if id.len() > 64 {
                            return Err("endpoint id is too long".into());
                        }
                        id.to_string()
                    }
                    None => Uuid::new_v4().to_string(),
                };
                if !seen_ids.insert(id.clone()) {
                    return Err(format!("duplicate endpoint id `{id}`"));
                }
                let prev = previous.iter().find(|e| e.id == id);
                let api_key = match &input.api_key {
                    Some(k) => validate_api_key(k)?,
                    None => prev.and_then(|e| e.api_key.clone()),
                };
                let timeout_secs = match input.timeout_secs {
                    Some(t) => Some(validate_timeout_secs(t)?),
                    None => prev.and_then(|e| e.timeout_secs),
                };
                let structured_outputs = input
                    .structured_outputs
                    .or_else(|| prev.and_then(|e| e.structured_outputs));
                let vision_enabled = input
                    .vision_enabled
                    .unwrap_or_else(|| prev.is_some_and(|e| e.vision_enabled));
                let context_window_tokens = match input.context_window_tokens {
                    Some(w) => Some(validate_context_window(w)?),
                    None => prev.and_then(|e| e.context_window_tokens),
                };
                let cost_per_1m_input_usd = match input.cost_per_1m_input_usd {
                    Some(r) => validate_rate(r)?,
                    None => prev.and_then(|e| e.cost_per_1m_input_usd),
                };
                let cost_per_1m_output_usd = match input.cost_per_1m_output_usd {
                    Some(r) => validate_rate(r)?,
                    None => prev.and_then(|e| e.cost_per_1m_output_usd),
                };
                next.push(LocalEndpoint {
                    id,
                    name,
                    base_url,
                    model,
                    api_key,
                    timeout_secs,
                    structured_outputs,
                    vision_enabled,
                    context_window_tokens,
                    cost_per_1m_input_usd,
                    cost_per_1m_output_usd,
                });
            }
            cfg.endpoints = next;
            let active_ok = cfg
                .active_endpoint_id
                .as_deref()
                .is_some_and(|id| cfg.endpoints.iter().any(|e| e.id == id));
            if !active_ok {
                cfg.active_endpoint_id = Some(cfg.endpoints[0].id.clone());
            }
            cfg.sync_active_from_endpoint();
        }

        if let Some(active) = &self.active_endpoint_id {
            let trimmed = active.trim().to_string();
            if trimmed.is_empty() {
                return Err("active_endpoint_id must not be empty".into());
            }
            if !cfg.endpoints.iter().any(|e| e.id == trimmed) {
                return Err(format!("no endpoint with id `{trimmed}`"));
            }
            cfg.active_endpoint_id = Some(trimmed);
            cfg.sync_active_from_endpoint();
        }

        if let Some(base) = &self.base_url {
            cfg.base_url = validate_base_url(base)?;
        }
        if let Some(model) = &self.model {
            cfg.model = validate_model(model)?;
        }
        if let Some(key) = &self.api_key {
            cfg.api_key = validate_api_key(key)?;
        }
        if let Some(t) = self.timeout_secs {
            cfg.timeout_secs = Some(validate_timeout_secs(t)?);
        }
        if let Some(so) = self.structured_outputs {
            cfg.structured_outputs = Some(so);
        }
        if let Some(vis) = self.vision_enabled {
            cfg.vision_enabled = vis;
        }
        if let Some(win) = self.context_window_tokens {
            cfg.context_window_tokens = Some(validate_context_window(win)?);
        }
        if let Some(in_rate) = self.cost_per_1m_input_usd {
            cfg.cost_per_1m_input_usd = validate_rate(in_rate)?;
        }
        if let Some(out_rate) = self.cost_per_1m_output_usd {
            cfg.cost_per_1m_output_usd = validate_rate(out_rate)?;
        }
        if let Some(h) = self.default_headless {
            cfg.default_headless = h;
        }

        cfg.sync_endpoint_from_active();
        cfg.normalize_endpoints();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cost_per1m_aliases_deserialize_on_config_and_endpoint_inputs() {
        let raw = serde_json::json!({
            "cost_per1m_input_usd": 0.35,
            "cost_per1m_output_usd": 1.25,
            "endpoints": [{
                "id": "ep-swift",
                "name": "Swift Client",
                "base_url": "https://api.example.com/v1",
                "model": "gpt-test",
                "cost_per1m_input_usd": 0.40,
                "cost_per1m_output_usd": 1.60
            }],
            "active_endpoint_id": "ep-swift"
        });
        let input: AgentConfigInput = serde_json::from_value(raw).unwrap();
        assert_eq!(input.cost_per_1m_input_usd, Some(Some(0.35)));
        assert_eq!(input.cost_per_1m_output_usd, Some(Some(1.25)));
        let ep_in = &input.endpoints.as_ref().unwrap()[0];
        assert_eq!(ep_in.cost_per_1m_input_usd, Some(Some(0.40)));
        assert_eq!(ep_in.cost_per_1m_output_usd, Some(Some(1.60)));

        let mut cfg = AgentConfig::default();
        input.apply_to(&mut cfg).unwrap();
        assert_eq!(cfg.cost_per_1m_input_usd, Some(0.35));
        assert_eq!(cfg.cost_per_1m_output_usd, Some(1.25));
    }

    #[test]
    fn default_headless_roundtrips_through_input_and_view() {
        let mut cfg = AgentConfig::default();
        assert!(!cfg.default_headless);
        let input: AgentConfigInput =
            serde_json::from_value(serde_json::json!({ "default_headless": true })).unwrap();
        input.apply_to(&mut cfg).unwrap();
        assert!(cfg.default_headless);
        assert!(cfg.view().default_headless);
    }
}
