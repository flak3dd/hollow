//! The wallet, as the API, the agent and MCP see it: saved payment cards and
//! personal-detail presets, filled into pages app-side.
//!
//! # The rule this module exists to keep
//!
//! A model never sees a card number or a CVC. It sees a card's id, label,
//! brand, last four and expiry, and a preset's name and field names. It asks
//! for a fill by id; the app opens the sealed values, finds the page's fields
//! itself ([`hollow_cdp::autofill`]) and types them in. What comes back to the
//! model is which *kinds* of field were filled, never a value.
//!
//! Four further guards back that up:
//!
//! * **Approval.** Every card fill, and every preset fill unless the person
//!   turned it off for that preset, waits for a person to approve it - showing
//!   the label, last four and the page's domain - through a single-use
//!   approval row the Mac app answers. A scoped token and an MCP client can
//!   ask, but neither can answer.
//! * **Where.** A card may be limited to domains; card fills refuse plain
//!   `http` outside loopback; values go only into the top document, frames of
//!   the same origin, known payment-field hosts or the item's own domains.
//!   The page is re-checked after approval, so an approval for one site cannot
//!   be spent on another.
//! * **Redaction.** [`Redactor`] scrubs every stored card number (in any digit
//!   grouping) - plus, after a fill, the CVC used - out of page text, element
//!   values, extract results and step outcomes before they reach a model, the
//!   task journal or an MCP client. Card fields' values are never read into
//!   snapshots in the first place (`hollow_cdp::page`).
//! * **No submit.** A fill types into fields and stops. Paying is a separate,
//!   visible action.

use hollow_cdp::{AutofillScan, CdpClient, FillWrite, PageSnapshot, ScannedField, ScannedFrame};
use hollow_core::ProfileId;
use hollow_store::{
    brand_display, domain_matches, normalize_wallet_domain, ApprovalStatus, CardSecret, CardView,
    CustomField, DetailsSecret, DetailsView, PostalAddress,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::service::Service;

// ---------------------------------------------------------------------------
// Wire DTOs
// ---------------------------------------------------------------------------

/// A postal address on the wire.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AddressInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postcode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

impl From<AddressInput> for PostalAddress {
    fn from(a: AddressInput) -> Self {
        PostalAddress {
            line1: a.line1,
            line2: a.line2,
            city: a.city,
            region: a.region,
            postcode: a.postcode,
            country: a.country,
        }
    }
}

impl From<&PostalAddress> for AddressInput {
    fn from(a: &PostalAddress) -> Self {
        AddressInput {
            line1: a.line1.clone(),
            line2: a.line2.clone(),
            city: a.city.clone(),
            region: a.region.clone(),
            postcode: a.postcode.clone(),
            country: a.country.clone(),
        }
    }
}

/// Create or update a saved card.
///
/// `number` and `cvc` are write-only. On update, an omitted `number` keeps the
/// stored one; an omitted `cvc` keeps the stored one unless `clear_cvc` is set.
#[derive(Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CardInput {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    pub exp_month: u8,
    pub exp_year: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cvc: Option<String>,
    /// Remove a stored CVC (storing one is optional).
    #[serde(default)]
    pub clear_cvc: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder_name: Option<String>,
    /// Inline billing address. Ignored for filling when `billing_details_id` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<AddressInput>,
    /// Use a saved personal-details preset as the billing address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_details_id: Option<String>,
    /// Empty: any site. Otherwise the fill is refused elsewhere.
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
}

impl std::fmt::Debug for CardInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardInput")
            .field("label", &self.label)
            .field("number", &self.number.as_ref().map(|_| "<redacted>"))
            .field("cvc", &self.cvc.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

/// The values of a personal-details preset.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DetailsValues {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub middle_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
    #[serde(default)]
    pub address: AddressInput,
    /// `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_date: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomField>,
}

impl std::fmt::Debug for DetailsValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DetailsValues(<redacted>)")
    }
}

impl From<DetailsValues> for DetailsSecret {
    fn from(v: DetailsValues) -> Self {
        let mut d = DetailsSecret::default();
        d.given_name = v.given_name;
        d.middle_name = v.middle_name;
        d.family_name = v.family_name;
        d.email = v.email;
        d.phone = v.phone;
        d.company = v.company;
        d.address = v.address.into();
        d.birth_date = v.birth_date;
        d.custom = v.custom;
        d
    }
}

impl From<&DetailsSecret> for DetailsValues {
    fn from(d: &DetailsSecret) -> Self {
        DetailsValues {
            given_name: d.given_name.clone(),
            middle_name: d.middle_name.clone(),
            family_name: d.family_name.clone(),
            email: d.email.clone(),
            phone: d.phone.clone(),
            company: d.company.clone(),
            address: (&d.address).into(),
            birth_date: d.birth_date.clone(),
            custom: d.custom.clone(),
        }
    }
}

/// Create or update a personal-details preset.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DetailsInput {
    pub label: String,
    #[serde(flatten)]
    pub values: DetailsValues,
    #[serde(default)]
    pub allowed_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    /// Ask a person before each fill. On by default.
    #[serde(default = "default_true")]
    pub require_approval: bool,
}

fn default_true() -> bool {
    true
}

/// What the owner's edit form needs: the masked card plus the non-PAN fields.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CardEditable {
    #[serde(flatten)]
    pub card: CardView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<AddressInput>,
}

/// What the owner's edit form needs for a preset: its values.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DetailsEditable {
    #[serde(flatten)]
    pub preset: DetailsView,
    pub values: DetailsValues,
}

/// Masked wallet contents, as a model or MCP client may see them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WalletListing {
    pub cards: Vec<CardView>,
    pub presets: Vec<DetailsView>,
}

/// `POST /wallet/approvals/{id}` body.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ApprovalAnswer {
    pub approve: bool,
}

/// `POST /sessions/{id}/wallet-fill` body, and the MCP tools' common shape.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WalletFillRequest {
    /// `card` or `details`.
    pub kind: FillKind,
    /// Card id or preset id from `list_wallet`.
    pub item_id: String,
    /// Seconds to wait for a person to approve (default 120, max 600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_secs: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FillKind {
    Card,
    Details,
}

impl FillKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FillKind::Card => "card",
            FillKind::Details => "details",
        }
    }
}

/// What a fill reports. Kinds and labels only.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WalletFillOutcome {
    /// `filled`, `declined`, `expired` or `timed_out`.
    pub status: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_filled: Vec<String>,
}

// ---------------------------------------------------------------------------
// Redaction
// ---------------------------------------------------------------------------

/// What a card number becomes in anything a model can read.
pub const CARD_NUMBER_HIDDEN: &str = "[card number hidden]";
/// What a CVC (after a fill) becomes.
pub const CARD_CODE_HIDDEN: &str = "[hidden]";

/// Scrubs card numbers - in any grouping of spaces, dashes or dots - and,
/// once a fill has used one, the CVC as a standalone digit group.
#[derive(Clone, Default)]
pub struct Redactor {
    pans: Vec<String>,
    codes: Vec<String>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Redactor({} numbers, {} codes)",
            self.pans.len(),
            self.codes.len()
        )
    }
}

impl Redactor {
    pub fn new(pans: Vec<String>) -> Self {
        let mut pans: Vec<String> = pans
            .into_iter()
            .map(|p| hollow_store::card_digits(&p))
            .filter(|p| p.len() >= 12)
            .collect();
        pans.sort();
        pans.dedup();
        Self {
            pans,
            codes: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pans.is_empty() && self.codes.is_empty()
    }

    pub fn add_pan(&mut self, pan: &str) {
        let d = hollow_store::card_digits(pan);
        if d.len() >= 12 && !self.pans.contains(&d) {
            self.pans.push(d);
        }
    }

    pub fn add_code(&mut self, code: &str) {
        let c = code.trim().to_string();
        if (3..=4).contains(&c.len()) && !self.codes.contains(&c) {
            self.codes.push(c);
        }
    }

    pub fn merge(&mut self, other: &Redactor) {
        for p in &other.pans {
            self.add_pan(p);
        }
        for c in &other.codes {
            self.add_code(c);
        }
    }

    /// The scrubbed text. Allocation-free when nothing matches.
    pub fn scrub(&self, text: &str) -> String {
        if self.is_empty() || !text.bytes().any(|b| b.is_ascii_digit()) {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        let is_sep = |c: char| matches!(c, ' ' | '-' | '.' | '\u{a0}' | '\u{2007}' | '\u{202f}');
        while i < chars.len() {
            if !chars[i].is_ascii_digit() {
                out.push(chars[i]);
                i += 1;
                continue;
            }
            // A run of digits and single separators, starting and ending on a digit.
            let start = i;
            let mut end = i; // exclusive, last digit + 1
            let mut j = i;
            while j < chars.len() {
                if chars[j].is_ascii_digit() {
                    j += 1;
                    end = j;
                } else if is_sep(chars[j]) && j + 1 < chars.len() && chars[j + 1].is_ascii_digit() {
                    j += 1;
                } else {
                    break;
                }
            }
            let run: String = chars[start..end].iter().collect();
            let digits: String = run.chars().filter(char::is_ascii_digit).collect();
            if digits.len() >= 12 && self.pans.iter().any(|p| digits.contains(p.as_str())) {
                out.push_str(CARD_NUMBER_HIDDEN);
            } else if self.codes.iter().any(|c| c == &digits) && run == digits {
                out.push_str(CARD_CODE_HIDDEN);
            } else if !self.codes.is_empty() {
                // Codes can sit inside a grouped run ("exp 12 34 cvc 123"):
                // replace whole groups that equal a code.
                let mut buf = String::new();
                let mut group = String::new();
                for c in run.chars() {
                    if c.is_ascii_digit() {
                        group.push(c);
                    } else {
                        if self.codes.contains(&group) {
                            buf.push_str(CARD_CODE_HIDDEN);
                        } else {
                            buf.push_str(&group);
                        }
                        group.clear();
                        buf.push(c);
                    }
                }
                if self.codes.contains(&group) {
                    buf.push_str(CARD_CODE_HIDDEN);
                } else {
                    buf.push_str(&group);
                }
                out.push_str(&buf);
            } else {
                out.push_str(&run);
            }
            i = end;
        }
        out
    }

    /// Scrubs every model-visible string of a snapshot in place.
    pub fn scrub_snapshot(&self, page: &mut PageSnapshot) {
        if self.is_empty() {
            return;
        }
        page.url = self.scrub(&page.url);
        page.title = self.scrub(&page.title);
        page.text = self.scrub(&page.text);
        for e in &mut page.elements {
            e.name = self.scrub(&e.name);
            if let Some(v) = e.value.as_mut() {
                *v = self.scrub(v);
            }
        }
        if let Some(d) = page.dialog.as_mut() {
            d.message = self.scrub(&d.message);
        }
    }

    /// Scrubs every string inside a JSON value in place.
    pub fn scrub_json(&self, v: &mut serde_json::Value) {
        if self.is_empty() {
            return;
        }
        match v {
            serde_json::Value::String(s) => *s = self.scrub(s),
            serde_json::Value::Array(a) => a.iter_mut().for_each(|x| self.scrub_json(x)),
            serde_json::Value::Object(o) => o.values_mut().for_each(|x| self.scrub_json(x)),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Planning: which value goes into which field
// ---------------------------------------------------------------------------

/// The payment providers whose hosted card fields (cross-origin iframes) a
/// card may be typed into without the card listing the site itself. Each
/// entry also covers its subdomains. Any other cross-origin frame receives a
/// card only when it is on the card's own allowed sites; personal-details
/// presets never go into a cross-origin frame unless it is on the preset's
/// allowed sites.
///
/// | Provider | Field frames served from |
/// |---|---|
/// | Stripe (Elements, Payment Element) | `js.stripe.com` |
/// | Braintree (Hosted Fields) | `assets.braintreegateway.com` |
/// | Adyen (secured fields) | `checkoutshopper-live.adyen.com`, `-test`, regional `*.adyen.com` |
/// | Checkout.com (Frames) | `*.checkout.com` |
/// | Square (Web Payments SDK) | `*.squarecdn.com`, `*.squareup.com` |
/// | PayPal / Braintree card fields | `*.paypal.com` |
/// | Shopify checkout card fields | `*.shopifycs.com`, `*.shopifyinc.com` |
/// | Spreedly, Recurly, Chargebee | `*.spreedly.com`, `*.recurly.com`, `*.chargebee.com` |
pub const PAYMENT_FIELD_HOSTS: &[&str] = &[
    "js.stripe.com",
    "braintreegateway.com",
    "adyen.com",
    "checkout.com",
    "squarecdn.com",
    "squareup.com",
    "paypal.com",
    "shopifyinc.com",
    "shopifycs.com",
    "spreedly.com",
    "recurly.com",
    "chargebee.com",
];

/// Whether `host` serves a known payment provider's hosted card fields.
pub fn is_payment_field_host(host: &str) -> bool {
    let host = host_of(host);
    !host.is_empty() && PAYMENT_FIELD_HOSTS.iter().any(|d| domain_matches(&host, d))
}

/// `host` of a `scheme://host[:port]` origin, lowercased, without `www.`.
pub fn host_of(origin_or_url: &str) -> String {
    normalize_wallet_domain(origin_or_url).unwrap_or_default()
}

fn scheme_of(origin: &str) -> &str {
    origin.split_once("://").map(|(s, _)| s).unwrap_or("")
}

fn is_loopback(host: &str) -> bool {
    host == "localhost" || host == "127.0.0.1" || host == "::1" || host.ends_with(".localhost")
}

/// Whether values may be written into `frame`.
pub fn frame_permitted(
    kind: FillKind,
    top_origin: &str,
    frame: &ScannedFrame,
    allowed_domains: &[String],
) -> bool {
    if frame.is_top || frame.origin == top_origin {
        return true;
    }
    let host = host_of(&frame.origin);
    if host.is_empty() {
        return false;
    }
    if allowed_domains.iter().any(|d| domain_matches(&host, d)) {
        return true;
    }
    kind == FillKind::Card && is_payment_field_host(&host)
}

/// Origins of the cross-origin frames a fill of `kind` would write into:
/// permitted frames, other than the top page's origin, holding fields of the
/// kind. These are shown in the approval and must not change before the fill.
pub fn fill_frame_origins(
    kind: FillKind,
    scan: &AutofillScan,
    allowed_domains: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = scan
        .frames
        .iter()
        .filter(|f| !f.is_top && f.origin != scan.top_origin)
        .filter(|f| frame_permitted(kind, &scan.top_origin, f, allowed_domains))
        .filter(|f| f.fields.iter().any(|x| relevant_to(kind, &x.kind)))
        .map(|f| f.origin.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Origins of cross-origin frames holding fields of the kind that the fill
/// will *not* write into (not a payment provider, not on the item's sites).
fn blocked_frame_origins(
    kind: FillKind,
    scan: &AutofillScan,
    allowed_domains: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = scan
        .frames
        .iter()
        .filter(|f| !frame_permitted(kind, &scan.top_origin, f, allowed_domains))
        .filter(|f| f.fields.iter().any(|x| relevant_to(kind, &x.kind)))
        .map(|f| f.origin.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn relevant_to(kind: FillKind, field_kind: &str) -> bool {
    match kind {
        FillKind::Card => is_card_kind(field_kind),
        FillKind::Details => !is_card_kind(field_kind),
    }
}

const ADDRESS_KINDS: &[&str] = &[
    "street-address",
    "address-line1",
    "address-line2",
    "address-level2",
    "address-level1",
    "postal-code",
    "country",
    "country-name",
];

fn is_card_kind(k: &str) -> bool {
    k.starts_with("cc-")
}

fn full_name(given: Option<&str>, middle: Option<&str>, family: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [given, middle, family]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn address_value(addr: &PostalAddress, kind: &str) -> Option<String> {
    let v = match kind {
        "street-address" => match (&addr.line1, &addr.line2) {
            (Some(a), Some(b)) => Some(format!("{a}, {b}")),
            (Some(a), None) => Some(a.clone()),
            (None, b) => b.clone(),
        },
        "address-line1" => addr.line1.clone(),
        "address-line2" => addr.line2.clone(),
        "address-level2" => addr.city.clone(),
        "address-level1" => addr.region.clone(),
        "postal-code" => addr.postcode.clone(),
        "country" | "country-name" => addr.country.clone(),
        _ => None,
    };
    v.filter(|s| !s.trim().is_empty())
}

fn format_exp(field: &ScannedField, month: u8, year: u16) -> String {
    let yy = year % 100;
    if field.input_type == "month" {
        return format!("{year:04}-{month:02}");
    }
    match field.exp_format.as_str() {
        "MM / YYYY" => format!("{month:02} / {year:04}"),
        "MM/YYYY" => format!("{month:02}/{year:04}"),
        "MM / YY" => format!("{month:02} / {yy:02}"),
        "MMYY" => format!("{month:02}{yy:02}"),
        _ => format!("{month:02}/{yy:02}"),
    }
}

fn format_birth(field: &ScannedField, iso: &str) -> Option<String> {
    let mut it = iso.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    let ph = field.placeholder.to_ascii_lowercase();
    let ph = ph.trim_start();
    Some(match field.kind.as_str() {
        "bday-day" => d.trim_start_matches('0').to_string(),
        "bday-month" => m.trim_start_matches('0').to_string(),
        "bday-year" => y.to_string(),
        _ if field.input_type == "date" => iso.to_string(),
        _ if ph.starts_with("dd") => format!("{d}/{m}/{y}"),
        _ if ph.starts_with("mm") => format!("{m}/{d}/{y}"),
        _ => iso.to_string(),
    })
}

fn details_value(d: &DetailsSecret, field: &ScannedField) -> Option<String> {
    let k = field.kind.as_str();
    let v = match k {
        "name" | "cc-name" => full_name(
            d.given_name.as_deref(),
            d.middle_name.as_deref(),
            d.family_name.as_deref(),
        ),
        "given-name" | "cc-given-name" => d.given_name.clone(),
        "additional-name" => d.middle_name.clone(),
        "family-name" | "cc-family-name" => d.family_name.clone(),
        "email" => d.email.clone(),
        "tel" => d.phone.clone(),
        "organization" => d.company.clone(),
        "bday" | "bday-day" | "bday-month" | "bday-year" => d
            .birth_date
            .as_deref()
            .and_then(|iso| format_birth(field, iso)),
        k if ADDRESS_KINDS.contains(&k) => address_value(&d.address, k),
        k if k.starts_with("custom:") => {
            let key = &k["custom:".len()..];
            d.custom
                .iter()
                .find(|c| c.key.eq_ignore_ascii_case(key))
                .map(|c| c.value.clone())
        }
        _ => None,
    };
    v.filter(|s| !s.trim().is_empty())
}

/// What a plan filled and what it could not.
#[derive(Default)]
pub struct Plan {
    pub writes: Vec<FillWrite>,
    /// Field kinds the page has but the item has no value for.
    pub missing: Vec<String>,
}

fn push(plan: &mut Plan, frame: &ScannedFrame, f: &ScannedField, value: Option<String>) {
    match value {
        Some(v) => plan.writes.push(FillWrite {
            frame_id: frame.frame_id.clone(),
            index: f.index,
            kind: f.kind.clone(),
            value: v,
        }),
        None => {
            if !plan.missing.contains(&f.kind) {
                plan.missing.push(f.kind.clone());
            }
        }
    }
}

/// Card fields, plus the billing address (from the linked preset or the
/// card's own) into billing-marked address fields - or, when the page marks
/// no section at all, into its only address fields.
pub fn plan_card(
    scan: &AutofillScan,
    permitted: &dyn Fn(&ScannedFrame) -> bool,
    card: &CardSecret,
    billing: Option<&DetailsSecret>,
) -> Plan {
    let mut plan = Plan::default();
    let any_marked = scan
        .frames
        .iter()
        .flat_map(|f| &f.fields)
        .any(|f| !f.section.is_empty());
    let holder = card.holder_name.clone().or_else(|| {
        billing.and_then(|b| {
            full_name(
                b.given_name.as_deref(),
                b.middle_name.as_deref(),
                b.family_name.as_deref(),
            )
        })
    });
    let inline_billing = card.billing.clone().unwrap_or_default();
    for frame in scan.frames.iter().filter(|f| permitted(f)) {
        for f in &frame.fields {
            let k = f.kind.as_str();
            if is_card_kind(k) {
                let v = match k {
                    "cc-number" => Some(card.number.clone()),
                    "cc-csc" => card.cvc.clone(),
                    "cc-exp" => Some(format_exp(f, card.exp_month, card.exp_year)),
                    "cc-exp-month" => Some(if f.tag == "select" {
                        card.exp_month.to_string()
                    } else {
                        format!("{:02}", card.exp_month)
                    }),
                    "cc-exp-year" => Some(if f.tag != "select" && f.max_length == 2 {
                        format!("{:02}", card.exp_year % 100)
                    } else {
                        card.exp_year.to_string()
                    }),
                    "cc-name" => holder.clone(),
                    "cc-given-name" => holder
                        .as_deref()
                        .and_then(|h| h.split_whitespace().next())
                        .map(str::to_string),
                    "cc-family-name" => holder.as_deref().and_then(|h| {
                        let mut it = h.split_whitespace();
                        it.next();
                        let rest: Vec<&str> = it.collect();
                        (!rest.is_empty()).then(|| rest.join(" "))
                    }),
                    _ => None,
                };
                push(&mut plan, frame, f, v);
                continue;
            }
            let billing_target = if any_marked {
                f.section == "billing"
            } else {
                ADDRESS_KINDS.contains(&k)
            };
            if !billing_target {
                continue;
            }
            let v = match billing {
                Some(b) => details_value(b, f),
                None if ADDRESS_KINDS.contains(&k) => address_value(&inline_billing, k),
                None if matches!(k, "name") => holder.clone(),
                None => None,
            };
            push(&mut plan, frame, f, v);
        }
    }
    plan
}

/// Every non-card field the preset has a value for. Billing-marked fields are
/// left alone when the page also has unmarked or shipping fields, because
/// they belong to the card's billing address.
pub fn plan_details(
    scan: &AutofillScan,
    permitted: &dyn Fn(&ScannedFrame) -> bool,
    d: &DetailsSecret,
) -> Plan {
    let mut plan = Plan::default();
    let has_non_billing = scan
        .frames
        .iter()
        .flat_map(|f| &f.fields)
        .any(|f| !is_card_kind(&f.kind) && f.section != "billing");
    for frame in scan.frames.iter().filter(|f| permitted(f)) {
        for f in &frame.fields {
            if is_card_kind(&f.kind) {
                continue;
            }
            if f.section == "billing" && has_non_billing {
                continue;
            }
            push(&mut plan, frame, f, details_value(d, f));
        }
    }
    plan
}

// ---------------------------------------------------------------------------
// Prepare -> approve -> execute
// ---------------------------------------------------------------------------

/// A fill that has been checked against the page and is ready to be approved.
#[derive(Debug, Clone)]
pub struct PreparedFill {
    pub kind: FillKind,
    pub item_id: String,
    pub label: String,
    /// `Personal Visa (Visa •••• 4242)` or `Work (personal details)`.
    pub summary: String,
    pub domain: String,
    pub top_origin: String,
    pub needs_approval: bool,
    /// Field kinds on the page this item can fill.
    pub fillable: Vec<String>,
    pub allowed_domains: Vec<String>,
    /// Cross-origin frames (`https://js.stripe.com`) the fill writes into.
    /// Shown in the approval; the fill is refused if this set grows.
    pub frame_origins: Vec<String>,
}

impl PreparedFill {
    /// What a person approves: the item, the page's site, and any provider
    /// frames the values go into.
    pub fn approval_summary(&self) -> String {
        if self.frame_origins.is_empty() {
            return self.summary.clone();
        }
        let hosts: Vec<String> = self.frame_origins.iter().map(|o| host_of(o)).collect();
        format!(
            "{} into fields hosted by {}",
            self.summary,
            hosts.join(", ")
        )
    }
}

fn custom_keys(d: Option<&DetailsSecret>) -> Vec<String> {
    d.map(|d| d.custom.iter().map(|c| c.key.clone()).collect())
        .unwrap_or_default()
}

/// Checks a fill against the page before anyone is asked to approve it:
/// the item exists and may be used by this profile on this domain, and the
/// page has fields it can fill.
pub async fn prepare_fill(
    client: &CdpClient,
    service: &Service,
    kind: FillKind,
    item_id: &str,
    profile_id: Option<ProfileId>,
) -> Result<PreparedFill, String> {
    let (meta, summary, needs_approval, custom) = match kind {
        FillKind::Card => {
            let (view, _) = service
                .open_wallet_card(item_id)
                .await
                .map_err(|e| format!("no saved card {item_id:?}: {e}"))?;
            let summary = format!("{} ({})", view.meta.label, view.display());
            (view.meta, summary, true, Vec::new())
        }
        FillKind::Details => {
            let (view, secret) = service
                .open_wallet_details(item_id)
                .await
                .map_err(|e| format!("no saved preset {item_id:?}: {e}"))?;
            let summary = format!("{} (personal details)", view.meta.label);
            (
                view.meta,
                summary,
                view.require_approval,
                custom_keys(Some(&secret)),
            )
        }
    };
    if !meta.permits_profile(profile_id) {
        return Err(format!("{:?} is locked to another profile", meta.label));
    }
    let scan = client
        .autofill_scan(&custom)
        .await
        .map_err(|e| format!("could not read the page's form fields: {e}"))?;
    client.autofill_release(&scan).await;
    let top_origin = scan.top_origin.clone();
    let domain = host_of(&top_origin);
    let scheme = scheme_of(&top_origin);
    if domain.is_empty() || !matches!(scheme, "https" | "http") {
        return Err("this page is not a web page a wallet item can be filled into".into());
    }
    if kind == FillKind::Card && scheme != "https" && !is_loopback(&domain) {
        return Err(format!(
            "refusing to fill a card into an unencrypted page ({top_origin})"
        ));
    }
    if !meta.permits_host(&domain) {
        return Err(format!(
            "{:?} may only be used on {}; this page is {domain}",
            meta.label,
            meta.allowed_domains.join(", ")
        ));
    }
    let allowed = meta.allowed_domains.clone();
    let permitted = |f: &ScannedFrame| frame_permitted(kind, &top_origin, f, &allowed);
    let mut fillable: Vec<String> = Vec::new();
    for frame in scan.frames.iter().filter(|f| permitted(f)) {
        for f in &frame.fields {
            let relevant = match kind {
                FillKind::Card => is_card_kind(&f.kind),
                FillKind::Details => !is_card_kind(&f.kind),
            };
            if relevant && !fillable.contains(&f.kind) {
                fillable.push(f.kind.clone());
            }
        }
    }
    if fillable.is_empty() {
        let mut msg = match kind {
            FillKind::Card => "no card fields were found on this page".to_string(),
            FillKind::Details => "no personal-detail fields were found on this page".to_string(),
        };
        let blocked = blocked_frame_origins(kind, &scan, &allowed);
        if !blocked.is_empty() {
            msg.push_str(&format!(
                " that it may fill: the fields are in frames from {}, which is not a known payment provider or one of {:?}'s allowed sites",
                blocked.join(", "),
                meta.label
            ));
        }
        if !scan.unreachable_frames.is_empty() {
            msg.push_str(&format!(
                " (frames from {} could not be entered; the person may need to fill those)",
                scan.unreachable_frames.join(", ")
            ));
        }
        return Err(msg);
    }
    let frame_origins = fill_frame_origins(kind, &scan, &allowed);
    Ok(PreparedFill {
        kind,
        item_id: item_id.to_string(),
        label: meta.label,
        summary,
        domain,
        top_origin,
        needs_approval,
        fillable,
        allowed_domains: allowed,
        frame_origins,
    })
}

/// Writes the item into the page. Re-reads the page first: if it is no
/// longer on the approved domain, nothing is written. An approval, when one
/// was needed, is spent here and cannot be spent again.
pub async fn execute_fill(
    client: &CdpClient,
    service: &Service,
    prepared: &PreparedFill,
    approval_id: Option<&str>,
) -> Result<(WalletFillOutcome, Redactor), String> {
    let (card, details): (Option<CardSecret>, Option<DetailsSecret>) = match prepared.kind {
        FillKind::Card => {
            let (view, secret) = service
                .open_wallet_card(&prepared.item_id)
                .await
                .map_err(|e| e.to_string())?;
            let billing = match view.billing_details_id.as_deref() {
                Some(bid) => service.open_wallet_details(bid).await.ok().map(|(_, d)| d),
                None => None,
            };
            (Some(secret), billing)
        }
        FillKind::Details => {
            let (_, d) = service
                .open_wallet_details(&prepared.item_id)
                .await
                .map_err(|e| e.to_string())?;
            (None, Some(d))
        }
    };
    let scan = client
        .autofill_scan(&custom_keys(details.as_ref()))
        .await
        .map_err(|e| format!("could not read the page's form fields: {e}"))?;
    let res = execute_scanned(client, service, prepared, approval_id, &scan, card, details).await;
    client.autofill_release(&scan).await;
    res
}

async fn execute_scanned(
    client: &CdpClient,
    service: &Service,
    prepared: &PreparedFill,
    approval_id: Option<&str>,
    scan: &AutofillScan,
    card: Option<CardSecret>,
    details: Option<DetailsSecret>,
) -> Result<(WalletFillOutcome, Redactor), String> {
    if scan.top_origin != prepared.top_origin {
        if let Some(id) = approval_id {
            let _ = service.withdraw_fill_approval(id).await;
        }
        return Err(format!(
            "the page moved from {} to {} after the fill was prepared; nothing was filled",
            prepared.domain,
            host_of(&scan.top_origin)
        ));
    }
    // A provider frame that was not part of what was approved (the page
    // swapped js.stripe.com for something else, or added a new frame) ends it.
    let now = fill_frame_origins(prepared.kind, scan, &prepared.allowed_domains);
    let unapproved: Vec<&String> = now
        .iter()
        .filter(|o| !prepared.frame_origins.contains(o))
        .collect();
    if !unapproved.is_empty() {
        if let Some(id) = approval_id {
            let _ = service.withdraw_fill_approval(id).await;
        }
        return Err(format!(
            "the fields moved into frames from {} after the fill was approved; nothing was filled",
            unapproved
                .iter()
                .map(|o| host_of(o))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if prepared.needs_approval {
        let Some(id) = approval_id else {
            return Err("this fill needs a person's approval".into());
        };
        let spent = service
            .consume_fill_approval(id)
            .await
            .map_err(|e| e.to_string())?;
        if !spent {
            return Err("the fill was not approved (or the approval was already used)".into());
        }
    }
    let allowed = prepared.allowed_domains.clone();
    let top = prepared.top_origin.clone();
    let kind = prepared.kind;
    let permitted = move |f: &ScannedFrame| frame_permitted(kind, &top, f, &allowed);
    let plan = match (&card, kind) {
        (Some(c), FillKind::Card) => plan_card(scan, &permitted, c, details.as_ref()),
        _ => plan_details(
            scan,
            &permitted,
            details
                .as_ref()
                .expect("details are loaded for a details fill"),
        ),
    };
    let report = client.autofill_fill(scan, &plan.writes).await;
    let mut redactor = Redactor::default();
    if let Some(c) = &card {
        redactor.add_pan(&c.number);
        if let Some(cvc) = &c.cvc {
            redactor.add_code(cvc);
        }
    }
    let mut not_filled: Vec<String> = plan.missing.clone();
    not_filled.extend(report.failed.iter().cloned());
    let mut message = if report.filled.is_empty() {
        format!("nothing could be filled with {}", prepared.summary)
    } else {
        format!(
            "filled {} on {}: {}",
            prepared.approval_summary(),
            prepared.domain,
            report.filled.join(", ")
        )
    };
    if !not_filled.is_empty() {
        message.push_str(&format!("; not filled: {}", not_filled.join(", ")));
    }
    if !scan.unreachable_frames.is_empty() && kind == FillKind::Card {
        message.push_str(&format!(
            "; card fields inside cross-origin frames ({}) could not be reached",
            scan.unreachable_frames.join(", ")
        ));
    }
    message.push_str(". Nothing was submitted; review the form before continuing.");
    Ok((
        WalletFillOutcome {
            status: if report.filled.is_empty() {
                "failed".into()
            } else {
                "filled".into()
            },
            message,
            filled: report.filled,
            not_filled,
        },
        redactor,
    ))
}

/// Waits for a person to answer an approval, polling the store (the MCP
/// process and the app share it through the database). `cancelled` is
/// polled between checks.
pub async fn wait_for_approval(
    service: &Service,
    approval_id: &str,
    timeout: Duration,
    cancelled: &(dyn Fn() -> bool + Send + Sync),
) -> ApprovalStatus {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if cancelled() {
            let _ = service.withdraw_fill_approval(approval_id).await;
            return ApprovalStatus::Expired;
        }
        match service.get_fill_approval(approval_id).await {
            Ok(a) if a.status != ApprovalStatus::Pending => return a.status,
            Ok(_) => {}
            Err(_) => return ApprovalStatus::Expired,
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = service.withdraw_fill_approval(approval_id).await;
            return ApprovalStatus::Expired;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

/// Whether any card field on the page currently holds a value. Screenshots
/// are refused while one does: a picture of a filled form is the one output
/// text redaction cannot clean.
pub async fn card_fields_hold_values(client: &CdpClient) -> bool {
    match client.autofill_scan(&[]).await {
        Ok(scan) => {
            client.autofill_release(&scan).await;
            scan.frames.iter().any(|f| {
                f.fields
                    .iter()
                    .any(|x| matches!(x.kind.as_str(), "cc-number" | "cc-csc") && x.has_value)
            })
        }
        Err(_) => false,
    }
}

/// The wallet section of an agent's step prompt: masked, and only what this
/// page's domain may use.
pub fn prompt_section(listing: &WalletListing, page_url: &str) -> String {
    let host = host_of(page_url);
    if host.is_empty() {
        return String::new();
    }
    let cards: Vec<&CardView> = listing
        .cards
        .iter()
        .filter(|c| c.meta.permits_host(&host))
        .collect();
    let presets: Vec<&DetailsView> = listing
        .presets
        .iter()
        .filter(|p| p.meta.permits_host(&host))
        .collect();
    if cards.is_empty() && presets.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\nSAVED WALLET (masked; fill with fill_card / fill_details, a person approves each fill):\n",
    );
    for c in cards {
        out.push_str(&format!(
            "  card {} \"{}\" {} •••• {} exp {:02}/{:02}\n",
            c.meta.id,
            c.meta.label.replace('"', "'"),
            brand_display(&c.brand),
            c.last4,
            c.exp_month,
            c.exp_year % 100
        ));
    }
    for p in presets {
        out.push_str(&format!(
            "  details {} \"{}\" fields: {}\n",
            p.meta.id,
            p.meta.label.replace('"', "'"),
            p.fields.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAN: &str = "4242424242424242";

    #[test]
    fn card_numbers_are_scrubbed_in_any_grouping() {
        let r = Redactor::new(vec![PAN.into()]);
        for s in [
            "card 4242424242424242 ok",
            "card 4242 4242 4242 4242 ok",
            "card 4242-4242-4242-4242 ok",
            "card 4242\u{a0}4242\u{a0}4242\u{a0}4242 ok",
            "{\"pan\":\"4242424242424242\"}",
        ] {
            let out = r.scrub(s);
            assert!(!hollow_store::card_digits(&out).contains(PAN), "{out}");
            assert!(out.contains(CARD_NUMBER_HIDDEN), "{out}");
        }
        // Unrelated numbers survive.
        assert_eq!(
            r.scrub("order 123456 total 42.00"),
            "order 123456 total 42.00"
        );
        assert_eq!(r.scrub("•••• 4242"), "•••• 4242");
    }

    #[test]
    fn a_cvc_is_scrubbed_only_as_a_whole_group_after_a_fill() {
        let mut r = Redactor::default();
        assert_eq!(r.scrub("cvc 123"), "cvc 123");
        r.add_code("123");
        assert_eq!(r.scrub("cvc 123"), "cvc [hidden]");
        assert_eq!(r.scrub("item 41234"), "item 41234");
        assert_eq!(r.scrub("12 34 123"), "12 34 [hidden]");
    }

    #[test]
    fn snapshots_and_json_are_scrubbed() {
        let r = Redactor::new(vec![PAN.into()]);
        let mut page = PageSnapshot {
            url: "https://shop.test/?pan=4242424242424242".into(),
            title: "t".into(),
            text: "Your card 4242 4242 4242 4242".into(),
            elements: vec![],
            truncated: false,
            omitted_elements: 0,
            omitted_text: 0,
            dialog: None,
        };
        r.scrub_snapshot(&mut page);
        let j = serde_json::to_string(&page).unwrap();
        assert!(!hollow_store::card_digits(&j).contains(PAN), "{j}");
        let mut v = serde_json::json!({"a": ["4242424242424242", {"b": "x 4242 4242 4242 4242"}]});
        r.scrub_json(&mut v);
        assert!(!hollow_store::card_digits(&v.to_string()).contains(PAN));
    }

    fn frame(origin: &str, top: bool, fields: Vec<ScannedField>) -> ScannedFrame {
        serde_json::from_value(serde_json::json!({
            "frame_id": origin, "origin": origin, "is_top": top,
            "fields": fields,
        }))
        .unwrap()
    }

    fn f(index: usize, kind: &str, section: &str) -> ScannedField {
        ScannedField {
            index,
            kind: kind.into(),
            section: section.into(),
            tag: "input".into(),
            input_type: "text".into(),
            label: kind.into(),
            has_value: false,
            exp_format: if kind == "cc-exp" {
                "MM/YY".into()
            } else {
                String::new()
            },
            max_length: 0,
            placeholder: String::new(),
        }
    }

    // Drop types cannot use struct-update syntax.
    #[allow(clippy::field_reassign_with_default)]
    fn card() -> CardSecret {
        let mut c = CardSecret::default();
        c.number = PAN.into();
        c.exp_month = 4;
        c.exp_year = 2031;
        c.cvc = Some("123".into());
        c.holder_name = Some("Jane Q Tester".into());
        let mut a = PostalAddress::default();
        a.line1 = Some("1 Card St".into());
        a.postcode = Some("3000".into());
        c.billing = Some(a);
        c
    }

    // Drop types cannot use struct-update syntax.
    #[allow(clippy::field_reassign_with_default)]
    fn details() -> DetailsSecret {
        let mut d = DetailsSecret::default();
        d.given_name = Some("Jane".into());
        d.family_name = Some("Tester".into());
        d.email = Some("jane@example.test".into());
        d.address.line1 = Some("9 Home Rd".into());
        d.address.city = Some("Melbourne".into());
        d.birth_date = Some("1990-01-31".into());
        d.custom = vec![CustomField {
            key: "loyalty_id".into(),
            value: "LOY-1".into(),
        }];
        d
    }

    fn writes(plan: &Plan) -> Vec<(String, String)> {
        plan.writes
            .iter()
            .map(|w| (w.kind.clone(), w.value.clone()))
            .collect()
    }

    #[test]
    fn a_card_plan_fills_card_fields_and_only_the_billing_section() {
        let scan = AutofillScan::new(
            "https://shop.test".into(),
            vec![frame(
                "https://shop.test",
                true,
                vec![
                    f(0, "cc-number", ""),
                    f(1, "cc-exp", ""),
                    f(2, "cc-csc", ""),
                    f(3, "cc-name", ""),
                    f(4, "address-line1", "shipping"),
                    f(5, "address-line1", "billing"),
                    f(6, "postal-code", "billing"),
                    f(7, "email", ""),
                ],
            )],
            vec![],
        );
        let plan = plan_card(&scan, &|_| true, &card(), None);
        let w = writes(&plan);
        assert!(w.contains(&("cc-number".into(), PAN.into())));
        assert!(w.contains(&("cc-exp".into(), "04/31".into())));
        assert!(w.contains(&("cc-csc".into(), "123".into())));
        assert!(w.contains(&("cc-name".into(), "Jane Q Tester".into())));
        assert!(w
            .iter()
            .any(|(k, v)| k == "address-line1" && v == "1 Card St"));
        assert_eq!(
            plan.writes
                .iter()
                .filter(|x| x.kind == "address-line1")
                .count(),
            1
        );
        assert_eq!(
            plan.writes
                .iter()
                .find(|x| x.kind == "address-line1")
                .unwrap()
                .index,
            5
        );
        assert!(!w.iter().any(|(k, _)| k == "email"));

        // A linked billing preset wins over the inline address.
        let plan = plan_card(&scan, &|_| true, &card(), Some(&details()));
        assert!(writes(&plan).contains(&("address-line1".into(), "9 Home Rd".into())));

        // No CVC stored: the CVC field is reported, not guessed.
        let mut c = card();
        c.cvc = None;
        let plan = plan_card(&scan, &|_| true, &c, None);
        assert!(plan.missing.contains(&"cc-csc".to_string()));
    }

    #[test]
    fn a_details_plan_maps_names_custom_fields_and_skips_card_fields() {
        let mut bday = f(5, "bday", "");
        bday.placeholder = "dd/mm/yyyy".into();
        let scan = AutofillScan::new(
            "https://form.test".into(),
            vec![frame(
                "https://form.test",
                true,
                vec![
                    f(0, "given-name", ""),
                    f(1, "family-name", ""),
                    f(2, "email", ""),
                    f(3, "custom:loyalty_id", ""),
                    f(4, "cc-number", ""),
                    bday,
                    f(6, "tel", ""),
                ],
            )],
            vec![],
        );
        let plan = plan_details(&scan, &|_| true, &details());
        let w = writes(&plan);
        assert!(w.contains(&("given-name".into(), "Jane".into())));
        assert!(w.contains(&("family-name".into(), "Tester".into())));
        assert!(w.contains(&("custom:loyalty_id".into(), "LOY-1".into())));
        assert!(w.contains(&("bday".into(), "31/01/1990".into())));
        assert!(!w.iter().any(|(k, _)| k == "cc-number"));
        assert_eq!(plan.missing, vec!["tel".to_string()]);
    }

    #[test]
    fn frames_are_permitted_by_origin_payment_host_or_allowlist() {
        let top = "https://shop.test";
        let same = frame("https://shop.test", false, vec![]);
        let stripe = frame("https://js.stripe.com", false, vec![]);
        let ad = frame("https://ads.evil.test", false, vec![]);
        assert!(frame_permitted(FillKind::Card, top, &same, &[]));
        assert!(frame_permitted(FillKind::Card, top, &stripe, &[]));
        assert!(!frame_permitted(FillKind::Details, top, &stripe, &[]));
        assert!(!frame_permitted(FillKind::Card, top, &ad, &[]));
        assert!(frame_permitted(
            FillKind::Card,
            top,
            &ad,
            &["evil.test".into()]
        ));
    }

    #[test]
    fn the_payment_provider_allowlist_is_explicit() {
        for host in [
            "js.stripe.com",
            "https://js.stripe.com",
            "assets.braintreegateway.com",
            "checkoutshopper-live.adyen.com",
            "checkoutshopper-test.adyen.com",
            "checkoutshopper-live-us.adyen.com",
            "frames.checkout.com",
            "web.squarecdn.com",
            "www.paypal.com",
            "checkout.shopifycs.com",
        ] {
            assert!(
                is_payment_field_host(host),
                "{host} should be a payment host"
            );
        }
        for host in [
            "stripe.com.evil.test",
            "evilstripe.com",
            "m.stripe.network",
            "notadyen.com",
            "shop.test",
            "127.0.0.1",
            "",
        ] {
            assert!(
                !is_payment_field_host(host),
                "{host} must not be a payment host"
            );
        }
    }

    #[test]
    fn provider_frames_are_named_in_the_approval_and_pinned() {
        let top = "https://shop.test";
        let scan: AutofillScan = serde_json::from_value(serde_json::json!({
            "top_origin": top,
            "frames": [
                frame(top, true, vec![f(0, "email", ""), f(1, "cc-name", "")]),
                frame("https://js.stripe.com", false, vec![f(0, "cc-number", "")]),
                frame("https://ads.evil.test", false, vec![f(0, "cc-csc", "")]),
                frame("https://js.stripe.com", false, vec![f(0, "cc-exp", "")]),
            ],
            "unreachable_frames": [],
        }))
        .unwrap();
        assert_eq!(
            fill_frame_origins(FillKind::Card, &scan, &[]),
            vec!["https://js.stripe.com".to_string()]
        );
        assert_eq!(
            blocked_frame_origins(FillKind::Card, &scan, &[]),
            vec!["https://ads.evil.test".to_string()]
        );
        assert!(fill_frame_origins(FillKind::Details, &scan, &[]).is_empty());
        let mut p = PreparedFill {
            kind: FillKind::Card,
            item_id: "c1".into(),
            label: "Visa".into(),
            summary: "Visa (Visa •••• 4242)".into(),
            domain: "shop.test".into(),
            top_origin: top.into(),
            needs_approval: true,
            fillable: vec![],
            allowed_domains: vec![],
            frame_origins: fill_frame_origins(FillKind::Card, &scan, &[]),
        };
        assert_eq!(
            p.approval_summary(),
            "Visa (Visa •••• 4242) into fields hosted by js.stripe.com"
        );
        p.frame_origins.clear();
        assert_eq!(p.approval_summary(), "Visa (Visa •••• 4242)");
        // Only listed frames are written into.
        let allowed = |fr: &ScannedFrame| frame_permitted(FillKind::Card, top, fr, &[]);
        let plan = plan_card(&scan, &allowed, &card(), None);
        assert!(plan
            .writes
            .iter()
            .all(|w| w.frame_id != "https://ads.evil.test"));
        assert!(plan.writes.iter().any(|w| w.kind == "cc-number"));
    }

    #[test]
    fn the_prompt_section_is_masked_and_domain_filtered() {
        let listing: WalletListing = serde_json::from_value(serde_json::json!({
            "cards": [
                {"id":"c1","label":"Personal Visa","allowed_domains":[],"created_at":"","updated_at":"",
                 "brand":"visa","last4":"4242","exp_month":4,"exp_year":2031,"has_cvc":true,
                 "has_holder_name":true,"has_billing_address":false},
                {"id":"c2","label":"Shop only","allowed_domains":["other.test"],"created_at":"","updated_at":"",
                 "brand":"mastercard","last4":"4444","exp_month":1,"exp_year":2030,"has_cvc":false,
                 "has_holder_name":false,"has_billing_address":false}
            ],
            "presets": [
                {"id":"d1","label":"Work","allowed_domains":[],"created_at":"","updated_at":"",
                 "fields":["given_name","email"],"require_approval":true}
            ]
        }))
        .unwrap();
        let s = prompt_section(&listing, "https://shop.test/checkout");
        assert!(
            s.contains("card c1 \"Personal Visa\" Visa •••• 4242 exp 04/31"),
            "{s}"
        );
        assert!(!s.contains("c2"), "{s}");
        assert!(
            s.contains("details d1 \"Work\" fields: given_name, email"),
            "{s}"
        );
    }

    async fn service() -> crate::service::Service {
        let secrets = std::sync::Arc::new(hollow_store::SecretBox::new(
            &hollow_store::MasterKey::from_bytes([9u8; 32]),
        ));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let appearance = std::sync::Arc::new(crate::appearance::Appearance::transient());
        crate::service::Service::new(conn, secrets, appearance)
    }

    #[tokio::test]
    async fn the_service_stores_cards_sealed_and_lists_them_masked() {
        let svc = service().await;
        let preset = svc
            .create_wallet_details(DetailsInput {
                label: "Personal".into(),
                values: DetailsValues {
                    given_name: Some("Ada".into()),
                    family_name: Some("Lovelace".into()),
                    email: Some("ada@example.test".into()),
                    ..Default::default()
                },
                allowed_domains: vec![],
                profile_id: None,
                require_approval: true,
            })
            .await
            .unwrap();
        let card = svc
            .create_wallet_card(CardInput {
                label: "Personal Visa".into(),
                number: Some("4242 4242 4242 4242".into()),
                exp_month: 12,
                exp_year: 30,
                cvc: Some("737".into()),
                billing_details_id: Some(preset.meta.id.clone()),
                allowed_domains: vec!["Shop.Test".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(card.last4, "4242");
        assert_eq!(card.exp_year, 2030);
        assert!(card.has_cvc);

        let listing = svc.list_wallet().await.unwrap();
        let json = serde_json::to_string(&listing).unwrap();
        assert!(!json.contains(PAN), "{json}");
        assert!(!json.contains("737"), "{json}");
        assert!(
            !json.contains("Lovelace"),
            "preset values stay sealed: {json}"
        );
        assert!(
            json.contains("family_name"),
            "field names are listed: {json}"
        );

        let prompt = prompt_section(&listing, "https://checkout.shop.test/pay");
        assert!(prompt.contains("4242") && !prompt.contains(PAN), "{prompt}");
        assert!(
            !prompt_section(&listing, "https://elsewhere.test/").contains("Personal Visa"),
            "a card limited to shop.test is not offered elsewhere"
        );

        // An edit without a number keeps the stored one; the CVC can be dropped.
        let edited = svc
            .update_wallet_card(
                &card.meta.id,
                CardInput {
                    label: "Visa".into(),
                    exp_month: 1,
                    exp_year: 2031,
                    clear_cvc: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(edited.last4, "4242");
        assert!(!edited.has_cvc);
        let editable =
            serde_json::to_string(&svc.wallet_card_editable(&card.meta.id).await.unwrap()).unwrap();
        assert!(!editable.contains(PAN), "{editable}");

        // The redactor knows every stored number.
        assert_eq!(
            svc.wallet_redactor().await.scrub("x 4242424242424242"),
            "x [card number hidden]"
        );

        // Rejected input: a bad Luhn check, a bad month.
        for bad in [
            CardInput {
                label: "x".into(),
                number: Some("4242424242424241".into()),
                exp_month: 1,
                exp_year: 2030,
                ..Default::default()
            },
            CardInput {
                label: "x".into(),
                number: Some(PAN.into()),
                exp_month: 13,
                exp_year: 2030,
                ..Default::default()
            },
        ] {
            assert!(svc.create_wallet_card(bad).await.is_err());
        }

        svc.delete_wallet_item(&card.meta.id).await.unwrap();
        assert!(svc.list_wallet().await.unwrap().cards.is_empty());
    }

    #[tokio::test]
    async fn approvals_are_single_use_and_answered_once() {
        let svc = service().await;
        let card = svc
            .create_wallet_card(CardInput {
                label: "Visa".into(),
                number: Some(PAN.into()),
                exp_month: 12,
                exp_year: 2030,
                ..Default::default()
            })
            .await
            .unwrap();
        let prepared = PreparedFill {
            kind: FillKind::Card,
            item_id: card.meta.id.clone(),
            label: "Visa".into(),
            summary: "Visa (Visa •••• 4242)".into(),
            domain: "shop.test".into(),
            top_origin: "https://shop.test".into(),
            needs_approval: true,
            fillable: vec!["cc-number".into()],
            allowed_domains: vec![],
            frame_origins: vec![],
        };
        let id = svc
            .request_fill_approval(&prepared, None, "test", None, 60)
            .await
            .unwrap()
            .id;
        let pending = svc.pending_fill_approvals().await.unwrap();
        assert_eq!(pending.len(), 1);
        assert!(!serde_json::to_string(&pending).unwrap().contains(PAN));
        assert!(
            !svc.consume_fill_approval(&id).await.unwrap(),
            "pending is not approved"
        );
        svc.resolve_fill_approval(&id, true).await.unwrap();
        assert!(
            svc.resolve_fill_approval(&id, false).await.is_err(),
            "answered once"
        );
        assert!(svc.consume_fill_approval(&id).await.unwrap());
        assert!(!svc.consume_fill_approval(&id).await.unwrap(), "single use");
    }
}
