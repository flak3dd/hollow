//! Locator resolution.
//!
//! # The ladder
//!
//! Resolution tries strategies in order of durability and stops at the first
//! that yields exactly one element:
//!
//! 1. `data-testid` / `data-test` / `data-qa` - authored for tests, survives
//!    redesigns and copy changes
//! 2. ARIA role + accessible name - what a user actually perceives
//! 3. Visible text - fragile to copy changes, but often the only handle
//! 4. CSS selector - precise but brittle
//! 5. XPath - last resort
//!
//! # Why "exactly one" is the stop condition
//!
//! A strategy that matches many elements is not a failure, it is a signal to
//! try something more specific. A strategy that matches none is a genuine miss.
//! Stopping only on a unique match means a page with fifty `div`s never
//! accidentally becomes a click on `div`.
//!
//! # Injection
//!
//! Element text and attributes are passed to the browser as JSON string
//! literals, not concatenated into JavaScript. The evaluated source is always
//! `JSON.stringify`-escaped, so a button labelled `"); alert(1); ("` is data,
//! not code.

use crate::client::CdpClient;
use crate::error::{CdpError, Result};
use serde_json::json;

/// A selector plus the strategy to try first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locator {
    pub value: String,
    /// `None` means "walk the whole ladder".
    pub strategy: Option<Strategy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    TestId,
    Role,
    Text,
    Css,
    XPath,
}

impl Locator {
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            strategy: None,
        }
    }

    pub fn with_strategy(value: impl Into<String>, strategy: Strategy) -> Self {
        Self {
            value: value.into(),
            strategy: Some(strategy),
        }
    }

    pub fn css(value: impl Into<String>) -> Self {
        Self::with_strategy(value, Strategy::Css)
    }

    pub fn test_id(value: impl Into<String>) -> Self {
        Self::with_strategy(value, Strategy::TestId)
    }

    pub fn xpath(value: impl Into<String>) -> Self {
        Self::with_strategy(value, Strategy::XPath)
    }

    /// Strategies to try, in order. An explicit strategy is tried alone.
    fn ladder(&self) -> Vec<Strategy> {
        match self.strategy {
            Some(s) => vec![s],
            None => vec![
                Strategy::TestId,
                Strategy::Role,
                Strategy::Text,
                Strategy::Css,
                Strategy::XPath,
            ],
        }
    }
}

/// Outcome of a successful resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub strategy: Strategy,
    /// Number of elements the winning strategy matched. Always 1.
    pub count: usize,
    /// A short description of the element, for logging and error messages.
    pub summary: String,
}

/// A strategy's result against the live page.
#[derive(Debug, Clone, PartialEq)]
struct Probe {
    count: usize,
    summary: String,
}

impl CdpClient {
    /// Resolves a locator to exactly one element.
    pub async fn resolve(&self, loc: &Locator) -> std::result::Result<Resolution, LocatorError> {
        let mut misses = Vec::new();

        for strategy in loc.ladder() {
            let probe = self
                .probe_strategy(strategy, &loc.value)
                .await
                .map_err(|e| LocatorError::Evaluation {
                    selector: loc.value.clone(),
                    reason: e.to_string(),
                })?;

            if probe.count == 1 {
                return Ok(Resolution {
                    strategy,
                    count: 1,
                    summary: probe.summary,
                });
            }
            if probe.count == 0 {
                misses.push(format!("{strategy:?}: no match"));
            } else {
                misses.push(format!("{strategy:?}: {} matches", probe.count));
            }
        }

        Err(LocatorError::Unresolved {
            selector: loc.value.clone(),
            attempts: misses,
        })
    }

    /// Counts matches for one strategy.
    async fn probe_strategy(&self, strategy: Strategy, value: &str) -> Result<Probe> {
        let raw = self.evaluate(&probe_program(strategy, value)).await?;

        if let Some(n) = raw.as_json().and_then(|v| v.as_u64()) {
            return Ok(Probe {
                count: n as usize,
                summary: String::new(),
            });
        }
        // The expression returned a summary string for a unique match.
        Ok(Probe {
            count: 1,
            summary: raw.as_str().unwrap_or_default().to_string(),
        })
    }

    /// Evaluates JS in the page and returns the remote object's value.
    pub async fn evaluate(&self, expression: &str) -> Result<crate::types::EvalResult> {
        let out = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;

        let result = out.get("result").ok_or_else(|| CdpError::Protocol {
            method: "Runtime.evaluate".into(),
            message: "no result in response".into(),
            code: crate::error::Code(None),
            data: None,
        })?;

        let exception = out.get("exceptionDetails");
        if let Some(details) = exception {
            let text = details
                .get("exception")
                .and_then(|e| e.get("description"))
                .and_then(|d| d.as_str())
                .or_else(|| details.get("text").and_then(|t| t.as_str()))
                .unwrap_or("evaluation threw")
                .to_string();
            return Err(CdpError::Protocol {
                method: "Runtime.evaluate".into(),
                message: text,
                code: crate::error::Code(None),
                data: None,
            });
        }

        Ok(serde_json::from_value(result.clone())?)
    }
}

/// Builds the JS probe for a strategy.
///
/// Every interpolated value goes through `JSON.stringify`, which produces a
/// valid JavaScript string literal with quotes and control characters escaped.
/// That is what keeps element text from becoming executable source.
fn probe_source(strategy: Strategy, value: &str) -> String {
    let v = js_string(value);
    match strategy {
        Strategy::TestId => format!(
            r#"(() => {{
              const want = {v};
              const nodes = document.querySelectorAll(
                '[data-testid],[data-test],[data-qa],[data-cy]'
              );
              let hits = 0, found = null;
              for (const n of nodes) {{
                for (const a of n.attributes) {{
                  if (a.value === want) {{ hits++; found = found || n; break; }}
                }}
              }}
              if (hits === 1) return describe(found);
              return hits;
            }})()"#
        ),
        Strategy::Role => {
            // Accepts "button:Save", "button[Save]", or a bare accessible name.
            let (role, name) = split_role(value);
            let role_lit = js_string(&role);
            let name_lit = js_string(&name);
            format!(
                r#"(() => {{
              const role = {role_lit}, name = {name_lit};
              const implicit = {{
                button:'button', a:'link', input:'textbox', textarea:'textbox',
                select:'combobox', img:'img', h1:'heading', h2:'heading',
                h3:'heading', h4:'heading', h5:'heading', h6:'heading',
                nav:'navigation', form:'form', table:'table', ul:'list',
                ol:'list', li:'listitem', option:'option', dialog:'dialog'
              }};
              const want = implicit[role] || role;
              let hits = [], found = null;
              for (const n of document.querySelectorAll('*')) {{
                const explicit = n.getAttribute('role');
                const tag = n.tagName.toLowerCase();
                const matches = explicit
                  ? explicit.split(/\s+/).includes(want)
                  : (tag === want) ||
                    (want === 'link' && tag === 'a' && n.hasAttribute('href')) ||
                    (want === 'textbox' && (tag === 'input' || tag === 'textarea'));
                if (!matches) continue;
                const label = (n.getAttribute('aria-label')
                  || (n.labels && n.labels[0] && n.labels[0].textContent)
                  || n.textContent || '').trim();
                if (name && !label.toLowerCase().includes(name.toLowerCase())) continue;
                hits.push(n);
              }}
              if (hits.length === 1) return describe(hits[0]);
              return hits.length;
            }})()"#
            )
        }
        Strategy::Text => format!(
            r#"(() => {{
              const want = {v}.toLowerCase();
              const hits = [];
              for (const n of document.querySelectorAll(
                'button,a,[role="button"],[role="link"],input[type="submit"],label,summary'
              )) {{
                const t = (n.innerText || n.value || n.textContent || '').trim();
                if (t.toLowerCase().includes(want)) hits.push(n);
              }}
              if (hits.length === 1) return describe(hits[0]);
              return hits.length;
            }})()"#
        ),
        Strategy::Css => format!(
            r#"(() => {{
              let nodes;
              try {{ nodes = document.querySelectorAll({v}); }}
              catch (e) {{ return 0; }}
              if (nodes.length === 1) return describe(nodes[0]);
              return nodes.length;
            }})()"#
        ),
        Strategy::XPath => {
            let xp = js_string(value);
            format!(
                r#"(() => {{
              const out = document.evaluate({xp}, document, null,
                XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
              if (out.snapshotLength === 1) return describe(out.snapshotItem(0));
              return out.snapshotLength;
            }})()"#
            )
        }
    }
}

/// The complete program sent to the browser for one probe.
///
/// Kept separate from [`probe_strategy`] so the assembly can be asserted
/// directly. The probes reference `describe` inside their own IIFE scope so
/// no global `window.describe` binding leaks into the page.
fn probe_program(strategy: Strategy, value: &str) -> String {
    let src = probe_source(strategy, value);
    if let Some(rest) = src.trim_start().strip_prefix("(() => {") {
        format!("(() => {{\n{DESCRIBE_FN}\n{rest}")
    } else {
        prepend_helpers(&src)
    }
}

/// Splits `button:Save` or `button[Save]` into (role, name).
fn split_role(value: &str) -> (String, String) {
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

/// Renders a Rust string as a JavaScript string literal.
///
/// `serde_json` emits a JSON string, which is a valid JS string literal for
/// every input: quotes, backslashes, and control characters are all escaped,
/// and `</script>` needs no special treatment outside a script tag.
fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// The JS `describe` helper, prepended to every probe.
///
/// `var` instead of `const` so multiple `Runtime.evaluate` calls in the same
/// page context can redeclare without throwing "Identifier 'describe' has
/// already been declared".
pub const DESCRIBE_FN: &str = r#"var describe = (n) => {
  if (!n) return 'null';
  const tag = n.tagName.toLowerCase();
  const text = (n.innerText || n.value || '').trim().slice(0, 40);
  const id = n.id ? '#' + n.id : '';
  const cls = n.className && typeof n.className === 'string'
    ? '.' + n.className.trim().split(/\s+/).slice(0,2).join('.') : '';
  return tag + id + cls + (text ? ' "' + text + '"' : '');
};"#;

/// Wraps `expr` in an IIFE with the `describe` helper kept local to that IIFE.
pub fn with_helpers(expr: &str) -> String {
    format!("(() => {{\n{DESCRIBE_FN}\n{expr}\n}})()")
}

/// Prepends the helper without rewrapping the expression.
///
/// [`with_helpers`] wraps its argument in an IIFE, so it only works for a
/// *statement body* that returns explicitly - wrapping an expression would
/// evaluate it and throw the value away. The probes are already complete
/// expression IIFEs whose value is the result, so they need the binding in
/// scope and nothing else.
pub fn prepend_helpers(expr: &str) -> String {
    format!("{DESCRIBE_FN}\n{expr}")
}

#[derive(Debug, thiserror::Error)]
pub enum LocatorError {
    #[error("could not evaluate a probe for {selector}: {reason}")]
    Evaluation { selector: String, reason: String },

    #[error("no strategy resolved {selector:?} ({attempts:?})")]
    Unresolved {
        selector: String,
        attempts: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_strategy_tried_alone() {
        assert_eq!(Locator::css("#a").ladder(), vec![Strategy::Css]);
    }

    #[test]
    fn implicit_locator_walks_the_whole_ladder() {
        assert_eq!(
            Locator::new("Save").ladder(),
            vec![
                Strategy::TestId,
                Strategy::Role,
                Strategy::Text,
                Strategy::Css,
                Strategy::XPath
            ]
        );
    }

    #[test]
    fn role_splits_on_colon() {
        assert_eq!(
            split_role("button:Save changes"),
            ("button".into(), "Save changes".into())
        );
    }

    #[test]
    fn role_splits_on_bracket_and_strips_close() {
        assert_eq!(split_role("button[Save]"), ("button".into(), "Save".into()));
    }

    #[test]
    fn role_with_bare_name_defaults_to_button() {
        assert_eq!(
            split_role("Save changes"),
            ("button".into(), "Save changes".into())
        );
    }

    #[test]
    fn role_recognises_a_leading_role_name() {
        assert_eq!(split_role("linkHome"), ("link".into(), "Home".into()));
    }

    /// The critical property: hostile text must survive as *data*, never as
    /// executable source.
    ///
    /// The invariant is lossless round-tripping: if the emitted literal parses
    /// back to the exact input under JSON (a subset of JS string syntax), then
    /// the browser can only ever see it as a string. Escaping the input by
    /// hand is what would be easy to get wrong, so it is not asserted here.
    #[test]
    fn js_string_escapes_injection_attempts() {
        for hostile in [
            r#""; alert(document.cookie); ("#,
            r#"{"}); fetch('http://evil.test'); ({"#,
            r#"'); alert(1); ('"#,
            r#"</script><script>alert(1)</script>"#,
            r#"\\"#,
            r#""#,
        ] {
            let out = js_string(hostile);
            assert!(
                out.starts_with('"') && out.ends_with('"'),
                "not a literal: {out}"
            );
            assert!(!out.contains('\n'), "raw newline in {out}");
            let parsed: String = serde_json::from_str(&out)
                .unwrap_or_else(|e| panic!("{out:?} is not a valid literal: {e}"));
            assert_eq!(parsed, hostile, "round-trip failed");
        }
    }

    #[test]
    fn js_string_escapes_newlines() {
        let out = js_string("a\nb");
        assert!(out.contains("\\n"));
        assert!(!out.contains('\n'));
    }

    #[test]
    fn js_string_escapes_backslashes() {
        assert_eq!(js_string(r"a\b"), r#""a\\b""#);
    }

    #[test]
    fn js_string_handles_unicode() {
        assert_eq!(js_string("héllo→"), "\"héllo→\"");
    }

    #[test]
    fn js_string_never_panics_on_control_characters() {
        for c in ['\u{0}', '\u{7}', '\u{1b}'] {
            let _ = js_string(&c.to_string());
        }
    }

    #[test]
    fn every_strategy_embeds_the_value_safely() {
        // No ':' or '[' in the payload, so no strategy splits it and the whole
        // string must appear JSON-encoded in the source.
        let hostile = r#""+(1+1)+""#;
        for s in [
            Strategy::TestId,
            Strategy::Role,
            Strategy::Text,
            Strategy::Css,
            Strategy::XPath,
        ] {
            let src = probe_source(s, hostile);
            // The raw hostile text must not appear verbatim in the source.
            assert!(!src.contains(hostile), "{s:?} leaked the selector verbatim");
            // It must appear JSON-encoded instead.
            assert!(src.contains(&js_string(hostile)), "{s:?} did not encode");
            // And that encoding must round-trip, so it can only be data.
            let back: String = serde_json::from_str(&js_string(hostile)).unwrap();
            assert_eq!(back, hostile);
        }
    }

    #[test]
    fn role_split_values_are_encoded_in_pieces() {
        // The ':' forces a split; both halves must round-trip individually.
        let hostile = r#""; alert(1); ("#;
        let src = probe_source(Strategy::Role, hostile);
        let (role, name) = split_role(hostile);
        assert!(src.contains(&js_string(&role)), "role half not encoded");
        assert!(src.contains(&js_string(&name)), "name half not encoded");

        // Neither half may parse as anything but a string, which is what stops
        // the payload from reaching the evaluator as code.
        for half in [role, name] {
            let _: String = serde_json::from_str(&js_string(&half))
                .unwrap_or_else(|e| panic!("half {half:?} is not a literal: {e}"));
        }
    }

    #[test]
    fn css_probe_is_guarded_against_invalid_selectors() {
        let src = probe_source(Strategy::Css, "###");
        assert!(src.contains("catch"), "invalid CSS must not throw");
    }

    #[test]
    fn probes_reference_the_describe_helper() {
        for s in [
            Strategy::TestId,
            Strategy::Role,
            Strategy::Text,
            Strategy::Css,
            Strategy::XPath,
        ] {
            assert!(probe_source(s, "x").contains("describe("));
        }
    }

    /// The bug this guards: probes call `describe` but do not define it, so the
    /// assembled program - not the probe - has to carry the binding. A test that
    /// only inspects `probe_source` passes while the browser throws
    /// `describe is not defined` on every resolve.
    #[test]
    fn assembled_probes_define_describe_before_calling_it() {
        for s in [
            Strategy::TestId,
            Strategy::Role,
            Strategy::Text,
            Strategy::Css,
            Strategy::XPath,
        ] {
            let src = probe_program(s, "x");
            // Match the definition by its signature rather than by declaration
            // keyword, so this test survives `var` <-> `const`. The keyword is
            // load-bearing and has its own test below.
            let def = src
                .find("describe = (n) =>")
                .unwrap_or_else(|| panic!("{s:?} program never defines describe"));
            let call = src
                .find("describe(")
                .unwrap_or_else(|| panic!("{s:?} program never calls describe"));
            assert!(def < call, "{s:?} calls describe before defining it");
        }
    }

    /// `var`, not `const`.
    ///
    /// Every verb re-sends the helper on each call, and `Runtime.evaluate`
    /// shares one global scope per page. A `const` redeclaration there throws
    /// `Identifier 'describe' has already been declared`, which would surface as
    /// a protocol error on the *second* click, type, or extract of a session -
    /// the kind of bug that passes a single-shot test and then breaks in use.
    #[test]
    fn helper_is_redeclarable_across_evaluate_calls() {
        assert!(
            DESCRIBE_FN.contains("var describe = (n) =>"),
            "helper must be declared with var to survive repeat Runtime.evaluate"
        );
        assert!(
            !DESCRIBE_FN.contains("const describe"),
            "const redeclaration throws in a shared page scope"
        );
    }

    /// The probe's value is its result, so the helper must be prepended without
    /// wrapping the IIFE in another one - that would evaluate it and discard
    /// the return value, turning every count into `undefined`.
    #[test]
    fn probe_program_preserves_the_expression_value() {
        let src = probe_program(Strategy::Css, "#a");
        assert!(!src.contains("(() => { (() =>"), "probe was double-wrapped");
        // The trailing IIFE must stay the last statement: for a Program, the
        // completion value is the last expression statement's value, which is
        // what `Runtime.evaluate` hands back.
        assert!(src.trim_end().ends_with("})()"), "got {src}");
    }

    #[test]
    fn prepend_helpers_does_not_wrap() {
        let out = prepend_helpers("1 + 1");
        assert!(out.contains("describe = (n) =>"));
        assert!(out.trim_end().ends_with("1 + 1"));
        assert!(!out.contains("(() => { 1 + 1"), "prepend must not wrap");
    }

    #[test]
    fn helpers_wrap_an_expression() {
        let out = with_helpers("return 1;");
        assert!(out.contains("describe = (n) =>"));
        assert!(out.contains("return 1;"));
    }

    #[test]
    fn test_id_probe_checks_all_common_attributes() {
        let src = probe_source(Strategy::TestId, "submit-btn");
        for attr in ["data-testid", "data-test", "data-qa", "data-cy"] {
            assert!(src.contains(attr), "missing {attr}");
        }
    }
}
