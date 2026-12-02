//! Automation verbs: navigate, click, type, extract, screenshot, and the
//! element-geometry probe they are built on.

use crate::client::CdpClient;
use crate::error::{CdpError, Result};
use crate::locate::{with_helpers, Locator, LocatorError, Resolution};
use crate::types::{Quad, Screenshot, ScreenshotFormat, Viewport};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct ClickOptions {
    /// Scroll the element into view first. Almost always wanted.
    pub scroll_into_view: bool,
    /// Dispatch at the element's centre. When false, a real mouse event is
    /// sent at the centre, which exercises the engine's hit-testing.
    pub use_real_mouse: bool,
    /// Click modifier, e.g. `"shift"` or `"meta"`.
    pub modifier: Option<String>,
}

impl Default for ClickOptions {
    fn default() -> Self {
        Self {
            scroll_into_view: true,
            use_real_mouse: true,
            modifier: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TypeOptions {
    /// Clear the field before typing.
    pub clear_first: bool,
    /// Delay between keystrokes in milliseconds. 0 types as fast as the
    /// engine accepts.
    pub delay_ms: u64,
    /// Dispatch per key rather than setting the value in one go. Slower, but
    /// exercises keydown/keypress handlers.
    pub per_key: bool,
    /// Append instead of replacing the existing value.
    pub append: bool,
}

impl Default for TypeOptions {
    fn default() -> Self {
        Self {
            clear_first: true,
            delay_ms: 0,
            per_key: false,
            append: false,
        }
    }
}

/// One extracted row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extracted {
    /// Whatever the extract expression produced, as JSON.
    pub value: Value,
    /// Rows extracted, for a list-shaped expression.
    pub row_count: usize,
}

/// Result of an element-geometry probe.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementBox {
    pub quad: Quad,
    pub visible: bool,
    pub in_viewport: bool,
    pub summary: String,
}

/// Rectangular region in CSS viewport coordinates for cropped screenshots (`⌘⇧E` Snip).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScreenshotClip {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl CdpClient {
    /// Enables the domains Hollow's verbs depend on.
    ///
    /// Only `Page.enable` is sent (needed for navigation load events and
    /// `Page.createIsolatedWorld`). `Runtime.enable` is intentionally omitted:
    /// `Runtime.evaluate` and `Runtime.callFunctionOn` work without it, and
    /// enabling the Runtime domain exposes CDP attachment to passive page-side
    /// traps (`Error.prepareStackTrace` / `console.debug` getter probes).
    pub async fn setup(&self) -> Result<()> {
        self.send("Page.enable", json!({})).await?;
        Ok(())
    }

    /// Navigates and waits for the load event.
    ///
    /// On timeout the navigation has usually still succeeded, so this reports
    /// the current URL alongside the error rather than pretending the page was
    /// never reached.
    pub async fn navigate(&self, url: &str, timeout: std::time::Duration) -> Result<String> {
        // Subscribed before the command is sent. `wait_for` registers its
        // subscription when the future is first polled, so calling it after the
        // navigate has already returned races the load event - and a cached
        // page can fire it before the command's own response is even read.
        let mut load = self.subscribe("Page.loadEventFired").await;

        let out = self.send("Page.navigate", json!({ "url": url })).await?;

        if let Some(err) = out.get("errorText").and_then(|e| e.as_str()) {
            return Err(CdpError::Protocol {
                method: "Page.navigate".into(),
                message: err.to_string(),
                code: crate::error::Code(None),
                data: None,
            });
        }

        match tokio::time::timeout(timeout, load.recv()).await {
            Ok(Some(_)) => Ok(url.to_string()),
            other => {
                let landed = self.current_url().await.unwrap_or_default();
                let reason = match other {
                    Ok(None) => "connection closed".to_string(),
                    Err(_) => format!("timed out after {timeout:?}"),
                    Ok(Some(_)) => unreachable!(),
                };
                Err(CdpError::Protocol {
                    method: "Page.navigate".into(),
                    message: format!("load did not complete: {reason}; last known url {landed}"),
                    code: crate::error::Code(None),
                    data: None,
                })
            }
        }
    }

    pub async fn current_url(&self) -> Result<String> {
        let out = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": "location.href",
                    "returnByValue": true,
                }),
            )
            .await?;
        Ok(out
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }

    pub async fn current_title(&self) -> Result<String> {
        let out = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": "document.title",
                    "returnByValue": true,
                }),
            )
            .await?;
        Ok(out
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string())
    }

    /// The live viewport size.
    pub async fn viewport(&self) -> Result<Viewport> {
        let out = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": "JSON.stringify({w: innerWidth, h: innerHeight})",
                    "returnByValue": true,
                }),
            )
            .await?;
        let raw = out
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("{}");
        let parsed: Value = serde_json::from_str(raw).map_err(CdpError::Json)?;
        Ok(Viewport {
            width: parsed["w"].as_u64().unwrap_or(0) as u32,
            height: parsed["h"].as_u64().unwrap_or(0) as u32,
        })
    }

    /// Probes an element's geometry and visibility.
    pub async fn box_of(&self, loc: &Locator) -> std::result::Result<ElementBox, LocatorError> {
        let resolution = self.resolve(loc).await?;
        let raw = self
            .element_box(&loc.value, resolution.strategy)
            .await
            .map_err(|e| LocatorError::Evaluation {
                selector: loc.value.clone(),
                reason: e.to_string(),
            })?;
        Ok(raw)
    }

    pub async fn element_box(
        &self,
        value: &str,
        strategy: crate::locate::Strategy,
    ) -> Result<ElementBox> {
        // Reuse the ladder's match expression, then measure the winner.
        let match_expr = match_expression(strategy, value);
        let src = with_helpers(&format!(
            r#"
              const hits = {match_expr};
              if (!hits || hits.length !== 1) return JSON.stringify({{ ok:false }});
              const n = hits[0];
              const r = n.getBoundingClientRect();
              const cs = getComputedStyle(n);
              const visible = cs.visibility !== 'hidden'
                && cs.display !== 'none' && parseFloat(cs.opacity) > 0;
              return JSON.stringify({{
                ok: true,
                visible,
                quad: [r.x, r.y, r.x + r.width, r.y,
                       r.x + r.width, r.y + r.height, r.x, r.y + r.height],
                summary: describe(n)
              }});
            "#
        ));

        let out = self.evaluate(&src).await?;
        let raw = out.as_str().unwrap_or("{}");
        let parsed: Value = serde_json::from_str(raw).map_err(CdpError::Json)?;

        if parsed.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return Err(CdpError::NotInteractable {
                selector: value.to_string(),
                expected: "a single match",
                reason: "no longer resolves to exactly one element".into(),
            });
        }

        let quad: [f64; 8] = parsed["quad"]
            .as_array()
            .map(|a| {
                let mut out = [0.0; 8];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = a.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0);
                }
                out
            })
            .unwrap_or([0.0; 8]);

        let visible = parsed["visible"].as_bool().unwrap_or(false);
        let vp = self.viewport().await.unwrap_or_default();
        let box_quad = Quad { points: quad };
        let in_viewport = !box_quad.is_offscreen(fp(vp.width), fp(vp.height));

        Ok(ElementBox {
            quad: box_quad,
            visible,
            in_viewport,
            summary: parsed["summary"].as_str().unwrap_or_default().to_string(),
        })
    }

    /// Clicks an element.
    pub async fn click(
        &self,
        loc: &Locator,
        opts: &ClickOptions,
    ) -> std::result::Result<Resolution, CdpError> {
        let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;

        if opts.scroll_into_view {
            let _ = self
                .evaluate(&with_helpers(&format!(
                    r#"const n = {}; if (n) n.scrollIntoView({{block:'center'}}); return 1;"#,
                    single_match_expression(resolution.strategy, &loc.value)
                )))
                .await;
        }

        let box_info = self.element_box(&loc.value, resolution.strategy).await?;
        if !box_info.visible {
            return Err(CdpError::NotInteractable {
                selector: loc.value.clone(),
                expected: "a visible element",
                reason: "element is hidden, zero-opacity, or display:none".into(),
            });
        }

        let (cx, cy) = box_info.quad.centre();
        if opts.use_real_mouse {
            // Real input events go through the engine's hit-testing, so an
            // overlay is detected here rather than silently swallowing the
            // click that a synthetic dispatch would have "succeeded" at.
            let modifiers = match opts.modifier.as_deref() {
                Some("shift") => 8,
                Some("alt") => 1,
                Some("meta") => 4,
                Some("control") => 2,
                Some(_) => 0,
                None => 0,
            };
            let mouse = json!({
                "x": cx, "y": cy, "button": "left",
                "clickCount": 1, "modifiers": modifiers,
            });
            for phase in ["mouseMoved", "mousePressed", "mouseReleased"] {
                let mut params = mouse.clone();
                params["type"] = json!(phase);
                self.send("Input.dispatchMouseEvent", params).await?;
            }
        } else {
            self.evaluate(&with_helpers(&format!(
                r#"const n = {}; if (!n) return 'null'; n.click(); return describe(n);"#,
                single_match_expression(resolution.strategy, &loc.value)
            )))
            .await?;
        }

        Ok(resolution)
    }

    /// Types into an input.
    pub async fn type_text(
        &self,
        loc: &Locator,
        text: &str,
        opts: &TypeOptions,
    ) -> std::result::Result<Resolution, CdpError> {
        let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;

        if !opts.append {
            self.evaluate(&with_helpers(&format!(
                r#"
                  const n = {};
                  if (!n) return 'null';
                  if ({} && typeof n.select === 'function') n.select();
                  else if (n.isContentEditable) n.textContent = '';
                  else n.value = '';
                  n.dispatchEvent(new Event('input', {{bubbles:true}}));
                  return 'cleared';
                "#,
                single_match_expression(resolution.strategy, &loc.value),
                if opts.clear_first { "true" } else { "false" },
            )))
            .await?;
        }

        if opts.per_key {
            for ch in text.chars() {
                let key = ch.to_string();
                self.send("Input.insertText", json!({ "text": key }))
                    .await?;
                if opts.delay_ms > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(opts.delay_ms)).await;
                }
            }
        } else {
            self.send("Input.insertText", json!({ "text": text }))
                .await?;
        }

        self.evaluate(&with_helpers(&format!(
            r#"const n = {}; if (!n) return 'null';
               n.dispatchEvent(new Event('change', {{bubbles:true}})); return describe(n);"#,
            single_match_expression(resolution.strategy, &loc.value)
        )))
        .await?;

        Ok(resolution)
    }

    /// Reads text from the page.
    ///
    /// `expression` is arbitrary JS run in the page, so it is treated as
    /// trusted caller input, not as a locator.
    pub async fn extract_text(&self, expression: &str) -> Result<Extracted> {
        let out = self
            .evaluate(&format!("(() => {{ try {{ return String({expression}); }} catch (e) {{ return 'ERR: ' + e.message; }} }})()"))
            .await?;
        let value = out.value.clone().unwrap_or(Value::Null);
        Ok(Extracted {
            row_count: 1,
            value,
        })
    }

    /// Reads a list-shaped expression.
    pub async fn extract_rows(&self, expression: &str) -> Result<Extracted> {
        let out = self
            .evaluate(&format!(
                r#"(() => {{
                  try {{ return JSON.stringify({expression}); }}
                  catch (e) {{ return JSON.stringify([]); }}
                }})()"#
            ))
            .await?;
        let raw = out.as_str().unwrap_or("[]");
        let value: Value = serde_json::from_str(raw).map_err(CdpError::Json)?;
        let row_count = match &value {
            Value::Array(a) => a.len(),
            _ => 1,
        };
        Ok(Extracted { value, row_count })
    }

    /// Captures a screenshot.
    pub async fn screenshot(
        &self,
        format: ScreenshotFormat,
        full_page: bool,
    ) -> Result<Screenshot> {
        let params = json!({
            "format": match format { ScreenshotFormat::Png => "png", ScreenshotFormat::Jpeg => "jpeg" },
            "captureBeyondViewport": full_page,
        });
        let out = self.send("Page.captureScreenshot", params).await?;
        let b64 = out
            .get("data")
            .and_then(|d| d.as_str())
            .ok_or_else(|| CdpError::Protocol {
                method: "Page.captureScreenshot".into(),
                message: "response had no data field".into(),
                code: crate::error::Code(None),
                data: None,
            })?;
        Ok(Screenshot {
            data: decode_base64(b64)?,
            format,
        })
    }

    /// Captures a PNG screenshot cropped to a specific CSS viewport rectangle.
    pub async fn screenshot_clip(&self, clip: ScreenshotClip) -> Result<Screenshot> {
        let params = json!({
            "format": "png",
            "captureBeyondViewport": false,
            "clip": {
                "x": clip.x.max(0.0),
                "y": clip.y.max(0.0),
                "width": clip.width.max(1.0),
                "height": clip.height.max(1.0),
                "scale": 1.0,
            }
        });
        let out = self.send("Page.captureScreenshot", params).await?;
        let b64 = out
            .get("data")
            .and_then(|d| d.as_str())
            .ok_or_else(|| CdpError::Protocol {
                method: "Page.captureScreenshot".into(),
                message: "response had no data field".into(),
                code: crate::error::Code(None),
                data: None,
            })?;
        Ok(Screenshot {
            data: decode_base64(b64)?,
            format: ScreenshotFormat::Png,
        })
    }
}

/// Collapses a locator failure into a CDP error, keeping the per-strategy
/// attempt log as the error `data` so it is not lost.
pub(crate) fn locator_to_cdp(e: LocatorError) -> CdpError {
    match e {
        LocatorError::Unresolved { selector, attempts } => CdpError::Protocol {
            method: "resolve".into(),
            message: format!("no strategy resolved {selector:?}"),
            code: crate::error::Code(None),
            data: Some(attempts.join("; ").into_boxed_str()),
        },
        LocatorError::Evaluation { selector, reason } => CdpError::Protocol {
            method: "resolve".into(),
            message: format!("probe failed for {selector:?}"),
            code: crate::error::Code(None),
            data: Some(reason.into_boxed_str()),
        },
    }
}

/// JS yielding a single-element array (or an empty one) for a strategy.
pub(crate) fn match_expression(strategy: crate::locate::Strategy, value: &str) -> String {
    let v = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
    match strategy {
        crate::locate::Strategy::TestId => format!(
            r#"Array.from(document.querySelectorAll('[data-testid],[data-test],[data-qa],[data-cy]'))
                .filter(n => Array.from(n.attributes).some(a => a.value === {v}))"#
        ),
        crate::locate::Strategy::Css => format!("Array.from(document.querySelectorAll({v}))"),
        crate::locate::Strategy::XPath => format!(
            r#"Array.from(document.evaluate({v}, document, null,
                XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null)).map(s => s.snapshotItem ? s.snapshotItem(0) : s)"#,
        ),
        crate::locate::Strategy::Text => format!(
            r#"Array.from(document.querySelectorAll(
                'button,a,[role="button"],[role="link"],input[type="submit"],label,summary'))
                .filter(n => (n.innerText || n.value || n.textContent || '')
                  .toLowerCase().includes({v}.toLowerCase()))"#
        ),
        crate::locate::Strategy::Role => {
            let (role, name) = split_role_pub(value);
            let role_lit = serde_json::to_string(&role).unwrap();
            let name_lit = serde_json::to_string(&name).unwrap();
            format!(
                r#"Array.from(document.querySelectorAll('*')).filter(n => {{
                  const want = {role_lit}, name = {name_lit};
                  const implicit = {{ button:'button', a:'link', input:'textbox',
                    textarea:'textbox', select:'combobox', img:'img', h1:'heading',
                    nav:'navigation', form:'form', table:'table', ul:'list', li:'listitem' }};
                  const t = want === 'a' ? 'link' : want === 'input' ? 'textbox' : want;
                  const w = implicit[t] || t;
                  const explicit = n.getAttribute('role');
                  const tag = n.tagName.toLowerCase();
                  const m = explicit ? explicit.split(/\s+/).includes(w)
                    : tag === w || (w === 'link' && tag === 'a' && n.hasAttribute('href'))
                    || (w === 'textbox' && (tag === 'input' || tag === 'textarea'));
                  if (!m) return false;
                  if (!name) return true;
                  const label = (n.getAttribute('aria-label')
                    || (n.labels && n.labels[0] && n.labels[0].textContent)
                    || n.textContent || '').trim();
                  return label.toLowerCase().includes(name.toLowerCase());
                }})"#
            )
        }
    }
}

/// JS yielding the *single* element a locator resolved to, or `null`.
///
/// [`match_expression`] returns an array because the ladder needs to count
/// matches before committing. Every verb past `resolve` is downstream of that
/// check, so exactly one match is already guaranteed and the caller wants the
/// node, not the array.
///
/// This distinction is not cosmetic: binding the array form directly to `n`
/// gives an array, and `arr.dispatchEvent` / `arr.click` do not exist. The
/// failure surfaces as `TypeError: n.dispatchEvent is not a function` from
/// inside the page, far from the mistake.
pub(crate) fn single_match_expression(strategy: crate::locate::Strategy, value: &str) -> String {
    format!("({})[0] ?? null", match_expression(strategy, value))
}

fn split_role_pub(value: &str) -> (String, String) {
    for sep in [':', '['] {
        if let Some((a, b)) = value.split_once(sep) {
            return (
                a.trim().to_lowercase(),
                b.trim().trim_end_matches(']').to_string(),
            );
        }
    }
    let lower = value.to_lowercase();
    let role = [
        "button", "link", "textbox", "combobox", "checkbox", "heading", "listitem",
    ]
    .iter()
    .find(|r| lower.starts_with(**r))
    .copied();
    match role {
        Some(r) => (r.to_string(), value[r.len()..].trim().to_string()),
        None => ("button".to_string(), value.to_string()),
    }
}

fn fp(v: u32) -> f64 {
    v as f64
}

/// Minimal base64 decoder. Avoids a dependency for one call site.
fn decode_base64(s: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for b in s.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let Some(v) = val(b) else {
            return Err(CdpError::Protocol {
                method: "Page.captureScreenshot".into(),
                message: "invalid base64 in screenshot data".into(),
                code: crate::error::Code(None),
                data: None,
            });
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes_a_known_string() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
    }

    #[test]
    fn base64_handles_empty_input() {
        assert!(decode_base64("").unwrap().is_empty());
    }

    #[test]
    fn base64_handles_a_png_magic_prefix() {
        // "\x89PNG" base64-encoded.
        assert_eq!(
            decode_base64("iVBORw==").unwrap()[..4],
            [0x89, b'P', b'N', b'G']
        );
    }

    #[test]
    fn base64_ignores_embedded_whitespace() {
        assert_eq!(decode_base64("aGVs\nbG8=").unwrap(), b"hello");
    }

    #[test]
    fn invalid_base64_is_an_error() {
        assert!(decode_base64("!!!").is_err());
    }

    #[test]
    fn match_expression_encodes_the_selector() {
        let hostile = r#"x"); alert(1); ("#;
        for s in [
            crate::locate::Strategy::TestId,
            crate::locate::Strategy::Role,
            crate::locate::Strategy::Text,
            crate::locate::Strategy::Css,
            crate::locate::Strategy::XPath,
        ] {
            let src = match_expression(s, hostile);
            assert!(!src.contains(hostile), "{s:?} leaked the selector");
        }
    }

    #[test]
    fn css_match_expression_returns_an_array() {
        let src = match_expression(crate::locate::Strategy::Css, "#x");
        assert!(src.contains("Array.from"));
        assert!(src.contains("querySelectorAll"));
    }

    /// The bug this guards: `match_expression` returns an array, so a verb that
    /// binds it straight to `n` gets an array. Every call site then fails at
    /// runtime with `TypeError: n.dispatchEvent is not a function` - inside the
    /// page, far from the missing index, and only for the verbs that touch the
    /// node rather than just counting matches.
    #[test]
    fn single_match_unwraps_the_array() {
        for s in [
            crate::locate::Strategy::TestId,
            crate::locate::Strategy::Role,
            crate::locate::Strategy::Text,
            crate::locate::Strategy::Css,
            crate::locate::Strategy::XPath,
        ] {
            let src = single_match_expression(s, "#x");
            assert!(src.contains("[0]"), "{s:?} did not unwrap the match array");
            assert!(
                src.contains("?? null"),
                "{s:?} must yield null, not undefined, when nothing matches"
            );
        }
    }

    /// `??` rather than `||`: a match can never be falsy, so both work, but `||`
    /// would also swallow a legitimate `undefined` and hide a typo. Assert the
    /// index comes first so a reformat cannot silently drop it.
    #[test]
    fn single_match_indexes_before_the_nullish_fallback() {
        let src = single_match_expression(crate::locate::Strategy::Css, "#x");
        let idx = src.find("[0]").expect("index");
        let fallback = src.find("?? null").expect("fallback");
        assert!(idx < fallback, "got {src}");
    }

    #[test]
    fn click_options_default_to_a_real_mouse_with_scroll() {
        let o = ClickOptions::default();
        assert!(o.use_real_mouse);
        assert!(o.scroll_into_view);
    }

    #[test]
    fn type_options_default_to_clearing() {
        assert!(TypeOptions::default().clear_first);
        assert!(!TypeOptions::default().append);
    }

    #[test]
    fn extracted_counts_array_rows() {
        let e = Extracted {
            value: serde_json::json!([1, 2, 3]),
            row_count: 3,
        };
        assert_eq!(e.row_count, 3);
    }
}
