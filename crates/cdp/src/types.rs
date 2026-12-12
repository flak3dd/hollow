//! Wire types for the CDP surface Hollow uses.
//!
//! These are hand-written rather than generated. The subset is small and
//! stable, and a pinned `serde` shape is easier to review than a build step
//! that rewrites on every protocol bump.

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Default per-command timeout.
///
/// Generous, because first navigation on a cold profile genuinely takes tens of
/// seconds. The point is to catch a dead browser, not to be fast.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// One entry from `GET /json/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub url: String,
    #[serde(rename = "webSocketDebuggerUrl", default)]
    pub websocket_url: String,
}

impl TargetInfo {
    pub fn is_page(&self) -> bool {
        self.kind == "page"
    }

    /// True for Chromium internal WebUI, DevTools, or MV3 extension surfaces
    /// (such as Hollow's Side Panel `chrome-extension://.../sidepanel.html`)
    /// that have `type == "page"` in `/json/list` but are not web tabs.
    pub fn is_internal_browser_url(&self) -> bool {
        let u = self.url.as_str();
        u.starts_with("chrome://")
            || u.starts_with("chrome-untrusted://")
            || u.starts_with("devtools://")
            || u.starts_with("chrome-extension://")
    }
}

/// The subset of `Runtime.evaluate` results Hollow needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvalResult {
    #[serde(rename = "type")]
    pub kind: String,
    pub value: Option<serde_json::Value>,
    #[serde(rename = "description", default)]
    pub description: String,
    #[serde(rename = "objectId", default)]
    pub object_id: Option<String>,
    #[serde(default)]
    pub subtype: Option<String>,
}

impl EvalResult {
    /// The value as a string, when the expression produced a string.
    pub fn as_str(&self) -> Option<&str> {
        self.value.as_ref().and_then(|v| v.as_str())
    }

    /// The value as JSON, when the expression produced an object or array.
    pub fn as_json(&self) -> Option<&serde_json::Value> {
        self.value.as_ref().filter(|v| !v.is_null())
    }
}

/// A node's geometry, in CSS pixels relative to the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quad {
    /// `[x0, y0, x1, y1, x2, y2, x3, y3]`, four corners in order.
    #[serde(rename = "quad")]
    pub points: [f64; 8],
}

impl Quad {
    /// Centre point, used as the click target.
    pub fn centre(&self) -> (f64, f64) {
        let p = &self.points;
        let cx = (p[0] + p[2] + p[4] + p[6]) / 4.0;
        let cy = (p[1] + p[3] + p[5] + p[7]) / 4.0;
        (cx, cy)
    }

    /// True when no part of the quad is inside the viewport.
    ///
    /// Checks every corner rather than the centre: a large element scrolled
    /// mostly off-screen can have a centre that is still in view, and a small
    /// one just past the edge has a centre that is not.
    pub fn is_offscreen(&self, viewport_w: f64, viewport_h: f64) -> bool {
        let p = &self.points;
        let inside = p
            .as_chunks::<2>()
            .0
            .iter()
            .any(|c| c[0] >= 0.0 && c[0] <= viewport_w && c[1] >= 0.0 && c[1] <= viewport_h);
        !inside
    }
}

/// Viewport dimensions, needed to decide whether an element is reachable.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1470,
            height: 956,
        }
    }
}

/// How a screenshot should be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenshotFormat {
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    pub fn mime(&self) -> &'static str {
        match self {
            ScreenshotFormat::Png => "image/png",
            ScreenshotFormat::Jpeg => "image/jpeg",
        }
    }
}

/// Result of `Page.captureScreenshot`, base64-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub data: Vec<u8>,
    pub format: ScreenshotFormat,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quad_centre_is_the_average_of_corners() {
        let q = Quad {
            points: [0.0, 0.0, 10.0, 0.0, 10.0, 20.0, 0.0, 20.0],
        };
        assert_eq!(q.centre(), (5.0, 10.0));
    }

    #[test]
    fn fully_offscreen_quad_is_detected() {
        let above = Quad {
            points: [-5.0, -50.0, 5.0, -50.0, 5.0, -10.0, -5.0, -10.0],
        };
        assert!(above.is_offscreen(1000.0, 800.0));
    }

    #[test]
    fn visible_quad_is_not_offscreen() {
        let on = Quad {
            points: [10.0, 10.0, 20.0, 10.0, 20.0, 30.0, 10.0, 30.0],
        };
        assert!(!on.is_offscreen(1000.0, 800.0));
    }

    #[test]
    fn quad_straddling_the_top_edge_counts_as_visible() {
        // Centre is above the viewport, but the bottom corners are inside.
        let straddle = Quad {
            points: [10.0, -40.0, 90.0, -40.0, 90.0, 20.0, 10.0, 20.0],
        };
        assert!(!straddle.is_offscreen(1000.0, 800.0));
    }

    #[test]
    fn target_parses_the_browser_shape() {
        let json = r#"{
            "id":"AB1","type":"page","title":"Example",
            "url":"https://example.com/","webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/AB1"
        }"#;
        let t: TargetInfo = serde_json::from_str(json).unwrap();
        assert!(t.is_page());
        assert_eq!(t.id, "AB1");
    }

    #[test]
    fn eval_result_with_null_value_reads_as_absent() {
        let r = EvalResult {
            kind: "object".into(),
            value: Some(serde_json::Value::Null),
            description: "null".into(),
            object_id: None,
            subtype: Some("null".into()),
        };
        assert!(r.as_json().is_none());
        assert!(r.as_str().is_none());
    }

    #[test]
    fn screenshot_mime_matches_format() {
        assert_eq!(ScreenshotFormat::Png.mime(), "image/png");
        assert_eq!(ScreenshotFormat::Jpeg.mime(), "image/jpeg");
    }
}
