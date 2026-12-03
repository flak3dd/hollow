//! Page observation and stable element references.
//!
//! # Why this is the important module
//!
//! Everything else here is a thing a browser can already do. This is the thing
//! a browser cannot do for itself: describe itself to something that was not
//! written by the same team, in a form that fits in a context window.
//!
//! The alternative - having the model write JavaScript to pull out whatever it
//! thinks it needs - fails three ways at once. It is expensive, because
//! bespoke extraction scripts are verbose and repeated per page. It is brittle,
//! because a script written against one page's markup throws on the next. And
//! it is unsafe: the model is reading text it did not write, on a page an
//! attacker may control, so a script the model is induced to write is a script
//! an attacker gets to choose. Structured observation removes the third failure
//! mode entirely, because the script that runs is fixed here and the model only
//! chooses among its output.
//!
//! # Refs are remote object handles
//!
//! Each interactive element gets an opaque `ref` backed by a CDP `objectId` -
//! the engine's own handle on a node. Acting goes through
//! `Runtime.callFunctionOn` against that handle, so there is no re-resolution
//! and no second selector lookup, and the handle reaches nodes inside shadow
//! roots that a document-level query cannot see.
//!
//! The cost of a handle is that it dies: a navigation tears it down, and a
//! re-render can replace the node. So every ref also carries a *fingerprint* -
//! tag, id, and leading text - recorded at the same moment the handle was
//! taken. Acting verifies the fingerprint first, and a mismatch is reported as a
//! stale ref rather than silently performed against whatever happens to occupy
//! the slot now. Clicking the wrong thing because a ref went stale is far worse
//! than an error the model can recover from.

use crate::client::CdpClient;
use crate::error::{CdpError, Result as CdpResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Default cap on elements in one observation.
///
/// A page has thousands of nodes and a model has a context window. 200 covers
/// a form-heavy page with room to spare, and the truncation is reported rather
/// than hidden so a model that needs more can ask for a narrower view instead
/// of assuming the page ended.
pub const DEFAULT_ELEMENT_LIMIT: usize = 200;

/// Default cap on returned page text.
pub const DEFAULT_TEXT_LIMIT: usize = 8_000;

/// Default cap on an element's accessible name.
pub const DEFAULT_NAME_LIMIT: usize = 120;

/// A reference to one element in the current page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ref {
    /// Opaque handle, e.g. `e7`. Meaningless to the model beyond that, which
    /// is the point: a ref cannot be constructed from page text, so injected
    /// instructions cannot invent one.
    pub id: String,
    pub role: String,
    pub name: String,
    /// Tag name, for the model's benefit when the role is ambiguous.
    pub tag: String,
    /// The element's DOM `id`, so a model writing a selector need not guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dom_id: Option<String>,
    /// The first few CSS classes, for the same reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// An `<input>`'s type (`password`, `email`, ...), so a model can tell a
    /// password field from the username field even when their labels clash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// `password` or `card` when the field holds a credential or payment-card
    /// value. Such a field's value is never read into a snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    /// Whether the element is inside the viewport, so a model knows whether it
    /// can be acted on without scrolling.
    pub in_viewport: bool,
}

/// Everything known about the page at one moment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageSnapshot {
    pub url: String,
    pub title: String,
    /// Visible text, truncated to the budget.
    pub text: String,
    /// Interactive elements, in document order.
    pub elements: Vec<Ref>,
    /// Whether either cap was hit, so the model knows this is a summary.
    pub truncated: bool,
    /// Elements omitted by the cap.
    pub omitted_elements: usize,
    /// Characters omitted from the text by the cap.
    pub omitted_text: usize,
    /// A dialog the page is currently showing, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog: Option<crate::dialog::Dialog>,
}

/// How much of the page to return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObserveOptions {
    pub element_limit: usize,
    pub text_limit: usize,
    /// Include page text at all. Off for a form-only interaction, which is
    /// where the text usually dominates the token cost for no benefit.
    pub include_text: bool,
    /// Only elements whose role is in this list, when set.
    pub roles: Option<Vec<String>>,
    /// Skip these; the difference between "what can I click" and "what is there".
    pub include_hidden: bool,
    /// Restrict returned interactive elements to those currently intersecting the viewport.
    #[serde(default)]
    pub viewport_only: bool,
    /// Optional CSS selector scoping observation to a subtree (e.g. `"main"` or `"form#checkout"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_selector: Option<String>,
}

impl Default for ObserveOptions {
    fn default() -> Self {
        Self {
            element_limit: DEFAULT_ELEMENT_LIMIT,
            text_limit: DEFAULT_TEXT_LIMIT,
            include_text: true,
            roles: None,
            include_hidden: false,
            viewport_only: false,
            scope_selector: None,
        }
    }
}

/// Behavioral kinematics applied to pointer and keyboard dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum InputRealism {
    /// Zero-latency synthetic center click and bulk `Input.insertText`.
    #[default]
    Instant,
    /// Profile-seeded Bezier pointer approach, safe inner-quad jitter, and
    /// natural per-keystroke digraph cadence.
    NaturalSeeded { seed: u64 },
}

/// Verified frame-origin and input-field metadata inspected directly on a [`Ref`]
/// right before secret interpolation (`Decision A2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefInputMeta {
    pub tag: String,
    pub input_type: String,
    pub frame_origin: String,
}

impl ObserveOptions {
    /// Elements of these roles only.
    pub fn roles(roles: &[&str]) -> Self {
        Self {
            roles: Some(roles.iter().map(|s| s.to_string()).collect()),
            ..Default::default()
        }
    }

    fn name_limit(&self) -> usize {
        DEFAULT_NAME_LIMIT
    }
}

/// A live element handle plus the evidence that it is still the same element.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Handle {
    object_id: String,
    fingerprint: String,
}

#[cfg(test)]
impl RefTable {
    pub(crate) fn with_test_ref(ref_id: &str, object_id: &str) -> Self {
        let mut handles = std::collections::HashMap::new();
        handles.insert(
            ref_id.to_string(),
            Handle {
                object_id: object_id.to_string(),
                fingerprint: "btn".to_string(),
            },
        );
        Self {
            handles,
            url: "https://example.test".into(),
            built: Some(Instant::now()),
            object_group: None,
        }
    }
}

/// The refs valid for one page.
#[derive(Debug, Clone, Default)]
pub struct RefTable {
    handles: HashMap<String, Handle>,
    /// When the table was built, for age-based invalidation.
    built: Option<Instant>,
    /// URL the table describes. A different URL means the page moved on.
    url: String,
    /// Shared V8 object group when allocated by `fetch_handles`, allowing single-RPC batch release.
    object_group: Option<&'static str>,
}

/// Why a ref could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RefError {
    #[error("ref {ref_id} is not known; call observe again")]
    Unknown { ref_id: String },

    #[error("ref {ref_id} is stale: the page changed since it was observed")]
    Stale { ref_id: String },

    #[error("ref {ref_id} could not be acted on")]
    Failed { ref_id: String },
}

impl RefTable {
    /// Number of live refs.
    pub fn len(&self) -> usize {
        self.handles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }

    /// Ref ids, sorted numerically so the model sees a stable order.
    pub fn ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.handles.keys().cloned().collect();
        v.sort_by_key(|id| {
            id.trim_start_matches('e')
                .parse::<u32>()
                .unwrap_or(u32::MAX)
        });
        v
    }

    /// Releases the engine-side objects behind every ref.
    ///
    /// Not optional housekeeping: a remote object is a live reference in the
    /// renderer, and a long-lived session that observes repeatedly would
    /// otherwise accumulate them until the target is in trouble.
    pub async fn release(&self, client: &CdpClient) {
        if self.handles.is_empty() {
            return;
        }
        if let Some(group) = self.object_group {
            if client
                .send(
                    "Runtime.releaseObjectGroup",
                    json!({ "objectGroup": group }),
                )
                .await
                .is_ok()
            {
                return;
            }
        }
        for handle in self.handles.values() {
            if let Err(e) = client
                .send(
                    "Runtime.releaseObject",
                    json!({ "objectId": handle.object_id }),
                )
                .await
            {
                tracing::debug!(error = %e, "could not release a ref object");
            }
        }
    }

    /// Whether the refs still describe the given URL.
    pub fn is_valid_for(&self, url: &str) -> bool {
        self.url == url
    }

    /// Whether the table is older than `max_age`.
    pub fn is_older_than(&self, max_age: Duration) -> bool {
        self.built.map(|b| b.elapsed() > max_age).unwrap_or(true)
    }
}

/// The script that builds the snapshot.
///
/// Fixed, and not parameterised by the model, for the reason in the module
/// docs. It walks the document *and* every open shadow root, because a
/// component framework's controls live in shadow DOM and a document-level walk
/// reports a page as having no buttons when it is full of them.
///
/// Node references are stashed on `window.__hollowRefs` in the same pass that
/// produces the metadata, so the handles and the descriptions cannot disagree
/// about ordering - they are built by one traversal, not two.
const SNAPSHOT_SCRIPT: &str = r#"
(() => {
  const LIMIT = __LIMIT__;
  const NAME_LIMIT = __NAME_LIMIT__;
  const TEXT_LIMIT = __TEXT_LIMIT__;
  const INCLUDE_TEXT = __INCLUDE_TEXT__;
  const ROLE_FILTER = __ROLE_FILTER__;
  const INCLUDE_HIDDEN = __INCLUDE_HIDDEN__;
  const VIEWPORT_ONLY = __VIEWPORT_ONLY__;
  const SCOPE_SELECTOR = __SCOPE_SELECTOR__;

  // The accessible name is a short label, so truncating it costs nothing and
  // keeps one runaway aria-label from eating the whole budget.
  const cut = (s, n) => {
    if (typeof s !== 'string') return '';
    return s.length > n ? s.slice(0, n) : s;
  };

  const isVisible = (n) => {
    if (!n) return false;
    if (n.hidden) return false;
    if (n.getAttribute && n.getAttribute('aria-hidden') === 'true') return false;
    const r = n.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return false;
    const st = window.getComputedStyle(n);
    if (st.visibility === 'hidden' || st.display === 'none') return false;
    if (parseFloat(st.opacity || '1') === 0) return false;
    return true;
  };

  const inViewport = (n) => {
    const r = n.getBoundingClientRect();
    return r.bottom > 0 && r.right > 0
        && r.top < (window.innerHeight || 0)
        && r.left < (window.innerWidth || 0);
  };

  const sensitiveKind = (n) => {
    if (!n) return null;
    const tag = (n.tagName || '').toLowerCase();
    if (tag !== 'input' && tag !== 'select' && tag !== 'textarea') return null;
    const attr = (k) => ((n.getAttribute && n.getAttribute(k)) || '').toLowerCase();
    if (tag === 'input' && attr('type') === 'password') return 'password';
    const ac = attr('autocomplete').split(/\s+/);
    if (ac.some((t) => t === 'current-password' || t === 'new-password' || t === 'one-time-code')) return 'password';
    if (ac.some((t) => t === 'cc-number' || t === 'cc-csc' || t === 'cc-exp' || t === 'cc-exp-month' || t === 'cc-exp-year')) return 'card';
    const hint = (attr('name') + ' ' + attr('id') + ' ' + attr('data-elements-stable-field-name') + ' ' + attr('aria-label') + ' ' + attr('placeholder')).replace(/[\s_\-.]+/g, '');
    if (/cardnumber|ccnumber|ccnum|creditcardnumber|cardno|cvc|cvv|cvn|csc|securitycode|cardcode|cardverification/.test(hint)) return 'card';
    return null;
  };
  // it. A full ARIA name computation is a large piece of code to get subtly
  // wrong; this covers label, aria-label, aria-labelledby, alt, title,
  // placeholder and the element's own text, which is what real pages use.
  const accName = (n) => {
    const labelledby = n.getAttribute && n.getAttribute('aria-labelledby');
    if (labelledby) {
      const parts = labelledby.split(/\s+/)
        .map((id) => {
          const el = document.getElementById(id);
          return el ? (el.innerText || el.textContent || '') : '';
        })
        .filter(Boolean);
      if (parts.length) return parts.join(' ').trim();
    }
    const aria = n.getAttribute && n.getAttribute('aria-label');
    if (aria && aria.trim()) return aria.trim();

    const tag = (n.tagName || '').toLowerCase();
    if (tag === 'img') return (n.getAttribute && n.getAttribute('alt')) || '';
    if (tag === 'input') {
      const type = (n.getAttribute('type') || 'text').toLowerCase();
      if (type === 'submit' || type === 'button' || type === 'reset') {
        return n.value || '';
      }
      if (n.labels && n.labels.length) {
        return Array.from(n.labels).map((l) => l.innerText || '').join(' ').trim();
      }
      const ph = n.getAttribute('placeholder');
      if (ph) return ph;
    }
    if ((tag === 'select' || tag === 'textarea') && n.labels && n.labels.length) {
      return Array.from(n.labels).map((l) => l.innerText || '').join(' ').trim();
    }
    const title = n.getAttribute && n.getAttribute('title');
    if (title && title.trim()) return title.trim();
    if (sensitiveKind(n)) return (n.getAttribute && n.getAttribute('name')) || '';
    return (n.innerText || n.value || n.textContent || '').trim();
  };

  const roleOf = (n) => {
    const explicit = n.getAttribute && n.getAttribute('role');
    if (explicit && explicit.trim()) return explicit.trim().split(/\s+/)[0];
    const tag = (n.tagName || '').toLowerCase();
    const type = (n.getAttribute && n.getAttribute('type') || '').toLowerCase();
    if (tag === 'a') return n.hasAttribute('href') ? 'link' : 'generic';
    if (tag === 'button') return 'button';
    if (tag === 'select') return 'combobox';
    if (tag === 'textarea') return 'textbox';
    if (tag === 'option') return 'option';
    if (tag === 'img') return 'img';
    if (tag === 'input') {
      if (type === 'checkbox') return 'checkbox';
      if (type === 'radio') return 'radio';
      if (type === 'submit' || type === 'button' || type === 'reset' || type === 'image') return 'button';
      if (type === 'file') return 'fileupload';
      if (type === 'range') return 'slider';
      if (type === 'search') return 'searchbox';
      return 'textbox';
    }
    if (tag === 'ul' || tag === 'ol') return 'list';
    if (tag === 'li') return 'listitem';
    if (tag === 'h1' || tag === 'h2' || tag === 'h3') return 'heading';
    if (tag === 'form') return 'form';
    if (tag === 'nav') return 'navigation';
    if (tag === 'table') return 'table';
    return 'generic';
  };

  const INTERACTIVE = new Set([
    'link', 'button', 'checkbox', 'radio', 'textbox', 'searchbox', 'combobox',
    'option', 'fileupload', 'slider', 'switch', 'menuitem', 'tab', 'listbox',
  ]);

  // Structural fingerprint: enough to notice the node is no longer the one we
  // described, cheap enough to compute on every act.
  //
  // Deliberately excludes a field's value. The agent changes a field's value by
  // acting on it, so a fingerprint that included the value would mark the ref
  // stale the moment it was used - and the second write to any field would be
  // refused. Identity is not state.
  const fingerprint = (n) => {
    const tag = (n.tagName || '').toLowerCase();
    const id = (n.getAttribute && n.getAttribute('id')) || '';
    const nm = (n.getAttribute && n.getAttribute('name')) || '';
    const isField = tag === 'input' || tag === 'textarea' || tag === 'select';
    const text = isField ? '' : (n.innerText || '').trim().slice(0, 40);
    return tag + '|' + id + '|' + nm + '|' + text;
  };

  const elements = [];
  const nodes = [];
  const seen = new Set();
  let omitted = 0;

  const visit = (root) => {
    const all = root.querySelectorAll('*');
    for (const n of all) {
      // Hollow's own in-page chrome is not part of the page. The agent bar
      // marks itself `data-hollow-ui`, and skipping it here is what keeps a
      // model from seeing - and clicking - the Run button that would start a
      // second task on the profile it is already driving.
      if (n.hasAttribute && n.hasAttribute('data-hollow-ui')) continue;

      // Open shadow roots: a component's real controls live in here, and
      // querySelectorAll on the document never sees them.
      if (n.shadowRoot) {
        try { visit(n.shadowRoot); } catch (e) { /* closed root */ }
      }

      if (elements.length >= LIMIT) { omitted += 1; continue; }

      const role = roleOf(n);
      const actionable = INTERACTIVE.has(role) || n.hasAttribute('onclick') || n.tabIndex >= 0;
      if (!actionable) continue;
      if (ROLE_FILTER && !ROLE_FILTER.includes(role)) continue;
      if (!INCLUDE_HIDDEN && !isVisible(n)) continue;
      const inVp = inViewport(n);
      if (VIEWPORT_ONLY && !inVp) continue;

      const name = cut(accName(n), NAME_LIMIT);
      // Two controls that present identically would be indistinguishable to the
      // model, and it would have no way to choose between them.
      const key = role + '|' + name + '|' + ((n.getAttribute && n.getAttribute('type')) || '');
      if (name && seen.has(key)) continue;
      seen.add(key);

      const tagLower = (n.tagName || '').toLowerCase();
      const sens = sensitiveKind(n);

      elements.push({
        role,
        name,
        tag: tagLower,
        domId: (typeof n.id === 'string' && n.id) ? n.id.slice(0, 64) : null,
        classes: Array.from(n.classList || []).slice(0, 3).map(c => String(c).slice(0, 40)),
        inputType: tagLower === 'input'
          ? String(n.type || n.getAttribute('type') || 'text').toLowerCase().slice(0, 24)
          : null,
        value: (typeof n.value === 'string' && n.value)
          ? (sens ? '[REDACTED]' : cut(n.value, NAME_LIMIT))
          : null,
        sensitive: sens,
        checked: (typeof n.checked === 'boolean') ? n.checked : null,
        disabled: n.disabled === true ? true : null,
        expanded: n.getAttribute && n.getAttribute('aria-expanded') !== null
          ? n.getAttribute('aria-expanded') === 'true' : null,
        selected: (typeof n.selected === 'boolean') ? n.selected : null,
        inViewport: inVp,
        fingerprint: fingerprint(n),
      });
      nodes.push(n);
    }
  };

  try {
    const startRoot = SCOPE_SELECTOR ? document.querySelector(SCOPE_SELECTOR) : document;
    if (startRoot) visit(startRoot);
  } catch (e) { /* a hostile DOM getter or invalid selector threw */ }

  // The live nodes, same order as the descriptions, published for the handle
  // fetch. Leaving this on the window would be a reference the page could walk,
  // so the caller releases it immediately.
  window.__hollowRefs = nodes;

  let text = '';
  let omittedText = 0;
  if (INCLUDE_TEXT) {
    text = (document.body && document.body.innerText) || '';
    if (text.length > TEXT_LIMIT) {
      omittedText = text.length - TEXT_LIMIT;
      text = text.slice(0, TEXT_LIMIT);
    }
  }

  return JSON.stringify({
    url: location.href,
    title: document.title || '',
    text,
    elements,
    omittedElements: omitted,
    omittedText,
  });
})()
"#;

/// What a sensitive field's non-empty value reads as in a snapshot.
pub const HIDDEN_VALUE: &str = "[REDACTED]";

/// Shortest credential value worth scrubbing from outputs.
pub const MIN_SCRUB_LEN: usize = 4;

/// Collects credential-field values for redaction.
const SENSITIVE_VALUES_SCRIPT: &str = r#"
(() => {
  const SENSITIVE_AUTOCOMPLETE = ['current-password', 'new-password', 'one-time-code', 'cc-number', 'cc-csc'];
  const isSensitive = (n) => {
    if (!n || (n.tagName || '').toLowerCase() !== 'input') return false;
    const type = ((n.getAttribute && n.getAttribute('type')) || '').toLowerCase();
    if (type === 'password') return true;
    const ac = ((n.getAttribute && n.getAttribute('autocomplete')) || '').toLowerCase();
    return ac.split(/\s+/).some((t) => SENSITIVE_AUTOCOMPLETE.includes(t));
  };
  const out = [];
  const walk = (doc) => {
    try {
      for (const n of doc.querySelectorAll('input')) {
        if (isSensitive(n) && typeof n.value === 'string' && n.value) out.push(n.value);
      }
      for (const f of doc.querySelectorAll('iframe')) {
        try { if (f.contentDocument) walk(f.contentDocument); } catch (e) {}
      }
    } catch (e) {}
  };
  walk(document);
  return JSON.stringify(out);
})()
"#;

/// Fills the script's placeholders with JSON literals.
///
/// Every substitution is a JSON-encoded literal, so a role filter containing a
/// quote cannot terminate the array and become code. The same discipline the
/// locator ladder uses, for the same reason.
fn build_script(opts: &ObserveOptions) -> String {
    let roles = match &opts.roles {
        Some(r) => json!(r).to_string(),
        None => "null".to_string(),
    };
    let scope = match opts
        .scope_selector
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => json!(s).to_string(),
        None => "null".to_string(),
    };
    SNAPSHOT_SCRIPT
        .replace("__LIMIT__", &opts.element_limit.to_string())
        .replace("__NAME_LIMIT__", &opts.name_limit().to_string())
        .replace("__TEXT_LIMIT__", &opts.text_limit.to_string())
        .replace("__INCLUDE_TEXT__", &opts.include_text.to_string())
        .replace("__ROLE_FILTER__", &roles)
        .replace("__INCLUDE_HIDDEN__", &opts.include_hidden.to_string())
        .replace("__VIEWPORT_ONLY__", &opts.viewport_only.to_string())
        .replace("__SCOPE_SELECTOR__", &scope)
}

impl CdpClient {
    /// Creates (or reuses) a dedicated isolated execution context by `world_name`
    /// on the main frame, caching its `executionContextId` across steps on the same document.
    pub async fn resolve_named_isolated_context_id(&self, world_name: &str) -> Option<i64> {
        if let Some(cached) = self.cached_isolated_world(world_name).await {
            return Some(cached);
        }
        let tree = self.send("Page.getFrameTree", json!({})).await.ok()?;
        let frame_id = tree
            .get("frameTree")
            .and_then(|ft| ft.get("frame"))
            .and_then(|f| f.get("id"))
            .and_then(Value::as_str)?;
        let created = self
            .send(
                "Page.createIsolatedWorld",
                json!({
                    "frameId": frame_id,
                    "worldName": world_name,
                    "grantUniveralAccess": false,
                }),
            )
            .await
            .ok()?;
        let id = created.get("executionContextId").and_then(Value::as_i64)?;
        self.set_cached_isolated_world(world_name, Some(id)).await;
        Some(id)
    }

    /// Creates (or reuses) a dedicated isolated execution context on the main
    /// frame so DOM observation and extraction do not pollute `MainWorld`
    /// globals or trigger page-world `window` traps. Returns `None` when the
    /// target does not implement `Page.getFrameTree` (e.g. lightweight unit mocks).
    pub async fn resolve_isolated_context_id(&self) -> Option<i64> {
        self.resolve_named_isolated_context_id("hollow-observe")
            .await
    }

    /// Evaluates a JavaScript expression inside the isolated observation world
    /// (falling back to `Runtime.evaluate` only when isolated worlds are unsupported).
    pub async fn evaluate_isolated(&self, expression: &str) -> CdpResult<crate::types::EvalResult> {
        let mut ctx_id = self.resolve_isolated_context_id().await;
        let make_params = |cid: Option<i64>| {
            let mut p = json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true,
            });
            if let Some(id) = cid {
                p["contextId"] = json!(id);
            }
            p
        };
        let out = match self.send("Runtime.evaluate", make_params(ctx_id)).await {
            Ok(v) => v,
            Err(CdpError::Protocol { .. }) if ctx_id.is_some() => {
                self.set_cached_isolated_world("hollow-observe", None).await;
                ctx_id = self.resolve_isolated_context_id().await;
                self.send("Runtime.evaluate", make_params(ctx_id)).await?
            }
            Err(e) => return Err(e),
        };
        if let Some(details) = out.get("exceptionDetails") {
            let text = details
                .get("exception")
                .and_then(|e| e.get("description"))
                .and_then(Value::as_str)
                .or_else(|| details.get("text").and_then(Value::as_str))
                .unwrap_or("isolated evaluation threw")
                .to_string();
            return Err(CdpError::Protocol {
                method: "Runtime.evaluate(isolated)".into(),
                message: text,
                code: crate::error::Code(None),
                data: None,
            });
        }
        let result = out.get("result").ok_or_else(|| CdpError::Protocol {
            method: "Runtime.evaluate(isolated)".into(),
            message: "no result in response".into(),
            code: crate::error::Code(None),
            data: None,
        })?;
        Ok(serde_json::from_value(result.clone())?)
    }

    /// Collects current values of credential/card fields on the page (and
    /// same-origin iframes) of length >= [`MIN_SCRUB_LEN`] so callers can
    /// scrub them from outgoing outputs.
    pub async fn sensitive_field_values(&self) -> Vec<String> {
        let out = match self.evaluate_isolated(SENSITIVE_VALUES_SCRIPT).await {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        };
        let raw = out.value.as_ref().and_then(Value::as_str).unwrap_or("[]");
        let mut vals: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
        vals.retain(|v| v.chars().count() >= MIN_SCRUB_LEN);
        vals.sort();
        vals.dedup();
        vals
    }

    /// Reads the page and returns a snapshot plus the refs that go with it.
    ///
    /// Executes in an isolated world when supported by the target so
    /// `window.__hollowRefs` never touches the page's `MainWorld` global object.
    pub async fn observe(&self, opts: &ObserveOptions) -> CdpResult<(PageSnapshot, RefTable)> {
        let script = build_script(opts);
        let mut ctx_id = self.resolve_isolated_context_id().await;
        let make_params = |cid: Option<i64>| {
            let mut p = json!({
                "expression": &script,
                "returnByValue": true,
                "awaitPromise": true,
            });
            if let Some(id) = cid {
                p["contextId"] = json!(id);
            }
            p
        };
        let out = match self.send("Runtime.evaluate", make_params(ctx_id)).await {
            Ok(v) => v,
            Err(CdpError::Protocol { .. }) if ctx_id.is_some() => {
                self.set_cached_isolated_world("hollow-observe", None).await;
                ctx_id = self.resolve_isolated_context_id().await;
                self.send("Runtime.evaluate", make_params(ctx_id)).await?
            }
            Err(e) => return Err(e),
        };

        if let Some(details) = out.get("exceptionDetails") {
            return Err(CdpError::Protocol {
                method: "Runtime.evaluate(observe)".into(),
                message: details
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("the page threw while being observed")
                    .to_string(),
                code: crate::error::Code(None),
                data: None,
            });
        }

        let raw = out
            .get("result")
            .and_then(|r| r.get("value"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| CdpError::Protocol {
                method: "Runtime.evaluate(observe)".into(),
                message: "no value in response".into(),
                code: crate::error::Code(None),
                data: None,
            })?;

        let parsed: Value = serde_json::from_str(raw).map_err(|e| CdpError::Protocol {
            method: "Runtime.evaluate(observe)".into(),
            message: format!("probe returned malformed JSON: {e}"),
            code: crate::error::Code(None),
            data: None,
        })?;

        let count = parsed["elements"].as_array().map(|a| a.len()).unwrap_or(0);
        let handles = self.fetch_handles(count, ctx_id).await?;

        let mut elements = Vec::new();
        let mut table = RefTable {
            url: parsed["url"].as_str().unwrap_or_default().to_string(),
            built: Some(Instant::now()),
            object_group: if count > 0 { Some("hollow-refs") } else { None },
            ..Default::default()
        };

        if let Some(list) = parsed["elements"].as_array().cloned() {
            for (i, e) in list.into_iter().enumerate() {
                let id = format!("e{}", i + 1);
                if let Some(object_id) = handles.get(&i) {
                    table.handles.insert(
                        id.clone(),
                        Handle {
                            object_id: object_id.clone(),
                            fingerprint: e["fingerprint"].as_str().unwrap_or_default().to_string(),
                        },
                    );
                }
                elements.push(Ref {
                    id,
                    role: e["role"].as_str().unwrap_or("generic").to_string(),
                    name: e["name"].as_str().unwrap_or_default().to_string(),
                    tag: e["tag"].as_str().unwrap_or_default().to_string(),
                    dom_id: e["domId"].as_str().map(str::to_string),
                    classes: e["classes"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|c| c.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    input_type: e["inputType"].as_str().map(str::to_string),
                    value: e["value"].as_str().map(str::to_string),
                    sensitive: e["sensitive"].as_str().map(str::to_string),
                    checked: e["checked"].as_bool(),
                    disabled: e["disabled"].as_bool(),
                    expanded: e["expanded"].as_bool(),
                    selected: e["selected"].as_bool(),
                    in_viewport: e["inViewport"].as_bool().unwrap_or(false),
                });
            }
        }

        let omitted_elements = parsed["omittedElements"].as_u64().unwrap_or(0) as usize;
        let omitted_text = parsed["omittedText"].as_u64().unwrap_or(0) as usize;

        let snapshot = PageSnapshot {
            url: parsed["url"].as_str().unwrap_or_default().to_string(),
            title: parsed["title"].as_str().unwrap_or_default().to_string(),
            text: parsed["text"].as_str().unwrap_or_default().to_string(),
            elements,
            truncated: omitted_elements > 0 || omitted_text > 0,
            omitted_elements,
            omitted_text,
            dialog: None,
        };
        Ok((snapshot, table))
    }

    /// Pulls the object ids for the stashed node array.
    async fn fetch_handles(
        &self,
        count: usize,
        ctx_id: Option<i64>,
    ) -> CdpResult<HashMap<usize, String>> {
        let mut out = HashMap::new();
        let with_ctx = |mut p: Value| {
            if let Some(id) = ctx_id {
                p["contextId"] = json!(id);
            }
            p
        };
        if count == 0 {
            let _ = self
                .send(
                    "Runtime.evaluate",
                    with_ctx(json!({
                        "expression": "delete window.__hollowRefs;",
                        "returnByValue": true
                    })),
                )
                .await;
            return Ok(out);
        }

        let arr = self
            .send(
                "Runtime.evaluate",
                with_ctx(json!({
                    "expression": "(() => { const r = window.__hollowRefs; delete window.__hollowRefs; return r; })()",
                    "objectGroup": "hollow-refs",
                    "returnByValue": false,
                })),
            )
            .await?;

        let Some(array_id) = arr
            .get("result")
            .and_then(|r| r.get("objectId"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
        else {
            tracing::debug!("no handle array; refs will not be actionable");
            return Ok(out);
        };

        let props = self
            .send(
                "Runtime.getProperties",
                json!({ "objectId": array_id, "ownProperties": true }),
            )
            .await?;

        if let Some(list) = props.get("result").and_then(|r| r.as_array()) {
            for p in list {
                let Some(idx) = p
                    .get("name")
                    .and_then(|n| n.as_str())
                    .and_then(|n| n.parse::<usize>().ok())
                else {
                    continue;
                };
                if let Some(id) = p
                    .get("value")
                    .and_then(|v| v.get("objectId"))
                    .and_then(|v| v.as_str())
                {
                    out.insert(idx, id.to_string());
                }
            }
        }

        let _ = self
            .send("Runtime.releaseObject", json!({ "objectId": array_id }))
            .await;

        Ok(out)
    }

    /// Checks whether a ref's node is still the node that was described.
    async fn verify_ref(&self, handle: &Handle) -> bool {
        if handle.fingerprint.is_empty() {
            return true;
        }
        let now: Option<String> = self
            .call_on_ref_raw(
                &handle.object_id,
                // The same fingerprint the snapshot recorded, plus the one check
                // that actually matters: `isConnected`. A replaced node's handle
                // stays alive in the renderer and still reports its tag, id and
                // text, so a fingerprint alone would happily match a node that
                // is no longer in the document - and the act would be attempted
                // at the coordinates of something that is not on the page.
                r#"function(){
                     if (!this || !this.isConnected) return null;
                     const tag = (this.tagName || '').toLowerCase();
                     const id = (this.getAttribute && this.getAttribute('id')) || '';
                     const nm = (this.getAttribute && this.getAttribute('name')) || '';
                     const isField = tag === 'input' || tag === 'textarea' || tag === 'select';
                     const text = isField ? '' : (this.innerText || '').trim().slice(0, 40);
                     return tag + '|' + id + '|' + nm + '|' + text;
                   }"#,
                &[],
            )
            .await
            .ok()
            .and_then(|v| v.as_str().map(str::to_string));

        // A detached or dead handle reads as null; that is a stale ref, not a
        // match.
        matches!(now.as_deref(), Some(fp) if fp == handle.fingerprint)
    }

    /// Calls a function on a ref, verifying it is still the same element.
    ///
    /// The fingerprint check is what makes a stale ref safe. Without it, a
    /// re-render that reused the same slot would act on whatever now occupies
    /// that position, and the model would be told it had clicked the thing it
    /// asked for.
    pub async fn call_on_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
        function: &str,
        args: &[Value],
    ) -> std::result::Result<Value, RefError> {
        let handle = table.handles.get(ref_id).ok_or_else(|| RefError::Unknown {
            ref_id: ref_id.to_string(),
        })?;

        if !self.verify_ref(handle).await {
            return Err(RefError::Stale {
                ref_id: ref_id.to_string(),
            });
        }

        self.call_on_ref_raw(&handle.object_id, function, args)
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })
    }

    async fn call_on_ref_raw(
        &self,
        object_id: &str,
        function: &str,
        args: &[Value],
    ) -> CdpResult<Value> {
        let out = self
            .send(
                "Runtime.callFunctionOn",
                json!({
                    "objectId": object_id,
                    "functionDeclaration": function,
                    "arguments": args,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;

        if let Some(details) = out.get("exceptionDetails") {
            return Err(CdpError::Protocol {
                method: "Runtime.callFunctionOn".into(),
                message: details
                    .get("text")
                    .and_then(|t| t.as_str())
                    .unwrap_or("the page threw")
                    .to_string(),
                code: crate::error::Code(None),
                data: None,
            });
        }

        Ok(out
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    /// Clicks an element by ref, as a person would: at its centre, through the
    /// engine's hit-testing.
    ///
    /// Not `.click()` from script. A scripted click reaches the handler
    /// regardless of what is on top, so an overlay that would swallow a real
    /// click reports success here - which is precisely the case an agent needs
    /// to be told about.
    pub async fn click_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
    ) -> std::result::Result<Value, RefError> {
        let handle = table.handles.get(ref_id).ok_or_else(|| RefError::Unknown {
            ref_id: ref_id.to_string(),
        })?;

        if !self.verify_ref(handle).await {
            return Err(RefError::Stale {
                ref_id: ref_id.to_string(),
            });
        }

        let box_info = self
            .call_on_ref_raw(
                &handle.object_id,
                r#"function(){
                     if (!this) return null;
                     this.scrollIntoView({block:'center'});
                     const r = this.getBoundingClientRect();
                     return {x: r.left + r.width/2, y: r.top + r.height/2, w: r.width, h: r.height};
                   }"#,
                &[],
            )
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })?;

        // A zero-size element cannot receive a real click, and a click that
        // silently does nothing is worse than being told the target is not
        // there.
        if box_info["w"].as_f64().unwrap_or(0.0) == 0.0
            || box_info["h"].as_f64().unwrap_or(0.0) == 0.0
        {
            return Err(RefError::Failed {
                ref_id: ref_id.to_string(),
            });
        }

        let x = box_info["x"].as_f64().unwrap_or(0.0);
        let y = box_info["y"].as_f64().unwrap_or(0.0);

        for phase in ["mouseMoved", "mousePressed", "mouseReleased"] {
            self.send(
                "Input.dispatchMouseEvent",
                json!({
                    "type": phase, "x": x, "y": y,
                    "button": "left", "clickCount": 1,
                }),
            )
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })?;
        }
        Ok(json!({ "x": x, "y": y }))
    }

    /// Sets a ref's value and fires the events a form expects.
    pub async fn fill_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
        value: &str,
    ) -> std::result::Result<(), RefError> {
        // Select-then-insert rather than assign-then-insert: setting `.value`
        // first and then inserting would append, because the caret is still
        // inside the field.
        self.call_on_ref(
            table,
            ref_id,
            r#"function(){
                 if (!this) return false;
                 this.focus();
                 if (typeof this.select === 'function') this.select();
                 return true;
               }"#,
            &[],
        )
        .await?;

        // Through the input path rather than `.value =`, so keydown handlers,
        // validation and IME composition all see a realistic edit.
        self.send("Input.insertText", json!({ "text": value }))
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })?;

        // A framework that tracks its own model may only react to `input`, and
        // a native caret write does not always produce one.
        let handle = table.handles.get(ref_id).expect("checked by call_on_ref");
        self.call_on_ref_raw(
            &handle.object_id,
            r#"function(){
                 this.dispatchEvent(new Event('input',  {bubbles: true}));
                 this.dispatchEvent(new Event('change', {bubbles: true}));
                 return true;
               }"#,
            &[],
        )
        .await
        .map_err(|_| RefError::Failed {
            ref_id: ref_id.to_string(),
        })?;

        Ok(())
    }

    /// Clicks an element by ref with optional profile-seeded Bezier pointer
    /// kinematics and safe inner-quad landing jitter.
    pub async fn click_ref_with_realism(
        &self,
        table: &RefTable,
        ref_id: &str,
        realism: InputRealism,
        modifier: Option<&str>,
    ) -> std::result::Result<Value, RefError> {
        let handle = table.handles.get(ref_id).ok_or_else(|| RefError::Unknown {
            ref_id: ref_id.to_string(),
        })?;
        if !self.verify_ref(handle).await {
            return Err(RefError::Stale {
                ref_id: ref_id.to_string(),
            });
        }

        let box_info = self
            .call_on_ref_raw(
                &handle.object_id,
                r#"function(){
                     if (!this) return null;
                     this.scrollIntoView({block:'center'});
                     const r = this.getBoundingClientRect();
                     return {x: r.left + r.width/2, y: r.top + r.height/2, w: r.width, h: r.height};
                   }"#,
                &[],
            )
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })?;

        let w = box_info["w"].as_f64().unwrap_or(0.0);
        let h = box_info["h"].as_f64().unwrap_or(0.0);
        if w == 0.0 || h == 0.0 {
            return Err(RefError::Failed {
                ref_id: ref_id.to_string(),
            });
        }
        let cx = box_info["x"].as_f64().unwrap_or(0.0);
        let cy = box_info["y"].as_f64().unwrap_or(0.0);

        let modifiers = match modifier {
            Some("shift") => 8,
            Some("alt") => 1,
            Some("meta") => 4,
            Some("control") | Some("ctrl") => 2,
            _ => 0,
        };

        let ((tx, ty), press_dwell_ms) = match realism {
            InputRealism::Instant => ((cx, cy), 0u64),
            InputRealism::NaturalSeeded { seed } => {
                let (target_x, target_y) = crate::input::target_inner_point(cx, cy, w, h, seed);
                let mut rng = seed ^ 0x9e37_79b9_7f4a_7c15;
                rng = rng
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let ox = (((rng >> 32) as f64) / (u32::MAX as f64) - 0.5) * 90.0;
                rng = rng
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let oy = (((rng >> 32) as f64) / (u32::MAX as f64) - 0.5) * 70.0;
                let start_x = (target_x - 110.0 + ox).max(4.0);
                let start_y = (target_y - 75.0 + oy).max(4.0);
                let trajectory = crate::input::cubic_bezier_trajectory(
                    (start_x, start_y),
                    (target_x, target_y),
                    seed,
                );
                for pt in trajectory {
                    let _ = self
                        .send(
                            "Input.dispatchMouseEvent",
                            json!({
                                "type": "mouseMoved",
                                "x": pt.x,
                                "y": pt.y,
                                "button": "none",
                                "modifiers": modifiers,
                            }),
                        )
                        .await;
                    tokio::time::sleep(Duration::from_millis(pt.delay_ms)).await;
                }
                ((target_x, target_y), crate::input::click_dwell_ms(seed))
            }
        };

        if matches!(realism, InputRealism::Instant) {
            self.send(
                "Input.dispatchMouseEvent",
                json!({
                    "type": "mouseMoved",
                    "x": tx,
                    "y": ty,
                    "button": "left",
                    "clickCount": 1,
                    "modifiers": modifiers,
                }),
            )
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })?;
        }
        self.send(
            "Input.dispatchMouseEvent",
            json!({
                "type": "mousePressed",
                "x": tx,
                "y": ty,
                "button": "left",
                "clickCount": 1,
                "modifiers": modifiers,
            }),
        )
        .await
        .map_err(|_| RefError::Failed {
            ref_id: ref_id.to_string(),
        })?;
        if press_dwell_ms > 0 {
            tokio::time::sleep(Duration::from_millis(press_dwell_ms)).await;
        }
        self.send(
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseReleased",
                "x": tx,
                "y": ty,
                "button": "left",
                "clickCount": 1,
                "modifiers": modifiers,
            }),
        )
        .await
        .map_err(|_| RefError::Failed {
            ref_id: ref_id.to_string(),
        })?;
        Ok(json!({ "x": tx, "y": ty }))
    }

    /// Fills a ref with optional natural per-keystroke cadence.
    pub async fn fill_ref_with_realism(
        &self,
        table: &RefTable,
        ref_id: &str,
        value: &str,
        realism: InputRealism,
    ) -> std::result::Result<(), RefError> {
        match realism {
            InputRealism::Instant => self.fill_ref(table, ref_id, value).await,
            InputRealism::NaturalSeeded { seed } => {
                self.call_on_ref(
                    table,
                    ref_id,
                    r#"function(){
                         if (!this) return false;
                         this.focus();
                         if (typeof this.select === 'function') this.select();
                         return true;
                       }"#,
                    &[],
                )
                .await?;
                if value.is_empty() {
                    self.send("Input.insertText", json!({ "text": "" }))
                        .await
                        .map_err(|_| RefError::Failed {
                            ref_id: ref_id.to_string(),
                        })?;
                } else {
                    let mut rng = seed ^ 0x517c_c1b7_2722_0a95;
                    let mut prev_ch: Option<char> = None;
                    let chars: Vec<char> = value.chars().collect();
                    let mut idx = 0;
                    while idx < chars.len() {
                        // Type the opening characters 1-by-1 at natural digraph cadence,
                        // then stream long tails in small 4-char bursts so 100+ char URLs
                        // or paragraphs don't stall for several seconds.
                        let chunk_len = if idx < 18 {
                            1
                        } else {
                            4.min(chars.len() - idx)
                        };
                        let chunk: String = chars[idx..idx + chunk_len].iter().collect();
                        let last_ch = chars[idx + chunk_len - 1];
                        self.send("Input.insertText", json!({ "text": chunk }))
                            .await
                            .map_err(|_| RefError::Failed {
                                ref_id: ref_id.to_string(),
                            })?;
                        rng = rng
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        let delay_ms = crate::input::keystroke_cadence_ms(rng, last_ch, prev_ch);
                        prev_ch = Some(last_ch);
                        idx += chunk_len;
                        if idx < chars.len() {
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        }
                    }
                }
                let handle = table.handles.get(ref_id).expect("checked by call_on_ref");
                self.call_on_ref_raw(
                    &handle.object_id,
                    r#"function(){
                         this.dispatchEvent(new Event('input',  {bubbles: true}));
                         this.dispatchEvent(new Event('change', {bubbles: true}));
                         return true;
                       }"#,
                    &[],
                )
                .await
                .map_err(|_| RefError::Failed {
                    ref_id: ref_id.to_string(),
                })?;
                Ok(())
            }
        }
    }

    /// Moves the pointer onto a ref's centre after scrolling it into view.
    pub async fn hover_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
    ) -> std::result::Result<Value, RefError> {
        let box_info = self
            .call_on_ref(
                table,
                ref_id,
                r#"function(){
                     if (!this) return null;
                     this.scrollIntoView({block:'center'});
                     const r = this.getBoundingClientRect();
                     return {x: r.left + r.width/2, y: r.top + r.height/2, w: r.width, h: r.height};
                   }"#,
                &[],
            )
            .await?;
        if box_info["w"].as_f64().unwrap_or(0.0) == 0.0
            || box_info["h"].as_f64().unwrap_or(0.0) == 0.0
        {
            return Err(RefError::Failed {
                ref_id: ref_id.to_string(),
            });
        }
        let x = box_info["x"].as_f64().unwrap_or(0.0);
        let y = box_info["y"].as_f64().unwrap_or(0.0);
        self.send(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": x, "y": y, "button": "none", "clickCount": 0 }),
        )
        .await
        .map_err(|_| RefError::Failed {
            ref_id: ref_id.to_string(),
        })?;
        Ok(json!({ "x": x, "y": y }))
    }

    /// Selects an `<option>` inside a `<select>` ref by visible text, label, or value.
    pub async fn select_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
        option: &str,
    ) -> std::result::Result<bool, RefError> {
        let out = self
            .call_on_ref(
                table,
                ref_id,
                r#"function(want){
                     if (!this) return false;
                     const opts = Array.from(this.options || []);
                     const hit = opts.find(o => (o.textContent || '').trim() === want
                                           || o.label === want
                                           || String(o.value) === want);
                     if (!hit) return false;
                     this.value = hit.value;
                     this.dispatchEvent(new Event('input',  {bubbles: true}));
                     this.dispatchEvent(new Event('change', {bubbles: true}));
                     return true;
                   }"#,
                &[json!({ "value": option })],
            )
            .await?;
        Ok(out.as_bool().unwrap_or(false))
    }

    /// Toggles a checkbox, switch, or radio ref.
    pub async fn toggle_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
    ) -> std::result::Result<bool, RefError> {
        let out = self
            .call_on_ref(
                table,
                ref_id,
                r#"function(){
                     if (!this) return false;
                     this.click();
                     return typeof this.checked === 'boolean' ? this.checked : true;
                   }"#,
                &[],
            )
            .await?;
        Ok(out.as_bool().unwrap_or(true))
    }

    /// Focuses `ref_id` and dispatches a real `keyDown`/`keyUp` sequence.
    pub async fn press_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
        key: &crate::input::Key,
        mods: crate::input::Modifiers,
    ) -> std::result::Result<(), RefError> {
        self.call_on_ref(
            table,
            ref_id,
            r#"function(){ if (!this) return false; this.focus(); return true; }"#,
            &[],
        )
        .await?;
        self.press(key, mods).await.map_err(|_| RefError::Failed {
            ref_id: ref_id.to_string(),
        })
    }

    /// Scrolls a specific scrollable element ref by `(dx, dy)`.
    pub async fn scroll_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
        dx: f64,
        dy: f64,
    ) -> std::result::Result<(), RefError> {
        self.call_on_ref(
            table,
            ref_id,
            r#"function(dx, dy){
                 if (!this) return false;
                 this.scrollBy(dx, dy);
                 return true;
               }"#,
            &[json!({ "value": dx }), json!({ "value": dy })],
        )
        .await?;
        Ok(())
    }

    /// Attaches local file paths to an `<input type="file">` ref via `DOM.setFileInputFiles`.
    pub async fn upload_file_ref(
        &self,
        table: &RefTable,
        ref_id: &str,
        files: &[String],
    ) -> std::result::Result<(), RefError> {
        let handle = table.handles.get(ref_id).ok_or_else(|| RefError::Unknown {
            ref_id: ref_id.to_string(),
        })?;
        if !self.verify_ref(handle).await {
            return Err(RefError::Stale {
                ref_id: ref_id.to_string(),
            });
        }
        self.send("DOM.enable", json!({}))
            .await
            .map_err(|_| RefError::Failed {
                ref_id: ref_id.to_string(),
            })?;
        self.send(
            "DOM.setFileInputFiles",
            json!({
                "objectId": handle.object_id,
                "files": files,
            }),
        )
        .await
        .map_err(|_| RefError::Failed {
            ref_id: ref_id.to_string(),
        })?;
        Ok(())
    }

    /// Reads the element's owning frame origin (`ownerDocument.location.origin`),
    /// tag, and `input` type right before late-binding a vault secret (`Decision A2`).
    pub async fn ref_input_metadata(
        &self,
        table: &RefTable,
        ref_id: &str,
    ) -> std::result::Result<RefInputMeta, RefError> {
        let out = self
            .call_on_ref(
                table,
                ref_id,
                r#"function(){
                     if (!this) return null;
                     const doc = this.ownerDocument || document;
                     const loc = (doc.defaultView && doc.defaultView.location) || location;
                     const tag = (this.tagName || '').toLowerCase();
                     const inputType = tag === 'input'
                       ? ((this.getAttribute && this.getAttribute('type')) || this.type || 'text').toLowerCase()
                       : tag;
                     return {
                       tag,
                       inputType,
                       frameOrigin: (loc && loc.origin) ? String(loc.origin) : ''
                     };
                   }"#,
                &[],
            )
            .await?;
        Ok(RefInputMeta {
            tag: out["tag"].as_str().unwrap_or_default().to_string(),
            input_type: out["inputType"].as_str().unwrap_or_default().to_string(),
            frame_origin: out["frameOrigin"].as_str().unwrap_or_default().to_string(),
        })
    }

    /// Resolves a CSS selector, human-readable label, and current non-sensitive value
    /// for a [`Ref`] so `Decision::StageFills` can project non-mutating ghost diffs.
    pub async fn ref_stage_target(
        &self,
        table: &RefTable,
        ref_id: &str,
    ) -> std::result::Result<(String, String, String), RefError> {
        let out = self
            .call_on_ref(
                table,
                ref_id,
                r#"function(){
                     if (!this || this.nodeType !== 1) return null;
                     const cssEsc = (s) => (window.CSS && CSS.escape) ? CSS.escape(s) : String(s).replace(/["\\#.:]/g, '\\$&');
                     let selector = '';
                     if (this.id) {
                       selector = '#' + cssEsc(this.id);
                     } else if (this.getAttribute('data-testid')) {
                       selector = '[data-testid="' + String(this.getAttribute('data-testid')).replace(/"/g, '\\"') + '"]';
                     } else if (this.getAttribute('name')) {
                       selector = this.tagName.toLowerCase() + '[name="' + String(this.getAttribute('name')).replace(/"/g, '\\"') + '"]';
                     } else {
                       const parts = [];
                       let cur = this;
                       for (let d = 0; cur && cur.nodeType === 1 && d < 5; d++) {
                         let seg = cur.tagName.toLowerCase();
                         if (cur.id) { seg = '#' + cssEsc(cur.id); parts.unshift(seg); break; }
                         const parent = cur.parentElement;
                         if (parent) {
                           const same = Array.from(parent.children).filter(c => c.tagName === cur.tagName);
                           if (same.length > 1) seg += ':nth-of-type(' + (same.indexOf(cur) + 1) + ')';
                         }
                         parts.unshift(seg);
                         cur = parent;
                       }
                       selector = parts.join(' > ');
                     }
                     const tag = (this.tagName || '').toLowerCase();
                     const inputType = tag === 'input' ? String(this.type || 'text').toLowerCase() : tag;
                     const sensitive = inputType === 'password';
                     const rawVal = typeof this.value === 'string' ? this.value : (this.textContent || '');
                     const label = String(
                       this.getAttribute('aria-label') ||
                       (this.labels && this.labels[0] && this.labels[0].textContent) ||
                       this.getAttribute('placeholder') ||
                       this.getAttribute('name') ||
                       this.id ||
                       tag
                     ).trim().slice(0, 80);
                     return {
                       selector,
                       label,
                       before: sensitive ? '' : String(rawVal || '').slice(0, 240)
                     };
                   }"#,
                &[],
            )
            .await?;
        let selector = out["selector"].as_str().unwrap_or_default().to_string();
        if selector.is_empty() {
            return Err(RefError::Failed {
                ref_id: ref_id.to_string(),
            });
        }
        Ok((
            selector,
            out["label"].as_str().unwrap_or_default().to_string(),
            out["before"].as_str().unwrap_or_default().to_string(),
        ))
    }

    /// Reads the viewport bounding rectangle `(x, y, width, height)` of a [`Ref`]
    /// so the isolated-world Co-Pilot halo can highlight the element before an action.
    pub async fn ref_bounding_box(
        &self,
        table: &RefTable,
        ref_id: &str,
    ) -> std::result::Result<(f64, f64, f64, f64), RefError> {
        let out = self
            .call_on_ref(
                table,
                ref_id,
                r#"function(){
                     if (!this) return null;
                     this.scrollIntoView({block:'nearest', inline:'nearest'});
                     const r = this.getBoundingClientRect();
                     return { x: r.left, y: r.top, w: r.width, h: r.height };
                   }"#,
                &[],
            )
            .await?;
        let w = out["w"].as_f64().unwrap_or(0.0);
        let h = out["h"].as_f64().unwrap_or(0.0);
        if w <= 0.0 || h <= 0.0 {
            return Err(RefError::Failed {
                ref_id: ref_id.to_string(),
            });
        }
        Ok((
            out["x"].as_f64().unwrap_or(0.0),
            out["y"].as_f64().unwrap_or(0.0),
            w,
            h,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> ObserveOptions {
        ObserveOptions::default()
    }

    #[test]
    fn the_defaults_are_a_token_budget_not_a_page_dump() {
        let o = ObserveOptions::default();
        assert!(o.element_limit <= DEFAULT_ELEMENT_LIMIT);
        assert!(o.text_limit <= DEFAULT_TEXT_LIMIT);
        assert!(o.include_text, "text is on by default");
        assert!(!o.include_hidden, "hidden elements are excluded by default");
        assert!(!o.viewport_only);
        assert!(o.scope_selector.is_none());
    }

    #[test]
    fn a_role_filter_can_replace_the_defaults() {
        let o = ObserveOptions::roles(&["button"]);
        assert_eq!(o.roles, Some(vec!["button".to_string()]));
        // Budgets still apply; narrowing the roles is not a licence to return
        // everything.
        assert_eq!(o.element_limit, DEFAULT_ELEMENT_LIMIT);
    }

    /// The script is fixed, so the only way a model influences it is through
    /// these substitutions. Every one has to be a JSON literal, or a role
    /// filter containing a quote becomes code.
    ///
    /// The property that matters is that the payload survives as *data*: the
    /// quotes have to be escaped, so the browser parses one array of strings
    /// rather than an array followed by an expression. Checking that a literal
    /// substring is absent is the wrong test, because the payload text
    /// legitimately appears inside the escaped string - what matters is that it
    /// cannot escape the literal.
    #[test]
    fn a_role_filter_cannot_escape_into_code() {
        let payload = r#"button"); alert(1); ("#;
        let o = ObserveOptions::roles(&[payload]);
        let script = build_script(&o);

        // Recover the substituted literal and parse it. If a quote had
        // terminated it early, this would not parse back to the original value.
        let line = script
            .lines()
            .find(|l| l.contains("const ROLE_FILTER = "))
            .expect("the role filter line");
        let literal = line
            .split("const ROLE_FILTER = ")
            .nth(1)
            .unwrap()
            .trim()
            .trim_end_matches(';');

        let parsed: Vec<String> = serde_json::from_str(literal).expect("valid JSON literal");
        assert_eq!(parsed, vec![payload.to_string()]);
    }

    #[test]
    fn substitutions_are_json_literals() {
        let o = ObserveOptions::roles(&[r#"button"); alert(1); ("#]);
        let script = build_script(&o);
        assert!(
            script.contains(r#"\"#),
            "the quote was not escaped, so the payload could terminate the literal"
        );
    }

    #[test]
    fn every_placeholder_is_replaced() {
        let script = build_script(&opts());
        for placeholder in [
            "__LIMIT__",
            "__NAME_LIMIT__",
            "__TEXT_LIMIT__",
            "__INCLUDE_TEXT__",
            "__ROLE_FILTER__",
            "__INCLUDE_HIDDEN__",
            "__VIEWPORT_ONLY__",
            "__SCOPE_SELECTOR__",
        ] {
            assert!(!script.contains(placeholder), "{placeholder} was left in");
        }
    }

    #[test]
    fn a_null_role_filter_is_emitted_as_null() {
        // Not an empty array: `[]` would match nothing, which is a different
        // behaviour from "no filter".
        let script = build_script(&ObserveOptions::default());
        assert!(script.contains("const ROLE_FILTER = null;"));
    }

    #[test]
    fn the_script_walks_shadow_roots() {
        let script = build_script(&opts());
        assert!(
            script.contains("n.shadowRoot"),
            "a component framework's controls would be invisible"
        );
    }

    /// The agent bar is Hollow's own, and it lives in the page it is driving.
    /// Without this skip, a model observing a page would be offered its own Run
    /// button as a control to click - which starts a second task on a profile
    /// that already has one.
    #[test]
    fn the_script_skips_hollows_own_in_page_ui() {
        let script = build_script(&opts());
        assert!(
            script.contains("data-hollow-ui"),
            "the agent bar would appear in the page it is driving"
        );
    }

    #[test]
    fn the_script_stashes_handles_in_the_same_pass() {
        let script = build_script(&opts());
        assert!(script.contains("window.__hollowRefs"));
        assert!(
            script.contains("fingerprint"),
            "refs must carry a fingerprint so staleness is detectable"
        );
    }

    /// Found against a real browser: a fingerprint built from a field's `value`
    /// goes stale the moment the agent writes to it, so the second write to any
    /// field was refused. Identity is not state.
    #[test]
    fn a_fingerprint_ignores_a_fields_own_value() {
        let script = build_script(&opts());
        let fp = script
            .lines()
            .skip_while(|l| !l.contains("const fingerprint"))
            .take(8)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !fp.contains("n.value"),
            "the value leaked into the fingerprint"
        );
        assert!(fp.contains("isField"), "fields are handled explicitly");
    }

    /// Also found against a real browser: a replaced node's `objectId` stays
    /// alive and still reports its tag, id and text, so a fingerprint match
    /// alone would send the act at the coordinates of a detached element.
    #[test]
    fn verification_requires_the_node_to_still_be_connected() {
        let body = include_str!("page.rs");
        assert!(
            body.contains("isConnected"),
            "staleness must be judged by connectedness, not identity alone"
        );
    }

    /// A model that cannot tell a truncated page from a short one will conclude
    /// the thing it was looking for does not exist.
    #[test]
    fn a_snapshot_reports_truncation_to_the_model() {
        let s = PageSnapshot {
            url: "u".into(),
            title: "t".into(),
            text: "x".into(),
            elements: vec![],
            truncated: true,
            omitted_elements: 40,
            omitted_text: 900,
            dialog: None,
        };
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains("\"truncated\":true"));
        assert!(j.contains("\"omitted_elements\":40"));
    }

    #[test]
    fn a_fresh_ref_table_is_empty_and_valid() {
        let t = RefTable {
            url: "https://example.com".into(),
            built: Some(Instant::now()),
            ..Default::default()
        };
        assert!(t.is_empty());
        assert!(t.is_valid_for("https://example.com"));
        assert!(
            !t.is_valid_for("https://other.com"),
            "a URL change invalidates"
        );
        assert!(!t.is_older_than(Duration::from_secs(60)));
    }

    #[test]
    fn an_unbuilt_table_counts_as_stale() {
        // A table with no build time is not "recently observed"; treating the
        // unknown as fresh would hand out refs that were never collected.
        let t = RefTable::default();
        assert!(t.is_older_than(Duration::from_secs(1)));
    }

    #[test]
    fn ref_ids_sort_numerically_not_lexically() {
        let t = RefTable {
            handles: [9, 10, 2]
                .into_iter()
                .map(|n| {
                    (
                        format!("e{n}"),
                        Handle {
                            object_id: format!("obj{n}"),
                            fingerprint: String::new(),
                        },
                    )
                })
                .collect(),
            url: "u".into(),
            built: Some(Instant::now()),
            ..Default::default()
        };
        assert_eq!(t.ids(), vec!["e2", "e9", "e10"]);
    }

    #[test]
    fn an_unknown_ref_is_reported_as_such() {
        let e = RefError::Unknown {
            ref_id: "e1".into(),
        };
        assert!(e.to_string().contains("observe again"));
    }

    #[test]
    fn a_ref_round_trips_through_the_wire() {
        let r = Ref {
            id: "e1".into(),
            role: "button".into(),
            name: "Sign in".into(),
            tag: "button".into(),
            dom_id: Some("submit-btn".into()),
            classes: vec!["primary".into()],
            input_type: None,
            value: None,
            sensitive: None,
            checked: None,
            disabled: Some(false),
            expanded: None,
            selected: None,
            in_viewport: true,
        };
        let j = serde_json::to_string(&r).unwrap();
        // Absent optionals are omitted, not null: a model pays for every key it
        // is shown, and "no value" is different from "empty value".
        assert!(!j.contains("\"checked\""), "{j}");
        assert!(!j.contains("\"expanded\""), "{j}");
        assert_eq!(serde_json::from_str::<Ref>(&j).unwrap(), r);
    }

    #[test]
    fn snapshot_script_redacts_sensitive_password_otp_and_card_fields() {
        let script = build_script(&opts());
        assert!(script.contains("[REDACTED]"));
        assert!(script.contains("one-time-code"));
        assert!(script.contains("cc-number"));
        assert!(script.contains("cc-csc"));
        assert!(script.contains("current-password"));
    }
}
