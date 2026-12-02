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

/// One waypoint along a human-kinematic pointer trajectory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KinematicPoint {
    pub x: f64,
    pub y: f64,
    /// Inter-frame delay in milliseconds before dispatching the next step.
    pub delay_ms: u64,
}

#[inline]
fn lcg_next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state
}

#[inline]
fn next_signed_unit(state: &mut u64) -> f64 {
    ((lcg_next(state) >> 32) as f64) / (u32::MAX as f64) - 0.5
}

/// Minimum-jerk quintic easing curve (`10t³ - 15t⁴ + 6t⁵`), producing zero
/// velocity and acceleration at endpoints with a smooth bell-shaped velocity
/// peak in mid-flight (Flash & Hogan biological reaching model).
#[inline]
pub fn minimum_jerk(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let t3 = t * t * t;
    t3 * (10.0 + t * (-15.0 + 6.0 * t))
}

/// Computes a safe inner-quad landing coordinate around `(cx, cy)` so clicks
/// land organically inside the element rather than repeating exact dead-center.
pub fn target_inner_point(cx: f64, cy: f64, w: f64, h: f64, seed: u64) -> (f64, f64) {
    let mut rng = seed ^ 0x9e37_79b9_7f4a_7c15;
    // Sum of two centered uniforms approximates a bounded bell curve in [-0.5, 0.5].
    let gx = (next_signed_unit(&mut rng) + next_signed_unit(&mut rng)) * 0.5;
    let gy = (next_signed_unit(&mut rng) + next_signed_unit(&mut rng)) * 0.5;
    let jx = gx * (w * 0.36).min(18.0);
    let jy = gy * (h * 0.36).min(12.0);
    (cx + jx, cy + jy)
}

/// Generates a non-collinear cubic-Bezier pointer trajectory from `from` to `to`
/// paced with a minimum-jerk velocity profile and Fitts's-Law step count.
pub fn cubic_bezier_trajectory(from: (f64, f64), to: (f64, f64), seed: u64) -> Vec<KinematicPoint> {
    let mut rng = seed ^ 0xd1b5_4a32_d192_ed03;
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let dist = dx.hypot(dy).max(1.0);

    // Fitts's-Law step count scaled logarithmically by travel distance.
    let steps = ((4.0 + 2.2 * (1.0 + dist / 24.0).log2()).round() as usize).clamp(6, 14);

    // Unit normal perpendicular to the chord for organic lateral bow.
    let (nx, ny) = (-dy / dist, dx / dist);
    let arc_sign = if (lcg_next(&mut rng) & 1) == 0 {
        1.0
    } else {
        -1.0
    };
    let bow1 = arc_sign
        * (dist * 0.14).clamp(6.0, 42.0)
        * (0.7 + (next_signed_unit(&mut rng) + 0.5) * 0.6);
    let bow2 = arc_sign
        * (dist * 0.09).clamp(4.0, 28.0)
        * (0.5 + (next_signed_unit(&mut rng) + 0.5) * 0.8);

    let p1 = (
        from.0 + dx * 0.28 + nx * bow1,
        from.1 + dy * 0.28 + ny * bow1,
    );
    let p2 = (
        from.0 + dx * 0.74 + nx * bow2,
        from.1 + dy * 0.74 + ny * bow2,
    );

    let mut points = Vec::with_capacity(steps);
    for step in 1..=steps {
        let linear_t = (step as f64) / (steps as f64);
        let u = minimum_jerk(linear_t);
        let omu = 1.0 - u;
        let x = if step == steps {
            to.0
        } else {
            omu * omu * omu * from.0
                + 3.0 * omu * omu * u * p1.0
                + 3.0 * omu * u * u * p2.0
                + u * u * u * to.0
        };
        let y = if step == steps {
            to.1
        } else {
            omu * omu * omu * from.1
                + 3.0 * omu * omu * u * p1.1
                + 3.0 * omu * u * u * p2.1
                + u * u * u * to.1
        };
        // Slightly slower frame intervals near the deceleration target.
        let jitter = (lcg_next(&mut rng) >> 56) % 6;
        let decel_bonus = if linear_t > 0.75 { 4 } else { 0 };
        let delay_ms = 7 + jitter + decel_bonus;
        points.push(KinematicPoint { x, y, delay_ms });
    }
    points
}

/// Seeded realistic human mouse button hold duration (`38..=92` ms) between
/// `mousePressed` and `mouseReleased`.
pub fn click_dwell_ms(seed: u64) -> u64 {
    let mut rng = seed ^ 0xa076_1d64_78bd_642f;
    38 + ((lcg_next(&mut rng) >> 48) % 55)
}

/// Seeded realistic human key hold duration (`22..=64` ms) between `keyDown`
/// and `keyUp`.
pub fn key_hold_ms(seed: u64) -> u64 {
    let mut rng = seed ^ 0xe703_7ed1_a0b4_28db;
    22 + ((lcg_next(&mut rng) >> 48) % 43)
}

/// Seeded realistic inter-keystroke interval (`18..=72` ms), faster on repeated
/// letters and slightly paused after spaces or punctuation.
pub fn keystroke_cadence_ms(seed: u64, ch: char, prev: Option<char>) -> u64 {
    let mut rng = seed ^ ((ch as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let base = 20 + ((lcg_next(&mut rng) >> 48) % 28);
    if prev == Some(ch) {
        base.saturating_sub(4).max(18)
    } else if ch.is_whitespace() || ch.is_ascii_punctuation() {
        (base + 14).min(72)
    } else {
        base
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
        self.press_with_dwell(key, mods, 0).await
    }

    /// Presses and releases a key with a realistic hold duration (`dwell_ms`)
    /// between `keyDown` and `keyUp`.
    pub async fn press_with_dwell(&self, key: &Key, mods: Modifiers, dwell_ms: u64) -> Result<()> {
        let base = json!({
            "key": key.dom_key(),
            "code": key.physical_code(),
            "windowsVirtualKeyCode": key.code(),
            "nativeVirtualKeyCode": key.code(),
            "modifiers": mods.bits(),
        });

        let mut down = base.clone();
        down["type"] = json!("keyDown");
        self.send("Input.dispatchKeyEvent", down).await?;
        if dwell_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(dwell_ms)).await;
        }
        let mut up = base;
        up["type"] = json!("keyUp");
        self.send("Input.dispatchKeyEvent", up).await?;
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

    #[test]
    fn minimum_jerk_has_bell_shaped_velocity_and_exact_endpoints() {
        assert_eq!(minimum_jerk(0.0), 0.0);
        assert_eq!(minimum_jerk(1.0), 1.0);
        let s1 = minimum_jerk(0.1) - minimum_jerk(0.0);
        let smid = minimum_jerk(0.55) - minimum_jerk(0.45);
        let send = minimum_jerk(1.0) - minimum_jerk(0.9);
        assert!(
            smid > s1 * 5.0,
            "mid-flight must be faster than launch: {smid} vs {s1}"
        );
        assert!(
            smid > send * 5.0,
            "mid-flight must be faster than landing: {smid} vs {send}"
        );
    }

    #[test]
    fn cubic_bezier_trajectory_is_non_collinear_and_hits_target() {
        let from = (120.0, 180.0);
        let to = (520.0, 420.0);
        let pts = cubic_bezier_trajectory(from, to, 0xCAFE_BABE);
        assert!((6..=14).contains(&pts.len()), "got {} points", pts.len());
        let last = pts.last().unwrap();
        assert_eq!((last.x, last.y), to);

        // Compute maximum perpendicular deviation from the straight chord from->to.
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let chord_len = dx.hypot(dy);
        let max_perp = pts
            .iter()
            .map(|p| ((p.x - from.0) * dy - (p.y - from.1) * dx).abs() / chord_len)
            .fold(0.0_f64, f64::max);
        assert!(
            max_perp > 2.0,
            "human trajectory must curve off the straight line, got max_perp={max_perp}"
        );
        assert!(pts.iter().all(|p| p.delay_ms >= 7));
    }

    #[test]
    fn target_inner_point_and_dwell_timings_stay_within_human_bounds() {
        let (x, y) = target_inner_point(200.0, 300.0, 100.0, 40.0, 42);
        assert!((x - 200.0).abs() <= 18.0);
        assert!((y - 300.0).abs() <= 12.0);
        for seed in [0_u64, 1, 42, 0xDEAD_BEEF, u64::MAX] {
            let dwell = click_dwell_ms(seed);
            assert!(
                (38..=92).contains(&dwell),
                "click dwell {dwell} out of range"
            );
            let hold = key_hold_ms(seed);
            assert!((22..=64).contains(&hold), "key hold {hold} out of range");
            let cadence = keystroke_cadence_ms(seed, 'a', Some('b'));
            assert!(
                (18..=72).contains(&cadence),
                "cadence {cadence} out of range"
            );
        }
    }
}
