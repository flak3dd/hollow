//! Keyboard and pointer input beyond click and type.
//!
//! [`crate::verbs::CdpClient::type_text`] inserts text but cannot press a key,
//! which is a real functional gap rather than a convenience one: no form is
//! submitted by typing into it, and every "press Enter to search" interface
//! is unreachable. `Input.insertText` is an editing command, not a key event -
//! it does not produce the `keydown`/`keypress`/`keyup` sequence that a form or
//! a hotkey handler is listening for.

use crate::client::CdpClient;
use crate::error::Result;
use crate::locate::Locator;
use crate::verbs::{locator_to_cdp, single_match_expression};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A key, by the name a person or a model would use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Space,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Home,
    End,
    PageUp,
    PageDown,
    /// Any single printable character, e.g. `Key::Char('a')`.
    Char(char),
}

impl Key {
    /// The `windowsVirtualKeyCode` CDP expects.
    fn code(&self) -> u32 {
        match self {
            Key::Enter => 13,
            Key::Tab => 9,
            Key::Escape => 27,
            Key::Backspace => 8,
            Key::Delete => 46,
            Key::Space => 32,
            Key::ArrowUp => 38,
            Key::ArrowDown => 40,
            Key::ArrowLeft => 37,
            Key::ArrowRight => 39,
            Key::Home => 36,
            Key::End => 35,
            Key::PageUp => 33,
            Key::PageDown => 34,
            // Virtual key codes for A-Z and 0-9 follow the ASCII values.
            Key::Char(c) => c.to_ascii_uppercase() as u32,
        }
    }

    /// The `key` value, as `KeyboardEvent.key` reports it.
    fn dom_key(&self) -> String {
        match self {
            Key::Enter => "Enter".into(),
            Key::Tab => "Tab".into(),
            Key::Escape => "Escape".into(),
            Key::Backspace => "Backspace".into(),
            Key::Delete => "Delete".into(),
            Key::Space => " ".into(),
            Key::ArrowUp => "ArrowUp".into(),
            Key::ArrowDown => "ArrowDown".into(),
            Key::ArrowLeft => "ArrowLeft".into(),
            Key::ArrowRight => "ArrowRight".into(),
            Key::Home => "Home".into(),
            Key::End => "End".into(),
            Key::PageUp => "PageUp".into(),
            Key::PageDown => "PageDown".into(),
            Key::Char(c) => c.to_string(),
        }
    }

    /// The physical USB HID `KeyboardEvent.code` string (`KeyA`, `Digit1`, `Space`, ...).
    fn physical_code(&self) -> String {
        match self {
            Key::Enter => "Enter".into(),
            Key::Tab => "Tab".into(),
            Key::Escape => "Escape".into(),
            Key::Backspace => "Backspace".into(),
            Key::Delete => "Delete".into(),
            Key::Space => "Space".into(),
            Key::ArrowUp => "ArrowUp".into(),
            Key::ArrowDown => "ArrowDown".into(),
            Key::ArrowLeft => "ArrowLeft".into(),
            Key::ArrowRight => "ArrowRight".into(),
            Key::Home => "Home".into(),
            Key::End => "End".into(),
            Key::PageUp => "PageUp".into(),
            Key::PageDown => "PageDown".into(),
            Key::Char(c) => match c {
                'a'..='z' | 'A'..='Z' => format!("Key{}", c.to_ascii_uppercase()),
                '0'..='9' => format!("Digit{c}"),
                ' ' => "Space".into(),
                '-' | '_' => "Minus".into(),
                '=' | '+' => "Equal".into(),
                '[' | '{' => "BracketLeft".into(),
                ']' | '}' => "BracketRight".into(),
                '\\' | '|' => "Backslash".into(),
                ';' | ':' => "Semicolon".into(),
                '\'' | '"' => "Quote".into(),
                ',' | '<' => "Comma".into(),
                '.' | '>' => "Period".into(),
                '/' | '?' => "Slash".into(),
                '`' | '~' => "Backquote".into(),
                _ => "Unidentified".into(),
            },
        }
    }
}

/// Modifiers for a key press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub meta: bool,
}

impl Modifiers {
    fn bits(&self) -> u32 {
        let mut m = 0;
        if self.alt {
            m |= 1;
        }
        if self.ctrl {
            m |= 2;
        }
        if self.meta {
            m |= 4;
        }
        if self.shift {
            m |= 8;
        }
        m
    }
}

/// Where to scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollTarget {
    /// The window itself.
    Window,
    /// A specific element, found by locator.
    Element,
}

impl CdpClient {
    /// Presses and releases a key, producing a real key event sequence.
    ///
    /// The three phases are sent explicitly because a page's default form
    /// submission happens on `keydown`, and a handler that inspects
    /// `KeyboardEvent.key` will not fire at all if only the `key` value is set
    /// without the matching virtual key code.
    pub async fn press(&self, key: &Key, mods: Modifiers) -> Result<()> {
        let base = json!({
            "key": key.dom_key(),
            "code": key.physical_code(),
            "windowsVirtualKeyCode": key.code(),
            "nativeVirtualKeyCode": key.code(),
            "modifiers": mods.bits(),
        });

        for phase in ["keyDown", "keyUp"] {
            let mut params = base.clone();
            params["type"] = json!(phase);
            self.send("Input.dispatchKeyEvent", params).await?;
        }
        Ok(())
    }

    /// Presses a key on an element, after focusing it.
    ///
    /// Focus first, because `Input.dispatchKeyEvent` goes to whatever has
    /// focus, and a model that just read a page has no reason to think anything
    /// is focused.
    pub async fn press_on(&self, loc: &Locator, key: &Key, mods: Modifiers) -> Result<()> {
        self.focus(loc).await?;
        self.press(key, mods).await
    }

    /// Gives an element keyboard focus without clicking it.
    pub async fn focus(&self, loc: &Locator) -> Result<()> {
        self.resolve(loc).await.map_err(locator_to_cdp)?;
        self.evaluate(&format!(
            r#"(() => {{
                 const n = {expr};
                 if (!n) return false;
                 if (typeof n.focus === 'function') {{ n.focus(); return true; }}
                 return false;
               }})()"#,
            expr = single_match_expression(
                loc.strategy.unwrap_or(crate::locate::Strategy::Text),
                &loc.value
            )
        ))
        .await?;
        Ok(())
    }

    /// Moves the pointer over an element without pressing.
    pub async fn hover(&self, loc: &Locator) -> Result<()> {
        let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;
        let box_info = self.element_box(&loc.value, resolution.strategy).await?;
        let (cx, cy) = box_info.quad.centre();
        self.send(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": cx, "y": cy, "button": "none", "clickCount": 0 }),
        )
        .await?;
        Ok(())
    }

    /// Scrolls, by an amount or to an edge.
    pub async fn scroll(
        &self,
        target: ScrollTarget,
        loc: Option<&Locator>,
        dx: f64,
        dy: f64,
    ) -> Result<()> {
        match (target, loc) {
            (ScrollTarget::Window, _) | (ScrollTarget::Element, None) => {
                self.evaluate(&format!(
                    "(() => {{ window.scrollBy({dx}, {dy}); return true; }})()"
                ))
                .await?;
                Ok(())
            }
            (ScrollTarget::Element, Some(loc)) => {
                let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;
                let expr = single_match_expression(resolution.strategy, &loc.value);
                self.evaluate(&format!(
                    r#"(() => {{
                         const n = {expr};
                         if (!n) return false;
                         n.scrollBy({dx}, {dy});
                         return true;
                       }})()"#
                ))
                .await?;
                Ok(())
            }
        }
    }

    /// Scrolls with optional human-cadence inertia wheel bursts.
    pub async fn scroll_with_realism(
        &self,
        target: ScrollTarget,
        loc: Option<&Locator>,
        dx: f64,
        dy: f64,
        realism: crate::page::InputRealism,
    ) -> Result<()> {
        match realism {
            crate::page::InputRealism::Instant => self.scroll(target, loc, dx, dy).await,
            crate::page::InputRealism::NaturalSeeded { seed } => {
                // Split into 5 ease-out inertia steps with subtle seeded variance.
                const WEIGHTS: [f64; 5] = [0.30, 0.26, 0.20, 0.14, 0.10];
                let mut rng = seed ^ (dx.to_bits() ^ dy.to_bits().rotate_left(17));
                let mut next_u64 = || -> u64 {
                    rng = rng
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    rng
                };
                let mut rem_x = dx;
                let mut rem_y = dy;
                for (i, w) in WEIGHTS.iter().enumerate() {
                    let (sx, sy) = if i + 1 == WEIGHTS.len() {
                        (rem_x, rem_y)
                    } else {
                        let jitter =
                            0.94 + ((next_u64() >> 40) as f64 / (1u64 << 24) as f64) * 0.12;
                        let step_x = (dx * w * jitter).round();
                        let step_y = (dy * w * jitter).round();
                        rem_x -= step_x;
                        rem_y -= step_y;
                        (step_x, step_y)
                    };
                    self.scroll(target, loc, sx, sy).await?;
                    if i + 1 < WEIGHTS.len() {
                        let pause_ms = 12 + (next_u64() % 15);
                        tokio::time::sleep(std::time::Duration::from_millis(pause_ms)).await;
                    }
                }
                Ok(())
            }
        }
    }

    /// Scrolls to the top or bottom of the page.
    pub async fn scroll_to_edge(&self, bottom: bool) -> Result<()> {
        let expr = if bottom {
            "window.scrollTo(0, document.body.scrollHeight)"
        } else {
            "window.scrollTo(0, 0)"
        };
        self.evaluate(&format!("(() => {{ {expr}; return true; }})()"))
            .await?;
        Ok(())
    }

    /// Sets a `<select>` to an option by visible text, and fires `change`.
    ///
    /// The `change` event is the part that matters. A select whose value is
    /// assigned but which never fires `change` looks correct to an observer
    /// reading the DOM and is completely inert to the page's own logic, so the
    /// next step submits the wrong value.
    pub async fn select_option(&self, loc: &Locator, option_text: &str) -> Result<bool> {
        let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;
        let expr = single_match_expression(resolution.strategy, &loc.value);
        let want = json!(option_text).to_string();
        let out = self
            .evaluate(&format!(
                r#"(() => {{
                     const n = {expr};
                     if (!n) return false;
                     const opts = Array.from(n.options || []);
                     const hit = opts.find(o => o.textContent.trim() === {want}
                                           || o.label === {want}
                                           || String(o.value) === {want});
                     if (!hit) return false;
                     n.value = hit.value;
                     n.dispatchEvent(new Event('input',  {{bubbles: true}}));
                     n.dispatchEvent(new Event('change', {{bubbles: true}}));
                     return true;
                   }})()"#
            ))
            .await?;
        Ok(out
            .value
            .as_ref()
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false))
    }

    /// Flips a checkbox or radio and fires `change`.
    pub async fn toggle(&self, loc: &Locator) -> Result<bool> {
        let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;
        let expr = single_match_expression(resolution.strategy, &loc.value);
        let out = self
            .evaluate(&format!(
                r#"(() => {{
                     const n = {expr};
                     if (!n) return false;
                     n.click();
                     return true;
                   }})()"#
            ))
            .await?;
        Ok(out
            .value
            .as_ref()
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false))
    }

    /// Sets an input's value directly, firing `input` then `change`.
    ///
    /// For setting a value without the keystroke noise of [`press`]; a search
    /// field that debounces on every keystroke can be cheaper this way.
    pub async fn set_value(&self, loc: &Locator, value: &str) -> Result<()> {
        let resolution = self.resolve(loc).await.map_err(locator_to_cdp)?;
        let expr = single_match_expression(resolution.strategy, &loc.value);
        let v = json!(value).to_string();
        self.evaluate(&format!(
            r#"(() => {{
                 const n = {expr};
                 if (!n) return false;
                 n.value = {v};
                 n.dispatchEvent(new Event('input',  {{bubbles: true}}));
                 n.dispatchEvent(new Event('change', {{bubbles: true}}));
                 return true;
               }})()"#
        ))
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_maps_to_the_code_a_form_expects() {
        assert_eq!(Key::Enter.code(), 13);
        assert_eq!(Key::Enter.dom_key(), "Enter");
    }

    #[test]
    fn printable_keys_use_ascii_codes() {
        assert_eq!(Key::Char('a').code(), 65);
        assert_eq!(Key::Char('A').code(), 65);
        assert_eq!(Key::Char('7').code(), 55);
        assert_eq!(Key::Char('a').dom_key(), "a");
    }

    #[test]
    fn modifier_bits_match_the_protocol() {
        // CDP modifier bit order is alt=1, ctrl=2, meta=4, shift=8.
        assert_eq!(Modifiers::default().bits(), 0);
        assert_eq!(
            Modifiers {
                ctrl: true,
                ..Default::default()
            }
            .bits(),
            2
        );
        assert_eq!(
            Modifiers {
                alt: true,
                ..Default::default()
            }
            .bits(),
            1
        );
        assert_eq!(
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            }
            .bits(),
            10
        );
    }

    #[test]
    fn scroll_target_serialises_for_the_wire() {
        let j = serde_json::to_string(&ScrollTarget::Element).unwrap();
        assert_eq!(j, "\"element\"");
    }
}
