//! Wallet: saved payment cards and personal-detail presets for form filling.
//!
//! # What is sealed and what is not
//!
//! Every value a person typed in - card number, expiry, CVC, cardholder name,
//! billing address, and every personal-detail field - lives in one
//! `SecretBox`-sealed JSON payload per row. The columns that stay in the clear
//! are only the ones the app needs to *route* a fill without opening anything:
//! the row's kind, the label the person chose, the profile lock, the domain
//! allowlist, the approval flag and the billing-preset link.
//!
//! The associated data binds the payload to `wallet:<kind>:<id>`, so a sealed
//! card cannot be pasted into a preset row (or another card's row) and still
//! open.
//!
//! # Masked views
//!
//! [`CardView`] and [`DetailsView`] are what leaves this crate towards a model,
//! an MCP client or a log: brand, last four and expiry for a card; field names
//! (never values) for a preset. Opening the plaintext is a separate, explicit
//! call ([`WalletStore::open_card`] / [`WalletStore::open_details`]) that only
//! the app-side fill path and the owner-only edit route make.
//!
//! # Approvals
//!
//! Fill approvals are rows in `wallet_fill_approvals`, not process memory,
//! because the MCP server is its own process: an approval asked for over MCP
//! has to be answerable from the Mac app, which talks to `hollow-api`. A row is
//! single-use - an approved fill moves it to `used` the moment the fill runs -
//! and carries an expiry so a forgotten request cannot be approved later for a
//! page that has since changed.

use hollow_core::ProfileId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use zeroize::Zeroize;

use crate::automation::now_rfc3339;
use crate::crypto::SecretBox;
use crate::StoreError;

// ---------------------------------------------------------------------------
// Plaintext payloads (never serialized anywhere but into a sealed blob)
// ---------------------------------------------------------------------------

/// A postal address. Used inline as a card's billing address and as part of a
/// personal-details preset.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostalAddress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    /// State, province or region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postcode: Option<String>,
    /// ISO 3166-1 alpha-2 code or a country name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

impl PostalAddress {
    pub fn is_empty(&self) -> bool {
        [
            &self.line1,
            &self.line2,
            &self.city,
            &self.region,
            &self.postcode,
            &self.country,
        ]
        .iter()
        .all(|f| f.as_deref().is_none_or(|s| s.trim().is_empty()))
    }

    fn zeroize_all(&mut self) {
        for f in [
            &mut self.line1,
            &mut self.line2,
            &mut self.city,
            &mut self.region,
            &mut self.postcode,
            &mut self.country,
        ] {
            if let Some(s) = f.as_mut() {
                s.zeroize();
            }
        }
    }

    fn normalized(mut self) -> Self {
        for f in [
            &mut self.line1,
            &mut self.line2,
            &mut self.city,
            &mut self.region,
            &mut self.postcode,
            &mut self.country,
        ] {
            *f = f
                .take()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        self
    }
}

impl std::fmt::Debug for PostalAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PostalAddress(<redacted>)")
    }
}

/// The sealed contents of a saved card.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSecret {
    /// Digits only, 12-19 long, Luhn-valid.
    pub number: String,
    pub exp_month: u8,
    /// Four-digit year.
    pub exp_year: u16,
    /// Optional: a person may choose not to store it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cvc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder_name: Option<String>,
    /// Inline billing address. Ignored for filling when the row links a
    /// personal-details preset as its billing address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<PostalAddress>,
}

impl std::fmt::Debug for CardSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CardSecret(•••• {})", last4(&self.number))
    }
}

impl Drop for CardSecret {
    fn drop(&mut self) {
        self.number.zeroize();
        if let Some(c) = self.cvc.as_mut() {
            c.zeroize();
        }
        if let Some(n) = self.holder_name.as_mut() {
            n.zeroize();
        }
        if let Some(b) = self.billing.as_mut() {
            b.zeroize_all();
        }
    }
}

/// One free-form `key: value` pair on a preset (e.g. `passport_number`).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CustomField {
    pub key: String,
    pub value: String,
}

impl std::fmt::Debug for CustomField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CustomField({}: <redacted>)", self.key)
    }
}

/// The sealed contents of a personal-details preset.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsSecret {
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
    pub address: PostalAddress,
    /// `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_date: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomField>,
}

impl std::fmt::Debug for DetailsSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DetailsSecret({:?})", self.field_names())
    }
}

impl Drop for DetailsSecret {
    fn drop(&mut self) {
        for f in [
            &mut self.given_name,
            &mut self.middle_name,
            &mut self.family_name,
            &mut self.email,
            &mut self.phone,
            &mut self.company,
            &mut self.birth_date,
        ] {
            if let Some(s) = f.as_mut() {
                s.zeroize();
            }
        }
        self.address.zeroize_all();
        for c in &mut self.custom {
            c.value.zeroize();
        }
    }
}

impl DetailsSecret {
    /// Names of the fields that hold a value - what a model may be told.
    pub fn field_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut push = |name: &str, v: &Option<String>| {
            if v.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                out.push(name.to_string());
            }
        };
        push("given_name", &self.given_name);
        push("middle_name", &self.middle_name);
        push("family_name", &self.family_name);
        push("email", &self.email);
        push("phone", &self.phone);
        push("company", &self.company);
        push("address_line1", &self.address.line1);
        push("address_line2", &self.address.line2);
        push("city", &self.address.city);
        push("region", &self.address.region);
        push("postcode", &self.address.postcode);
        push("country", &self.address.country);
        push("birth_date", &self.birth_date);
        for c in &self.custom {
            if !c.value.trim().is_empty() {
                out.push(format!("custom:{}", c.key));
            }
        }
        out
    }

    fn normalized(mut self) -> Result<Self, String> {
        for f in [
            &mut self.given_name,
            &mut self.middle_name,
            &mut self.family_name,
            &mut self.email,
            &mut self.phone,
            &mut self.company,
            &mut self.birth_date,
        ] {
            *f = f
                .take()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        self.address = std::mem::take(&mut self.address).normalized();
        if let Some(d) = &self.birth_date {
            validate_birth_date(d)?;
        }
        let mut seen = std::collections::HashSet::new();
        let mut custom = Vec::new();
        for c in std::mem::take(&mut self.custom) {
            let key = c.key.trim().to_string();
            if key.is_empty() {
                continue;
            }
            if key.len() > 64 {
                return Err("a custom field key is at most 64 characters".into());
            }
            if c.value.len() > 1024 {
                return Err(format!("custom field {key:?} is over 1024 bytes"));
            }
            if !seen.insert(key.to_ascii_lowercase()) {
                return Err(format!("custom field {key:?} appears twice"));
            }
            custom.push(CustomField {
                key,
                value: c.value.trim().to_string(),
            });
        }
        self.custom = custom;
        Ok(self)
    }
}

fn validate_birth_date(d: &str) -> Result<(), String> {
    let bad = || format!("birth date {d:?} must be YYYY-MM-DD");
    let parts: Vec<&str> = d.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return Err(bad());
    }
    let y: u16 = parts[0].parse().map_err(|_| bad())?;
    let m: u8 = parts[1].parse().map_err(|_| bad())?;
    let day: u8 = parts[2].parse().map_err(|_| bad())?;
    if !(1900..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return Err(bad());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Card number helpers
// ---------------------------------------------------------------------------

/// Digits only.
pub fn card_digits(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).collect()
}

/// Luhn checksum over a digit string.
pub fn luhn_valid(digits: &str) -> bool {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut sum = 0u32;
    for (i, b) in digits.bytes().rev().enumerate() {
        let mut d = u32::from(b - b'0');
        if i % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    sum % 10 == 0
}

/// The last four digits (fewer if the number is shorter).
pub fn last4(number: &str) -> String {
    let d = card_digits(number);
    d[d.len().saturating_sub(4)..].to_string()
}

/// Card network from the IIN prefix. `"card"` when unrecognised.
pub fn card_brand(number: &str) -> &'static str {
    let d = card_digits(number);
    let p = |n: usize| d.get(..n).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    if d.starts_with('4') {
        "visa"
    } else if (51..=55).contains(&p(2)) || (2221..=2720).contains(&p(4)) {
        "mastercard"
    } else if matches!(p(2), 34 | 37) {
        "amex"
    } else if p(4) == 6011 || p(2) == 65 || (644..=649).contains(&p(3)) {
        "discover"
    } else if (3528..=3589).contains(&p(4)) {
        "jcb"
    } else if (300..=305).contains(&p(3)) || matches!(p(2), 36 | 38) {
        "diners"
    } else if p(2) == 62 {
        "unionpay"
    } else {
        "card"
    }
}

fn validate_card(mut c: CardSecret) -> Result<CardSecret, String> {
    let digits = card_digits(&c.number);
    if !(12..=19).contains(&digits.len()) {
        return Err("a card number has 12 to 19 digits".into());
    }
    if !luhn_valid(&digits) {
        return Err("that card number fails its checksum; check for a typo".into());
    }
    c.number = digits;
    if !(1..=12).contains(&c.exp_month) {
        return Err("expiry month must be 1-12".into());
    }
    if c.exp_year < 100 {
        c.exp_year += 2000;
    }
    if !(2000..=2100).contains(&c.exp_year) {
        return Err("expiry year must be a four-digit year".into());
    }
    c.cvc = c
        .cvc
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(cvc) = &c.cvc {
        if !(3..=4).contains(&cvc.len()) || !cvc.bytes().all(|b| b.is_ascii_digit()) {
            return Err("a CVC is 3 or 4 digits".into());
        }
    }
    c.holder_name = c
        .holder_name
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    c.billing = c
        .billing
        .take()
        .map(PostalAddress::normalized)
        .filter(|a| !a.is_empty());
    Ok(c)
}

/// Lowercase host, no scheme, path, port or leading `www.`.
pub fn normalize_wallet_domain(raw: &str) -> Result<String, String> {
    let t = raw.trim().to_ascii_lowercase();
    let after = t.split_once("://").map(|(_, r)| r).unwrap_or(&t);
    let host = after
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit_once('@')
        .map(|(_, h)| h.to_string())
        .unwrap_or_else(|| {
            after
                .split(['/', '?', '#'])
                .next()
                .unwrap_or("")
                .to_string()
        });
    let host = host.split(':').next().unwrap_or("").trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty()
        || host.len() > 253
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err(format!("{raw:?} is not a domain"));
    }
    Ok(host.to_string())
}

/// True when `page_host` is `domain` or a subdomain of it.
pub fn domain_matches(page_host: &str, domain: &str) -> bool {
    page_host == domain || page_host.ends_with(&format!(".{domain}"))
}

fn validate_label(raw: &str) -> Result<String, String> {
    let l = raw.trim();
    if l.is_empty() {
        return Err("a label is required".into());
    }
    if l.chars().count() > 64 {
        return Err("a label is at most 64 characters".into());
    }
    if l.chars().any(char::is_control) {
        return Err("a label cannot contain control characters".into());
    }
    Ok(l.to_string())
}

// ---------------------------------------------------------------------------
// Rows and masked views
// ---------------------------------------------------------------------------

/// Routing columns shared by both kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WalletItemMeta {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    /// Empty means "any site". Otherwise a fill is refused unless the page's
    /// host is one of these or a subdomain of one.
    pub allowed_domains: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl WalletItemMeta {
    pub fn permits_host(&self, host: &str) -> bool {
        self.allowed_domains.is_empty()
            || self.allowed_domains.iter().any(|d| domain_matches(host, d))
    }

    pub fn permits_profile(&self, profile: Option<ProfileId>) -> bool {
        match (self.profile_id, profile) {
            (None, _) => true,
            (Some(lock), Some(p)) => lock == p,
            (Some(_), None) => false,
        }
    }
}

/// A card as anything outside the fill path may see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CardView {
    #[serde(flatten)]
    pub meta: WalletItemMeta,
    pub brand: String,
    pub last4: String,
    pub exp_month: u8,
    pub exp_year: u16,
    pub has_cvc: bool,
    pub has_holder_name: bool,
    pub has_billing_address: bool,
    /// A personal-details preset used as this card's billing address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_details_id: Option<String>,
}

impl CardView {
    /// `Visa •••• 4242`.
    pub fn display(&self) -> String {
        format!("{} •••• {}", brand_display(&self.brand), self.last4)
    }
}

pub fn brand_display(brand: &str) -> &'static str {
    match brand {
        "visa" => "Visa",
        "mastercard" => "Mastercard",
        "amex" => "Amex",
        "discover" => "Discover",
        "jcb" => "JCB",
        "diners" => "Diners",
        "unionpay" => "UnionPay",
        _ => "Card",
    }
}

/// A preset as anything outside the fill path may see it: names, not values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DetailsView {
    #[serde(flatten)]
    pub meta: WalletItemMeta,
    /// Field names that hold a value, e.g. `["given_name","email","custom:loyalty_id"]`.
    pub fields: Vec<String>,
    /// When false, fills of this preset skip the per-fill approval.
    pub require_approval: bool,
}

// ---------------------------------------------------------------------------
// Approvals
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Denied,
    Expired,
    /// An approved fill that has run. Single use.
    Used,
}

impl ApprovalStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::Expired => "expired",
            Self::Used => "used",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "pending" => Self::Pending,
            "approved" => Self::Approved,
            "denied" => Self::Denied,
            "used" => Self::Used,
            _ => Self::Expired,
        }
    }
}

/// One request to fill a wallet item into one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FillApproval {
    pub id: String,
    /// `card` or `details`.
    pub kind: String,
    pub item_id: String,
    /// What the person is asked about, e.g. `Personal Visa (Visa •••• 4242)`.
    pub summary: String,
    /// The page's host the fill would go into.
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<ProfileId>,
    /// `agent`, `mcp` or `api`.
    pub requested_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub status: ApprovalStatus,
    pub created_at: String,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
}

// ---------------------------------------------------------------------------
// The store
// ---------------------------------------------------------------------------

pub struct WalletStore<'a> {
    conn: &'a Connection,
    secrets: &'a SecretBox,
}

const KIND_CARD: &str = "card";
const KIND_DETAILS: &str = "details";

impl<'a> WalletStore<'a> {
    pub fn new(conn: &'a Connection, secrets: &'a SecretBox) -> Self {
        Self { conn, secrets }
    }

    fn aad(kind: &str, id: &str) -> String {
        format!("wallet:{kind}:{id}")
    }

    fn normalize_domains(domains: &[String]) -> Result<Vec<String>, StoreError> {
        let mut out: Vec<String> = Vec::new();
        for d in domains {
            if d.trim().is_empty() {
                continue;
            }
            let n = normalize_wallet_domain(d).map_err(StoreError::Validation)?;
            if !out.contains(&n) {
                out.push(n);
            }
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn write_row(
        &self,
        id: &str,
        kind: &str,
        label: &str,
        profile_id: Option<ProfileId>,
        allowed_domains: &[String],
        require_approval: bool,
        billing_details_id: Option<&str>,
        payload_json: &str,
    ) -> Result<WalletItemMeta, StoreError> {
        let label = validate_label(label).map_err(StoreError::Validation)?;
        let domains = Self::normalize_domains(allowed_domains)?;
        let existing: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT kind, created_at FROM wallet_items WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((k, _)) = &existing {
            if k != kind {
                return Err(StoreError::Validation(format!(
                    "wallet item {id} is a {k}, not a {kind}"
                )));
            }
        }
        let sealed = self.secrets.seal(&Self::aad(kind, id), payload_json)?;
        let now = now_rfc3339();
        let created_at = existing.map(|(_, c)| c).unwrap_or_else(|| now.clone());
        let domains_json = serde_json::to_string(&domains).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO wallet_items (
                id, kind, label, profile_id, allowed_domains, require_approval,
                billing_details_id, sealed_payload, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                profile_id = excluded.profile_id,
                allowed_domains = excluded.allowed_domains,
                require_approval = excluded.require_approval,
                billing_details_id = excluded.billing_details_id,
                sealed_payload = excluded.sealed_payload,
                updated_at = excluded.updated_at",
            params![
                id,
                kind,
                label,
                profile_id.map(|p| p.to_string()),
                domains_json,
                i32::from(require_approval),
                billing_details_id,
                sealed,
                created_at,
                now,
            ],
        )?;
        Ok(WalletItemMeta {
            id: id.to_string(),
            label,
            profile_id,
            allowed_domains: domains,
            created_at,
            updated_at: now,
        })
    }

    /// Creates or replaces a card. The number is validated (length + Luhn)
    /// and stored as digits only.
    pub fn upsert_card(
        &self,
        id: &str,
        label: &str,
        profile_id: Option<ProfileId>,
        allowed_domains: &[String],
        billing_details_id: Option<&str>,
        card: CardSecret,
    ) -> Result<CardView, StoreError> {
        let card = validate_card(card).map_err(StoreError::Validation)?;
        if let Some(bid) = billing_details_id {
            let k: Option<String> = self
                .conn
                .query_row("SELECT kind FROM wallet_items WHERE id = ?1", [bid], |r| {
                    r.get(0)
                })
                .optional()?;
            if k.as_deref() != Some(KIND_DETAILS) {
                return Err(StoreError::Validation(format!(
                    "billing preset {bid} is not a saved personal-details preset"
                )));
            }
        }
        let mut payload = serde_json::to_string(&card).map_err(|e| StoreError::CorruptRow {
            id: id.into(),
            message: e.to_string(),
        })?;
        let meta = self.write_row(
            id,
            KIND_CARD,
            label,
            profile_id,
            allowed_domains,
            true,
            billing_details_id,
            &payload,
        );
        payload.zeroize();
        let meta = meta?;
        Ok(card_view(
            meta,
            &card,
            billing_details_id.map(str::to_string),
        ))
    }

    pub fn upsert_details(
        &self,
        id: &str,
        label: &str,
        profile_id: Option<ProfileId>,
        allowed_domains: &[String],
        require_approval: bool,
        details: DetailsSecret,
    ) -> Result<DetailsView, StoreError> {
        let details = details.normalized().map_err(StoreError::Validation)?;
        let mut payload = serde_json::to_string(&details).map_err(|e| StoreError::CorruptRow {
            id: id.into(),
            message: e.to_string(),
        })?;
        let meta = self.write_row(
            id,
            KIND_DETAILS,
            label,
            profile_id,
            allowed_domains,
            require_approval,
            None,
            &payload,
        );
        payload.zeroize();
        Ok(DetailsView {
            meta: meta?,
            fields: details.field_names(),
            require_approval,
        })
    }

    fn read_rows(&self, kind: &str) -> Result<Vec<RawRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, profile_id, allowed_domains, require_approval,
                    billing_details_id, sealed_payload, created_at, updated_at
             FROM wallet_items WHERE kind = ?1 ORDER BY label COLLATE NOCASE, created_at",
        )?;
        let rows = stmt.query_map([kind], RawRow::map)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    fn read_row(&self, kind: &str, id: &str) -> Result<RawRow, StoreError> {
        self.conn
            .query_row(
                "SELECT id, label, profile_id, allowed_domains, require_approval,
                        billing_details_id, sealed_payload, created_at, updated_at
                 FROM wallet_items WHERE kind = ?1 AND id = ?2",
                params![kind, id],
                RawRow::map,
            )
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))
    }

    fn open_payload<T: for<'de> Deserialize<'de>>(
        &self,
        kind: &str,
        row: &RawRow,
    ) -> Result<T, StoreError> {
        let mut plain = self.secrets.open(&Self::aad(kind, &row.id), &row.sealed)?;
        let parsed = serde_json::from_str(&plain).map_err(|e| StoreError::CorruptRow {
            id: row.id.clone(),
            message: e.to_string(),
        });
        plain.zeroize();
        parsed
    }

    /// Masked views of every card. Rows that do not open (a rekeyed store)
    /// are skipped rather than failing the whole list.
    pub fn list_cards(&self) -> Result<Vec<CardView>, StoreError> {
        let mut out = Vec::new();
        for row in self.read_rows(KIND_CARD)? {
            if let Ok(card) = self.open_payload::<CardSecret>(KIND_CARD, &row) {
                let bid = row.billing_details_id.clone();
                out.push(card_view(row.meta()?, &card, bid));
            }
        }
        Ok(out)
    }

    pub fn list_details(&self) -> Result<Vec<DetailsView>, StoreError> {
        let mut out = Vec::new();
        for row in self.read_rows(KIND_DETAILS)? {
            if let Ok(d) = self.open_payload::<DetailsSecret>(KIND_DETAILS, &row) {
                out.push(DetailsView {
                    fields: d.field_names(),
                    require_approval: row.require_approval,
                    meta: row.meta()?,
                });
            }
        }
        Ok(out)
    }

    /// The card's masked view and its plaintext. Only the app-side fill and
    /// the owner-only edit route call this.
    pub fn open_card(&self, id: &str) -> Result<(CardView, CardSecret), StoreError> {
        let row = self.read_row(KIND_CARD, id)?;
        let card: CardSecret = self.open_payload(KIND_CARD, &row)?;
        let view = card_view(row.meta()?, &card, row.billing_details_id.clone());
        Ok((view, card))
    }

    pub fn open_details(&self, id: &str) -> Result<(DetailsView, DetailsSecret), StoreError> {
        let row = self.read_row(KIND_DETAILS, id)?;
        let d: DetailsSecret = self.open_payload(KIND_DETAILS, &row)?;
        let view = DetailsView {
            fields: d.field_names(),
            require_approval: row.require_approval,
            meta: row.meta()?,
        };
        Ok((view, d))
    }

    /// Every stored card number, for output redaction.
    pub fn card_numbers(&self) -> Result<Vec<String>, StoreError> {
        let mut out = Vec::new();
        for row in self.read_rows(KIND_CARD)? {
            if let Ok(card) = self.open_payload::<CardSecret>(KIND_CARD, &row) {
                out.push(card.number.clone());
            }
        }
        Ok(out)
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM wallet_items WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(StoreError::RowNotFound(id.to_string()));
        }
        Ok(())
    }

    /// Ids of rows whose payload does not open under the current key.
    pub fn unreadable_ids(&self) -> Result<Vec<String>, StoreError> {
        let mut out = Vec::new();
        for kind in [KIND_CARD, KIND_DETAILS] {
            for row in self.read_rows(kind)? {
                if self
                    .secrets
                    .open(&Self::aad(kind, &row.id), &row.sealed)
                    .is_err()
                {
                    out.push(row.id);
                }
            }
        }
        Ok(out)
    }

    // ---- approvals ----

    #[allow(clippy::too_many_arguments)]
    pub fn request_approval(
        &self,
        kind: &str,
        item_id: &str,
        summary: &str,
        domain: &str,
        profile_id: Option<ProfileId>,
        requested_by: &str,
        task_id: Option<&str>,
        ttl_secs: u64,
    ) -> Result<FillApproval, StoreError> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = OffsetDateTime::now_utc();
        let exp = now + time::Duration::seconds(ttl_secs.clamp(5, 3600) as i64);
        let fmt = &time::format_description::well_known::Rfc3339;
        let created_at = now.format(fmt).unwrap_or_default();
        let expires_at = exp.format(fmt).unwrap_or_default();
        self.conn.execute(
            "INSERT INTO wallet_fill_approvals (
                id, kind, item_id, summary, domain, profile_id, requested_by, task_id,
                status, created_at, expires_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9, ?10)",
            params![
                id,
                kind,
                item_id,
                summary,
                domain,
                profile_id.map(|p| p.to_string()),
                requested_by,
                task_id,
                created_at,
                expires_at,
            ],
        )?;
        self.get_approval(&id)
    }

    pub fn get_approval(&self, id: &str) -> Result<FillApproval, StoreError> {
        self.expire_stale()?;
        self.conn
            .query_row(
                &format!("{APPROVAL_SELECT} WHERE id = ?1"),
                [id],
                map_approval,
            )
            .optional()?
            .ok_or_else(|| StoreError::RowNotFound(id.to_string()))
    }

    /// Pending approvals, oldest first. Expires stale ones on the way.
    pub fn pending_approvals(&self) -> Result<Vec<FillApproval>, StoreError> {
        self.expire_stale()?;
        let mut stmt = self.conn.prepare(&format!(
            "{APPROVAL_SELECT} WHERE status = 'pending' ORDER BY created_at"
        ))?;
        let rows = stmt.query_map([], map_approval)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// A person's answer. Only a pending, unexpired request can be resolved.
    pub fn resolve_approval(&self, id: &str, approve: bool) -> Result<FillApproval, StoreError> {
        self.expire_stale()?;
        let status = if approve {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Denied
        };
        let n = self.conn.execute(
            "UPDATE wallet_fill_approvals SET status = ?2, resolved_at = ?3
             WHERE id = ?1 AND status = 'pending'",
            params![id, status.as_str(), now_rfc3339()],
        )?;
        let current = self.get_approval(id)?;
        if n == 0 {
            return Err(StoreError::Validation(format!(
                "approval {id} is {}, not pending",
                current.status.as_str()
            )));
        }
        Ok(current)
    }

    /// Spends an approved request. Returns false when it was not approved
    /// (or was already spent), so a single approval fills exactly once.
    pub fn consume_approval(&self, id: &str) -> Result<bool, StoreError> {
        let n = self.conn.execute(
            "UPDATE wallet_fill_approvals SET status = 'used'
             WHERE id = ?1 AND status = 'approved' AND expires_at >= ?2",
            params![id, now_rfc3339()],
        )?;
        Ok(n == 1)
    }

    /// Withdraws a request that has not been spent, pending or approved (the
    /// asker gave up, was cancelled, or the page changed after approval), so
    /// it can never be spent later.
    pub fn withdraw_approval(&self, id: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE wallet_fill_approvals SET status = 'expired', resolved_at = ?2
             WHERE id = ?1 AND status IN ('pending', 'approved')",
            params![id, now_rfc3339()],
        )?;
        Ok(())
    }

    fn expire_stale(&self) -> Result<(), StoreError> {
        let now = now_rfc3339();
        self.conn.execute(
            "UPDATE wallet_fill_approvals SET status = 'expired', resolved_at = ?1
             WHERE status = 'pending' AND expires_at < ?1",
            [&now],
        )?;
        // Keep the table small: resolved rows older than a day go.
        let cutoff = (OffsetDateTime::now_utc() - time::Duration::days(1))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        self.conn.execute(
            "DELETE FROM wallet_fill_approvals WHERE status != 'pending' AND created_at < ?1",
            [&cutoff],
        )?;
        Ok(())
    }
}

const APPROVAL_SELECT: &str = "SELECT id, kind, item_id, summary, domain, profile_id, requested_by,
        task_id, status, created_at, expires_at, resolved_at FROM wallet_fill_approvals";

fn map_approval(r: &rusqlite::Row<'_>) -> rusqlite::Result<FillApproval> {
    let pid: Option<String> = r.get(5)?;
    let status: String = r.get(8)?;
    Ok(FillApproval {
        id: r.get(0)?,
        kind: r.get(1)?,
        item_id: r.get(2)?,
        summary: r.get(3)?,
        domain: r.get(4)?,
        profile_id: pid
            .and_then(|s| uuid::Uuid::parse_str(&s).ok())
            .map(ProfileId::from_uuid),
        requested_by: r.get(6)?,
        task_id: r.get(7)?,
        status: ApprovalStatus::parse(&status),
        created_at: r.get(9)?,
        expires_at: r.get(10)?,
        resolved_at: r.get(11)?,
    })
}

struct RawRow {
    id: String,
    label: String,
    profile_id: Option<String>,
    allowed_domains: String,
    require_approval: bool,
    billing_details_id: Option<String>,
    sealed: String,
    created_at: String,
    updated_at: String,
}

impl RawRow {
    fn map(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            label: r.get(1)?,
            profile_id: r.get(2)?,
            allowed_domains: r.get(3)?,
            require_approval: r.get::<_, i64>(4)? != 0,
            billing_details_id: r.get(5)?,
            sealed: r.get(6)?,
            created_at: r.get(7)?,
            updated_at: r.get(8)?,
        })
    }

    fn meta(&self) -> Result<WalletItemMeta, StoreError> {
        let profile_id = match &self.profile_id {
            Some(s) => Some(ProfileId::from_uuid(uuid::Uuid::parse_str(s).map_err(
                |_| StoreError::CorruptRow {
                    id: self.id.clone(),
                    message: "bad profile id".into(),
                },
            )?)),
            None => None,
        };
        Ok(WalletItemMeta {
            id: self.id.clone(),
            label: self.label.clone(),
            profile_id,
            allowed_domains: serde_json::from_str(&self.allowed_domains).unwrap_or_default(),
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
        })
    }
}

fn card_view(
    meta: WalletItemMeta,
    card: &CardSecret,
    billing_details_id: Option<String>,
) -> CardView {
    CardView {
        meta,
        brand: card_brand(&card.number).to_string(),
        last4: last4(&card.number),
        exp_month: card.exp_month,
        exp_year: card.exp_year,
        has_cvc: card.cvc.is_some(),
        has_holder_name: card.holder_name.is_some(),
        has_billing_address: billing_details_id.is_some()
            || card.billing.as_ref().is_some_and(|b| !b.is_empty()),
        billing_details_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MasterKey;

    const PAN: &str = "4242424242424242";

    fn setup() -> (Connection, SecretBox) {
        let secrets = SecretBox::new(&MasterKey::from_bytes([9u8; 32]));
        let conn = crate::open_in_memory(&secrets).unwrap();
        (conn, secrets)
    }

    fn card() -> CardSecret {
        CardSecret {
            number: "4242 4242 4242 4242".into(),
            exp_month: 12,
            exp_year: 34,
            cvc: Some("123".into()),
            holder_name: Some("Jane Tester".into()),
            billing: Some(PostalAddress {
                line1: Some("1 Test St".into()),
                city: Some("Melbourne".into()),
                postcode: Some("3000".into()),
                country: Some("AU".into()),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn luhn_and_brand() {
        assert!(luhn_valid(PAN));
        assert!(!luhn_valid("4242424242424241"));
        assert_eq!(card_brand(PAN), "visa");
        assert_eq!(card_brand("5555555555554444"), "mastercard");
        assert_eq!(card_brand("2223003122003222"), "mastercard");
        assert_eq!(card_brand("378282246310005"), "amex");
        assert_eq!(card_brand("6011111111111117"), "discover");
        assert_eq!(last4(PAN), "4242");
    }

    #[test]
    fn a_card_is_sealed_at_rest_and_the_view_is_masked() {
        let (conn, secrets) = setup();
        let store = WalletStore::new(&conn, &secrets);
        let view = store
            .upsert_card("c1", "Personal Visa", None, &[], None, card())
            .unwrap();
        assert_eq!(view.last4, "4242");
        assert_eq!(view.brand, "visa");
        assert_eq!(view.exp_year, 2034);
        assert!(view.has_cvc && view.has_billing_address && view.has_holder_name);

        // Nothing typed in is in the clear in the database.
        let raw: String = conn
            .query_row(
                "SELECT sealed_payload || label || allowed_domains FROM wallet_items WHERE id='c1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        // (A bare "123" could turn up in random ciphertext text by chance, so
        // the code is looked for as the plaintext JSON would carry it.)
        for needle in [PAN, "4242 4242", "\"cvc\":", "Jane", "Test St", "Melbourne"] {
            assert!(!raw.contains(needle), "{needle} leaked into the row");
        }
        // The masked view serializes without the number or CVC.
        let json = serde_json::to_string(&store.list_cards().unwrap()).unwrap();
        assert!(!json.contains(PAN) && !json.contains("\"123\"") && !json.contains("Jane"));
        // And Debug is masked too.
        let (_, secret) = store.open_card("c1").unwrap();
        assert_eq!(format!("{secret:?}"), "CardSecret(•••• 4242)");
        assert_eq!(secret.number, PAN);
    }

    #[test]
    fn a_sealed_card_cannot_be_moved_to_another_row() {
        let (conn, secrets) = setup();
        let store = WalletStore::new(&conn, &secrets);
        store
            .upsert_card("c1", "A", None, &[], None, card())
            .unwrap();
        store
            .upsert_details("d1", "Personal", None, &[], true, DetailsSecret::default())
            .unwrap();
        conn.execute(
            "UPDATE wallet_items SET sealed_payload = (SELECT sealed_payload FROM wallet_items WHERE id='c1') WHERE id='d1'",
            [],
        )
        .unwrap();
        assert!(store.open_details("d1").is_err());
        assert_eq!(store.unreadable_ids().unwrap(), vec!["d1".to_string()]);
    }

    #[test]
    fn cvc_is_optional_and_validation_refuses_bad_cards() {
        let (conn, secrets) = setup();
        let store = WalletStore::new(&conn, &secrets);
        let mut c = card();
        c.cvc = None;
        let v = store
            .upsert_card("c1", "No CVC", None, &[], None, c)
            .unwrap();
        assert!(!v.has_cvc);
        let mut bad = card();
        bad.number = "4242424242424241".into();
        assert!(store.upsert_card("c2", "x", None, &[], None, bad).is_err());
        let mut bad = card();
        bad.exp_month = 13;
        assert!(store.upsert_card("c3", "x", None, &[], None, bad).is_err());
        let mut bad = card();
        bad.cvc = Some("12a".into());
        assert!(store.upsert_card("c4", "x", None, &[], None, bad).is_err());
    }

    #[test]
    fn domains_normalize_and_match_subdomains() {
        let (conn, secrets) = setup();
        let store = WalletStore::new(&conn, &secrets);
        let v = store
            .upsert_card(
                "c1",
                "Shop card",
                None,
                &[
                    "https://www.Shop.example/checkout".into(),
                    "shop.example".into(),
                ],
                None,
                card(),
            )
            .unwrap();
        assert_eq!(v.meta.allowed_domains, vec!["shop.example".to_string()]);
        assert!(v.meta.permits_host("shop.example"));
        assert!(v.meta.permits_host("pay.shop.example"));
        assert!(!v.meta.permits_host("evilshop.example"));
        assert!(!v.meta.permits_host("shop.example.evil.test"));
    }

    #[test]
    fn presets_list_field_names_never_values_and_link_as_billing() {
        let (conn, secrets) = setup();
        let store = WalletStore::new(&conn, &secrets);
        let mut d = DetailsSecret::default();
        d.given_name = Some("Jane".into());
        d.family_name = Some("Tester".into());
        d.email = Some("jane@example.test".into());
        d.birth_date = Some("1990-01-31".into());
        d.custom = vec![CustomField {
            key: "loyalty_id".into(),
            value: "LOY-9981".into(),
        }];
        let v = store
            .upsert_details("d1", "Personal", None, &[], true, d)
            .unwrap();
        assert_eq!(
            v.fields,
            vec![
                "given_name",
                "family_name",
                "email",
                "birth_date",
                "custom:loyalty_id"
            ]
        );
        let json = serde_json::to_string(&store.list_details().unwrap()).unwrap();
        assert!(!json.contains("Jane") && !json.contains("LOY-9981"));

        let mut c = card();
        c.billing = None;
        let cv = store
            .upsert_card("c1", "Visa", None, &[], Some("d1"), c)
            .unwrap();
        assert!(cv.has_billing_address);
        assert_eq!(cv.billing_details_id.as_deref(), Some("d1"));
        // Linking a card id (not a preset) as billing is refused.
        assert!(store
            .upsert_card("c2", "Visa", None, &[], Some("c1"), card())
            .is_err());
        // Deleting the preset unlinks it.
        store.delete("d1").unwrap();
        assert_eq!(store.list_cards().unwrap()[0].billing_details_id, None);

        let mut bad = DetailsSecret::default();
        bad.birth_date = Some("31/01/1990".into());
        assert!(store
            .upsert_details("d2", "Bad", None, &[], true, bad)
            .is_err());
    }

    #[test]
    fn approvals_are_single_use_and_only_pending_ones_resolve() {
        let (conn, secrets) = setup();
        let store = WalletStore::new(&conn, &secrets);
        let a = store
            .request_approval(
                "card",
                "c1",
                "Visa •••• 4242",
                "shop.example",
                None,
                "mcp",
                None,
                60,
            )
            .unwrap();
        assert_eq!(a.status, ApprovalStatus::Pending);
        assert_eq!(store.pending_approvals().unwrap().len(), 1);
        assert!(
            !store.consume_approval(&a.id).unwrap(),
            "pending is not spendable"
        );
        store.resolve_approval(&a.id, true).unwrap();
        assert!(
            store.resolve_approval(&a.id, false).is_err(),
            "already resolved"
        );
        assert!(store.consume_approval(&a.id).unwrap());
        assert!(!store.consume_approval(&a.id).unwrap(), "single use");

        // An approved but unspent request can still be withdrawn for good.
        let w = store
            .request_approval("card", "c1", "s", "d", None, "mcp", None, 60)
            .unwrap();
        store.resolve_approval(&w.id, true).unwrap();
        store.withdraw_approval(&w.id).unwrap();
        assert!(
            !store.consume_approval(&w.id).unwrap(),
            "withdrawn after approval"
        );

        let b = store
            .request_approval("card", "c1", "s", "d", None, "mcp", None, 60)
            .unwrap();
        store.resolve_approval(&b.id, false).unwrap();
        assert!(!store.consume_approval(&b.id).unwrap());

        let c = store
            .request_approval("card", "c1", "s", "d", None, "mcp", None, 60)
            .unwrap();
        conn.execute(
            "UPDATE wallet_fill_approvals SET expires_at = '2000-01-01T00:00:00Z' WHERE id = ?1",
            [&c.id],
        )
        .unwrap();
        assert_eq!(
            store.get_approval(&c.id).unwrap().status,
            ApprovalStatus::Expired
        );
        assert!(store.resolve_approval(&c.id, true).is_err());
    }
}
