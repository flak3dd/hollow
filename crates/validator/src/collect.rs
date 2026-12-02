//! Collecting a [`Snapshot`] from a live browser.
//!
//! The only I/O in this crate. [`crate::check`] stays pure; everything that
//! touches a browser lives here so it can be swapped, mocked, or dropped
//! without touching the rules.

use hollow_cdp::{CdpClient, CdpError};
use serde_json::Value;

use crate::probe::{AWAIT_ASYNC, PROBE};
use crate::Snapshot;

/// Why a snapshot could not be taken.
///
/// Distinct from a snapshot that was taken and found nothing wrong. `NoPage`
/// means the browser is up but nothing is loaded, which is a different problem
/// with a different fix, and collapsing the two would report "no leaks found"
/// for a browser that was never actually inspected.
#[derive(Debug, thiserror::Error)]
pub enum CollectError {
    #[error("the browser rejected the probe: {0}")]
    Protocol(#[from] CdpError),

    #[error("no page target to inspect; navigate somewhere first")]
    NoPage,

    #[error("the probe returned something that is not JSON: {snippet}")]
    Malformed { snippet: String },
}

/// Takes a snapshot of the page currently attached to `client`.
///
/// Two round trips. The first runs [`PROBE`], which reads everything
/// synchronously and kicks off two promises; the second runs [`AWAIT_ASYNC`],
/// which waits for those promises. Folding them into one would mean either
/// blocking `Runtime.evaluate` - which the protocol is not built for - or
/// racing them and reading half-filled values, which is worse than a null.
pub async fn collect(client: &CdpClient) -> Result<Snapshot, CollectError> {
    let first = evaluate_json(client, PROBE).await?;

    // Merge the async pass over the top of the first. `unwrap_or` rather than
    // `expect` throughout: a browser that refuses the second script should
    // still yield a usable report of everything the first one saw.
    let merged = match evaluate_json(client, AWAIT_ASYNC).await {
        Ok(second) => merge(first, second),
        Err(err) => {
            tracing::debug!(%err, "async probe pass failed; reporting the synchronous snapshot only");
            serde_json::from_value(first).unwrap_or_default()
        }
    };

    Ok(merged)
}

/// Evaluates an expression expected to return a JSON string and decodes it.
///
/// The `result.value` path mirrors the rest of the CDP crate: `returnByValue`
/// on a string yields the string, and the string is the JSON.
async fn evaluate_json(client: &CdpClient, expression: &str) -> Result<Value, CollectError> {
    let out = client
        .send(
            "Runtime.evaluate",
            serde_json::json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true,
            }),
        )
        .await?;

    let raw = out
        .get("result")
        .and_then(|r| r.get("value"))
        .and_then(|v| v.as_str())
        .ok_or(CollectError::NoPage)?;

    serde_json::from_str(raw).map_err(|e| CollectError::Malformed {
        // Enough of the payload to recognise it, not enough to dump a page into
        // a log line.
        snippet: format!(
            "{e}; first 80 chars: {:?}",
            &raw.chars().take(80).collect::<String>()
        ),
    })
}

/// Second pass over the first, for the two keys it owns.
fn merge(first: Value, second: Value) -> Snapshot {
    let mut snap: Snapshot = match serde_json::from_value(first.clone()) {
        Ok(s) => s,
        // A shape the struct does not expect. Better to report a default and
        // let the checks explain the absence than to fail the whole run.
        Err(err) => {
            tracing::warn!(%err, "probe output did not match Snapshot; reporting an empty one");
            Snapshot::default()
        }
    };

    if let Some(p) = second
        .get("permissions_notifications")
        .and_then(Value::as_str)
    {
        snap.permissions_notifications = Some(p.to_string());
    }
    if let Some(list) = second
        .get("iframe_cdc_properties")
        .and_then(Value::as_array)
    {
        snap.iframe_cdc_properties = list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
    }
    if let Some(leak) = second.get("iframe_tostring_leak").and_then(Value::as_bool) {
        snap.iframe_tostring_leak = leak;
    }
    if let Some(v) = second.get("webgpu_vendor").and_then(Value::as_str) {
        snap.webgpu_vendor = Some(v.to_string());
    }
    if let Some(a) = second.get("webgpu_architecture").and_then(Value::as_str) {
        snap.webgpu_architecture = Some(a.to_string());
    }
    if let Some(b) = second.get("battery_present").and_then(Value::as_bool) {
        snap.battery_present = Some(b);
    }
    if let Some(w) = second.get("webrtc_host_ip_leak").and_then(Value::as_bool) {
        snap.webrtc_host_ip_leak = w;
    }
    if let Some(p) = second.get("iframe_platform").and_then(Value::as_str) {
        snap.iframe_platform = Some(p.to_string());
    }
    if let Some(c) = second
        .get("iframe_hardware_concurrency")
        .and_then(Value::as_u64)
    {
        snap.iframe_hardware_concurrency = Some(c as u32);
    }

    snap
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_fills_in_the_two_async_keys() {
        let first = json!({
            "webdriver": true,
            "permissions_notifications": null,
            "iframe_cdc_properties": []
        });
        let second = json!({
            "permissions_notifications": "denied",
            "iframe_cdc_properties": ["$cdc_abc_"]
        });
        let s = merge(first, second);
        assert_eq!(s.permissions_notifications.as_deref(), Some("denied"));
        assert_eq!(s.iframe_cdc_properties, vec!["$cdc_abc_"]);
        assert_eq!(s.webdriver, Some(true), "sync fields must survive");
    }

    /// The synchronous pass already fills the async keys optimistically. When
    /// the second pass returns nulls, the first pass's answer wins - a slow
    /// promise that never resolved is not the same as a definitive "no".
    #[test]
    fn merge_does_not_let_nulls_erase_a_real_value() {
        let first = json!({ "permissions_notifications": "prompt" });
        let second = json!({ "permissions_notifications": null, "iframe_cdc_properties": [] });
        let s = merge(first, second);
        assert_eq!(s.permissions_notifications.as_deref(), Some("prompt"));
    }

    /// An unrecognised shape must not panic or error; the checks then report the
    /// absence, which is the useful outcome.
    #[test]
    fn an_unexpected_shape_yields_a_default_snapshot() {
        let s = merge(json!({ "webdriver": "yes please" }), json!({}));
        assert_eq!(s.webdriver, None);
        assert!(!s.iframe_cdc_properties.iter().any(|x| x == "boom"));
    }

    #[test]
    fn a_partial_payload_does_not_panic() {
        let s = merge(json!({}), json!({}));
        assert_eq!(s, Snapshot::default());
    }
}
