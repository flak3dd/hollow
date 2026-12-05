//! Thin HTTP client used by `hollow-mcp` when `hollow-api` is already running.
//!
//! Task, session and batch control then happens in one process, so the Mac app
//! can cancel and resume work that Claude or Cursor started.

use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::api_port;
use crate::auth;

/// A loopback client authenticated with the data-directory bearer token.
#[derive(Clone)]
pub struct ApiForward {
    base: String,
    token: String,
    lease_id: Option<String>,
    http: reqwest::Client,
}

#[derive(Debug, thiserror::Error)]
pub enum ForwardError {
    #[error("could not reach hollow-api: {0}")]
    Transport(String),
    #[error("{status}: {message}")]
    Api { status: u16, message: String },
}

impl ApiForward {
    /// Discover a live `hollow-api` for this data directory. Returns `None`
    /// when the port file is missing or the health check fails, so MCP falls
    /// back to its in-process runner.
    pub async fn discover(data_root: &Path) -> Option<Self> {
        let port = api_port::read_port(data_root)?;
        let token = std::fs::read_to_string(auth::token_path(data_root))
            .ok()?
            .trim()
            .to_string();
        if token.is_empty() {
            return None;
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .ok()?;
        let client = Self {
            base: format!("http://127.0.0.1:{port}"),
            token,
            lease_id: None,
            http,
        };
        // Health requires the token (it sits behind the same admit layer).
        match client
            .http
            .get(format!("{}/healthz", client.base))
            .header("Authorization", format!("Bearer {}", client.token))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => Some(client),
            _ => None,
        }
    }

    /// Constructs a stateless loopback forwarder from `HOLLOW_API_URL` and `HOLLOW_API_TOKEN`
    /// for Seatbelt-confined `hollow-mcp --mode=worker` children (zero filesystem/DB reads).
    pub fn from_worker_env(lease_id: Option<String>) -> Result<Self, String> {
        let base = std::env::var("HOLLOW_API_URL")
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .map_err(|_| "HOLLOW_API_URL must be set for hollow-mcp --mode=worker".to_string())?;
        let token = std::env::var("HOLLOW_API_TOKEN")
            .map(|s| s.trim().to_string())
            .map_err(|_| "HOLLOW_API_TOKEN must be set for hollow-mcp --mode=worker".to_string())?;
        if base.is_empty() || token.is_empty() {
            return Err("HOLLOW_API_URL and HOLLOW_API_TOKEN must be non-empty".into());
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("http client init failed: {e}"))?;
        Ok(Self {
            base,
            token,
            lease_id: lease_id.filter(|s| !s.trim().is_empty()),
            http,
        })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ForwardError> {
        self.send("GET", path, None::<&()>).await
    }

    pub async fn post<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ForwardError> {
        self.send("POST", path, body).await
    }

    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> Result<T, ForwardError> {
        self.send("DELETE", path, None::<&()>).await
    }

    pub async fn put<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ForwardError> {
        self.send("PUT", path, body).await
    }

    /// POST that may wait for a long-running tool (e.g. `run_task` with wait).
    pub async fn post_long<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ForwardError> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(60 * 31))
            .build()
            .map_err(|e| ForwardError::Transport(e.to_string()))?;
        self.send_with(&http, "POST", path, body).await
    }

    async fn send<B: Serialize, T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ForwardError> {
        self.send_with(&self.http, method, path, body).await
    }

    async fn send_with<B: Serialize, T: DeserializeOwned>(
        &self,
        http: &reqwest::Client,
        method: &str,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ForwardError> {
        let url = format!("{}{}", self.base, path);
        let verb = match method {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            "PUT" => reqwest::Method::PUT,
            "DELETE" => reqwest::Method::DELETE,
            "PATCH" => reqwest::Method::PATCH,
            other => {
                return Err(ForwardError::Transport(format!(
                    "unsupported method {other}"
                )));
            }
        };
        let mut req = http.request(verb, &url);
        req = req.header("Authorization", format!("Bearer {}", self.token));
        if let Some(ref lease) = self.lease_id {
            req = req.header("X-Hollow-Lease-Id", lease);
        }
        if let Some(body) = body {
            req = req.json(body);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| ForwardError::Transport(e.to_string()))?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ForwardError::Transport(e.to_string()))?;
        if !status.is_success() {
            let message = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .unwrap_or_else(|| String::from_utf8_lossy(&bytes).chars().take(240).collect());
            return Err(ForwardError::Api {
                status: status.as_u16(),
                message,
            });
        }
        if bytes.is_empty() {
            // 204 / empty body: try decoding a unit-like value via null.
            return serde_json::from_value(serde_json::Value::Null)
                .map_err(|e| ForwardError::Transport(e.to_string()));
        }
        serde_json::from_slice(&bytes).map_err(|e| ForwardError::Transport(e.to_string()))
    }
}

impl From<ForwardError> for rmcp::ErrorData {
    fn from(e: ForwardError) -> Self {
        match e {
            ForwardError::Transport(msg) => {
                rmcp::ErrorData::internal_error(format!("hollow-api: {msg}"), None)
            }
            ForwardError::Api { status, message } if status == 400 || status == 404 => {
                rmcp::ErrorData::invalid_params(message, None)
            }
            ForwardError::Api { message, .. } => rmcp::ErrorData::internal_error(message, None),
        }
    }
}
