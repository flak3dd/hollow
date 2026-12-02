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
//! iframe that the browser runs out of process (most hosted payment fields)
//! is not reachable from this page target; it is reported in
//! [`AutofillScan::unreachable_frames`] rather than silently ignored.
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
    pub fields: Vec<ScannedField>,
    #[serde(skip)]
    context_id: i64,
}

/// What a page offers for filling.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillScan {
    pub top_origin: String,
    pub frames: Vec<ScannedFrame>,
    /// Origins of frames that could not be entered (out-of-process iframes).
    pub unreachable_frames: Vec<String>,
}

impl AutofillScan {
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
        if (/yyyy/.test(ph) || max === 7) expFormat = /mm \/ yyyy/.test(ph) ? 'MM / YYYY' : 'MM/YYYY';
        else if (/mm \/ yy/.test(ph) || max === 7) expFormat = 'MM / YY';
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

/// Focus-and-select before `Input.insertText`.
const FOCUS_SCRIPT: &str = r#"
(() => {
  const n = (globalThis.__hollowAf || [])[__INDEX__];
  if (!n || !n.isConnected) return 'gone';
  n.focus();
  try { if (typeof n.select === 'function') n.select(); } catch (e) {}
  try { if (n.setSelectionRange && n.value) n.setSelectionRange(0, n.value.length); } catch (e) {}
  return 'ok';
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

impl CdpClient {
    async fn eval_in_context(&self, context_id: i64, expression: &str) -> CdpResult<Value> {
        let out = self
            .send(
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

    /// Classifies the fillable fields in every reachable frame.
    ///
    /// `custom_keys` are extra field names to recognise (a preset's custom
    /// fields), matched against name, id and label.
    pub async fn autofill_scan(&self, custom_keys: &[String]) -> CdpResult<AutofillScan> {
        let tree = self.send("Page.getFrameTree", json!({})).await?;
        let mut frames: Vec<(String, String, bool)> = Vec::new();
        fn walk(node: &Value, top: bool, out: &mut Vec<(String, String, bool)>) {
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
                    .unwrap_or_else(|| {
                        origin_of(f.get("url").and_then(Value::as_str).unwrap_or(""))
                    });
                if !id.is_empty() {
                    out.push((id, origin, top));
                }
            }
            if let Some(children) = node.get("childFrames").and_then(Value::as_array) {
                for c in children {
                    walk(c, false, out);
                }
            }
        }
        if let Some(root) = tree.get("frameTree") {
            walk(root, true, &mut frames);
        }
        let custom_json = serde_json::to_string(custom_keys).unwrap_or_else(|_| "[]".into());
        let script = SCAN_SCRIPT.replace("__CUSTOM_KEYS__", &custom_json);
        let mut scan = AutofillScan::default();
        for (frame_id, origin, is_top) in frames {
            if is_top {
                scan.top_origin = origin.clone();
            }
            let ctx = self
                .send(
                    "Page.createIsolatedWorld",
                    json!({ "frameId": frame_id, "worldName": WORLD, "grantUniveralAccess": false }),
                )
                .await
                .ok()
                .and_then(|v| v.get("executionContextId").and_then(Value::as_i64));
            let Some(context_id) = ctx else {
                scan.unreachable_frames.push(origin);
                continue;
            };
            let raw = match self.eval_in_context(context_id, &script).await {
                Ok(v) => v,
                Err(_) => {
                    scan.unreachable_frames.push(origin);
                    continue;
                }
            };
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
                .unwrap_or(origin);
            if is_top {
                scan.top_origin = doc_origin.clone();
            }
            scan.frames.push(ScannedFrame {
                frame_id,
                origin: doc_origin,
                is_top,
                fields,
                context_id,
            });
        }
        Ok(scan)
    }

    /// Writes values into fields found by `scan`. Each write names a frame and
    /// a field index from that scan. Stops at nothing: a field that fails is
    /// reported and the rest still go in. Never submits.
    pub async fn autofill_fill(&self, scan: &AutofillScan, writes: &[FillWrite]) -> AutofillReport {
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
            let idx = w.index.to_string();
            let via_setter =
                field.tag == "select" || matches!(field.input_type.as_str(), "date" | "month");
            let res: Result<(), String> = if via_setter {
                let candidates = candidates_for(field, &w.value);
                let script = SET_SCRIPT.replace("__INDEX__", &idx).replace(
                    "__CANDIDATES__",
                    &serde_json::to_string(&candidates).unwrap_or_else(|_| "[]".into()),
                );
                match self.eval_in_context(frame.context_id, &script).await {
                    Ok(Value::String(s)) if s == "ok" => Ok(()),
                    Ok(Value::String(s)) if s == "nomatch" => Err("no matching option".into()),
                    Ok(_) => Err("field gone".into()),
                    Err(_) => Err("script failed".into()),
                }
            } else {
                let focus = FOCUS_SCRIPT.replace("__INDEX__", &idx);
                match self.eval_in_context(frame.context_id, &focus).await {
                    Ok(Value::String(s)) if s == "ok" => {
                        match self
                            .send("Input.insertText", json!({ "text": w.value }))
                            .await
                        {
                            Ok(_) => {
                                let settle = SETTLE_SCRIPT.replace("__INDEX__", &idx);
                                match self.eval_in_context(frame.context_id, &settle).await {
                                    Ok(Value::String(s)) if s == "ok" => Ok(()),
                                    _ => Err("value did not stick".into()),
                                }
                            }
                            Err(_) => Err("input failed".into()),
                        }
                    }
                    _ => Err("field gone".into()),
                }
            };
            match res {
                Ok(()) => report.filled.push(w.kind.clone()),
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
    fn origins_are_scheme_and_host() {
        assert_eq!(
            origin_of("https://a.example:8443/x?y"),
            "https://a.example:8443"
        );
    }
}
