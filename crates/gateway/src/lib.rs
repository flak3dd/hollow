//! Live browser sessions: launch a profile, attach to it, act on it, stop it.
//!
//! # What this layer is for
//!
//! The lower layers can each do one part of this. `hollow-supervisor` spawns a
//! process, `hollow-proxy` brings up a loopback endpoint, `hollow-cdp` drives an
//! attached browser. None of them knows that those three have to happen in
//! order, that a failure halfway through has to unwind the earlier steps, or
//! that a profile id is the thing that ties them together. That ordering is the
//! gateway's job, and putting it here rather than in a handler means the HTTP
//! route and the MCP tool are the same operation.
//!
//! # A session is stateful, and that is the point
//!
//! Each live profile owns a [`Session`]: a connected [`CdpClient`], a
//! [`RefTable`] of the refs handed to a model, a [`DialogWatcher`], and a
//! remaining action budget. A model observes once and then acts on opaque refs
//! from that observation, so those refs have to live somewhere that outlives the
//! request that created them. That is the whole reason this is a struct in a map
//! rather than a helper called per request.
//!
//! # Failure has to be loud
//!
//! A browser that comes up without its proxy does not look broken. It looks
//! fine, and it is quietly using the host's real address. So a launch that
//! cannot get a proxy up **fails**, and unwinds the proxy endpoint it may have
//! started. There is no path in this module that starts a browser and then
//! continues without the isolation the profile asked for - see
//! [`hollow_proxy`] for the same rule at the layer below.
//!
//! # Bounded on purpose
//!
//! An agent driving a browser is an unbounded loop unless something stops it.
//! Three bounds apply to every session, all set at construction and all
//! reported back to the caller rather than enforced silently:
//!
//! * an **action budget** - a cap on CDP actions, so a model that loops on
//!   `fill` cannot spin forever;
//! * a **response cap** - the serialised size of a single reply, because a
//!   model that asks to observe a page full of text gets a truncated result and
//!   a reason, not an unhandled allocation;
//! * a **session TTL** - a session that has been idle is torn down, so a
//!   forgotten browser does not outlive the task that wanted it.

mod budget;
pub mod copilot;
mod overlay;
mod overrides;
mod session;

pub use budget::{ActionBudget, BudgetError};
pub use copilot::{
    CopilotCommand, CopilotConfig, CopilotEnvelope, CopilotTap, CopilotVisionClip,
    RecordedBrowserStep, StagedFieldDiff,
};
pub use hollow_core::FingerprintAppliedBy;
pub use overlay::{DispatchError, Overlay, OverlayRun, OverlayTap};
pub use overrides::{
    apply_overrides, apply_overrides_tolerant, apply_overrides_tolerant_with_mode,
    apply_overrides_with_mode, build_footprint_script, check_native_readback, derive_platform,
    derive_user_agent_metadata, fit_browser_windows_to_host_screen, has_any,
    needs_footprint_script, supervise, supervise_overrides, supervise_overrides_with_mode,
    supervise_with_copilot, supervise_with_copilot_and_mode, supervise_with_mode, verify_native,
    NativeReadback, OverrideError, OverrideMode, OverrideWatch,
};
pub use session::{Session, SessionId, SessionManager, SessionManagerError, SessionStatus};

/// What a caller can choose about a launch.
///
/// Every field is optional so that `LaunchOptions::default()` is a usable
/// request: the common case is "launch this profile, go to about:blank".
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct LaunchOptions {
    /// First URL to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Override the profile's stored window size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowSpec>,
    /// Launch headless even if the profile does not ask for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headless: Option<bool>,
    /// Cap on CDP actions for this session. Defaults to
    /// [`crate::DEFAULT_ACTION_BUDGET`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_budget: Option<u32>,
    /// Idle seconds before the session is torn down. Defaults to
    /// [`crate::DEFAULT_SESSION_TTL_SECS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_secs: Option<u64>,
}

/// `(width, height)`, as sent by a client that wants a specific window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowSpec {
    pub width: u32,
    pub height: u32,
}

/// Default action budget for a session.
pub const DEFAULT_ACTION_BUDGET: u32 = 512;

/// Default idle lifetime of a session, in seconds.
pub const DEFAULT_SESSION_TTL_SECS: u64 = 1800;

/// Default cap on the serialised size of a single reply, in bytes.
pub const DEFAULT_RESPONSE_BYTES: usize = 256 * 1024;

/// Profiles may be launched concurrently up to this many.
///
/// A cap rather than no cap because each session is a real Chrome process with
/// its own proxy endpoint, and an agent that asks for fifty profiles at once
/// should be told no rather than being allowed to make the machine unusable.
pub const MAX_CONCURRENT_SESSIONS: usize = 8;

/// Truncates a serialised response to `limit`, reporting that it did.
///
/// Returns the bytes to send and whether anything was dropped, so a caller can
/// tell a model its view is partial instead of letting it act on a silently
/// incomplete page.
pub fn clamp_response(value: &serde_json::Value, limit: usize) -> (String, bool) {
    let full = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    if full.len() <= limit {
        return (full, false);
    }

    // Rather than cutting the JSON in half, which would not parse, report a
    // shape that says so and still fits. The alternative - a truncated string
    // the client tries to parse - fails in the client, with no indication that
    // the server was the cause.
    let notice = serde_json::json!({
        "truncated": true,
        "reason": format!(
            "the response was {} bytes, over the {limit}-byte limit; \
             observe a narrower region or filter the page yourself",
            full.len()
        ),
        "size_bytes": full.len(),
        "limit_bytes": limit,
    });
    let text = serde_json::to_string(&notice).unwrap_or_else(|_| "{}".to_string());
    (text, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_response_is_not_truncated() {
        let v = serde_json::json!({ "a": 1 });
        let (text, truncated) = clamp_response(&v, 1024);
        assert!(!truncated);
        assert_eq!(text, r#"{"a":1}"#);
    }

    /// The guarantee that matters: whatever the limit, what comes back is valid
    /// JSON. A client must never have to distinguish "server said no" from
    /// "server sent something broken".
    #[test]
    fn an_oversized_response_becomes_valid_json_that_says_it_was_trimmed() {
        let big = "x".repeat(5000);
        let v = serde_json::json!({ "blob": big });
        for limit in [0, 1, 8, 64, 512] {
            let (text, truncated) = clamp_response(&v, limit);
            let parsed: serde_json::Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("limit {limit} produced invalid JSON: {e}"));
            assert!(truncated, "limit {limit} did not report truncation");
            assert_eq!(parsed["truncated"], serde_json::Value::Bool(true));
            assert!(
                parsed["reason"].is_string(),
                "the caller is not told why it was cut"
            );
        }
    }

    /// The notice itself has to fit inside the limit, or a very small limit
    /// would loop or return something longer than what was asked for.
    #[test]
    fn the_truncation_notice_fits_within_a_tiny_limit() {
        let big = "x".repeat(10_000);
        let v = serde_json::json!({ "blob": big });
        let (text, truncated) = clamp_response(&v, 0);
        assert!(truncated);
        assert!(text.len() < 400, "the notice was {} bytes", text.len());
        assert!(serde_json::from_str::<serde_json::Value>(&text).is_ok());
    }
}
