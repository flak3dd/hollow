//! MCP error/result helpers.

use super::*;

pub(super) fn ok(value: serde_json::Value) -> Result<CallToolResult, McpError> {
    Ok(CallToolResult::structured(value))
}

/// Emits a `session_observe` tool result where any `som_screenshot_base64` payload is
/// stripped out of the JSON text representation and attached as a native MCP
/// `ContentBlock::image` block, avoiding hundreds of thousands of base64 text tokens.
pub(super) fn ok_observation(mut value: serde_json::Value) -> Result<CallToolResult, McpError> {
    let som_b64 = value
        .as_object_mut()
        .and_then(|m| m.remove("som_screenshot_base64"))
        .and_then(|v| v.as_str().map(str::to_string));
    let mut res = CallToolResult::structured(value);
    if let Some(b64) = som_b64.filter(|s| !s.is_empty()) {
        res.content
            .push(rmcp::model::ContentBlock::image(b64, "image/jpeg"));
    }
    Ok(res)
}

/// A store or service failure is the server's problem, not the caller's.
pub(super) fn internal(e: impl std::fmt::Display) -> McpError {
    ErrorData::internal_error(format!("the store rejected this operation: {e}"), None)
}

/// Maps a client-supplied-value failure to invalid params, keeping the detail.
pub(super) fn invalid(e: crate::service::ApiError) -> McpError {
    ErrorData::invalid_params(e.to_string(), None)
}

/// Maps a lookup failure, so a missing row is a params problem and a real
/// failure is not reported as "not found".
pub(super) fn lookup(e: crate::service::ApiError) -> McpError {
    match e {
        crate::service::ApiError::NotFound(_) => ErrorData::invalid_params(e.to_string(), None),
        crate::service::ApiError::BadRequest(_) => ErrorData::invalid_params(e.to_string(), None),
        crate::service::ApiError::Conflict { .. } => ErrorData::invalid_params(e.to_string(), None),
        other => internal(other),
    }
}

/// Parses a proxy id, rejecting a typo here rather than letting it surface as a
/// database error. Profile and proxy ids are both UUIDs but are different types,
/// so each is parsed by its own function: a profile id passing as a proxy id
/// should be a lookup miss, never a silent cross-read.
pub(super) fn proxy_id(id: &str) -> Result<hollow_core::ProxyId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(hollow_core::ProxyId::from_uuid)
        .map_err(|_| bad_id(id))
}

pub(super) fn identity_id(id: &str) -> Result<hollow_core::IdentityId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(hollow_core::IdentityId::from_uuid)
        .map_err(|_| bad_id(id))
}

pub(super) fn profile_id(id: &str) -> Result<hollow_core::ProfileId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(hollow_core::ProfileId::from_uuid)
        .map_err(|_| bad_id(id))
}

pub(super) fn task_id(id: &str) -> Result<crate::agent::TaskId, McpError> {
    id.parse::<uuid::Uuid>()
        .map(crate::agent::TaskId::from)
        .map_err(|_| bad_id(id))
}

/// Maps an agent failure, the same split as the HTTP status codes: a conflict
/// or a missing row is the caller's to fix, the rest is ours.
pub(super) fn agent_error(e: crate::agent::AgentError) -> McpError {
    use crate::agent::AgentError as E;
    match e {
        E::BadRequest(_)
        | E::NoSuchProfile
        | E::NoSuchTask
        | E::TaskAlreadyRunning(_)
        | E::NotAwaitingHuman(_)
        | E::NotPaused(_)
        | E::Busy(_)
        | E::ModelNotConfigured => ErrorData::invalid_params(e.to_string(), None),
        E::ConfigStore(_) => internal(e),
    }
}

pub(super) fn archive_mcp_error(e: crate::archives::ArchiveOpError) -> McpError {
    use crate::archives::ArchiveOpError as E;
    match e {
        E::BadRequest(m) | E::NotFound(m) | E::Conflict(m) => ErrorData::invalid_params(m, None),
        other => internal(other),
    }
}

pub(super) fn cookie_mcp_error(e: crate::cookies::CookieOpError) -> McpError {
    // NotRunning and BadRequest are the caller's to fix; attach/CDP failures
    // against a supposedly running browser, and staged writes (hollow's own
    // storage), are ours.
    use crate::cookies::CookieOpError as E;
    let message = e.to_string();
    match e {
        E::NotRunning | E::BadRequest(_) | E::TooLarge(_) => {
            ErrorData::invalid_params(message, None)
        }
        E::Staging(_) | E::Attach(_) | E::Cdp(_) => internal(message),
    }
}

pub(super) fn bad_id(id: &str) -> McpError {
    ErrorData::invalid_params(format!("{id:?} is not an id"), None)
}
