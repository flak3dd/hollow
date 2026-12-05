//! Blind-Handle Encrypted Autofill Engine:
//! - Saved Cards (`{{card:<alias>}}`), Personal Detail Presets (`{{preset:<alias>}}`),
//!   Business/Tax Entity Packs (`{{entity:<alias>}}`), and Blind Document Presets (`{{doc:<alias>}}`)
//! - Per-fill human approval queue with single-use 90-second `(origin, dom_form_hash)` nonces
//!   for desktop AND remote iPhone Face ID approval over HTTPS Tunnel
//! - Card spend-cap, currency, merchant, PCI PSP iframe, and geo-country coherence guardrails
//! - Post-Fill Redaction Shield (scrubs blind-filled secrets from subsequent DOM/LLM snapshots)
//! - Hard Post-Card Non-Submit Click Freeze (agent can NEVER submit an order after filling a card)
//! - Immutable metadata-only Fill Audit Receipts

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hollow_cdp::{AutofillScan, FillWrite, PageSnapshot, ScannedField, ScannedFrame};
use hollow_core::ProfileId;
use hollow_store::{
    now_rfc3339, sha256_hex, AutofillPresetKind, AutofillPresetMetadata, AutofillPresetRecord,
    AutofillReceiptRecord, SealedAutofillPayload,
};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::launch::Launcher;
use crate::service::{ApiError, Service};

const APPROVAL_TTL: Duration = Duration::from_secs(90);
const MAX_DOCUMENT_BYTES: usize = 8 * 1024 * 1024;

/// Payment providers whose hosted card fields (cross-origin OOPIF iframes) a
/// card preset may be typed into without listing the provider host explicitly.
/// Subdomains of each entry match (`assets.braintreegateway.com`,
/// `checkoutshopper-live.adyen.com`, etc.), while `js.stripe.com` stays narrow
/// so bare `stripe.com` or `m.stripe.network` are excluded.
pub const PAYMENT_FIELD_HOSTS: &[&str] = &[
    "js.stripe.com",
    "checkout.stripe.com",
    "elements.stripe.com",
    "braintreegateway.com",
    "adyen.com",
    "checkout.com",
    "squarecdn.com",
    "squareup.com",
    "paypal.com",
    "shopifyinc.com",
    "shopifycs.com",
    "pay.shopify.com",
    "spreedly.com",
    "recurly.com",
    "chargebee.com",
];

/// Whether `host_or_origin` serves a recognized payment provider's hosted card fields.
pub fn is_payment_field_host(host_or_origin: &str) -> bool {
    let Some(host) = extract_origin_host(host_or_origin) else {
        return false;
    };
    PAYMENT_FIELD_HOSTS.iter().any(|d| domain_matches(&host, d))
}

fn domain_matches(host: &str, entry: &str) -> bool {
    let cleaned = entry.trim().trim_start_matches("*.").to_ascii_lowercase();
    let Some(target) = extract_origin_host(&cleaned) else {
        return false;
    };
    host == target || host.ends_with(&format!(".{target}"))
}

fn is_loopback_host(host: &str) -> bool {
    host == "127.0.0.1" || host == "localhost" || host == "::1" || host.ends_with(".localhost")
}

/// Whether `preset` is permitted to write values into `frame` when the page's
/// top-level origin is `top_origin`.
pub fn frame_permitted(
    preset: &AutofillPresetRecord,
    top_origin: &str,
    frame: &ScannedFrame,
) -> bool {
    if frame.is_top || (!frame.origin.is_empty() && frame.origin.eq_ignore_ascii_case(top_origin)) {
        return true;
    }
    let Some(fhost) = extract_origin_host(&frame.origin) else {
        return false;
    };
    if preset
        .metadata
        .allowed_origins
        .iter()
        .any(|o| domain_matches(&fhost, o))
        || preset
            .metadata
            .allowed_merchants
            .iter()
            .any(|m| domain_matches(&fhost, m))
    {
        return true;
    }
    match preset.kind {
        AutofillPresetKind::Card => {
            if is_payment_field_host(&fhost) {
                return true;
            }
            let top_loopback =
                extract_origin_host(top_origin).is_some_and(|h| is_loopback_host(&h));
            if preset.metadata.allowed_origins.is_empty()
                && top_loopback
                && is_loopback_host(&fhost)
            {
                return true;
            }
            !preset.metadata.require_known_psp_iframe
        }
        AutofillPresetKind::Personal
        | AutofillPresetKind::Entity
        | AutofillPresetKind::Document => false,
    }
}

fn field_relevant_to_preset(kind: AutofillPresetKind, scanned_kind: &str) -> bool {
    match kind {
        AutofillPresetKind::Card => scanned_kind.starts_with("cc-"),
        AutofillPresetKind::Personal | AutofillPresetKind::Entity => {
            !scanned_kind.starts_with("cc-")
        }
        AutofillPresetKind::Document => false,
    }
}

/// Permitted cross-origin frame origins holding fields relevant to `preset`.
/// Recorded in [`PendingFillApprovalView::frame_origins`] and pinned on execute.
pub fn fill_frame_origins(preset: &AutofillPresetRecord, scan: &AutofillScan) -> Vec<String> {
    let mut out: Vec<String> = scan
        .frames
        .iter()
        .filter(|f| {
            !f.is_top && !f.origin.is_empty() && !f.origin.eq_ignore_ascii_case(&scan.top_origin)
        })
        .filter(|f| frame_permitted(preset, &scan.top_origin, f))
        .filter(|f| {
            f.fields
                .iter()
                .any(|x| field_relevant_to_preset(preset.kind, &x.kind))
        })
        .map(|f| f.origin.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Cross-origin frame origins holding relevant fields that `preset` is NOT
/// permitted to fill.
pub fn blocked_frame_origins(preset: &AutofillPresetRecord, scan: &AutofillScan) -> Vec<String> {
    let mut out: Vec<String> = scan
        .frames
        .iter()
        .filter(|f| !frame_permitted(preset, &scan.top_origin, f))
        .filter(|f| {
            f.fields
                .iter()
                .any(|x| field_relevant_to_preset(preset.kind, &x.kind))
        })
        .map(|f| f.origin.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Scans and immediately releases flattened child targets to check whether any
/// `cc-number` or `cc-csc` input on the page currently holds a value.
pub async fn card_fields_hold_values(client: &hollow_cdp::CdpClient) -> bool {
    let Ok(scan) = client.autofill_scan(&[]).await else {
        return false;
    };
    let held = scan
        .frames
        .iter()
        .flat_map(|f| &f.fields)
        .any(|f| f.has_value && matches!(f.kind.as_str(), "cc-number" | "cc-csc"));
    client.autofill_release(&scan).await;
    held
}

// ---------------------------------------------------------------------------
// Wire DTOs
// ---------------------------------------------------------------------------

/// Write-only creation / update input for an encrypted autofill preset.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AutofillPresetInput {
    pub kind: String,
    pub alias: String,
    pub label: String,
    #[serde(default)]
    pub tier: Option<u8>,
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    #[serde(default)]
    pub country_code: Option<String>,
    // Policy & guardrails
    #[serde(default)]
    pub max_amount_cents: Option<u64>,
    #[serde(default)]
    pub allowed_currencies: Vec<String>,
    #[serde(default)]
    pub allowed_merchants: Vec<String>,
    #[serde(default)]
    pub require_known_psp_iframe: Option<bool>,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    // Card fields (write-only + non-secret G8..G10 metadata)
    #[serde(default)]
    pub card_number: Option<String>,
    #[serde(default)]
    pub card_cvv: Option<String>,
    #[serde(default)]
    pub card_exp_month: Option<u8>,
    #[serde(default)]
    pub card_exp_year: Option<u16>,
    #[serde(default)]
    pub cardholder_name: Option<String>,
    #[serde(default)]
    pub billing_postal_code: Option<String>,
    #[serde(default)]
    pub billing_country: Option<String>,
    #[serde(default)]
    pub billing_region: Option<String>,
    #[serde(default)]
    pub billing_city: Option<String>,
    #[serde(default)]
    pub issuer_country: Option<String>,
    #[serde(default)]
    pub card_status: Option<String>,
    // Personal fields (write-only)
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub address_line1: Option<String>,
    #[serde(default)]
    pub address_line2: Option<String>,
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub postal_code: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub date_of_birth: Option<String>,
    #[serde(default)]
    pub gov_id_number: Option<String>,
    #[serde(default)]
    pub shipping_notes: Option<String>,
    // Business/Tax entity fields (write-only)
    #[serde(default)]
    pub legal_name: Option<String>,
    #[serde(default)]
    pub trade_name: Option<String>,
    #[serde(default)]
    pub tax_id: Option<String>,
    #[serde(default)]
    pub billing_email: Option<String>,
    #[serde(default)]
    pub billing_phone: Option<String>,
    #[serde(default)]
    pub iban: Option<String>,
    #[serde(default)]
    pub bsb_account: Option<String>,
    // Document fields (write-only)
    #[serde(default)]
    pub doc_filename: Option<String>,
    #[serde(default)]
    pub doc_mime: Option<String>,
    #[serde(default)]
    pub doc_type: Option<String>,
    #[serde(default)]
    pub doc_base64: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// Public blind summary returned to desktop, iOS, and LLM prompts.
/// Never contains raw card numbers, CVVs, addresses, tax IDs, or document bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillPresetView {
    pub id: String,
    pub kind: AutofillPresetKind,
    pub alias: String,
    pub label: String,
    pub handle: String,
    pub tier: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country_code: Option<String>,
    pub metadata: AutofillPresetMetadata,
    pub created_at: String,
    pub updated_at: String,
}

impl From<AutofillPresetRecord> for AutofillPresetView {
    fn from(r: AutofillPresetRecord) -> Self {
        let prefix = match r.kind {
            AutofillPresetKind::Card => "card",
            AutofillPresetKind::Personal => "preset",
            AutofillPresetKind::Entity => "entity",
            AutofillPresetKind::Document => "doc",
        };
        let handle = format!("{{{{{prefix}:{}}}}}", r.alias);
        Self {
            id: r.id,
            kind: r.kind,
            alias: r.alias,
            label: r.label,
            handle,
            tier: r.tier,
            profile_id: r.profile_id,
            country_code: r.country_code,
            metadata: r.metadata,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

/// One target field proposed for blind injection inside a fill approval request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ProposedFillField {
    /// Logical preset key (e.g. `card_number`, `email`, `address_line1`, `document`).
    pub field_key: String,
    /// Human-readable label shown in the approval sheet.
    #[serde(default)]
    pub label: String,
    /// Optional DOM ref (`e7`) or CSS selector (`input[name='email']`) for live CDP fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    /// Whether the form marks this input as required (drives minimum-necessary default projection).
    #[serde(default = "default_true")]
    pub required: bool,
    /// Masked preview shown to the operator (e.g. `•••• 4242`, `a***@example.com`). Never raw PII.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked_preview: Option<String>,
    /// Default checkbox state in the approval prompt.
    #[serde(default = "default_true")]
    pub selected_by_default: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutofillGuardrail {
    pub code: String,
    /// `"ok"`, `"warning"`, or `"block"`.
    pub severity: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RequestFillApprovalBody {
    pub preset_alias: String,
    pub origin: String,
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub form_action: Option<String>,
    #[serde(default)]
    pub frame_origin: Option<String>,
    #[serde(default)]
    pub visible_total: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub fields: Vec<ProposedFillField>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingFillApprovalView {
    pub id: String,
    pub nonce: String,
    pub preset_id: String,
    pub preset_alias: String,
    pub preset_kind: AutofillPresetKind,
    pub preset_label: String,
    pub preset_summary: String,
    pub tier: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_origin: Option<String>,
    /// Cross-origin provider frame origins (`https://js.stripe.com`) discovered
    /// during live scan and pinned for this approval.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frame_origins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_total: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    pub dom_form_hash: String,
    pub fields: Vec<ProposedFillField>,
    pub guardrails: Vec<AutofillGuardrail>,
    pub hard_blocked: bool,
    pub non_submit_enforced: bool,
    pub created_at: String,
    pub expires_at: String,
}

impl PendingFillApprovalView {
    /// Human-readable target summary naming cross-origin payment frames when present.
    pub fn approval_target_summary(&self) -> String {
        if self.frame_origins.is_empty() {
            return self.preset_summary.clone();
        }
        let hosts: Vec<String> = self
            .frame_origins
            .iter()
            .filter_map(|o| extract_origin_host(o))
            .collect();
        if hosts.is_empty() {
            self.preset_summary.clone()
        } else {
            format!(
                "{} into fields hosted by {}",
                self.preset_summary,
                hosts.join(", ")
            )
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApproveFillBody {
    pub nonce: String,
    /// Optional subset of `field_key`s checked by the user in the approval modal.
    #[serde(default)]
    pub selected_fields: Option<Vec<String>>,
    /// `"macos_desktop"`, `"windows_desktop"`, `"ios_face_id"`, `"web_panel"`, or `"api"`.
    #[serde(default = "default_approval_source")]
    pub approval_source: String,
    /// Optional current origin/total for explicit drift verification before injecting.
    #[serde(default)]
    pub current_origin: Option<String>,
    #[serde(default)]
    pub current_visible_total: Option<String>,
    #[serde(default)]
    pub current_dom_form_hash: Option<String>,
}

fn default_approval_source() -> String {
    "desktop".into()
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RejectFillBody {
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default = "default_approval_source")]
    pub approval_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteFillResult {
    pub approval_id: String,
    pub status: String,
    pub fields_filled: Vec<String>,
    pub cdp_injected_count: usize,
    pub redaction_shield_active: bool,
    pub post_card_click_frozen: bool,
    pub receipt: AutofillReceiptRecord,
}

/// Request body to record a checkout / card transaction outcome (`POST /cards/transactions`
/// and `POST /autofill/transactions`) feeding gates `G9`, `G10`, and `CardTerm`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CardTransactionInput {
    /// Card preset UUID or `@vault:card:<alias>` / `<alias>`.
    #[serde(default)]
    pub card_preset_id: Option<String>,
    #[serde(default)]
    pub profile_id: Option<ProfileId>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub receipt_id: Option<String>,
    pub merchant_origin: String,
    #[serde(default)]
    pub amount_cents: Option<u64>,
    #[serde(default)]
    pub currency: Option<String>,
    /// `'approved'` | `'soft_decline'` | `'hard_decline'` | `'3ds_failed'` | `'declined'`
    /// | `'staged'` | `'aborted'` | `'blocked_coherence'`.
    pub outcome: String,
    #[serde(default)]
    pub decline_code: Option<String>,
    /// `'none'` | `'frictionless'` | `'challenge_passed'` | `'challenge_failed'`.
    #[serde(default)]
    pub three_ds_status: Option<String>,
    #[serde(default)]
    pub fill_to_submit_ms: Option<u64>,
    #[serde(default)]
    pub submitted_by_human: Option<bool>,
}

/// Returned after recording a card transaction outcome (`POST /cards/transactions`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardTransactionOutcomeView {
    pub transaction: hollow_store::CardTransactionRecord,
    pub velocity: hollow_store::CardVelocitySummary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_status: Option<String>,
}

// ---------------------------------------------------------------------------
// Input Normalization, Sealing & Blind Masking
// ---------------------------------------------------------------------------

pub fn build_sealed_preset(
    input: &AutofillPresetInput,
    existing: Option<(&AutofillPresetRecord, &SealedAutofillPayload)>,
) -> Result<
    (
        AutofillPresetKind,
        u8,
        AutofillPresetMetadata,
        SealedAutofillPayload,
    ),
    ApiError,
> {
    let kind = if let Some((rec, _)) = existing {
        rec.kind
    } else {
        AutofillPresetKind::from_str_strict(&input.kind)
            .map_err(|e| ApiError::BadRequest(e.to_string()))?
    };
    let tier = input.tier.unwrap_or_else(|| kind.default_tier()).min(2);

    let allowed_origins = input
        .allowed_origins
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();

    match kind {
        AutofillPresetKind::Card => {
            let prev = match existing {
                Some((
                    rec,
                    SealedAutofillPayload::Card {
                        number,
                        cvv,
                        exp_month,
                        exp_year,
                        cardholder_name,
                        billing_postal_code,
                        billing_address_line1,
                        billing_city,
                        billing_region,
                        billing_country,
                    },
                )) => Some((
                    rec,
                    number,
                    cvv,
                    *exp_month,
                    *exp_year,
                    cardholder_name,
                    billing_postal_code,
                    billing_address_line1,
                    billing_city,
                    billing_region,
                    billing_country,
                )),
                _ => None,
            };
            let raw_num = input
                .card_number
                .as_deref()
                .map(digits_only)
                .filter(|d| !d.is_empty())
                .or_else(|| prev.map(|p| p.1.clone()))
                .ok_or_else(|| ApiError::BadRequest("card_number is required".into()))?;
            if !(12..=19).contains(&raw_num.len()) {
                return Err(ApiError::BadRequest(
                    "card_number must contain 12 to 19 digits".into(),
                ));
            }
            if !luhn_valid(&raw_num) {
                return Err(ApiError::BadRequest(
                    "card_number failed Luhn check digit validation".into(),
                ));
            }
            let exp_month = input
                .card_exp_month
                .or_else(|| prev.map(|p| p.3))
                .ok_or_else(|| ApiError::BadRequest("card_exp_month is required".into()))?;
            if !(1..=12).contains(&exp_month) {
                return Err(ApiError::BadRequest("card_exp_month must be 1..=12".into()));
            }
            let raw_exp_year = input
                .card_exp_year
                .or_else(|| prev.map(|p| p.4))
                .ok_or_else(|| ApiError::BadRequest("card_exp_year is required".into()))?;
            let exp_year = if (24..=99).contains(&raw_exp_year) {
                2000 + raw_exp_year
            } else {
                raw_exp_year
            };
            if !(2024..=2099).contains(&exp_year) {
                return Err(ApiError::BadRequest(
                    "card_exp_year must be a valid year (24..=99 or 2024..=2099)".into(),
                ));
            }
            let cardholder_name = clean_opt(input.cardholder_name.as_deref())
                .or_else(|| prev.map(|p| p.5.clone()))
                .ok_or_else(|| ApiError::BadRequest("cardholder_name is required".into()))?;
            let cvv = input
                .card_cvv
                .as_deref()
                .map(digits_only)
                .filter(|d| !d.is_empty())
                .or_else(|| prev.and_then(|p| p.2.clone()));
            if let Some(ref c) = cvv {
                if !(3..=4).contains(&c.len()) {
                    return Err(ApiError::BadRequest(
                        "card_cvv must be 3 or 4 digits".into(),
                    ));
                }
            }
            let billing_postal_code = clean_opt(input.billing_postal_code.as_deref())
                .or_else(|| clean_opt(input.postal_code.as_deref()))
                .or_else(|| prev.and_then(|p| p.6.clone()));
            let billing_address_line1 = clean_opt(input.address_line1.as_deref())
                .or_else(|| prev.and_then(|p| p.7.clone()));
            let billing_city = clean_opt(input.billing_city.as_deref())
                .or_else(|| clean_opt(input.city.as_deref()))
                .or_else(|| prev.and_then(|p| p.8.clone()))
                .or_else(|| prev.and_then(|p| p.0.metadata.billing_city.clone()));
            let billing_region = clean_opt(input.billing_region.as_deref())
                .or_else(|| clean_opt(input.state.as_deref()))
                .or_else(|| prev.and_then(|p| p.9.clone()))
                .or_else(|| prev.and_then(|p| p.0.metadata.billing_region.clone()));
            let billing_country = clean_opt(input.billing_country.as_deref())
                .or_else(|| clean_opt(input.country_code.as_deref()))
                .or_else(|| clean_opt(input.country.as_deref()))
                .or_else(|| prev.and_then(|p| p.10.clone()))
                .or_else(|| prev.and_then(|p| p.0.metadata.billing_country.clone()))
                .or_else(|| prev.and_then(|p| p.0.country_code.clone()))
                .map(|c| c.to_ascii_uppercase());
            let issuer_country = clean_opt(input.issuer_country.as_deref())
                .or_else(|| prev.and_then(|p| p.0.metadata.issuer_country.clone()))
                .map(|c| c.to_ascii_uppercase());
            let card_status = clean_opt(input.card_status.as_deref())
                .map(|s| s.to_ascii_lowercase())
                .or_else(|| prev.and_then(|p| p.0.metadata.card_status.clone()))
                .or_else(|| Some("ready".into()));
            let cooldown_until =
                if card_status.as_deref() == Some("ready") && input.card_status.is_some() {
                    None
                } else {
                    prev.and_then(|p| p.0.metadata.cooldown_until.clone())
                };

            let brand = detect_card_brand(&raw_num).to_string();
            let last4 = raw_num[raw_num.len() - 4..].to_string();
            let bin_prefix = (raw_num.len() >= 6).then(|| raw_num[..6].to_string());
            let mut available = vec![
                "card_number".to_string(),
                "card_exp_month".to_string(),
                "card_exp_year".to_string(),
                "cardholder_name".to_string(),
            ];
            if cvv.is_some() {
                available.push("card_cvv".to_string());
            }
            if billing_postal_code.is_some() {
                available.push("billing_postal_code".to_string());
            }
            if billing_address_line1.is_some() {
                available.push("billing_address_line1".to_string());
            }
            if billing_city.is_some() {
                available.push("billing_city".to_string());
            }
            if billing_region.is_some() {
                available.push("billing_region".to_string());
            }
            if billing_country.is_some() {
                available.push("billing_country".to_string());
            }

            let meta = AutofillPresetMetadata {
                card_brand: Some(brand.clone()),
                last4: Some(last4.clone()),
                exp_month: Some(exp_month),
                exp_year: Some(exp_year),
                max_amount_cents: input.max_amount_cents,
                allowed_currencies: input
                    .allowed_currencies
                    .iter()
                    .map(|c| c.trim().to_ascii_uppercase())
                    .filter(|c| !c.is_empty())
                    .collect(),
                allowed_merchants: input
                    .allowed_merchants
                    .iter()
                    .map(|m| m.trim().to_ascii_lowercase())
                    .filter(|m| !m.is_empty())
                    .collect(),
                require_known_psp_iframe: input.require_known_psp_iframe.unwrap_or(true),
                allowed_origins,
                masked_summary: Some(format!("{brand} •••• {last4} ({exp_month:02}/{exp_year})")),
                available_fields: available,
                billing_country: billing_country.clone(),
                billing_region: billing_region.clone(),
                billing_city: billing_city.clone(),
                bin_prefix,
                issuer_country,
                card_status,
                cooldown_until,
                ..Default::default()
            };
            let payload = SealedAutofillPayload::Card {
                number: raw_num,
                cvv,
                exp_month,
                exp_year,
                cardholder_name,
                billing_postal_code,
                billing_address_line1,
                billing_city,
                billing_region,
                billing_country,
            };
            // Cards are always Tier 2 (financial).
            Ok((kind, 2, meta, payload))
        }
        AutofillPresetKind::Personal => {
            let full_name = clean_opt(input.full_name.as_deref()).or_else(|| {
                match (
                    clean_opt(input.first_name.as_deref()),
                    clean_opt(input.last_name.as_deref()),
                ) {
                    (Some(f), Some(l)) => Some(format!("{f} {l}")),
                    (Some(f), None) => Some(f),
                    (None, Some(l)) => Some(l),
                    (None, None) => None,
                }
            });
            let first_name = clean_opt(input.first_name.as_deref()).or_else(|| {
                full_name
                    .as_deref()
                    .and_then(|n| n.split_whitespace().next())
                    .map(str::to_string)
            });
            let last_name = clean_opt(input.last_name.as_deref()).or_else(|| {
                full_name
                    .as_deref()
                    .and_then(|n| n.split_whitespace().skip(1).last())
                    .map(str::to_string)
            });
            let email = clean_opt(input.email.as_deref());
            let phone = clean_opt(input.phone.as_deref());
            let address_line1 = clean_opt(input.address_line1.as_deref());
            let address_line2 = clean_opt(input.address_line2.as_deref());
            let city = clean_opt(input.city.as_deref());
            let state = clean_opt(input.state.as_deref());
            let postal_code = clean_opt(input.postal_code.as_deref());
            let country = clean_opt(input.country.as_deref());
            let date_of_birth = clean_opt(input.date_of_birth.as_deref());
            let gov_id_number = clean_opt(input.gov_id_number.as_deref());
            let shipping_notes = clean_opt(input.shipping_notes.as_deref());

            let mut available = Vec::new();
            for (k, present) in [
                ("full_name", full_name.is_some()),
                ("first_name", first_name.is_some()),
                ("last_name", last_name.is_some()),
                ("email", email.is_some()),
                ("phone", phone.is_some()),
                ("address_line1", address_line1.is_some()),
                ("address_line2", address_line2.is_some()),
                ("city", city.is_some()),
                ("state", state.is_some()),
                ("postal_code", postal_code.is_some()),
                ("country", country.is_some()),
                ("date_of_birth", date_of_birth.is_some()),
                ("gov_id_number", gov_id_number.is_some()),
                ("shipping_notes", shipping_notes.is_some()),
            ] {
                if present {
                    available.push(k.to_string());
                }
            }
            if available.is_empty() {
                return Err(ApiError::BadRequest(
                    "personal preset must provide at least one field".into(),
                ));
            }
            let summary_parts: Vec<String> = [
                full_name.as_deref().map(mask_name),
                email.as_deref().map(mask_email),
                city.clone(),
            ]
            .into_iter()
            .flatten()
            .collect();
            let has_gov_id = gov_id_number.is_some() || date_of_birth.is_some();
            let effective_tier = if has_gov_id { tier.max(2) } else { tier };

            let meta = AutofillPresetMetadata {
                allowed_origins,
                masked_summary: Some(if summary_parts.is_empty() {
                    format!("{} fields", available.len())
                } else {
                    summary_parts.join(" · ")
                }),
                available_fields: available,
                has_gov_id,
                ..Default::default()
            };
            let payload = SealedAutofillPayload::Personal {
                full_name,
                first_name,
                last_name,
                email,
                phone,
                address_line1,
                address_line2,
                city,
                state,
                postal_code,
                country,
                date_of_birth,
                gov_id_number,
                shipping_notes,
            };
            Ok((kind, effective_tier, meta, payload))
        }
        AutofillPresetKind::Entity => {
            let legal_name = clean_opt(input.legal_name.as_deref()).ok_or_else(|| {
                ApiError::BadRequest("legal_name is required for entity preset".into())
            })?;
            let trade_name = clean_opt(input.trade_name.as_deref());
            let tax_id = clean_opt(input.tax_id.as_deref());
            let billing_email = clean_opt(input.billing_email.as_deref())
                .or_else(|| clean_opt(input.email.as_deref()));
            let billing_phone = clean_opt(input.billing_phone.as_deref())
                .or_else(|| clean_opt(input.phone.as_deref()));
            let address_line1 = clean_opt(input.address_line1.as_deref());
            let address_line2 = clean_opt(input.address_line2.as_deref());
            let city = clean_opt(input.city.as_deref());
            let state = clean_opt(input.state.as_deref());
            let postal_code = clean_opt(input.postal_code.as_deref());
            let country = clean_opt(input.country.as_deref());
            let iban = clean_opt(input.iban.as_deref());
            let bsb_account = clean_opt(input.bsb_account.as_deref());

            let mut available = vec!["legal_name".to_string()];
            for (k, present) in [
                ("trade_name", trade_name.is_some()),
                ("tax_id", tax_id.is_some()),
                ("billing_email", billing_email.is_some()),
                ("billing_phone", billing_phone.is_some()),
                ("address_line1", address_line1.is_some()),
                ("address_line2", address_line2.is_some()),
                ("city", city.is_some()),
                ("state", state.is_some()),
                ("postal_code", postal_code.is_some()),
                ("country", country.is_some()),
                ("iban", iban.is_some()),
                ("bsb_account", bsb_account.is_some()),
            ] {
                if present {
                    available.push(k.to_string());
                }
            }
            let last4 = iban.as_deref().or(tax_id.as_deref()).map(mask_last4);
            let effective_tier = if iban.is_some() || tax_id.is_some() {
                2
            } else {
                tier
            };
            let meta = AutofillPresetMetadata {
                last4: last4.clone(),
                allowed_origins,
                masked_summary: Some(match last4 {
                    Some(ref l4) => format!("{legal_name} · •••• {l4}"),
                    None => legal_name.clone(),
                }),
                available_fields: available,
                ..Default::default()
            };
            let payload = SealedAutofillPayload::Entity {
                legal_name,
                trade_name,
                tax_id,
                billing_email,
                billing_phone,
                address_line1,
                address_line2,
                city,
                state,
                postal_code,
                country,
                iban,
                bsb_account,
            };
            Ok((kind, effective_tier, meta, payload))
        }
        AutofillPresetKind::Document => {
            let filename = clean_opt(input.doc_filename.as_deref())
                .ok_or_else(|| ApiError::BadRequest("doc_filename is required".into()))?;
            if filename.contains('/') || filename.contains('\\') || filename.contains("..") {
                return Err(ApiError::BadRequest(
                    "doc_filename must be a plain filename without path separators".into(),
                ));
            }
            let mime_type =
                clean_opt(input.doc_mime.as_deref()).unwrap_or_else(|| "application/pdf".into());
            let doc_type =
                clean_opt(input.doc_type.as_deref()).unwrap_or_else(|| "document".into());
            let content_base64 = clean_opt(input.doc_base64.as_deref())
                .ok_or_else(|| ApiError::BadRequest("doc_base64 is required".into()))?;
            let decoded = decode_standard_base64(&content_base64)
                .map_err(|e| ApiError::BadRequest(format!("invalid doc_base64: {e}")))?;
            if decoded.is_empty() || decoded.len() > MAX_DOCUMENT_BYTES {
                return Err(ApiError::BadRequest(format!(
                    "document size must be 1..={MAX_DOCUMENT_BYTES} bytes"
                )));
            }
            let meta = AutofillPresetMetadata {
                allowed_origins,
                masked_summary: Some(format!(
                    "{filename} ({doc_type}, {} KB)",
                    decoded.len().div_ceil(1024)
                )),
                available_fields: vec!["document".into()],
                doc_filename: Some(filename.clone()),
                doc_mime: Some(mime_type.clone()),
                doc_type: Some(doc_type.clone()),
                doc_bytes: Some(decoded.len()),
                expires_at: clean_opt(input.expires_at.as_deref()),
                ..Default::default()
            };
            let payload = SealedAutofillPayload::Document {
                filename,
                mime_type,
                doc_type,
                content_base64,
            };
            Ok((kind, 2, meta, payload))
        }
    }
}

// ---------------------------------------------------------------------------
// Post-Fill Redaction Shield & Hard Post-Card Non-Submit Click Freeze
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ShieldEntry {
    raw_secret: String,
    opaque_token: String,
}

#[derive(Debug, Default)]
struct ProfileShieldState {
    entries: Vec<ShieldEntry>,
    /// Origins on which a Card / Tier-2 financial preset was injected.
    /// While frozen, the agent is hard-blocked from clicking Pay / Submit.
    frozen_card_origins: HashMap<String, String>,
}

/// Shared post-fill redaction & non-submit click freeze state across the runner.
#[derive(Clone, Default)]
pub struct RedactionShield {
    by_profile: Arc<Mutex<HashMap<ProfileId, ProfileShieldState>>>,
}

impl RedactionShield {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers blind-filled secret values for scrubbing from subsequent DOM/LLM
    /// observations, and activates the hard post-card non-submit freeze for card fills.
    pub fn record_fill(
        &self,
        profile_id: Option<ProfileId>,
        origin: &str,
        preset_alias: &str,
        kind: AutofillPresetKind,
        filled_values: &[(String, String)],
    ) {
        let Some(pid) = profile_id else { return };
        let mut guard = self.by_profile.lock().unwrap_or_else(|e| e.into_inner());
        let state = guard.entry(pid).or_default();
        let prefix = match kind {
            AutofillPresetKind::Card => "card",
            AutofillPresetKind::Personal => "preset",
            AutofillPresetKind::Entity => "entity",
            AutofillPresetKind::Document => "doc",
        };
        for (field_key, raw) in filled_values {
            let trimmed = raw.trim();
            // Skip tiny tokens (e.g. "12" month) that would over-redact benign UI text.
            if trimmed.len() < 4 {
                continue;
            }
            let opaque = format!("[REDACTED:{{{{{prefix}:{preset_alias}.{field_key}}}}}]");
            state.entries.push(ShieldEntry {
                raw_secret: trimmed.to_string(),
                opaque_token: opaque.clone(),
            });
            // Also redact spaced/grouped PAN representations (e.g. "4242 4242 4242 4242").
            if field_key == "card_number" && trimmed.len() >= 12 {
                let grouped = trimmed
                    .as_bytes()
                    .chunks(4)
                    .map(|c| std::str::from_utf8(c).unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join(" ");
                state.entries.push(ShieldEntry {
                    raw_secret: grouped,
                    opaque_token: opaque.clone(),
                });
                let dashed = trimmed
                    .as_bytes()
                    .chunks(4)
                    .map(|c| std::str::from_utf8(c).unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join("-");
                state.entries.push(ShieldEntry {
                    raw_secret: dashed,
                    opaque_token: opaque,
                });
            }
        }
        if kind == AutofillPresetKind::Card {
            let host = extract_origin_host(origin).unwrap_or_else(|| origin.to_ascii_lowercase());
            state.frozen_card_origins.insert(
                host,
                format!(
                    "Saved card {{{{card:{preset_alias}}}}} was filled on {origin}. Hollow never submits orders automatically — please review the checkout and click Pay yourself."
                ),
            );
        }
    }

    /// Scrubs any blind-filled secret values from text before it enters an LLM prompt or log.
    pub fn scrub_text(&self, profile_id: &ProfileId, input: &str) -> String {
        let entries = {
            let guard = self.by_profile.lock().unwrap_or_else(|e| e.into_inner());
            let Some(state) = guard.get(profile_id) else {
                return input.to_string();
            };
            state.entries.clone()
        };
        let mut out = input.to_string();
        for e in &entries {
            if out.contains(&e.raw_secret) {
                out = out.replace(&e.raw_secret, &e.opaque_token);
            }
        }
        out
    }

    /// Scrubs a live [`PageSnapshot`] in place so subsequent agent turns never see
    /// plaintext card PANs, CVVs, or blind-filled personal details.
    pub fn scrub_snapshot(&self, profile_id: &ProfileId, snap: &mut PageSnapshot) {
        let has_entries = {
            let guard = self.by_profile.lock().unwrap_or_else(|e| e.into_inner());
            guard.get(profile_id).is_some_and(|s| !s.entries.is_empty())
        };
        if !has_entries {
            return;
        }
        snap.text = self.scrub_text(profile_id, &snap.text);
        for el in &mut snap.elements {
            if let Some(ref val) = el.value {
                let scrubbed = self.scrub_text(profile_id, val);
                el.value = Some(scrubbed);
            }
            if !el.name.is_empty() {
                el.name = self.scrub_text(profile_id, &el.name);
            }
        }
    }

    /// Returns `Some(reason)` when a Saved Card has been filled on the active origin,
    /// enforcing a hard non-submit click freeze until the human completes checkout.
    pub fn post_card_freeze_reason(
        &self,
        profile_id: &ProfileId,
        current_url: &str,
    ) -> Option<String> {
        let host = extract_origin_host(current_url)?;
        let guard = self.by_profile.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(profile_id)
            .and_then(|s| s.frozen_card_origins.get(&host))
            .cloned()
    }

    pub fn clear_profile(&self, profile_id: &ProfileId) {
        let mut guard = self.by_profile.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(profile_id);
    }
}

// ---------------------------------------------------------------------------
// Pending Fill Approval Coordinator
// ---------------------------------------------------------------------------

struct PendingApprovalEntry {
    view: PendingFillApprovalView,
    created_instant: Instant,
    consumed: bool,
}

pub struct AutofillCoordinator {
    service: Arc<Service>,
    launcher: Arc<Launcher>,
    data_root: PathBuf,
    shield: RedactionShield,
    pending: Mutex<HashMap<String, PendingApprovalEntry>>,
    last_card_fill_ts: Mutex<HashMap<(Option<ProfileId>, String), Instant>>,
}

impl AutofillCoordinator {
    pub fn new(
        service: Arc<Service>,
        launcher: Arc<Launcher>,
        data_root: PathBuf,
        shield: RedactionShield,
    ) -> Self {
        Self {
            service,
            launcher,
            data_root,
            shield,
            pending: Mutex::new(HashMap::new()),
            last_card_fill_ts: Mutex::new(HashMap::new()),
        }
    }

    /// Returns elapsed milliseconds since the most recent card fill for `(profile_id, card_id)` (`G10`).
    pub fn elapsed_since_card_fill_ms(
        &self,
        profile_id: Option<ProfileId>,
        card_preset_id: &str,
    ) -> Option<u64> {
        let guard = self
            .last_card_fill_ts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard
            .get(&(profile_id, card_preset_id.to_string()))
            .or_else(|| guard.get(&(None, card_preset_id.to_string())))
            .map(|ts| ts.elapsed().as_millis() as u64)
    }

    pub fn shield(&self) -> &RedactionShield {
        &self.shield
    }

    /// Scans same-process and cross-origin OOPIF frames via `hollow_cdp::autofill`.
    pub async fn scan(
        &self,
        client: &hollow_cdp::CdpClient,
        custom_keys: &[String],
    ) -> Result<AutofillScan, ApiError> {
        client
            .autofill_scan(custom_keys)
            .await
            .map_err(|e| ApiError::Internal(format!("autofill scan failed: {e}")))
    }

    /// Lists all active (unconsumed, unexpired) fill approval requests.
    pub fn list_pending(&self) -> Vec<PendingFillApprovalView> {
        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, e| !e.consumed && e.created_instant.elapsed() <= APPROVAL_TTL);
        let mut out: Vec<_> = guard.values().map(|e| e.view.clone()).collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        out
    }

    /// Creates a new pending fill approval request with deterministic `(origin, dom_form_hash)`
    /// binding, policy guardrail checks, and a 90-second single-use approval nonce.
    pub async fn request_approval(
        &self,
        req: RequestFillApprovalBody,
    ) -> Result<PendingFillApprovalView, ApiError> {
        let origin = req.origin.trim().to_string();
        if origin.is_empty() {
            return Err(ApiError::BadRequest("origin must not be empty".into()));
        }
        let preset = self
            .service
            .get_autofill_preset_by_alias(&req.preset_alias)
            .await?;

        // Build field list with minimum-necessary defaults (Tier 1 defaults to required fields).
        let fields = build_proposed_fields(&preset, req.fields);
        if fields.is_empty() {
            return Err(ApiError::BadRequest(
                "preset has no applicable fields to fill".into(),
            ));
        }

        // Evaluate profile lock, geo-country coherence, spend cap, currency, merchant, and PSP iframe.
        let mut guardrails = Vec::new();
        let mut hard_blocked = false;

        if let Some(locked_pid) = preset.profile_id {
            match req.profile_id {
                Some(pid) if pid == locked_pid => {
                    guardrails.push(AutofillGuardrail {
                        code: "profile_lock_ok".into(),
                        severity: "ok".into(),
                        message: "Preset matches its locked Hollow profile.".into(),
                    });
                }
                _ => {
                    hard_blocked = true;
                    guardrails.push(AutofillGuardrail {
                        code: "profile_lock_mismatch".into(),
                        severity: "block".into(),
                        message: format!(
                            "Preset {:?} is locked to profile {locked_pid} and cannot be filled in another profile.",
                            preset.alias
                        ),
                    });
                }
            }
        }

        // Geo-country coherence check when profile has an attached proxy/identity country.
        if let (Some(pid), Some(ref preset_cc)) = (req.profile_id, &preset.country_code) {
            if let Ok(Some(proxy)) = self.service.profile_proxy(&pid).await {
                if let Some(ref proxy_cc) = proxy.expected_country {
                    if !proxy_cc.eq_ignore_ascii_case(preset_cc) {
                        guardrails.push(AutofillGuardrail {
                            code: "geo_country_mismatch".into(),
                            severity: "warning".into(),
                            message: format!(
                                "Preset country ({preset_cc}) differs from profile proxy exit country ({proxy_cc})."
                            ),
                        });
                    }
                }
            }
        }

        // Card-specific guardrails: CardTerm burn/expiry, G9 velocity cooldown, G8 billing geo, spend cap, currency, merchant allowlist, known PCI PSP iframe.
        if preset.kind == AutofillPresetKind::Card {
            if preset.metadata.card_status.as_deref() == Some("burned") {
                hard_blocked = true;
                guardrails.push(AutofillGuardrail {
                    code: "card_status_burned".into(),
                    severity: "block".into(),
                    message: format!(
                        "Card {:?} is marked Burned (CardTerm=0.0) and cannot be submitted.",
                        preset.label
                    ),
                });
            }
            if let Ok(vel) = self
                .service
                .summarize_card_velocity(
                    Some(&preset.id),
                    req.profile_id.as_ref(),
                    preset.metadata.cooldown_until.as_deref(),
                )
                .await
            {
                if vel.hard_decline_seen {
                    hard_blocked = true;
                    guardrails.push(AutofillGuardrail {
                        code: "card_hard_decline_burned".into(),
                        severity: "block".into(),
                        message: "Card has recorded an unrecoverable hard decline (CardTerm=0.0)."
                            .into(),
                    });
                } else if vel.effective_failed_attempts_for_g9() >= 3 {
                    hard_blocked = true;
                    guardrails.push(AutofillGuardrail {
                        code: "card_velocity_cooldown".into(),
                        severity: "block".into(),
                        message: format!(
                            "Gate G9 velocity cooldown active ({} consecutive declines, {} attempts in 15m); reset cooldown or wait before retrying.",
                            vel.consecutive_declines, vel.attempts_15m
                        ),
                    });
                } else if vel.effective_failed_attempts_for_g9() >= 1 {
                    guardrails.push(AutofillGuardrail {
                        code: "card_velocity_elevated".into(),
                        severity: "warning".into(),
                        message: format!(
                            "Gate G9 caution: {} recent decline(s) / {} attempts in 15m.",
                            vel.consecutive_declines, vel.attempts_15m
                        ),
                    });
                }
                if vel.evaluate_g10_cadence() == Some(false) {
                    guardrails.push(AutofillGuardrail {
                        code: "card_g10_cadence_warning".into(),
                        severity: "warning".into(),
                        message: "Gate G10 caution: prior checkout showed <1.5s machine cadence or a failed 3DS step-up.".into(),
                    });
                }
            }
            if let Some(pid) = req.profile_id {
                let card_cc = preset
                    .metadata
                    .billing_country
                    .as_deref()
                    .or(preset.country_code.as_deref());
                if let Some(bcc) = card_cc {
                    let egress_cc = self.service.resolve_profile_egress_country(&pid).await;
                    if let Some(ref ecc) = egress_cc {
                        if !ecc.eq_ignore_ascii_case(bcc) {
                            guardrails.push(AutofillGuardrail {
                                code: "billing_geo_mismatch".into(),
                                severity: "warning".into(),
                                message: format!(
                                    "Gate G8 mismatch: card billing country ({bcc}) differs from profile egress geo ({ecc})."
                                ),
                            });
                        }
                    }
                }
            }
            let origin_host = extract_origin_host(&origin).unwrap_or_default();
            if !preset.metadata.allowed_merchants.is_empty() {
                let matched = preset
                    .metadata
                    .allowed_merchants
                    .iter()
                    .any(|m| origin_host == *m || origin_host.ends_with(&format!(".{m}")));
                if !matched {
                    hard_blocked = true;
                    guardrails.push(AutofillGuardrail {
                        code: "merchant_not_allowed".into(),
                        severity: "block".into(),
                        message: format!(
                            "Origin {origin_host:?} is not in this card's allowed merchants list."
                        ),
                    });
                }
            }
            if let Some(ref curr_raw) = req.currency {
                let curr = curr_raw.trim().to_ascii_uppercase();
                if !curr.is_empty()
                    && !preset.metadata.allowed_currencies.is_empty()
                    && !preset
                        .metadata
                        .allowed_currencies
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case(&curr))
                {
                    hard_blocked = true;
                    guardrails.push(AutofillGuardrail {
                        code: "currency_not_allowed".into(),
                        severity: "block".into(),
                        message: format!(
                            "Checkout currency {curr} is not permitted by this card preset."
                        ),
                    });
                }
            }
            if let (Some(cap), Some(ref total_str)) =
                (preset.metadata.max_amount_cents, &req.visible_total)
            {
                if let Some(parsed_cents) = parse_amount_cents(total_str) {
                    if parsed_cents > cap {
                        hard_blocked = true;
                        guardrails.push(AutofillGuardrail {
                            code: "spend_cap_exceeded".into(),
                            severity: "block".into(),
                            message: format!(
                                "Visible checkout total ({total_str}) exceeds this card's per-fill cap ({:.2}).",
                                cap as f64 / 100.0
                            ),
                        });
                    } else {
                        guardrails.push(AutofillGuardrail {
                            code: "spend_cap_ok".into(),
                            severity: "ok".into(),
                            message: format!(
                                "Visible total ({total_str}) is within per-fill cap ({:.2}).",
                                cap as f64 / 100.0
                            ),
                        });
                    }
                }
            }
            if preset.metadata.require_known_psp_iframe {
                if let Some(ref frame_orig) = req.frame_origin {
                    let fhost = extract_origin_host(frame_orig).unwrap_or_default();
                    let same_origin = fhost == origin_host && !fhost.is_empty();
                    let known_psp = is_payment_field_host(&fhost)
                        || (preset.metadata.allowed_origins.is_empty()
                            && is_loopback_host(&origin_host)
                            && is_loopback_host(&fhost))
                        || preset
                            .metadata
                            .allowed_origins
                            .iter()
                            .any(|o| domain_matches(&fhost, o))
                        || preset
                            .metadata
                            .allowed_merchants
                            .iter()
                            .any(|m| domain_matches(&fhost, m));
                    if !same_origin && !known_psp {
                        guardrails.push(AutofillGuardrail {
                            code: "unrecognized_payment_iframe".into(),
                            severity: "warning".into(),
                            message: format!(
                                "Card frame host {fhost:?} is not a recognized PCI processor or same-origin host."
                            ),
                        });
                    }
                }
            }
        }

        // Live CDP OOPIF scan when attached to a running profile browser:
        // record permitted cross-origin frame origins for operator approval &
        // pin enforcement, and immediately release flattened child sessions so
        // `Target.setAutoAttach` is never held open across the 90s human gate.
        let mut frame_origin = req.frame_origin;
        let mut frame_origins: Vec<String> = Vec::new();
        if let Some(pid) = req.profile_id {
            if let Some(debug_port) = self.launcher.debug_port(&pid).await {
                if let Ok(targets) = hollow_cdp::list_targets(debug_port).await {
                    if let Ok(target) = hollow_cdp::preferred_page(&targets) {
                        if let Ok(client) = hollow_cdp::CdpClient::connect_with_timeout(
                            &target.ws_url,
                            Duration::from_secs(8),
                        )
                        .await
                        {
                            let _ = client.setup().await;
                            if let Ok(scan) = client.autofill_scan(&[]).await {
                                client.autofill_release(&scan).await;
                                frame_origins = fill_frame_origins(&preset, &scan);
                                let blocked = blocked_frame_origins(&preset, &scan);
                                let has_permitted_fields = scan
                                    .frames
                                    .iter()
                                    .filter(|f| frame_permitted(&preset, &scan.top_origin, f))
                                    .any(|f| {
                                        f.fields
                                            .iter()
                                            .any(|x| field_relevant_to_preset(preset.kind, &x.kind))
                                    });
                                if frame_origin.is_none() && !frame_origins.is_empty() {
                                    frame_origin = frame_origins.first().cloned();
                                }
                                if !blocked.is_empty() && !has_permitted_fields {
                                    hard_blocked = true;
                                    guardrails.push(AutofillGuardrail {
                                        code: "unrecognized_payment_iframe".into(),
                                        severity: "block".into(),
                                        message: format!(
                                            "Fields for {:?} exist only in unapproved cross-origin frames ({}).",
                                            preset.alias,
                                            blocked.join(", ")
                                        ),
                                    });
                                }
                            }
                            client.close().await;
                        }
                    }
                }
            }
        }

        let dom_form_hash = compute_dom_form_hash(
            &origin,
            req.form_action.as_deref(),
            &fields,
            req.visible_total.as_deref(),
            req.currency.as_deref(),
        );
        let id = Uuid::new_v4().to_string();
        let nonce = hollow_store::MasterKey::generate().to_hex();
        let now_dt = time::OffsetDateTime::now_utc();
        let created_at = now_dt
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| now_rfc3339());
        let expires_at = (now_dt + time::Duration::seconds(APPROVAL_TTL.as_secs() as i64))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| created_at.clone());

        let preset_summary = preset
            .metadata
            .masked_summary
            .clone()
            .unwrap_or_else(|| preset.label.clone());

        let view = PendingFillApprovalView {
            id: id.clone(),
            nonce,
            preset_id: preset.id,
            preset_alias: preset.alias,
            preset_kind: preset.kind,
            preset_label: preset.label,
            preset_summary,
            tier: preset.tier,
            profile_id: req.profile_id,
            task_id: req.task_id,
            origin,
            form_action: req.form_action,
            frame_origin,
            frame_origins,
            visible_total: req.visible_total,
            currency: req.currency,
            dom_form_hash,
            fields,
            guardrails,
            hard_blocked,
            non_submit_enforced: true,
            created_at,
            expires_at,
        };

        let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, e| !e.consumed && e.created_instant.elapsed() <= APPROVAL_TTL);
        guard.insert(
            id,
            PendingApprovalEntry {
                view: view.clone(),
                created_instant: Instant::now(),
                consumed: false,
            },
        );
        Ok(view)
    }

    /// Consumes a single-use approval nonce, verifies origin & total immutability,
    /// decrypts ONLY the checked fields, injects via CDP (if browser running),
    /// activates Post-Fill Redaction Shield + Hard Post-Card Click Freeze, and
    /// writes an immutable metadata-only Fill Receipt.
    pub async fn approve_and_execute(
        &self,
        approval_id: &str,
        body: ApproveFillBody,
    ) -> Result<ExecuteFillResult, ApiError> {
        let entry_view = {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .get_mut(approval_id)
                .ok_or_else(|| ApiError::NotFound(format!("fill approval {approval_id}")))?;
            if entry.consumed {
                return Err(ApiError::Conflict {
                    message: "fill approval nonce was already consumed (replay rejected)".into(),
                    detail: None,
                });
            }
            if entry.created_instant.elapsed() > APPROVAL_TTL {
                entry.consumed = true;
                return Err(ApiError::Conflict {
                    message: "fill approval expired after 90 seconds; request a fresh fill prompt"
                        .into(),
                    detail: None,
                });
            }
            let nonce_ok: bool = entry
                .view
                .nonce
                .as_bytes()
                .ct_eq(body.nonce.trim().as_bytes())
                .into();
            if !nonce_ok {
                return Err(ApiError::BadRequest(
                    "invalid single-use approval nonce".into(),
                ));
            }
            if entry.view.hard_blocked {
                return Err(ApiError::Conflict {
                    message: "fill is hard-blocked by card/profile policy guardrails".into(),
                    detail: None,
                });
            }
            // Mark consumed atomically BEFORE decrypting or injecting.
            entry.consumed = true;
            entry.view.clone()
        };

        // Verify form/origin/total did not mutate between prompt and approval!
        let origin_drifted = body
            .current_origin
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some_and(|cur| !cur.eq_ignore_ascii_case(&entry_view.origin));
        let total_drifted = match (
            entry_view.visible_total.as_deref().map(str::trim),
            body.current_visible_total.as_deref().map(str::trim),
        ) {
            (Some(exp), Some(cur)) if !cur.is_empty() => exp != cur,
            _ => false,
        };
        let hash_drifted = body
            .current_dom_form_hash
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some_and(|cur| cur != entry_view.dom_form_hash);

        if origin_drifted || total_drifted || hash_drifted {
            let receipt = AutofillReceiptRecord {
                id: Uuid::new_v4().to_string(),
                task_id: entry_view.task_id.clone(),
                profile_id: entry_view.profile_id,
                origin: entry_view.origin.clone(),
                preset_id: entry_view.preset_id.clone(),
                preset_alias: entry_view.preset_alias.clone(),
                preset_kind: entry_view.preset_kind,
                preset_label: entry_view.preset_label.clone(),
                fields_filled: Vec::new(),
                approval_source: body.approval_source.clone(),
                visible_total: body
                    .current_visible_total
                    .clone()
                    .or_else(|| entry_view.visible_total.clone()),
                status: "aborted_mutated".into(),
                submitted_by_human: false,
                created_at: now_rfc3339(),
            };
            let _ = self.service.record_autofill_receipt(&receipt).await;
            return Err(ApiError::Conflict {
                message:
                    "fill aborted: target origin, checkout total, or form hash mutated before injection"
                        .into(),
                detail: None,
            });
        }

        // Determine the exact subset of fields the user checked.
        let allowed_keys: HashSet<String> = match body.selected_fields {
            Some(ref chosen) => chosen.iter().map(|s| s.trim().to_string()).collect(),
            None => entry_view
                .fields
                .iter()
                .filter(|f| f.selected_by_default)
                .map(|f| f.field_key.clone())
                .collect(),
        };
        if allowed_keys.is_empty() {
            return Err(ApiError::BadRequest(
                "select at least one field to fill".into(),
            ));
        }

        // Decrypt sealed preset ONLY now, after nonce + drift verification succeeded.
        let preset_record = self
            .service
            .get_autofill_preset_record(&entry_view.preset_id)
            .await?;
        let payload = self
            .service
            .open_autofill_payload(&entry_view.preset_id)
            .await?;

        let field_map = extract_decrypted_fields(&payload);
        let mut to_inject: Vec<(ProposedFillField, String)> = Vec::new();
        for f in &entry_view.fields {
            let key_selected = allowed_keys.contains(&f.field_key)
                || (allowed_keys.contains("card_exp")
                    && matches!(f.field_key.as_str(), "card_exp_month" | "card_exp_year"));
            if !key_selected {
                continue;
            }
            if let Some(val) = field_map.get(&f.field_key) {
                to_inject.push((f.clone(), val.clone()));
            }
        }
        if to_inject.is_empty() {
            return Err(ApiError::BadRequest(
                "none of the selected fields are present in the encrypted preset".into(),
            ));
        }

        // Perform live CDP injection (including cross-origin OOPIF frames) when a
        // running profile browser is attached.
        let mut cdp_injected_count = 0usize;
        if let Some(pid) = entry_view.profile_id {
            if let Some(debug_port) = self.launcher.debug_port(&pid).await {
                if let Ok(targets) = hollow_cdp::list_targets(debug_port).await {
                    if let Ok(target) = hollow_cdp::preferred_page(&targets) {
                        // Live browser origin check: refuse if active browser navigated elsewhere!
                        if let (Some(expected_host), Some(live_host)) = (
                            extract_origin_host(&entry_view.origin),
                            extract_origin_host(&target.info.url),
                        ) {
                            if expected_host != live_host {
                                self.record_aborted_mutated_receipt(
                                    &entry_view,
                                    &body.approval_source,
                                    body.current_visible_total.as_ref(),
                                )
                                .await;
                                return Err(ApiError::Conflict {
                                    message: format!(
                                        "fill aborted: live browser tab navigated to {live_host:?} (expected {expected_host:?})"
                                    ),
                                    detail: None,
                                });
                            }
                        }
                        if let Ok(client) = hollow_cdp::CdpClient::connect_with_timeout(
                            &target.ws_url,
                            Duration::from_secs(8),
                        )
                        .await
                        {
                            let _ = client.setup().await;
                            let exec_res = self
                                .execute_live_cdp_fill(
                                    &client,
                                    &entry_view,
                                    &preset_record,
                                    &payload,
                                    &allowed_keys,
                                    &to_inject,
                                )
                                .await;
                            client.close().await;
                            match exec_res {
                                Ok(count) => cdp_injected_count = count,
                                Err(msg) => {
                                    self.record_aborted_mutated_receipt(
                                        &entry_view,
                                        &body.approval_source,
                                        body.current_visible_total.as_ref(),
                                    )
                                    .await;
                                    return Err(ApiError::Conflict {
                                        message: msg,
                                        detail: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Register filled values with Post-Fill Redaction Shield + Hard Post-Card Click Freeze.
        let shield_pairs: Vec<(String, String)> = to_inject
            .iter()
            .filter(|(f, _)| f.field_key != "document")
            .map(|(f, v)| (f.field_key.clone(), v.clone()))
            .collect();
        self.shield.record_fill(
            entry_view.profile_id,
            &entry_view.origin,
            &entry_view.preset_alias,
            entry_view.preset_kind,
            &shield_pairs,
        );

        let fields_filled: Vec<String> =
            to_inject.iter().map(|(f, _)| f.field_key.clone()).collect();

        // Persist immutable metadata-only Fill Audit Receipt (ZERO raw PII/PAN!).
        let receipt = AutofillReceiptRecord {
            id: Uuid::new_v4().to_string(),
            task_id: entry_view.task_id.clone(),
            profile_id: entry_view.profile_id,
            origin: entry_view.origin.clone(),
            preset_id: entry_view.preset_id.clone(),
            preset_alias: entry_view.preset_alias.clone(),
            preset_kind: entry_view.preset_kind,
            preset_label: entry_view.preset_label.clone(),
            fields_filled: fields_filled.clone(),
            approval_source: body.approval_source,
            visible_total: entry_view.visible_total.clone(),
            status: "filled".into(),
            submitted_by_human: false,
            created_at: now_rfc3339(),
        };
        self.service.record_autofill_receipt(&receipt).await?;

        if entry_view.preset_kind == AutofillPresetKind::Card {
            {
                let mut guard = self
                    .last_card_fill_ts
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                guard.insert(
                    (entry_view.profile_id, entry_view.preset_id.clone()),
                    Instant::now(),
                );
            }
            let _ = self
                .service
                .record_card_transaction(CardTransactionInput {
                    card_preset_id: Some(entry_view.preset_id.clone()),
                    profile_id: entry_view.profile_id,
                    task_id: entry_view.task_id.clone(),
                    receipt_id: Some(receipt.id.clone()),
                    merchant_origin: entry_view.origin.clone(),
                    amount_cents: entry_view
                        .visible_total
                        .as_deref()
                        .and_then(parse_amount_cents),
                    currency: entry_view.currency.clone(),
                    outcome: "staged".into(),
                    decline_code: None,
                    three_ds_status: Some("none".into()),
                    fill_to_submit_ms: None,
                    submitted_by_human: Some(false),
                })
                .await;
        }

        Ok(ExecuteFillResult {
            approval_id: approval_id.to_string(),
            status: "filled".into(),
            fields_filled,
            cdp_injected_count,
            redaction_shield_active: true,
            post_card_click_frozen: entry_view.preset_kind == AutofillPresetKind::Card,
            receipt,
        })
    }

    pub async fn reject(
        &self,
        approval_id: &str,
        body: RejectFillBody,
    ) -> Result<AutofillReceiptRecord, ApiError> {
        let entry_view = {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard
                .get_mut(approval_id)
                .ok_or_else(|| ApiError::NotFound(format!("fill approval {approval_id}")))?;
            if entry.consumed {
                return Err(ApiError::Conflict {
                    message: "fill approval already finalized".into(),
                    detail: None,
                });
            }
            entry.consumed = true;
            entry.view.clone()
        };

        let receipt = AutofillReceiptRecord {
            id: Uuid::new_v4().to_string(),
            task_id: entry_view.task_id,
            profile_id: entry_view.profile_id,
            origin: entry_view.origin,
            preset_id: entry_view.preset_id,
            preset_alias: entry_view.preset_alias,
            preset_kind: entry_view.preset_kind,
            preset_label: entry_view.preset_label,
            fields_filled: Vec::new(),
            approval_source: body.approval_source,
            visible_total: entry_view.visible_total,
            status: "rejected".into(),
            submitted_by_human: false,
            created_at: now_rfc3339(),
        };
        self.service.record_autofill_receipt(&receipt).await?;
        Ok(receipt)
    }

    async fn record_aborted_mutated_receipt(
        &self,
        entry_view: &PendingFillApprovalView,
        approval_source: &str,
        current_visible_total: Option<&String>,
    ) {
        let receipt = AutofillReceiptRecord {
            id: Uuid::new_v4().to_string(),
            task_id: entry_view.task_id.clone(),
            profile_id: entry_view.profile_id,
            origin: entry_view.origin.clone(),
            preset_id: entry_view.preset_id.clone(),
            preset_alias: entry_view.preset_alias.clone(),
            preset_kind: entry_view.preset_kind,
            preset_label: entry_view.preset_label.clone(),
            fields_filled: Vec::new(),
            approval_source: approval_source.to_string(),
            visible_total: current_visible_total
                .cloned()
                .or_else(|| entry_view.visible_total.clone()),
            status: "aborted_mutated".into(),
            submitted_by_human: false,
            created_at: now_rfc3339(),
        };
        let _ = self.service.record_autofill_receipt(&receipt).await;
    }

    async fn execute_live_cdp_fill(
        &self,
        client: &hollow_cdp::CdpClient,
        entry_view: &PendingFillApprovalView,
        preset: &AutofillPresetRecord,
        payload: &SealedAutofillPayload,
        allowed_keys: &HashSet<String>,
        to_inject: &[(ProposedFillField, String)],
    ) -> Result<usize, String> {
        let mut injected = 0usize;
        let mut scanned_filled = false;

        if preset.kind != AutofillPresetKind::Document {
            if let Ok(scan) = client.autofill_scan(&[]).await {
                // Pin check 1: top-level page host must still match the approved origin!
                if let (Some(expected_host), Some(scan_host)) = (
                    extract_origin_host(&entry_view.origin),
                    extract_origin_host(&scan.top_origin),
                ) {
                    if expected_host != scan_host {
                        client.autofill_release(&scan).await;
                        return Err(format!(
                            "fill aborted: live page moved from {expected_host:?} to {scan_host:?} before injection"
                        ));
                    }
                }
                // Pin check 2: no new unapproved cross-origin payment/form frame may appear!
                let now_frames = fill_frame_origins(preset, &scan);
                let unapproved: Vec<String> = now_frames
                    .iter()
                    .filter(|o| !entry_view.frame_origins.contains(o))
                    .cloned()
                    .collect();
                if !unapproved.is_empty() {
                    client.autofill_release(&scan).await;
                    let hosts: Vec<String> = unapproved
                        .iter()
                        .map(|o| extract_origin_host(o).unwrap_or_else(|| o.clone()))
                        .collect();
                    return Err(format!(
                        "fill aborted: fields moved into unapproved cross-origin frames ({}) after approval",
                        hosts.join(", ")
                    ));
                }

                let writes = build_fill_writes(preset, payload, &scan, allowed_keys);
                if !writes.is_empty() {
                    let report = client.autofill_fill(&scan, &writes).await;
                    injected += report.filled.len();
                    scanned_filled = !report.filled.is_empty();
                }
                client.autofill_release(&scan).await;
            }
        }

        // Document attachments and any explicit CSS selectors not already filled by scan.
        injected += self
            .inject_via_cdp(client, payload, to_inject, scanned_filled)
            .await;
        Ok(injected)
    }

    async fn inject_via_cdp(
        &self,
        client: &hollow_cdp::CdpClient,
        payload: &SealedAutofillPayload,
        items: &[(ProposedFillField, String)],
        skip_text_if_scanned: bool,
    ) -> usize {
        let mut injected = 0usize;
        for (field, value) in items {
            let Some(ref selector) = field.selector else {
                continue;
            };
            if field.field_key == "document" {
                if let SealedAutofillPayload::Document {
                    filename,
                    content_base64,
                    ..
                } = payload
                {
                    if let Ok(bytes) = decode_standard_base64(content_base64) {
                        if let Ok(tmp_path) = write_ephemeral_doc(&self.data_root, filename, &bytes)
                        {
                            let path_str = tmp_path.to_string_lossy().to_string();
                            let ok =
                                attach_file_via_css_selector(client, selector, &path_str).await;
                            // Immediately zero and unlink the ephemeral temp file.
                            shred_file(&tmp_path);
                            if ok {
                                injected += 1;
                            }
                        }
                    }
                }
                continue;
            }
            if skip_text_if_scanned {
                continue;
            }
            // Fallback for explicit same-origin CSS selectors not matched by autocomplete scan.
            if client
                .type_text(
                    &hollow_cdp::Locator::css(selector.clone()),
                    value,
                    &hollow_cdp::TypeOptions::default(),
                )
                .await
                .is_ok()
            {
                injected += 1;
            }
        }
        injected
    }
}

/// Maps decrypted [`SealedAutofillPayload`] fields allowed by `allowed_keys`
/// onto [`FillWrite`] items across permitted frames in `scan`.
pub fn build_fill_writes(
    preset: &AutofillPresetRecord,
    payload: &SealedAutofillPayload,
    scan: &AutofillScan,
    allowed_keys: &HashSet<String>,
) -> Vec<FillWrite> {
    let mut writes = Vec::new();
    let any_section_marked = scan
        .frames
        .iter()
        .flat_map(|f| &f.fields)
        .any(|f| !f.section.is_empty());
    let has_non_billing = scan
        .frames
        .iter()
        .flat_map(|f| &f.fields)
        .any(|f| !f.kind.starts_with("cc-") && f.section != "billing");

    for frame in scan
        .frames
        .iter()
        .filter(|f| frame_permitted(preset, &scan.top_origin, f))
    {
        for field in &frame.fields {
            let k = field.kind.as_str();
            let val = match payload {
                SealedAutofillPayload::Card {
                    number,
                    cvv,
                    exp_month,
                    exp_year,
                    cardholder_name,
                    billing_postal_code,
                    billing_address_line1,
                    billing_city,
                    billing_region,
                    billing_country,
                } => {
                    let exp_allowed = allowed_keys.contains("card_exp")
                        || (allowed_keys.contains("card_exp_month")
                            && allowed_keys.contains("card_exp_year"));
                    let exp_month_allowed = allowed_keys.contains("card_exp_month")
                        || allowed_keys.contains("card_exp");
                    let exp_year_allowed =
                        allowed_keys.contains("card_exp_year") || allowed_keys.contains("card_exp");
                    let billing_ok = field.section == "billing" || !any_section_marked;
                    match k {
                        "cc-number" if allowed_keys.contains("card_number") => Some(number.clone()),
                        "cc-csc" if allowed_keys.contains("card_cvv") => cvv.clone(),
                        "cc-exp" if exp_allowed => Some(format_exp(field, *exp_month, *exp_year)),
                        "cc-exp-month" if exp_month_allowed => Some(if field.tag == "select" {
                            exp_month.to_string()
                        } else {
                            format!("{exp_month:02}")
                        }),
                        "cc-exp-year" if exp_year_allowed => {
                            Some(if field.tag != "select" && field.max_length == 2 {
                                format!("{:02}", exp_year % 100)
                            } else {
                                exp_year.to_string()
                            })
                        }
                        "cc-name" if allowed_keys.contains("cardholder_name") => {
                            Some(cardholder_name.clone())
                        }
                        "cc-given-name" if allowed_keys.contains("cardholder_name") => {
                            cardholder_name
                                .split_whitespace()
                                .next()
                                .map(str::to_string)
                        }
                        "cc-family-name" if allowed_keys.contains("cardholder_name") => {
                            let mut it = cardholder_name.split_whitespace();
                            it.next();
                            let rest: Vec<&str> = it.collect();
                            (!rest.is_empty()).then(|| rest.join(" "))
                        }
                        "postal-code"
                            if allowed_keys.contains("billing_postal_code") && billing_ok =>
                        {
                            billing_postal_code.clone()
                        }
                        "address-line1"
                            if allowed_keys.contains("billing_address_line1") && billing_ok =>
                        {
                            billing_address_line1.clone()
                        }
                        "address-level2" if allowed_keys.contains("billing_city") && billing_ok => {
                            billing_city.clone()
                        }
                        "address-level1"
                            if allowed_keys.contains("billing_region") && billing_ok =>
                        {
                            billing_region.clone()
                        }
                        "country" | "country-name"
                            if allowed_keys.contains("billing_country") && billing_ok =>
                        {
                            billing_country.clone()
                        }
                        _ => None,
                    }
                }
                SealedAutofillPayload::Personal {
                    full_name,
                    first_name,
                    last_name,
                    email,
                    phone,
                    address_line1,
                    address_line2,
                    city,
                    state,
                    postal_code,
                    country,
                    date_of_birth,
                    ..
                } => {
                    if k.starts_with("cc-") || (field.section == "billing" && has_non_billing) {
                        None
                    } else {
                        match k {
                            "name" if allowed_keys.contains("full_name") => full_name.clone(),
                            "given-name" if allowed_keys.contains("first_name") => {
                                first_name.clone()
                            }
                            "family-name" if allowed_keys.contains("last_name") => {
                                last_name.clone()
                            }
                            "email" if allowed_keys.contains("email") => email.clone(),
                            "tel" if allowed_keys.contains("phone") => phone.clone(),
                            "street-address" if allowed_keys.contains("address_line1") => {
                                match (address_line1, address_line2) {
                                    (Some(a), Some(b))
                                        if allowed_keys.contains("address_line2") =>
                                    {
                                        Some(format!("{a}, {b}"))
                                    }
                                    (Some(a), _) => Some(a.clone()),
                                    _ => None,
                                }
                            }
                            "address-line1" if allowed_keys.contains("address_line1") => {
                                address_line1.clone()
                            }
                            "address-line2" if allowed_keys.contains("address_line2") => {
                                address_line2.clone()
                            }
                            "address-level2" if allowed_keys.contains("city") => city.clone(),
                            "address-level1" if allowed_keys.contains("state") => state.clone(),
                            "postal-code" if allowed_keys.contains("postal_code") => {
                                postal_code.clone()
                            }
                            "country" | "country-name" if allowed_keys.contains("country") => {
                                country.clone()
                            }
                            "bday" | "bday-day" | "bday-month" | "bday-year"
                                if allowed_keys.contains("date_of_birth") =>
                            {
                                date_of_birth
                                    .as_deref()
                                    .and_then(|iso| format_birth(field, iso))
                            }
                            _ => None,
                        }
                    }
                }
                SealedAutofillPayload::Entity {
                    legal_name,
                    trade_name,
                    billing_email,
                    billing_phone,
                    address_line1,
                    address_line2,
                    city,
                    state,
                    postal_code,
                    country,
                    ..
                } => {
                    if k.starts_with("cc-") {
                        None
                    } else {
                        match k {
                            "name" if allowed_keys.contains("legal_name") => {
                                Some(legal_name.clone())
                            }
                            "organization" => {
                                if allowed_keys.contains("legal_name") {
                                    Some(legal_name.clone())
                                } else if allowed_keys.contains("trade_name") {
                                    trade_name.clone()
                                } else {
                                    None
                                }
                            }
                            "email" if allowed_keys.contains("billing_email") => {
                                billing_email.clone()
                            }
                            "tel" if allowed_keys.contains("billing_phone") => {
                                billing_phone.clone()
                            }
                            "street-address" if allowed_keys.contains("address_line1") => {
                                match (address_line1, address_line2) {
                                    (Some(a), Some(b))
                                        if allowed_keys.contains("address_line2") =>
                                    {
                                        Some(format!("{a}, {b}"))
                                    }
                                    (Some(a), _) => Some(a.clone()),
                                    _ => None,
                                }
                            }
                            "address-line1" if allowed_keys.contains("address_line1") => {
                                address_line1.clone()
                            }
                            "address-line2" if allowed_keys.contains("address_line2") => {
                                address_line2.clone()
                            }
                            "address-level2" if allowed_keys.contains("city") => city.clone(),
                            "address-level1" if allowed_keys.contains("state") => state.clone(),
                            "postal-code" if allowed_keys.contains("postal_code") => {
                                postal_code.clone()
                            }
                            "country" | "country-name" if allowed_keys.contains("country") => {
                                country.clone()
                            }
                            _ => None,
                        }
                    }
                }
                SealedAutofillPayload::Document { .. } => None,
            };

            if let Some(v) = val.filter(|s| !s.trim().is_empty()) {
                writes.push(FillWrite {
                    frame_id: frame.frame_id.clone(),
                    index: field.index,
                    kind: field.kind.clone(),
                    value: v,
                });
            }
        }
    }
    writes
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

async fn attach_file_via_css_selector(
    client: &hollow_cdp::CdpClient,
    selector: &str,
    file_path: &str,
) -> bool {
    if client
        .send("DOM.enable", serde_json::json!({}))
        .await
        .is_err()
    {
        return false;
    }
    let Ok(doc) = client
        .send("DOM.getDocument", serde_json::json!({ "depth": 1 }))
        .await
    else {
        return false;
    };
    let Some(root_node_id) = doc
        .get("root")
        .and_then(|r| r.get("nodeId"))
        .and_then(|v| v.as_i64())
    else {
        return false;
    };
    let Ok(found) = client
        .send(
            "DOM.querySelector",
            serde_json::json!({ "nodeId": root_node_id, "selector": selector }),
        )
        .await
    else {
        return false;
    };
    let Some(node_id) = found
        .get("nodeId")
        .and_then(|v| v.as_i64())
        .filter(|n| *n > 0)
    else {
        return false;
    };
    client
        .send(
            "DOM.setFileInputFiles",
            serde_json::json!({ "nodeId": node_id, "files": [file_path] }),
        )
        .await
        .is_ok()
}

// ---------------------------------------------------------------------------
// Helpers (Luhn, Brand Detection, Masking, Hashing, Shredding)
// ---------------------------------------------------------------------------

fn build_proposed_fields(
    preset: &AutofillPresetRecord,
    requested: Vec<ProposedFillField>,
) -> Vec<ProposedFillField> {
    if !requested.is_empty() {
        return requested
            .into_iter()
            .map(|mut f| {
                if f.label.trim().is_empty() {
                    f.label = human_field_label(&f.field_key).to_string();
                }
                if f.masked_preview.is_none() {
                    f.masked_preview = masked_preview_for_key(preset, &f.field_key);
                }
                // Minimum-necessary default: Tier 1 presets pre-select required fields only.
                if preset.tier <= 1 {
                    f.selected_by_default = f.required;
                }
                f
            })
            .collect();
    }
    preset
        .metadata
        .available_fields
        .iter()
        .map(|key| {
            let is_optional_sensitive = matches!(
                key.as_str(),
                "date_of_birth" | "gov_id_number" | "shipping_notes" | "address_line2"
            );
            ProposedFillField {
                field_key: key.clone(),
                label: human_field_label(key).to_string(),
                selector: None,
                required: !is_optional_sensitive,
                masked_preview: masked_preview_for_key(preset, key),
                selected_by_default: preset.kind == AutofillPresetKind::Card
                    || !is_optional_sensitive,
            }
        })
        .collect()
}

fn masked_preview_for_key(preset: &AutofillPresetRecord, key: &str) -> Option<String> {
    match key {
        "card_number" => preset
            .metadata
            .last4
            .as_ref()
            .map(|l4| format!("•••• •••• •••• {l4}")),
        "card_cvv" => Some("•••".into()),
        "card_exp_month" => preset.metadata.exp_month.map(|m| format!("{m:02}")),
        "card_exp_year" => preset.metadata.exp_year.map(|y| y.to_string()),
        "document" => preset.metadata.doc_filename.clone(),
        _ => Some("Encrypted (blind)".into()),
    }
}

fn human_field_label(key: &str) -> &'static str {
    match key {
        "card_number" => "Card number",
        "card_cvv" => "Security code (CVV)",
        "card_exp_month" => "Expiry month",
        "card_exp_year" => "Expiry year",
        "cardholder_name" => "Cardholder name",
        "billing_postal_code" => "Billing postal code",
        "full_name" => "Full name",
        "first_name" => "First name",
        "last_name" => "Last name",
        "email" => "Email address",
        "phone" => "Phone number",
        "address_line1" => "Street address",
        "address_line2" => "Address line 2",
        "city" => "City",
        "state" => "State / Region",
        "postal_code" => "Postal / ZIP code",
        "country" => "Country",
        "date_of_birth" => "Date of birth",
        "gov_id_number" => "Government ID",
        "shipping_notes" => "Shipping notes",
        "legal_name" => "Legal entity name",
        "trade_name" => "Trading name",
        "tax_id" => "Tax / VAT / ABN ID",
        "billing_email" => "Billing email",
        "billing_phone" => "Billing phone",
        "iban" => "IBAN",
        "bsb_account" => "BSB / Account",
        "document" => "Encrypted file attachment",
        _ => "Preset field",
    }
}

fn extract_decrypted_fields(payload: &SealedAutofillPayload) -> HashMap<String, String> {
    let mut map = HashMap::new();
    match payload {
        SealedAutofillPayload::Card {
            number,
            cvv,
            exp_month,
            exp_year,
            cardholder_name,
            billing_postal_code,
            billing_address_line1,
            billing_city,
            billing_region,
            billing_country,
        } => {
            map.insert("card_number".into(), number.clone());
            map.insert("card_exp_month".into(), format!("{exp_month:02}"));
            map.insert("card_exp_year".into(), exp_year.to_string());
            map.insert(
                "card_exp".into(),
                format!("{exp_month:02}/{}", exp_year % 100),
            );
            map.insert("cardholder_name".into(), cardholder_name.clone());
            if let Some(c) = cvv {
                map.insert("card_cvv".into(), c.clone());
            }
            if let Some(p) = billing_postal_code {
                map.insert("billing_postal_code".into(), p.clone());
            }
            if let Some(a) = billing_address_line1 {
                map.insert("billing_address_line1".into(), a.clone());
            }
            if let Some(ci) = billing_city {
                map.insert("billing_city".into(), ci.clone());
            }
            if let Some(r) = billing_region {
                map.insert("billing_region".into(), r.clone());
            }
            if let Some(co) = billing_country {
                map.insert("billing_country".into(), co.clone());
            }
        }
        SealedAutofillPayload::Personal {
            full_name,
            first_name,
            last_name,
            email,
            phone,
            address_line1,
            address_line2,
            city,
            state,
            postal_code,
            country,
            date_of_birth,
            gov_id_number,
            shipping_notes,
        } => {
            for (k, v) in [
                ("full_name", full_name),
                ("first_name", first_name),
                ("last_name", last_name),
                ("email", email),
                ("phone", phone),
                ("address_line1", address_line1),
                ("address_line2", address_line2),
                ("city", city),
                ("state", state),
                ("postal_code", postal_code),
                ("country", country),
                ("date_of_birth", date_of_birth),
                ("gov_id_number", gov_id_number),
                ("shipping_notes", shipping_notes),
            ] {
                if let Some(val) = v {
                    map.insert(k.into(), val.clone());
                }
            }
        }
        SealedAutofillPayload::Entity {
            legal_name,
            trade_name,
            tax_id,
            billing_email,
            billing_phone,
            address_line1,
            address_line2,
            city,
            state,
            postal_code,
            country,
            iban,
            bsb_account,
        } => {
            map.insert("legal_name".into(), legal_name.clone());
            for (k, v) in [
                ("trade_name", trade_name),
                ("tax_id", tax_id),
                ("billing_email", billing_email),
                ("billing_phone", billing_phone),
                ("address_line1", address_line1),
                ("address_line2", address_line2),
                ("city", city),
                ("state", state),
                ("postal_code", postal_code),
                ("country", country),
                ("iban", iban),
                ("bsb_account", bsb_account),
            ] {
                if let Some(val) = v {
                    map.insert(k.into(), val.clone());
                }
            }
        }
        SealedAutofillPayload::Document { filename, .. } => {
            map.insert("document".into(), filename.clone());
        }
    }
    map
}

pub fn compute_dom_form_hash(
    origin: &str,
    form_action: Option<&str>,
    fields: &[ProposedFillField],
    visible_total: Option<&str>,
    currency: Option<&str>,
) -> String {
    let mut keys: Vec<String> = fields
        .iter()
        .map(|f| format!("{}:{}", f.field_key, f.selector.as_deref().unwrap_or("")))
        .collect();
    keys.sort();
    let canonical = format!(
        "{}|{}|{}|{}|{}",
        origin.trim().to_ascii_lowercase(),
        form_action.unwrap_or("").trim().to_ascii_lowercase(),
        keys.join(","),
        visible_total.unwrap_or("").trim(),
        currency.unwrap_or("").trim().to_ascii_uppercase(),
    );
    sha256_hex(canonical.as_bytes())
}

pub fn parse_amount_cents(raw: &str) -> Option<u64> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if cleaned.is_empty() {
        return None;
    }
    let val: f64 = cleaned.parse().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    Some((val * 100.0).round() as u64)
}

pub fn detect_card_brand(digits: &str) -> &'static str {
    if digits.starts_with('4') {
        "Visa"
    } else if digits.starts_with("34") || digits.starts_with("37") {
        "Amex"
    } else if (51..=55).any(|p| digits.starts_with(&p.to_string()))
        || digits
            .get(..4)
            .and_then(|s| s.parse::<u16>().ok())
            .is_some_and(|n| (2221..=2720).contains(&n))
    {
        "Mastercard"
    } else if digits.starts_with("6011") || digits.starts_with("65") {
        "Discover"
    } else {
        "Card"
    }
}

pub fn luhn_valid(digits: &str) -> bool {
    if digits.len() < 12 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    let mut double = false;
    for b in digits.bytes().rev() {
        let mut d = u32::from(b - b'0');
        if double {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        double = !double;
    }
    sum.is_multiple_of(10)
}

fn digits_only(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn clean_opt(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn mask_name(name: &str) -> String {
    name.split_whitespace()
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) if part.chars().count() > 1 => format!("{first}***"),
                Some(first) => first.to_string(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn mask_email(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first = local.chars().next().unwrap_or('*');
            format!("{first}***@{domain}")
        }
        None => "***".into(),
    }
}

fn mask_last4(raw: &str) -> String {
    let clean: String = raw.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if clean.len() <= 4 {
        clean
    } else {
        clean[clean.len() - 4..].to_string()
    }
}

fn extract_origin_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let after = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let authority = after.split(&['/', '?', '#'][..]).next()?.trim();
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let lower = host.trim().to_ascii_lowercase();
    (!lower.is_empty()).then_some(lower)
}

fn write_ephemeral_doc(
    data_root: &std::path::Path,
    filename: &str,
    bytes: &[u8],
) -> Result<PathBuf, std::io::Error> {
    let dir = data_root.join("autofill-tmp");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}-{}", Uuid::new_v4(), filename));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        f.write_all(bytes)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, bytes)?;
    }
    Ok(path)
}

fn shred_file(path: &std::path::Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        let len = meta.len() as usize;
        if len > 0 {
            let zeros = vec![0u8; len.min(1024 * 1024)];
            let _ = std::fs::write(path, zeros);
        }
    }
    let _ = std::fs::remove_file(path);
}

fn decode_standard_base64(input: &str) -> Result<Vec<u8>, &'static str> {
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !cleaned.len().is_multiple_of(4) {
        return Err("base64 length must be a multiple of 4");
    }
    let mut out = Vec::with_capacity(cleaned.len() / 4 * 3);
    for chunk in cleaned.chunks(4) {
        let mut vals = [0u32; 4];
        let mut pad = 0usize;
        for (i, &b) in chunk.iter().enumerate() {
            vals[i] = match b {
                b'A'..=b'Z' => u32::from(b - b'A'),
                b'a'..=b'z' => u32::from(b - b'a') + 26,
                b'0'..=b'9' => u32::from(b - b'0') + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    pad += 1;
                    0
                }
                _ => return Err("invalid base64 character"),
            };
        }
        let triple = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push(((triple >> 16) & 0xFF) as u8);
        if pad < 2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if pad < 1 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_luhn_brand_and_redaction_shield_work() {
        assert!(luhn_valid("4242424242424242"));
        assert!(!luhn_valid("4242424242424243"));
        assert_eq!(detect_card_brand("4242424242424242"), "Visa");
        assert_eq!(detect_card_brand("5555555555554444"), "Mastercard");
        assert_eq!(detect_card_brand("378282246310005"), "Amex");
        assert_eq!(parse_amount_cents("USD $49.95"), Some(4995));

        let shield = RedactionShield::new();
        let pid = ProfileId::new();
        shield.record_fill(
            Some(pid),
            "https://shop.example/checkout",
            "visa_biz",
            AutofillPresetKind::Card,
            &[("card_number".into(), "4242424242424242".into())],
        );

        let scrubbed = shield.scrub_text(&pid, "Review card 4242 4242 4242 4242 before paying");
        assert!(!scrubbed.contains("4242 4242"));
        assert!(scrubbed.contains("[REDACTED:{{card:visa_biz.card_number}}]"));

        // Hard post-card non-submit click freeze active on shop.example, not elsewhere.
        assert!(shield
            .post_card_freeze_reason(&pid, "https://shop.example/checkout/pay")
            .is_some());
        assert!(shield
            .post_card_freeze_reason(&pid, "https://other.example/")
            .is_none());
    }

    fn mock_field(index: usize, kind: &str, section: &str) -> ScannedField {
        ScannedField {
            index,
            kind: kind.into(),
            section: section.into(),
            tag: "input".into(),
            input_type: "text".into(),
            label: kind.into(),
            has_value: false,
            exp_format: "MM / YY".into(),
            max_length: 0,
            placeholder: String::new(),
        }
    }

    fn mock_frame(origin: &str, is_top: bool, fields: Vec<ScannedField>) -> ScannedFrame {
        serde_json::from_value(serde_json::json!({
            "frame_id": origin,
            "origin": origin,
            "is_top": is_top,
            "out_of_process": !is_top,
            "fields": fields,
        }))
        .unwrap()
    }

    fn mock_card_preset(allowed_origins: Vec<String>) -> AutofillPresetRecord {
        AutofillPresetRecord {
            id: "p_card".into(),
            kind: AutofillPresetKind::Card,
            alias: "visa_biz".into(),
            label: "Business Visa".into(),
            tier: 2,
            profile_id: None,
            country_code: Some("US".into()),
            metadata: AutofillPresetMetadata {
                card_brand: Some("Visa".into()),
                last4: Some("4242".into()),
                exp_month: Some(4),
                exp_year: Some(2031),
                require_known_psp_iframe: true,
                allowed_origins,
                masked_summary: Some("Visa •••• 4242 (04/2031)".into()),
                ..Default::default()
            },
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn payment_provider_allowlist_is_explicit_and_narrow() {
        for host in [
            "js.stripe.com",
            "https://js.stripe.com",
            "assets.braintreegateway.com",
            "checkoutshopper-live.adyen.com",
            "checkoutshopper-test.adyen.com",
            "checkoutshopper-live-us.adyen.com",
            "frames.checkout.com",
            "web.squarecdn.com",
            "pci-connect.squareup.com",
            "www.paypal.com",
            "checkout.shopifycs.com",
            "pay.shopify.com",
        ] {
            assert!(
                is_payment_field_host(host),
                "{host} should be recognized as a payment field host"
            );
        }
        for host in [
            "stripe.com",
            "stripe.com.evil.test",
            "evilstripe.com",
            "m.stripe.network",
            "notadyen.com",
            "shop.test",
            "127.0.0.1",
            "localhost",
            "",
        ] {
            assert!(
                !is_payment_field_host(host),
                "{host} must NOT be recognized as a payment field host"
            );
        }
    }

    #[test]
    fn provider_frames_are_permitted_pinned_and_blocked_when_untrusted() {
        let top = "https://shop.test";
        let card_preset = mock_card_preset(vec![]);
        let mut personal_preset = mock_card_preset(vec![]);
        personal_preset.kind = AutofillPresetKind::Personal;

        let same = mock_frame(top, false, vec![]);
        let stripe = mock_frame("https://js.stripe.com", false, vec![]);
        let ad = mock_frame("https://ads.evil.test", false, vec![]);

        assert!(frame_permitted(&card_preset, top, &same));
        assert!(frame_permitted(&card_preset, top, &stripe));
        assert!(!frame_permitted(&personal_preset, top, &stripe));
        assert!(!frame_permitted(&card_preset, top, &ad));

        let allowlisted = mock_card_preset(vec!["evil.test".into()]);
        assert!(frame_permitted(&allowlisted, top, &ad));

        // Loopback-to-loopback cross-port is permitted when allowed_origins is empty.
        let loop_frame = mock_frame("http://127.0.0.1:19999", false, vec![]);
        assert!(frame_permitted(
            &card_preset,
            "http://localhost:18888",
            &loop_frame
        ));
        // Non-loopback top_origin never permits a loopback iframe unless allowlisted.
        assert!(!frame_permitted(&card_preset, top, &loop_frame));

        let scan = AutofillScan::new(
            top.into(),
            vec![
                mock_frame(
                    top,
                    true,
                    vec![mock_field(0, "email", ""), mock_field(1, "cc-name", "")],
                ),
                mock_frame(
                    "https://js.stripe.com",
                    false,
                    vec![mock_field(0, "cc-number", ""), mock_field(1, "cc-exp", "")],
                ),
                mock_frame(
                    "https://ads.evil.test",
                    false,
                    vec![mock_field(0, "cc-csc", "")],
                ),
            ],
            vec![],
        );

        assert_eq!(
            fill_frame_origins(&card_preset, &scan),
            vec!["https://js.stripe.com".to_string()]
        );
        assert_eq!(
            blocked_frame_origins(&card_preset, &scan),
            vec!["https://ads.evil.test".to_string()]
        );
        assert!(fill_frame_origins(&personal_preset, &scan).is_empty());

        let payload = SealedAutofillPayload::Card {
            number: "4242424242424242".into(),
            cvv: Some("737".into()),
            exp_month: 4,
            exp_year: 2031,
            cardholder_name: "Jane Tester".into(),
            billing_postal_code: Some("94107".into()),
            billing_address_line1: None,
            billing_city: None,
            billing_region: None,
            billing_country: Some("US".into()),
        };
        let allowed_keys: HashSet<String> = [
            "card_number",
            "card_cvv",
            "card_exp_month",
            "card_exp_year",
            "cardholder_name",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        let writes = build_fill_writes(&card_preset, &payload, &scan, &allowed_keys);
        assert!(writes.iter().all(|w| w.frame_id != "https://ads.evil.test"));
        assert!(writes
            .iter()
            .any(|w| w.kind == "cc-number" && w.frame_id == "https://js.stripe.com"));
        assert!(writes
            .iter()
            .any(|w| w.kind == "cc-exp" && w.value == "04 / 31"));
        assert!(writes
            .iter()
            .any(|w| w.kind == "cc-name" && w.frame_id == top));
        assert!(!writes.iter().any(|w| w.kind == "cc-csc"));
    }
}
