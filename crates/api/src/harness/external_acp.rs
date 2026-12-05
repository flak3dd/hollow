//! Tier 2 (`ExternalAcpDriver`) — runs a user-selected external ACP `stdio` CLI
//! (`claude`, `codex`, `opencode`, or custom command) inside the same per-profile
//! Seatbelt sandbox and worker-scoped `hollow-mcp` substrate.

use super::driver::{
    DriverFuture, HarnessControl, HarnessDriver, HarnessError, HarnessEvent, HarnessKind,
    HarnessRunContext,
};
use super::engine::resolve_command_on_host;
use super::grok_acp::run_acp_stdio_session;
use hollow_core::ExternalAcpPreset;
use std::path::PathBuf;
use tokio::sync::mpsc;

/// Tier 2 external ACP CLI driver.
#[derive(Debug, Clone, Default)]
pub struct ExternalAcpDriver {
    test_override: Option<(PathBuf, Vec<String>)>,
}

impl ExternalAcpDriver {
    pub fn new() -> Self {
        Self {
            test_override: None,
        }
    }

    pub fn with_test_command(program: impl Into<PathBuf>, args: Vec<String>) -> Self {
        Self {
            test_override: Some((program.into(), args)),
        }
    }

    fn resolve_invocation(ctx: &HarnessRunContext) -> Result<(PathBuf, Vec<String>), HarnessError> {
        match ctx.config.external_acp_preset {
            ExternalAcpPreset::Claude => {
                let bin = resolve_command_on_host("claude").ok_or_else(|| {
                    HarnessError::NotAvailable("`claude` CLI not found on PATH".into())
                })?;
                Ok((bin, vec!["acp".into()]))
            }
            ExternalAcpPreset::Codex => {
                let bin = resolve_command_on_host("codex").ok_or_else(|| {
                    HarnessError::NotAvailable("`codex` CLI not found on PATH".into())
                })?;
                Ok((bin, vec!["acp".into()]))
            }
            ExternalAcpPreset::OpenCode => {
                let bin = resolve_command_on_host("opencode").ok_or_else(|| {
                    HarnessError::NotAvailable("`opencode` CLI not found on PATH".into())
                })?;
                Ok((bin, vec!["acp".into()]))
            }
            ExternalAcpPreset::Custom => {
                let raw = ctx
                    .config
                    .external_acp_command
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        HarnessError::NotAvailable(
                            "no custom external ACP command configured".into(),
                        )
                    })?;
                let mut parts = raw.split_whitespace();
                let cmd_name = parts.next().ok_or_else(|| {
                    HarnessError::NotAvailable("empty custom external ACP command".into())
                })?;
                let bin = resolve_command_on_host(cmd_name).ok_or_else(|| {
                    HarnessError::NotAvailable(format!(
                        "custom ACP executable `{cmd_name}` not found"
                    ))
                })?;
                let args: Vec<String> = parts.map(str::to_string).collect();
                Ok((bin, args))
            }
        }
    }
}

impl HarnessDriver for ExternalAcpDriver {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Tier2ExternalAcp
    }

    fn run_session<'a>(
        &'a self,
        ctx: HarnessRunContext,
        events_tx: mpsc::Sender<HarnessEvent>,
        control_rx: mpsc::Receiver<HarnessControl>,
    ) -> DriverFuture<'a> {
        Box::pin(async move {
            let (program, args, use_seatbelt) = if let Some((p, a)) = &self.test_override {
                (p.clone(), a.clone(), false)
            } else {
                let (p, a) = Self::resolve_invocation(&ctx)?;
                (p, a, true)
            };
            run_acp_stdio_session(
                HarnessKind::Tier2ExternalAcp,
                &program,
                &args,
                use_seatbelt,
                ctx,
                events_tx,
                control_rx,
            )
            .await
        })
    }
}
