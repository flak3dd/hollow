//! Shared Browser Use Cloud **config** contract.
//!
//! The live Browser Use Cloud HTTP client stays in HollowApp (Swift). This
//! crate owns the on-disk shape of `<data_root>/browser-use-config.json` so
//! Rust tools can load, migrate, and validate the same file without depending
//! on Swift. See `docs/adr/2026-09-30-hollow-spark.md`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Errors reading or writing Browser Use Cloud config.
#[derive(Debug, thiserror::Error)]
pub enum SparkError {
    #[error("reading {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("parsing {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// Supported Browser Use Cloud API V4 model tiers (wire strings).
///
/// Unknown or legacy values (e.g. `bu-ultra`) deserialize as [`ModelTier::Auto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ModelTier {
    #[default]
    Auto,
    #[serde(rename = "gpt-5.6-luna")]
    GptLuna,
    #[serde(rename = "grok-4.5")]
    Grok45,
    #[serde(rename = "grok-4.6")]
    Grok46,
    #[serde(rename = "claude-sonnet-5")]
    ClaudeSonnet,
    #[serde(rename = "claude-opus-5")]
    ClaudeOpus,
    #[serde(rename = "deepseek-v4-flash-vision")]
    Deepseek,
    #[serde(rename = "glm-5.3-flash")]
    GlmFlash,
}

impl ModelTier {
    /// Wire string matching HollowApp / Browser Use Cloud.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::GptLuna => "gpt-5.6-luna",
            Self::Grok45 => "grok-4.5",
            Self::Grok46 => "grok-4.6",
            Self::ClaudeSonnet => "claude-sonnet-5",
            Self::ClaudeOpus => "claude-opus-5",
            Self::Deepseek => "deepseek-v4-flash-vision",
            Self::GlmFlash => "glm-5.3-flash",
        }
    }

    /// Parse a wire string; unknown / legacy → [`ModelTier::Auto`].
    pub fn parse_lenient(raw: &str) -> Self {
        match raw.trim() {
            "auto" => Self::Auto,
            "gpt-5.6-luna" => Self::GptLuna,
            "grok-4.5" => Self::Grok45,
            "grok-4.6" => Self::Grok46,
            "claude-sonnet-5" => Self::ClaudeSonnet,
            "claude-opus-5" => Self::ClaudeOpus,
            "deepseek-v4-flash-vision" => Self::Deepseek,
            "glm-5.3-flash" => Self::GlmFlash,
            // Legacy HollowApp stored "bu-ultra"; treat like auto.
            _ => Self::Auto,
        }
    }
}

impl<'de> Deserialize<'de> for ModelTier {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::parse_lenient(&raw))
    }
}

/// Stored settings for Browser Use Cloud (`browser-use-config.json`).
///
/// Field names match HollowApp's `BrowserUseConfig` Codable keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BrowserUseConfig {
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub selected_model: ModelTier,
    #[serde(default)]
    pub target_profile_id: Option<String>,
    #[serde(default)]
    pub custom_cdp_url: String,
}

impl BrowserUseConfig {
    /// Whether `api_key` looks non-empty after trim (does not call the network).
    pub fn has_api_key(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    /// Light shape check: trimmed key is non-empty and has no whitespace.
    ///
    /// Does not claim cryptographic validity; rejects obvious paste mistakes.
    pub fn api_key_looks_plausible(&self) -> bool {
        let k = self.api_key.trim();
        !k.is_empty() && !k.chars().any(|c| c.is_whitespace())
    }
}

/// Path of the Browser Use Cloud config under a Hollow data root.
pub fn config_path(data_root: &Path) -> PathBuf {
    data_root.join("browser-use-config.json")
}

/// Load config, or [`BrowserUseConfig::default`] if the file is absent.
pub fn load(data_root: &Path) -> Result<BrowserUseConfig, SparkError> {
    let path = config_path(data_root);
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|source| SparkError::Json {
            path: path.clone(),
            source,
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BrowserUseConfig::default()),
        Err(source) => Err(SparkError::Io { path, source }),
    }
}

/// Write config with mode `0600` on Unix (API key material).
pub fn save(data_root: &Path, config: &BrowserUseConfig) -> Result<(), SparkError> {
    let path = config_path(data_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| SparkError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let body = serde_json::to_vec_pretty(config).map_err(|source| SparkError::Json {
        path: path.clone(),
        source,
    })?;
    write_private(&path, &body)?;
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), SparkError> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|source| SparkError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    file.write_all(bytes).map_err(|source| SparkError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    // Tighten pre-existing files whose mode bits weren't 0600 on creation.
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|source| {
        SparkError::Io {
            path: path.to_path_buf(),
            source,
        }
    })?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), SparkError> {
    fs::write(path, bytes).map_err(|source| SparkError::Io {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_bu_ultra_migrates_to_auto() {
        let raw = r#"{"apiKey":"k","selectedModel":"bu-ultra"}"#;
        let cfg: BrowserUseConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(cfg.selected_model, ModelTier::Auto);
        assert_eq!(cfg.api_key, "k");
    }

    #[test]
    fn known_model_round_trips() {
        let raw = r#"{"apiKey":"abc","selectedModel":"grok-4.6","targetProfileId":"p1","customCdpUrl":""}"#;
        let cfg: BrowserUseConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(cfg.selected_model, ModelTier::Grok46);
        assert_eq!(cfg.target_profile_id.as_deref(), Some("p1"));
        let out = serde_json::to_value(&cfg).unwrap();
        assert_eq!(out["selectedModel"], "grok-4.6");
        assert_eq!(out["apiKey"], "abc");
    }

    #[test]
    fn missing_file_is_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = load(dir.path()).unwrap();
        assert_eq!(cfg, BrowserUseConfig::default());
        assert!(!cfg.has_api_key());
    }

    #[test]
    fn save_load_round_trip_and_mode() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = BrowserUseConfig {
            api_key: "secret-key".into(),
            selected_model: ModelTier::ClaudeSonnet,
            target_profile_id: None,
            custom_cdp_url: "http://127.0.0.1:9222".into(),
        };
        save(dir.path(), &cfg).unwrap();
        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded, cfg);
        assert!(loaded.api_key_looks_plausible());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(config_path(dir.path()))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn api_key_with_whitespace_is_not_plausible() {
        let cfg = BrowserUseConfig {
            api_key: "ab cd".into(),
            ..Default::default()
        };
        assert!(cfg.has_api_key());
        assert!(!cfg.api_key_looks_plausible());
    }
}
