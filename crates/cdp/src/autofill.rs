//! App-side form autofill: classify a page's form fields and write values into
//! them, in every reachable frame, without the values passing through a model.
//!
//! # Shape
//!
//! [`CdpClient::autofill_scan`] runs a fixed classification script in a
//! dedicated isolated world in each frame and returns *what* fields exist
//! (`cc-number`, `email`, `custom:loyalty_id`, ...) - never their values. The
//! caller decides which frames it is willing to write into and what values go
//! where, then [`CdpClient::autofill_fill`] writes them:
//!
//! * text-like inputs are focused and selected in the isolated world, and the
//!   value goes in through `Input.insertText`, so the page sees trusted input
//!   events exactly as from a keyboard (masking libraries and frameworks that
//!   ignore synthetic `.value` writes still update);
//! * `<select>`s and `type=date|month` inputs are set through the native value
//!   setter, with `input` and `change` dispatched.
//!
//! Nothing here submits a form, presses Enter or clicks anything.
//!
//! # Frames
//!
//! Same-process frames (the top document and any same-origin or same-process
//! iframes) are reachable through `Page.createIsolatedWorld`. A cross-origin
//! iframe that the browser runs out of process (hosted payment fields such
//! as Stripe Elements, Braintree Hosted Fields, Adyen secured fields) is
//! reached by switching on `Target.setAutoAttach` (flattened) for the length
//! of a scan and fill, and scanning each frame target through its own
//! session and isolated world. Such widgets often ignore script-set values,
//! so text goes in as trusted input into the focused field: a trusted click
//! focuses it when the frame will not take focus from script, the value is
//! read back, and keystrokes are typed one by one when an insert did not
//! take. The caller releases the attachment with
//! [`CdpClient::autofill_release`]. Frames that still cannot be entered are
//! reported in [`AutofillScan::unreachable_frames`]. Which frames may be
//! written into is the caller's decision, per frame origin.
//!
//! # Classification
//!
//! The `autocomplete` attribute is authoritative when present. Otherwise the
//! field's `name`, `id`, label, `aria-label` and `placeholder` are matched
//! against a small, conservative set of patterns. Password, hidden, disabled
//! and read-only fields are never candidates.

use crate::client::CdpClient;
use crate::error::{CdpError, Result as CdpResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// One classified field. No value - only whether it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedField {
    /// Index within the frame's candidate list.
    pub index: usize,
    /// Canonical kind: an autocomplete token (`cc-number`, `given-name`,
    /// `address-line1`, ...) or `custom:<key>`.
    pub kind: String,
    /// `billing`, `shipping` or empty: the address section the field belongs to.
    pub section: String,
    /// `input`, `select` or `textarea`.
    pub tag: String,
    /// Input type (`text`, `tel`, `date`, ...).
    pub input_type: String,
    /// A short human label for reports (never the value).
    pub label: String,
    /// True when the field already holds a value.
    pub has_value: bool,
    /// For a single expiry field: the format the field appears to expect.
    #[serde(default)]
    pub exp_format: String,
    /// The `maxlength` attribute, 0 when absent.
    #[serde(default)]
    pub max_length: i64,
    /// The page's placeholder text, lowercased and cut short (a format hint
    /// such as `dd/mm/yyyy`; never a value).
    #[serde(default)]
    pub placeholder: String,
}

/// The fields of one frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedFrame {
    pub frame_id: String,
    /// `scheme://host[:port]` of the frame's document.
    pub origin: String,
    pub is_top: bool,
    /// True for a cross-origin iframe the browser runs in its own process
    /// (Stripe, Braintree and Adyen card fields), reached by attaching to it.
    #[serde(default)]
    pub out_of_process: bool,
    pub fields: Vec<ScannedField>,
    #[serde(skip)]
    context_id: i64,
    /// The flattened session the frame is reached through, if not this page's.
    #[serde(skip)]
    session_id: Option<String>,
}

/// What a page offers for filling.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillScan {
    pub top_origin: String,
    pub frames: Vec<ScannedFrame>,
    /// Origins of frames that could not be entered at all.
    pub unreachable_frames: Vec<String>,
    /// Frame targets attached for this scan; see [`CdpClient::autofill_release`].
    #[serde(skip)]
    sessions: Vec<ChildSession>,
}

impl AutofillScan {
    /// A scan put together by hand (tests, or a caller replaying one).
    pub fn new(
        top_origin: String,
        frames: Vec<ScannedFrame>,
        unreachable_frames: Vec<String>,
    ) -> Self {
        Self {
            top_origin,
            frames,
            unreachable_frames,
            sessions: Vec::new(),
        }
    }

    pub fn kinds(&self) -> Vec<&str> {
        self.frames
            .iter()
            .flat_map(|f| f.fields.iter().map(|x| x.kind.as_str()))
            .collect()
    }

    pub fn has_kind(&self, pred: impl Fn(&str) -> bool) -> bool {
        self.kinds().into_iter().any(pred)
    }
}

/// One write: which field, what value. Values are only ever held here, in
/// the app, on their way into the page.
#[derive(Clone)]
pub struct FillWrite {
    pub frame_id: String,
    pub index: usize,
    pub kind: String,
    pub value: String,
}

impl std::fmt::Debug for FillWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "FillWrite({} #{} {})",
            self.frame_id, self.index, self.kind
        )
    }
}

impl Drop for FillWrite {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.value.zeroize();
    }
}

/// The outcome of a fill, safe to show a model: kinds and labels only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillReport {
    /// `kind` of every field written.
    pub filled: Vec<String>,
    /// `kind: reason` for writes that failed.
    pub failed: Vec<String>,
    /// How each written field was reached, for diagnostics: `kind: how`
    /// (`script focus`, `trusted click`, plus `keystrokes` when a widget
    /// ignored the insert).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<String>,
}

/// How [`CdpClient::autofill_fill_with`] writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FillOptions {
    /// Focus out-of-process fields with a trusted click even when script
    /// focus worked (some widgets only arm on a real pointer event).
    pub force_trusted_click: bool,
}

const WORLD: &str = "hollow-autofill";

/// Classification script. Stores the candidate nodes on the isolated world's
/// own global (invisible to the page) and returns their descriptions.
const SCAN_SCRIPT: &str = r#"
(() => {
  const CUSTOM = __CUSTOM_KEYS__;
  const norm = (s) => String(s || '').toLowerCase().replace(/[\s_\-.:\[\]()*]+/g, '');
  const attr = (n, k) => ((n.getAttribute && n.getAttribute(k)) || '');
  const labelOf = (n) => {
    let t = '';
    try { if (n.labels && n.labels.length) t = Array.from(n.labels).map((l) => l.innerText || '').join(' '); } catch (e) {}
    if (!t) {
      const lb = attr(n, 'aria-labelledby');
      if (lb) t = lb.split(/\s+/).map((id) => { const el = document.getElementById(id); return el ? (el.innerText || '') : ''; }).join(' ');
    }
    if (!t) {
      const p = n.closest && n.closest('label');
      if (p) t = p.innerText || '';
    }
    return t.trim();
  };
  const visible = (n) => {
    const r = n.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return false;
    const st = window.getComputedStyle(n);
    return !(st.visibility === 'hidden' || st.display === 'none');
  };
  const AC_KINDS = new Set(['cc-number','cc-exp','cc-exp-month','cc-exp-year','cc-csc','cc-name','cc-given-name','cc-family-name',
    'name','given-name','additional-name','family-name','email','tel','tel-national','organization',
    'street-address','address-line1','address-line2','address-level2','address-level1','postal-code','country','country-name',
    'bday','bday-day','bday-month','bday-year']);
  const fromAutocomplete = (n) => {
    const toks = attr(n, 'autocomplete').toLowerCase().split(/\s+/).filter(Boolean);
    let section = '';
    if (toks.includes('billing')) section = 'billing';
    if (toks.includes('shipping')) section = 'shipping';
    for (const t of toks) if (AC_KINDS.has(t)) return { kind: t === 'tel-national' ? 'tel' : t, section };
    return { kind: null, section };
  };
  const RULES = [
    ['cc-number', /cardnumber|ccnumber|ccnum|creditcardnumber|cardno|debitcardnumber|^pan$/],
    ['cc-csc', /cvc|cvv|cvn|csc|securitycode|cardcode|cardverification/],
    ['cc-exp-month', /(exp|expiry|expiration|card|cc).*(month|mm$)|^(mm|month)$/],
    ['cc-exp-year', /(exp|expiry|expiration|card|cc).*(year|yy$|yyyy$)|^(yy|yyyy|year)$/],
    ['cc-exp', /^(exp|expiry|expiration|expirydate|expirationdate|ccexp|cardexpiry|cardexpiration|validthru|mmyy|mm\/yy)$|expir|mmyy/],
    ['cc-name', /nameoncard|cardholder|ccname|holdername|cardname/],
    ['bday', /birthdate|dateofbirth|^dob$|birthday|dob/],
    ['email', /email|e-mail/],
    ['tel', /phone|mobile|telephone|^tel$|phonenumber/],
    ['given-name', /firstname|givenname|^fname$|forename/],
    ['family-name', /lastname|surname|familyname|^lname$/],
    ['additional-name', /middlename/],
    ['organization', /company|organi[sz]ation|businessname/],
    ['address-line2', /address(line)?2|addr2|apartment|^apt|suite|^unit/],
    ['address-line1', /address(line)?1|addr1|streetaddress|^street|^address$|billingaddress$|shippingaddress$/],
    ['address-level2', /city|town|suburb|locality/],
    ['address-level1', /state|province|region|county/],
    ['postal-code', /zip|postal|postcode/],
    ['country', /country/],
    ['name', /fullname|^name$|yourname|^billingname$|^shippingname$/],
  ];
  const sectionHint = (h) => /billing/.test(h) ? 'billing' : (/shipping|delivery/.test(h) ? 'shipping' : '');
  const SKIP_TYPES = new Set(['hidden','submit','button','reset','image','checkbox','radio','file','password','range','color']);
  const out = [];
  const nodes = [];
  const visit = (root) => {
    for (const n of root.querySelectorAll('input, select, textarea, *')) {
      if (n.shadowRoot) { try { visit(n.shadowRoot); } catch (e) {} }
      const tag = (n.tagName || '').toLowerCase();
      if (tag !== 'input' && tag !== 'select' && tag !== 'textarea') continue;
      const type = tag === 'input' ? (attr(n, 'type') || 'text').toLowerCase() : tag;
      if (SKIP_TYPES.has(type)) continue;
      if (n.disabled || n.readOnly) continue;
      if (!visible(n)) continue;
      const ac = fromAutocomplete(n);
      const label = labelOf(n);
      const hintRaw = [attr(n, 'name'), attr(n, 'id'), label, attr(n, 'aria-label'), attr(n, 'placeholder'), attr(n, 'data-elements-stable-field-name')].join(' ');
      const hints = [attr(n, 'name'), attr(n, 'id'), label, attr(n, 'aria-label'), attr(n, 'placeholder'), attr(n, 'data-elements-stable-field-name')].map(norm).filter(Boolean);
      let kind = ac.kind;
      if (!kind) {
        for (const key of CUSTOM) {
          const k = norm(key);
          if (k && hints.some((h) => h === k)) { kind = 'custom:' + key; break; }
        }
      }
      if (!kind) {
        if (type === 'email') kind = 'email';
        else if (type === 'tel') kind = 'tel';
      }
      if (!kind) {
        outer: for (const [k, re] of RULES) {
          for (const h of hints) { if (re.test(h)) { kind = k; break outer; } }
        }
      }
      if (!kind) continue;
      // A date-of-birth split into parts.
      // A placeholder like DD/MM/YYYY means one field holds the whole date.
      const wholeDate = /d+[^a-z]*m+[^a-z]*y+|m+[^a-z]*d+[^a-z]*y+|y+[^a-z]*m+[^a-z]*d+/i.test(attr(n, 'placeholder'));
      if (kind === 'bday' && !wholeDate && (tag === 'select' || type !== 'date')) {
        const h = hints.join(' ');
        if (/day$|dd$/.test(h) || /\bday\b/i.test(hintRaw)) kind = 'bday-day';
        else if (/month|mm$/.test(h)) kind = 'bday-month';
        else if (/year|yyyy$|yy$/.test(h)) kind = 'bday-year';
      }
      let expFormat = '';
      if (kind === 'cc-exp' && tag === 'input' && type !== 'month') {
        const ph = (attr(n, 'placeholder') + ' ' + label).toLowerCase();
        const max = parseInt(attr(n, 'maxlength') || '0', 10);
        // The placeholder is the page's own statement of the format; the
        // length limit is only a fallback hint.
        if (/yyyy/.test(ph)) expFormat = /mm \/ yyyy/.test(ph) ? 'MM / YYYY' : 'MM/YYYY';
        else if (/mm \/ yy/.test(ph)) expFormat = 'MM / YY';
        else if (/mm\/yy/.test(ph)) expFormat = 'MM/YY';
        else if (/mmyy/.test(ph)) expFormat = 'MMYY';
        else if (max === 7) expFormat = 'MM/YYYY';
        else if (max === 4) expFormat = 'MMYY';
        else expFormat = 'MM/YY';
      }
      const section = ac.section || sectionHint(norm(hintRaw) + ' ' + norm(n.form ? (attr(n.form, 'id') + attr(n.form, 'name')) : '') + ' ' + norm((n.closest && n.closest('fieldset,section,[data-section]') || {}).id || ''));
      out.push({
        index: nodes.length,
        kind,
        section,
        tag,
        input_type: type,
        label: (label || attr(n, 'name') || attr(n, 'id') || attr(n, 'placeholder')).slice(0, 48),
        has_value: tag === 'select' ? false : !!(n.value && String(n.value).length),
        exp_format: expFormat,
        max_length: parseInt(attr(n, 'maxlength') || '0', 10) || 0,
        placeholder: attr(n, 'placeholder').toLowerCase().slice(0, 24),
      });
      nodes.push(n);
    }
  };
  try { visit(document); } catch (e) {}
  globalThis.__hollowAf = nodes;
  return JSON.stringify({ origin: location.origin, fields: out });
})()
"#;

/// Focus-and-select before trusted input. Refuses when the frame's document
/// is no longer the origin that was scanned. Reports whether the field really
/// holds focus (a cross-origin frame cannot always take focus from script)
/// and where it is, for a trusted click.
const FOCUS_SCRIPT: &str = r#"
(() => {
  const n = (globalThis.__hollowAf || [])[__INDEX__];
  if (location.origin !== __ORIGIN__) return JSON.stringify({ s: 'moved' });
  if (!n || !n.isConnected) return JSON.stringify({ s: 'gone' });
  try { n.scrollIntoView({ block: 'center', inline: 'nearest' }); } catch (e) {}
  n.focus();
  try { if (typeof n.select === 'function') n.select(); } catch (e) {}
  try { if (n.setSelectionRange && n.value) n.setSelectionRange(0, n.value.length); } catch (e) {}
  const r = n.getBoundingClientRect();
  const x = r.left + r.width / 2, y = r.top + r.height / 2;
  const at = document.elementFromPoint(x, y);
  return JSON.stringify({
    s: 'ok',
    focused: document.hasFocus() && document.activeElement === n,
    x, y,
    // Nothing of the frame's own covers the field's centre.
    hit: !!at && (at === n || n.contains(at)),
  });
})()
"#;

/// The field's current value, read back into the app (never the model) to
/// check that a trusted insert was accepted by the page's own handlers.
const VALUE_SCRIPT: &str = r#"
(() => {
  const n = (globalThis.__hollowAf || [])[__INDEX__];
  if (!n || !n.isConnected) return null;
  return String(n.value || '');
})()
"#;

/// Selects the field's contents so the next trusted input replaces them.
const SELECT_SCRIPT: &str = r#"
(() => {
  const n = (globalThis.__hollowAf || [])[__INDEX__];
  if (!n || !n.isConnected) return 'gone';
  try { if (typeof n.select === 'function') n.select(); } catch (e) {}
  return (document.hasFocus() && document.activeElement === n) ? 'focused' : 'unfocused';
})()
"#;

/// After the trusted insert: `change` and `blur`, which most validators wait for.
const SETTLE_SCRIPT: &str = r#"
(() => {
  const n = (globalThis.__hollowAf || [])[__INDEX__];
  if (!n) return 'gone';
  n.dispatchEvent(new Event('change', { bubbles: true }));
  n.blur();
  return (n.value && String(n.value).length) ? 'ok' : 'empty';
})()
"#;

/// Selects and date/month inputs: set through the native setter.
const SET_SCRIPT: &str = r#"
(() => {
  const n = (globalThis.__hollowAf || [])[__INDEX__];
  const candidates = __CANDIDATES__;
  if (location.origin !== __ORIGIN__) return 'moved';
  if (!n || !n.isConnected) return 'gone';
  const tag = (n.tagName || '').toLowerCase();
  const norm = (s) => String(s || '').trim().toLowerCase();
  if (tag === 'select') {
    let hit = -1;
    for (const c of candidates) {
      const want = norm(c);
      if (!want) continue;
      for (let i = 0; i < n.options.length; i++) {
        const o = n.options[i];
        if (norm(o.value) === want || norm(o.text) === want || norm(o.label) === want) { hit = i; break; }
      }
      if (hit >= 0) break;
    }
    if (hit < 0) return 'nomatch';
    n.selectedIndex = hit;
  } else {
    const proto = tag === 'textarea' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, 'value').set;
    setter.call(n, candidates[0]);
  }
  n.dispatchEvent(new Event('input', { bubbles: true }));
  n.dispatchEvent(new Event('change', { bubbles: true }));
  return 'ok';
})()
"#;

fn origin_of(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{host}")
}

/// Whether what the page now holds is what was typed. Card-like fields are
/// compared on their digits (widgets reformat `4242424242424242` as
/// `4242 4242 4242 4242`, an expiry as `04 / 31`); anything else only has to
/// be non-empty, since pages legitimately reformat names and phone numbers.
fn value_took(kind: &str, typed: &str, now: &str) -> bool {
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    match kind {
        "cc-number" | "cc-csc" => digits(now) == digits(typed),
        "cc-exp" => {
            let (n, t) = (digits(now), digits(typed));
            // MM/YYYY typed into an MM/YY widget keeps only what fits.
            !n.is_empty()
                && (n == t
                    || (t.len() == 6 && n.len() == 4 && n[..2] == t[..2] && n[2..] == t[4..]))
        }
        _ => !now.trim().is_empty(),
    }
}

/// A frame tree walk: `(frame_id, origin)` in document order, top first.
fn frames_of(tree: &Value) -> Vec<(String, String)> {
    fn walk(node: &Value, out: &mut Vec<(String, String)>) {
        if let Some(f) = node.get("frame") {
            let id = f
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let origin = f
                .get("securityOrigin")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "://")
                .map(str::to_string)
                .unwrap_or_else(|| origin_of(f.get("url").and_then(Value::as_str).unwrap_or("")));
            if !id.is_empty() {
                out.push((id, origin));
            }
        }
        if let Some(children) = node.get("childFrames").and_then(Value::as_array) {
            for c in children {
                walk(c, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(root) = tree.get("frameTree") {
        walk(root, &mut out);
    }
    out
}

/// An out-of-process frame target attached for the length of one scan/fill.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChildSession {
    session_id: String,
    /// The session it was attached through (`None`: this page's own).
    parent: Option<String>,
    /// The frame's id, which for a frame target is its target id.
    frame_id: String,
}

/// How long to keep listening for `Target.attachedToTarget` once
/// auto-attach is switched on; Chrome reports existing frames promptly.
const ATTACH_QUIET: std::time::Duration = std::time::Duration::from_millis(250);
const ATTACH_BUDGET: std::time::Duration = std::time::Duration::from_millis(1500);

impl CdpClient {
    async fn send_maybe(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> CdpResult<Value> {
        match session {
            Some(s) => self.send_in_session(s, method, params).await,
            None => self.send(method, params).await,
        }
    }

    async fn eval_in_context(
        &self,
        session: Option<&str>,
        context_id: i64,
        expression: &str,
    ) -> CdpResult<Value> {
        let out = self
            .send_maybe(
                session,
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "contextId": context_id,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;
        if let Some(details) = out.get("exceptionDetails") {
            let text = details
                .get("exception")
                .and_then(|e| e.get("description"))
                .and_then(Value::as_str)
                .unwrap_or("autofill script threw")
                .to_string();
            return Err(CdpError::Protocol {
                method: "Runtime.evaluate(autofill)".into(),
                message: text,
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

    /// Runs the scan script in one frame, through `session` (`None`: this
    /// page's own). `None` when the frame cannot be entered from there.
    async fn scan_frame(
        &self,
        session: Option<&str>,
        frame_id: &str,
        origin: &str,
        is_top: bool,
        script: &str,
    ) -> Option<ScannedFrame> {
        let context_id = self
            .send_maybe(
                session,
                "Page.createIsolatedWorld",
                json!({ "frameId": frame_id, "worldName": WORLD, "grantUniveralAccess": false }),
            )
            .await
            .ok()
            .and_then(|v| v.get("executionContextId").and_then(Value::as_i64))?;
        let raw = self
            .eval_in_context(session, context_id, script)
            .await
            .ok()?;
        let parsed: Value = raw
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        let fields: Vec<ScannedField> = parsed
            .get("fields")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let doc_origin = parsed
            .get("origin")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && *s != "null")
            .map(str::to_string)
            .unwrap_or_else(|| origin.to_string());
        Some(ScannedFrame {
            frame_id: frame_id.to_string(),
            origin: doc_origin,
            is_top,
            out_of_process: session.is_some(),
            fields,
            context_id,
            session_id: session.map(str::to_string),
        })
    }

    /// Switches on flattened auto-attach for `session` and collects the
    /// out-of-process iframe targets Chrome reports under it.
    async fn attach_child_frames(&self, session: Option<&str>) -> Vec<ChildSession> {
        let mut rx = self.subscribe("Target.attachedToTarget").await;
        let on = self
            .send_maybe(
                session,
                "Target.setAutoAttach",
                json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }),
            )
            .await;
        if on.is_err() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let deadline = tokio::time::Instant::now() + ATTACH_BUDGET;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                break;
            }
            let Ok(Some(ev)) = tokio::time::timeout(ATTACH_QUIET.min(left), rx.recv()).await else {
                break;
            };
            if ev.session_id.as_deref() != session {
                continue;
            }
            let p = &ev.params;
            let info = p.get("targetInfo").cloned().unwrap_or(Value::Null);
            if info.get("type").and_then(Value::as_str) != Some("iframe") {
                continue;
            }
            let (Some(sid), Some(tid)) = (
                p.get("sessionId").and_then(Value::as_str),
                info.get("targetId").and_then(Value::as_str),
            ) else {
                continue;
            };
            out.push(ChildSession {
                session_id: sid.to_string(),
                parent: session.map(str::to_string),
                frame_id: tid.to_string(),
            });
        }
        out
    }

    /// Classifies the fillable fields in every reachable frame, including
    /// out-of-process cross-origin iframes (hosted payment fields), which are
    /// attached to for the purpose. Call [`CdpClient::autofill_release`] with
    /// the scan when done with it.
    ///
    /// `custom_keys` are extra field names to recognise (a preset's custom
    /// fields), matched against name, id and label.
    pub async fn autofill_scan(&self, custom_keys: &[String]) -> CdpResult<AutofillScan> {
        let tree = self.send("Page.getFrameTree", json!({})).await?;
        let custom_json = serde_json::to_string(custom_keys).unwrap_or_else(|_| "[]".into());
        let script = SCAN_SCRIPT.replace("__CUSTOM_KEYS__", &custom_json);
        let mut scan = AutofillScan::default();
        let mut unreached: Vec<(String, String)> = Vec::new();
        for (i, (frame_id, origin)) in frames_of(&tree).into_iter().enumerate() {
            let is_top = i == 0;
            if is_top {
                scan.top_origin = origin.clone();
            }
            match self
                .scan_frame(None, &frame_id, &origin, is_top, &script)
                .await
            {
                Some(f) => {
                    if is_top {
                        scan.top_origin = f.origin.clone();
                    }
                    scan.frames.push(f);
                }
                None => unreached.push((frame_id, origin)),
            }
        }
        // Out-of-process frames: attach, then scan each frame target's own
        // tree (its root and any same-process children), one level of
        // nesting deep. Not every Chrome lists out-of-process children in
        // this page's frame tree, so this does not wait for one to be seen.
        {
            let mut queue = self.attach_child_frames(None).await;
            let mut depth_two = Vec::new();
            for child in &queue {
                depth_two.extend(self.attach_child_frames(Some(&child.session_id)).await);
            }
            queue.extend(depth_two);
            for child in &queue {
                let Ok(sub) = self
                    .send_in_session(&child.session_id, "Page.getFrameTree", json!({}))
                    .await
                else {
                    continue;
                };
                for (frame_id, origin) in frames_of(&sub) {
                    if scan.frames.iter().any(|f| f.frame_id == frame_id) {
                        continue;
                    }
                    if let Some(f) = self
                        .scan_frame(Some(&child.session_id), &frame_id, &origin, false, &script)
                        .await
                    {
                        unreached.retain(|(id, _)| *id != frame_id);
                        scan.frames.push(f);
                    }
                }
            }
            scan.sessions = queue;
        }
        scan.unreachable_frames = unreached.into_iter().map(|(_, o)| o).collect();
        scan.unreachable_frames.dedup();
        Ok(scan)
    }

    /// Detaches from the frame targets a scan attached to and switches
    /// auto-attach back off. Safe to call more than once.
    pub async fn autofill_release(&self, scan: &AutofillScan) {
        for child in scan.sessions.iter().rev() {
            let _ = self
                .send_maybe(
                    child.parent.as_deref(),
                    "Target.detachFromTarget",
                    json!({ "sessionId": child.session_id }),
                )
                .await;
        }
        if !scan.sessions.is_empty() {
            let _ = self
                .send(
                    "Target.setAutoAttach",
                    json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true }),
                )
                .await;
        }
    }

    /// A trusted click on a field inside an out-of-process frame, at its
    /// position in this page's viewport: the frame's `<iframe>` content box
    /// plus the field's position inside the frame. Gives the frame real focus,
    /// which script inside a cross-origin frame cannot always take.
    async fn click_into_frame(&self, frame: &ScannedFrame, idx: &str) -> Result<(), String> {
        let owner = self
            .send("DOM.getFrameOwner", json!({ "frameId": frame.frame_id }))
            .await
            .map_err(|_| "frame owner not found".to_string())?;
        let backend = owner
            .get("backendNodeId")
            .and_then(Value::as_i64)
            .ok_or("frame owner not found")?;
        let _ = self
            .send(
                "DOM.scrollIntoViewIfNeeded",
                json!({ "backendNodeId": backend }),
            )
            .await;
        let session = frame.session_id.as_deref();
        let focus = FOCUS_SCRIPT.replace("__INDEX__", idx).replace(
            "__ORIGIN__",
            &serde_json::to_string(&frame.origin).unwrap_or_default(),
        );
        let at: Value = self
            .eval_in_context(session, frame.context_id, &focus)
            .await
            .ok()
            .and_then(|v| v.as_str().and_then(|s| serde_json::from_str(s).ok()))
            .ok_or("field gone")?;
        let model = self
            .send("DOM.getBoxModel", json!({ "backendNodeId": backend }))
            .await
            .map_err(|_| "frame not visible".to_string())?;
        let content = model
            .get("model")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
            .ok_or("frame not visible")?;
        let ox = content.first().and_then(Value::as_f64).unwrap_or(0.0);
        let oy = content.get(1).and_then(Value::as_f64).unwrap_or(0.0);
        if !at.get("hit").and_then(Value::as_bool).unwrap_or(false) {
            return Err("something inside the frame covers the field".into());
        }
        let x = ox + at.get("x").and_then(Value::as_f64).unwrap_or(0.0);
        let y = oy + at.get("y").and_then(Value::as_f64).unwrap_or(0.0);
        // The click only goes ahead when the point is over this frame's
        // `<iframe>` in the page, so it can never land on a button or an
        // overlay instead.
        let under = self
            .send(
                "DOM.getNodeForLocation",
                json!({ "x": x.round() as i64, "y": y.round() as i64, "includeUserAgentShadowDOM": false }),
            )
            .await
            .ok()
            .and_then(|v| v.get("backendNodeId").and_then(Value::as_i64));
        if under != Some(backend) {
            return Err("the field's frame is covered at that point".into());
        }
        for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
            let mut ev = json!({ "type": kind, "x": x, "y": y, "buttons": buttons });
            if kind != "mouseMoved" {
                ev["button"] = json!("left");
                ev["clickCount"] = json!(1);
            }
            self.send("Input.dispatchMouseEvent", ev)
                .await
                .map_err(|_| "click failed".to_string())?;
        }
        Ok(())
    }

    /// Trusted text input into whatever holds focus in `session`'s target,
    /// falling back to this page's own session.
    async fn insert_text(&self, session: Option<&str>, text: &str) -> CdpResult<()> {
        match self
            .send_maybe(session, "Input.insertText", json!({ "text": text }))
            .await
        {
            Ok(_) => Ok(()),
            Err(e) if session.is_none() => Err(e),
            Err(_) => self
                .send("Input.insertText", json!({ "text": text }))
                .await
                .map(|_| ()),
        }
    }

    /// Key-by-key trusted typing, for widgets that only accept keystrokes.
    /// Clears the selection first with Backspace.
    async fn type_keys(&self, session: Option<&str>, text: &str) -> CdpResult<()> {
        let key = |t: &str, k: &str, txt: Option<&str>| {
            let mut v = json!({ "type": t, "key": k });
            if let Some(c) = txt {
                v["text"] = json!(c);
                v["unmodifiedText"] = json!(c);
            }
            if k == "Backspace" {
                v["code"] = json!("Backspace");
                v["windowsVirtualKeyCode"] = json!(8);
            }
            v
        };
        self.send_maybe(
            session,
            "Input.dispatchKeyEvent",
            key("rawKeyDown", "Backspace", None),
        )
        .await?;
        self.send_maybe(
            session,
            "Input.dispatchKeyEvent",
            key("keyUp", "Backspace", None),
        )
        .await?;
        let mut buf = [0u8; 4];
        for ch in text.chars() {
            let c = ch.encode_utf8(&mut buf);
            self.send_maybe(
                session,
                "Input.dispatchKeyEvent",
                key("keyDown", c, Some(c)),
            )
            .await?;
            self.send_maybe(session, "Input.dispatchKeyEvent", key("keyUp", c, None))
                .await?;
        }
        Ok(())
    }

    async fn read_value(
        &self,
        frame: &ScannedFrame,
        idx: &str,
    ) -> Option<zeroize::Zeroizing<String>> {
        let script = VALUE_SCRIPT.replace("__INDEX__", idx);
        match self
            .eval_in_context(frame.session_id.as_deref(), frame.context_id, &script)
            .await
        {
            Ok(Value::String(s)) => Some(zeroize::Zeroizing::new(s)),
            _ => None,
        }
    }

    /// One text-like write: focus (a trusted click when a cross-origin frame
    /// will not take focus from script), trusted insert, read back, and
    /// key-by-key typing when the widget ignored the insert.
    async fn write_text(
        &self,
        frame: &ScannedFrame,
        w: &FillWrite,
        opts: FillOptions,
    ) -> Result<String, String> {
        let idx = w.index.to_string();
        let session = frame.session_id.as_deref();
        let origin_js = serde_json::to_string(&frame.origin).unwrap_or_default();
        let focus = FOCUS_SCRIPT
            .replace("__INDEX__", &idx)
            .replace("__ORIGIN__", &origin_js);
        let state: Value = self
            .eval_in_context(session, frame.context_id, &focus)
            .await
            .ok()
            .and_then(|v| v.as_str().and_then(|s| serde_json::from_str(s).ok()))
            .ok_or("field gone")?;
        match state.get("s").and_then(Value::as_str) {
            Some("ok") => {}
            Some("moved") => return Err("frame navigated away".into()),
            _ => return Err("field gone".into()),
        }
        let focused = state
            .get("focused")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut how = String::from("script focus");
        if frame.out_of_process && (!focused || opts.force_trusted_click) {
            how = "trusted click".into();
            self.click_into_frame(frame, &idx).await?;
            let select = SELECT_SCRIPT.replace("__INDEX__", &idx);
            match self
                .eval_in_context(session, frame.context_id, &select)
                .await
            {
                Ok(Value::String(s)) if s == "focused" => {}
                _ => return Err("could not focus the field".into()),
            }
        }
        self.insert_text(session, &w.value)
            .await
            .map_err(|_| "input failed".to_string())?;
        let took = self
            .read_value(frame, &idx)
            .await
            .is_some_and(|now| value_took(&w.kind, &w.value, &now));
        if !took {
            how.push_str(" + keystrokes");
            let select = SELECT_SCRIPT.replace("__INDEX__", &idx);
            let _ = self
                .eval_in_context(session, frame.context_id, &select)
                .await;
            self.type_keys(session, &w.value)
                .await
                .map_err(|_| "typing failed".to_string())?;
            let took = self
                .read_value(frame, &idx)
                .await
                .is_some_and(|now| value_took(&w.kind, &w.value, &now));
            if !took {
                return Err("the field did not accept the value".into());
            }
        }
        let settle = SETTLE_SCRIPT.replace("__INDEX__", &idx);
        match self
            .eval_in_context(session, frame.context_id, &settle)
            .await
        {
            Ok(Value::String(s)) if s == "ok" => Ok(how),
            _ => Err("value did not stick".into()),
        }
    }

    /// Writes values into fields found by `scan`. Each write names a frame and
    /// a field index from that scan. Stops at nothing: a field that fails is
    /// reported and the rest still go in. Never submits.
    pub async fn autofill_fill(&self, scan: &AutofillScan, writes: &[FillWrite]) -> AutofillReport {
        self.autofill_fill_with(scan, writes, FillOptions::default())
            .await
    }

    /// [`CdpClient::autofill_fill`] with options.
    pub async fn autofill_fill_with(
        &self,
        scan: &AutofillScan,
        writes: &[FillWrite],
        opts: FillOptions,
    ) -> AutofillReport {
        let mut report = AutofillReport::default();
        for w in writes {
            let Some(frame) = scan.frames.iter().find(|f| f.frame_id == w.frame_id) else {
                report.failed.push(format!("{}: frame gone", w.kind));
                continue;
            };
            let Some(field) = frame.fields.iter().find(|f| f.index == w.index) else {
                report.failed.push(format!("{}: field gone", w.kind));
                continue;
            };
            let via_setter =
                field.tag == "select" || matches!(field.input_type.as_str(), "date" | "month");
            let res: Result<String, String> = if via_setter {
                let candidates = candidates_for(field, &w.value);
                let script = SET_SCRIPT
                    .replace("__INDEX__", &w.index.to_string())
                    .replace(
                        "__ORIGIN__",
                        &serde_json::to_string(&frame.origin).unwrap_or_default(),
                    )
                    .replace(
                        "__CANDIDATES__",
                        &serde_json::to_string(&candidates).unwrap_or_else(|_| "[]".into()),
                    );
                match self
                    .eval_in_context(frame.session_id.as_deref(), frame.context_id, &script)
                    .await
                {
                    Ok(Value::String(s)) if s == "ok" => Ok("value setter".into()),
                    Ok(Value::String(s)) if s == "nomatch" => Err("no matching option".into()),
                    Ok(Value::String(s)) if s == "moved" => Err("frame navigated away".into()),
                    Ok(_) => Err("field gone".into()),
                    Err(_) => Err("script failed".into()),
                }
            } else {
                self.write_text(frame, w, opts).await
            };
            match res {
                Ok(how) => {
                    report.methods.push(format!("{}: {how}", w.kind));
                    report.filled.push(w.kind.clone());
                }
                Err(e) => report.failed.push(format!("{}: {e}", w.kind)),
            }
        }
        report
    }
}

/// Option candidates for a select (or the single value for a date input).
fn candidates_for(field: &ScannedField, value: &str) -> Vec<String> {
    let v = value.trim().to_string();
    let mut out = vec![v.clone()];
    let month_names = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    match field.kind.as_str() {
        "cc-exp-month" | "bday-month" => {
            if let Ok(m) = v.parse::<usize>() {
                out.push(format!("{m:02}"));
                out.push(m.to_string());
                if (1..=12).contains(&m) {
                    let name = month_names[m - 1];
                    out.push(name.to_string());
                    out.push(name[..3].to_string());
                    out.push(format!("{m:02} - {}", &name[..3]));
                }
            }
        }
        "cc-exp-year" | "bday-year" if v.len() == 4 => {
            out.push(v[2..].to_string());
        }
        "bday-day" => {
            if let Ok(d) = v.parse::<u32>() {
                out.push(format!("{d:02}"));
                out.push(d.to_string());
            }
        }
        _ => {}
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(kind: &str) -> ScannedField {
        ScannedField {
            index: 0,
            kind: kind.into(),
            section: String::new(),
            tag: "select".into(),
            input_type: "select".into(),
            label: String::new(),
            has_value: false,
            exp_format: String::new(),
            max_length: 0,
            placeholder: String::new(),
        }
    }

    #[test]
    fn month_and_year_candidates_cover_common_option_shapes() {
        let c = candidates_for(&field("cc-exp-month"), "3");
        assert!(c.contains(&"03".to_string()) && c.contains(&"march".to_string()));
        assert!(c.contains(&"mar".to_string()));
        let y = candidates_for(&field("cc-exp-year"), "2034");
        assert_eq!(y, vec!["2034".to_string(), "34".to_string()]);
    }

    #[test]
    fn a_write_never_prints_its_value() {
        let w = FillWrite {
            frame_id: "F".into(),
            index: 2,
            kind: "cc-number".into(),
            value: "4242424242424242".into(),
        };
        assert!(!format!("{w:?}").contains("4242"));
    }

    #[test]
    fn a_reformatted_value_still_counts_as_taken() {
        assert!(value_took(
            "cc-number",
            "4242424242424242",
            "4242 4242 4242 4242"
        ));
        assert!(!value_took("cc-number", "4242424242424242", "4242 4242"));
        assert!(!value_took("cc-number", "4242424242424242", ""));
        assert!(value_took("cc-exp", "04 / 31", "04 / 31"));
        assert!(value_took("cc-exp", "04/2031", "04 / 31"));
        assert!(!value_took("cc-exp", "04/2031", "04 / 20"));
        assert!(value_took("cc-csc", "737", "737"));
        assert!(!value_took("cc-csc", "737", ""));
        assert!(value_took("given-name", "Jane", "JANE"));
    }

    #[test]
    fn origins_are_scheme_and_host() {
        assert_eq!(
            origin_of("https://a.example:8443/x?y"),
            "https://a.example:8443"
        );
    }
}
