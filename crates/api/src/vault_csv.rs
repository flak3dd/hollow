//! Bulk CSV Import and Downloadable CSV Templates for:
//! 1. Origin-Pinned Website Logins (`@vault:<alias>`, `/vault/secrets/import-csv` & `/vault/secrets/template.csv`)
//! 2. Encrypted Autofill Vault (`card`, `personal`, `entity`, `/autofill/presets/import-csv` & `/autofill/presets/template.csv`)
//!
//! Security guarantees:
//! - Enforces hard size (2 MiB) and row (500) bounds before processing.
//! - Uses strict RFC 4180 quoted-field parsing (supporting UTF-8 BOM, `\r\n`/`\n`, embedded commas/newlines, and `""` escapes).
//! - All secret material is validated and sealed locally via `SecretBox` (`XChaCha20-Poly1305`).
//! - Error/skip diagnostics NEVER echo passwords, TOTP seeds, API tokens, card PANs, CVVs, tax IDs, or bank/ID numbers.

use std::collections::{HashMap, HashSet};

use hollow_core::ProfileId;
use hollow_store::AutofillPresetKind;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::autofill::{AutofillPresetInput, AutofillPresetView};
use crate::service::{ApiError, Service};
use crate::vault::{VaultSecretInput, VaultSecretView};

const MAX_CSV_BYTES: usize = 2 * 1024 * 1024;
const MAX_CSV_ROWS: usize = 500;

/// Duplicate-alias policy when importing Vault CSV rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CsvDuplicateMode {
    /// Keep the existing Vault record and report the row in `skipped`.
    #[default]
    Skip,
    /// Update the existing Vault record in place (preserving omitted secret fields).
    Update,
    /// Treat duplicate aliases as row errors and report them in `errors`.
    Error,
}

impl CsvDuplicateMode {
    pub fn from_opt_str(raw: Option<&str>) -> Result<Self, ApiError> {
        let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::default());
        };
        match s.to_ascii_lowercase().as_str() {
            "skip" => Ok(Self::Skip),
            "update" | "upsert" | "overwrite" => Ok(Self::Update),
            "error" | "fail" => Ok(Self::Error),
            other => Err(ApiError::BadRequest(format!(
                "unsupported duplicate_mode {other:?} (use skip, update, or error)"
            ))),
        }
    }
}

/// Request body for `POST /vault/secrets/import-csv` and `POST /autofill/presets/import-csv`.
#[derive(Debug, Clone, Deserialize)]
pub struct VaultCsvImportBody {
    pub csv: String,
    #[serde(default)]
    pub duplicate_mode: Option<CsvDuplicateMode>,
    /// Optional fallback preset kind (`card`, `personal`, `entity`) for `/autofill/presets/import-csv`
    /// when a CSV omits the `kind` column.
    #[serde(default)]
    pub default_kind: Option<String>,
}

/// Row-level skip or failure diagnostic (never contains secret values).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultCsvRowIssue {
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultSecretsCsvImportResult {
    pub total_rows: usize,
    pub created: Vec<VaultSecretView>,
    pub updated: Vec<VaultSecretView>,
    pub skipped: Vec<VaultCsvRowIssue>,
    pub errors: Vec<VaultCsvRowIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutofillCsvImportResult {
    pub total_rows: usize,
    pub created: Vec<AutofillPresetView>,
    pub updated: Vec<AutofillPresetView>,
    pub skipped: Vec<VaultCsvRowIssue>,
    pub errors: Vec<VaultCsvRowIssue>,
}

// ---------------------------------------------------------------------------
// RFC 4180 CSV Parser & Formatter
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ParsedCsvRow {
    line: usize,
    cells: Vec<String>,
}

#[derive(Debug, Clone)]
struct ParsedCsvTable {
    headers: Vec<String>,
    rows: Vec<ParsedCsvRow>,
}

/// Parses an RFC 4180 CSV document into normalized headers and 1-based line-numbered rows.
fn parse_csv_table(raw_csv: &str) -> Result<ParsedCsvTable, String> {
    if raw_csv.len() > MAX_CSV_BYTES {
        return Err(format!(
            "CSV exceeds maximum supported size of {} KB",
            MAX_CSV_BYTES / 1024
        ));
    }

    let input = raw_csv.strip_prefix('\u{FEFF}').unwrap_or(raw_csv);
    let mut records: Vec<(usize, Vec<String>)> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell = String::new();
    let mut in_quotes = false;
    let mut row_start_line: usize = 1;
    let mut current_line: usize = 1;
    let mut at_row_start = true;
    let mut comment_line = false;

    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if comment_line {
            if ch == '\n' {
                comment_line = false;
                current_line += 1;
                at_row_start = true;
            } else if ch == '\r' {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                comment_line = false;
                current_line += 1;
                at_row_start = true;
            }
            continue;
        }

        if at_row_start && !in_quotes {
            row_start_line = current_line;
            if ch == '#' && current_row.is_empty() && current_cell.is_empty() {
                comment_line = true;
                continue;
            }
        }
        at_row_start = false;

        if in_quotes {
            match ch {
                '"' => {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        current_cell.push('"');
                    } else {
                        in_quotes = false;
                    }
                }
                '\r' => {
                    current_cell.push('\n');
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    current_line += 1;
                }
                '\n' => {
                    current_cell.push('\n');
                    current_line += 1;
                }
                other => current_cell.push(other),
            }
            continue;
        }

        match ch {
            '"' if current_cell.is_empty() => {
                in_quotes = true;
            }
            ',' => {
                current_row.push(std::mem::take(&mut current_cell));
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                current_row.push(std::mem::take(&mut current_cell));
                if current_row.iter().any(|c| !c.trim().is_empty()) {
                    records.push((row_start_line, std::mem::take(&mut current_row)));
                } else {
                    current_row.clear();
                }
                current_line += 1;
                at_row_start = true;
            }
            '\n' => {
                current_row.push(std::mem::take(&mut current_cell));
                if current_row.iter().any(|c| !c.trim().is_empty()) {
                    records.push((row_start_line, std::mem::take(&mut current_row)));
                } else {
                    current_row.clear();
                }
                current_line += 1;
                at_row_start = true;
            }
            other => current_cell.push(other),
        }
    }

    if in_quotes {
        return Err(format!("line {row_start_line}: unclosed quoted CSV field"));
    }

    if !current_cell.is_empty() || !current_row.is_empty() {
        current_row.push(current_cell);
        if current_row.iter().any(|c| !c.trim().is_empty()) {
            records.push((row_start_line, current_row));
        }
    }

    let mut iter = records.into_iter();
    let Some((_, raw_headers)) = iter.next() else {
        return Err("CSV document is empty; download a template to see expected columns".into());
    };

    let headers: Vec<String> = raw_headers
        .into_iter()
        .map(|h| normalize_header_key(&h))
        .collect();
    if headers.iter().all(|h| h.is_empty()) {
        return Err("CSV header row contains no column names".into());
    }

    let mut rows = Vec::new();
    for (line, cells) in iter {
        if rows.len() >= MAX_CSV_ROWS {
            return Err(format!(
                "CSV exceeds the limit of {MAX_CSV_ROWS} data rows per upload"
            ));
        }
        rows.push(ParsedCsvRow { line, cells });
    }

    if rows.is_empty() {
        return Err("CSV contains a header row and no data rows".into());
    }

    Ok(ParsedCsvTable { headers, rows })
}

fn normalize_header_key(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' => c,
            _ => '_',
        })
        .collect::<String>()
        .split('_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

fn build_header_map(headers: &[String]) -> HashMap<&str, usize> {
    let mut map = HashMap::with_capacity(headers.len());
    for (idx, name) in headers.iter().enumerate() {
        if !name.is_empty() {
            map.entry(name.as_str()).or_insert(idx);
        }
    }
    map
}

fn cell_for<'a>(
    map: &HashMap<&str, usize>,
    row: &'a ParsedCsvRow,
    keys: &[&str],
) -> Option<&'a str> {
    for key in keys {
        if let Some(&idx) = map.get(key) {
            if let Some(val) = row.cells.get(idx) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        }
    }
    None
}

fn cell_raw_opt(map: &HashMap<&str, usize>, row: &ParsedCsvRow, keys: &[&str]) -> Option<String> {
    cell_for(map, row, keys).map(str::to_string)
}

fn split_multi_value(raw: &str) -> Vec<String> {
    raw.split([';', '|', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_bool_cell(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "y" | "on" => Ok(true),
        "0" | "false" | "no" | "n" | "off" => Ok(false),
        other => Err(format!("invalid boolean {other:?} (use true/false or 1/0)")),
    }
}

fn slugify_alias(raw: &str, fallback_prefix: &str, line: usize) -> String {
    let mut slug = String::new();
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !slug.is_empty() {
            slug.push('_');
            prev_sep = true;
        }
    }
    let trimmed = slug.trim_matches('_').to_string();
    let bounded: String = trimmed.chars().take(64).collect();
    if bounded.is_empty() {
        format!("{fallback_prefix}_{line}")
    } else {
        bounded
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn format_csv(headers: &[&str], rows: &[Vec<&str>]) -> String {
    let mut out = String::new();
    out.push_str(
        &headers
            .iter()
            .map(|h| csv_escape(h))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push('\n');
    for row in rows {
        out.push_str(
            &row.iter()
                .map(|c| csv_escape(c))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    out
}

async fn build_profile_lookup(service: &Service) -> Result<HashMap<String, ProfileId>, ApiError> {
    let profiles = service.list_profiles().await?;
    let mut lookup = HashMap::with_capacity(profiles.len() * 2);
    for p in profiles {
        lookup.insert(p.id.to_string().to_ascii_lowercase(), p.id);
        lookup.insert(p.name.trim().to_ascii_lowercase(), p.id);
    }
    Ok(lookup)
}

fn resolve_profile_cell(
    raw: Option<&str>,
    lookup: &HashMap<String, ProfileId>,
) -> Result<Option<ProfileId>, String> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if let Some(&pid) = lookup.get(&val.to_ascii_lowercase()) {
        return Ok(Some(pid));
    }
    Err(format!(
        "unknown profile {val:?} (expected a profile name or UUID)"
    ))
}

// ---------------------------------------------------------------------------
// 1. Vault Logins (@vault:<alias>) CSV Template & Bulk Import
// ---------------------------------------------------------------------------

/// Generates a downloadable RFC 4180 CSV template for origin-pinned Vault Logins.
pub fn vault_logins_template_csv() -> (&'static str, String) {
    let headers = [
        "alias",
        "primary_origin",
        "username",
        "password",
        "totp_secret",
        "api_token",
        "allowed_origins",
        "profile",
        "allow_non_password_input",
    ];
    let rows = vec![
        vec![
            "example_portal",
            "https://portal.example.com",
            "ops@example.com",
            "replace-with-strong-password",
            "JBSWY3DPEHPK3PXP",
            "",
            "https://sso.example.com;https://auth.example.com",
            "",
            "false",
        ],
        vec![
            "example_github",
            "https://github.com",
            "builder@example.com",
            "replace-with-strong-password",
            "",
            "",
            "",
            "",
            "false",
        ],
    ];
    (
        "hollow-vault-logins-template.csv",
        format_csv(&headers, &rows),
    )
}

/// Bulk-imports origin-pinned `@vault` logins from CSV.
pub async fn import_vault_secrets_csv(
    service: &Service,
    raw_csv: &str,
    duplicate_mode: CsvDuplicateMode,
) -> Result<VaultSecretsCsvImportResult, ApiError> {
    let table = parse_csv_table(raw_csv).map_err(ApiError::BadRequest)?;
    let headers = build_header_map(&table.headers);

    let has_alias_col = headers.contains_key("alias") || headers.contains_key("handle");
    let has_name_col = headers.contains_key("name") || headers.contains_key("title");
    let has_origin_col = [
        "primary_origin",
        "origin",
        "url",
        "website",
        "site",
        "login_url",
    ]
    .iter()
    .any(|k| headers.contains_key(k));

    if !has_alias_col && !has_name_col {
        return Err(ApiError::BadRequest(
            "CSV header must include an `alias` (or `name`) column; download the Vault CSV template to check column names".into(),
        ));
    }
    if !has_origin_col {
        return Err(ApiError::BadRequest(
            "CSV header must include a `primary_origin` (or `origin`/`url`) column".into(),
        ));
    }

    let profile_lookup = build_profile_lookup(service).await?;
    let existing_secrets = service.list_vault_secrets().await?;
    let mut existing_by_alias: HashMap<String, String> = existing_secrets
        .into_iter()
        .map(|s| (s.alias, s.id))
        .collect();
    let mut seen_in_csv: HashSet<String> = HashSet::new();

    let total_rows = table.rows.len();
    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();

    for row in table.rows {
        let explicit_alias = cell_for(&headers, &row, &["alias", "handle"]);
        let fallback_name = cell_for(&headers, &row, &["name", "title"]);
        let alias = match (explicit_alias, fallback_name) {
            (Some(a), _) => a.to_string(),
            (None, Some(n)) => slugify_alias(n, "login", row.line),
            (None, None) => {
                errors.push(VaultCsvRowIssue {
                    line: row.line,
                    alias: None,
                    message: "alias is required".into(),
                });
                continue;
            }
        };

        let Some(primary_origin) = cell_raw_opt(
            &headers,
            &row,
            &[
                "primary_origin",
                "origin",
                "url",
                "website",
                "site",
                "login_url",
            ],
        ) else {
            errors.push(VaultCsvRowIssue {
                line: row.line,
                alias: Some(alias),
                message: "primary_origin is required (e.g. https://portal.example.com)".into(),
            });
            continue;
        };

        let allowed_origins = cell_for(
            &headers,
            &row,
            &["allowed_origins", "companion_origins", "sso_origins"],
        )
        .map(split_multi_value)
        .unwrap_or_default();

        let profile_id = match resolve_profile_cell(
            cell_for(&headers, &row, &["profile", "profile_id", "profile_name"]),
            &profile_lookup,
        ) {
            Ok(pid) => pid,
            Err(msg) => {
                errors.push(VaultCsvRowIssue {
                    line: row.line,
                    alias: Some(alias),
                    message: msg,
                });
                continue;
            }
        };

        let allow_non_password_input = match cell_for(
            &headers,
            &row,
            &["allow_non_password_input", "allow_non_password"],
        ) {
            Some(raw_bool) => match parse_bool_cell(raw_bool) {
                Ok(b) => b,
                Err(msg) => {
                    errors.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: Some(alias),
                        message: msg,
                    });
                    continue;
                }
            },
            None => false,
        };

        let mut username = cell_raw_opt(&headers, &row, &["username", "user", "email", "login"]);
        let mut password = cell_raw_opt(&headers, &row, &["password", "pass", "pwd"]);
        let mut totp_secret = cell_raw_opt(
            &headers,
            &row,
            &["totp_secret", "totp", "otp", "otp_secret", "twofa", "2fa"],
        );
        let mut api_token = cell_raw_opt(&headers, &row, &["api_token", "token", "bearer_token"]);

        let clean_up = |u: &mut Option<String>,
                        p: &mut Option<String>,
                        t: &mut Option<String>,
                        k: &mut Option<String>| {
            if let Some(s) = u.as_mut() {
                s.zeroize();
            }
            if let Some(s) = p.as_mut() {
                s.zeroize();
            }
            if let Some(s) = t.as_mut() {
                s.zeroize();
            }
            if let Some(s) = k.as_mut() {
                s.zeroize();
            }
        };

        if !seen_in_csv.insert(alias.clone()) && duplicate_mode != CsvDuplicateMode::Update {
            clean_up(
                &mut username,
                &mut password,
                &mut totp_secret,
                &mut api_token,
            );
            let issue = VaultCsvRowIssue {
                line: row.line,
                alias: Some(alias),
                message: "duplicate alias earlier in this CSV".into(),
            };
            match duplicate_mode {
                CsvDuplicateMode::Skip => skipped.push(issue),
                CsvDuplicateMode::Error => errors.push(issue),
                CsvDuplicateMode::Update => unreachable!(),
            }
            continue;
        }

        let existing_id = existing_by_alias.get(&alias).cloned();
        if let Some(ref eid) = existing_id {
            match duplicate_mode {
                CsvDuplicateMode::Skip => {
                    clean_up(
                        &mut username,
                        &mut password,
                        &mut totp_secret,
                        &mut api_token,
                    );
                    skipped.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: Some(alias),
                        message: "vault alias already exists".into(),
                    });
                    continue;
                }
                CsvDuplicateMode::Error => {
                    clean_up(
                        &mut username,
                        &mut password,
                        &mut totp_secret,
                        &mut api_token,
                    );
                    errors.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: Some(alias),
                        message: "vault alias already exists".into(),
                    });
                    continue;
                }
                CsvDuplicateMode::Update => {
                    let input = VaultSecretInput {
                        alias: alias.clone(),
                        primary_origin,
                        allowed_origins,
                        profile_id,
                        allow_non_password_input,
                        username: username.take(),
                        password: password.take(),
                        totp_secret: totp_secret.take(),
                        api_token: api_token.take(),
                    };
                    match service.update_vault_secret(eid, input).await {
                        Ok(view) => updated.push(view),
                        Err(e) => errors.push(VaultCsvRowIssue {
                            line: row.line,
                            alias: Some(alias),
                            message: e.to_string(),
                        }),
                    }
                    continue;
                }
            }
        }

        let input = VaultSecretInput {
            alias: alias.clone(),
            primary_origin,
            allowed_origins,
            profile_id,
            allow_non_password_input,
            username: username.take(),
            password: password.take(),
            totp_secret: totp_secret.take(),
            api_token: api_token.take(),
        };
        match service.create_vault_secret(input).await {
            Ok(view) => {
                existing_by_alias.insert(view.alias.clone(), view.id.clone());
                created.push(view);
            }
            Err(e) => errors.push(VaultCsvRowIssue {
                line: row.line,
                alias: Some(alias),
                message: e.to_string(),
            }),
        }
    }

    Ok(VaultSecretsCsvImportResult {
        total_rows,
        created,
        updated,
        skipped,
        errors,
    })
}

// ---------------------------------------------------------------------------
// 2. Autofill Vault (Card / Personal / Entity) CSV Templates & Bulk Import
// ---------------------------------------------------------------------------

/// Generates a downloadable RFC 4180 CSV template for encrypted Autofill Vault presets.
pub fn autofill_presets_template_csv(kind: Option<AutofillPresetKind>) -> (&'static str, String) {
    match kind {
        Some(AutofillPresetKind::Card) => {
            let headers = [
                "kind",
                "alias",
                "label",
                "cardholder_name",
                "card_number",
                "card_exp_month",
                "card_exp_year",
                "card_cvv",
                "billing_postal_code",
                "billing_country",
                "billing_region",
                "billing_city",
                "issuer_country",
                "max_amount_dollars",
                "allowed_currencies",
                "allowed_merchants",
                "require_known_psp_iframe",
                "profile",
            ];
            let rows = vec![
                vec![
                    "card",
                    "example_corp_visa",
                    "Example Test Visa",
                    "Alex Morgan",
                    "4242424242424242",
                    "08",
                    "2029",
                    "123",
                    "10001",
                    "US",
                    "NY",
                    "New York",
                    "US",
                    "250.00",
                    "USD;AUD",
                    "stripe.com;shop.example.com",
                    "true",
                    "",
                ],
                vec![
                    "card",
                    "example_eu_mc",
                    "Example Test Mastercard",
                    "Taylor Reid",
                    "5555555555554444",
                    "11",
                    "2030",
                    "456",
                    "3000",
                    "AU",
                    "VIC",
                    "Melbourne",
                    "AU",
                    "500.00",
                    "AUD",
                    "",
                    "true",
                    "",
                ],
            ];
            (
                "hollow-vault-cards-template.csv",
                format_csv(&headers, &rows),
            )
        }
        Some(AutofillPresetKind::Personal) => {
            let headers = [
                "kind",
                "alias",
                "label",
                "full_name",
                "first_name",
                "last_name",
                "email",
                "phone",
                "address_line1",
                "address_line2",
                "city",
                "state",
                "postal_code",
                "country",
                "date_of_birth",
                "gov_id_number",
                "shipping_notes",
                "profile",
            ];
            let rows = vec![vec![
                "personal",
                "example_home",
                "Home Shipping",
                "Alex Morgan",
                "Alex",
                "Morgan",
                "alex@example.com",
                "+1 555 010 9988",
                "123 Market St",
                "Suite 4B",
                "San Francisco",
                "CA",
                "94105",
                "US",
                "1990-05-14",
                "",
                "Leave with concierge",
                "",
            ]];
            (
                "hollow-vault-personal-template.csv",
                format_csv(&headers, &rows),
            )
        }
        Some(AutofillPresetKind::Entity) => {
            let headers = [
                "kind",
                "alias",
                "label",
                "legal_name",
                "trade_name",
                "tax_id",
                "billing_email",
                "billing_phone",
                "address_line1",
                "address_line2",
                "city",
                "state",
                "postal_code",
                "country",
                "iban",
                "bsb_account",
                "profile",
            ];
            let rows = vec![vec![
                "entity",
                "example_acme",
                "Acme Labs Pty Ltd",
                "Acme Labs Pty Ltd",
                "Acme Cloud",
                "ABN-12345678901",
                "ap@acme.example.com",
                "+61 3 5550 1200",
                "200 Collins St",
                "Level 9",
                "Melbourne",
                "VIC",
                "3000",
                "AU",
                "",
                "062-000 12345678",
                "",
            ]];
            (
                "hollow-vault-entities-template.csv",
                format_csv(&headers, &rows),
            )
        }
        Some(AutofillPresetKind::Document) | None => {
            let headers = [
                "kind",
                "alias",
                "label",
                "cardholder_name",
                "card_number",
                "card_exp_month",
                "card_exp_year",
                "card_cvv",
                "billing_postal_code",
                "billing_country",
                "billing_region",
                "billing_city",
                "issuer_country",
                "max_amount_dollars",
                "allowed_currencies",
                "allowed_merchants",
                "require_known_psp_iframe",
                "full_name",
                "email",
                "phone",
                "address_line1",
                "address_line2",
                "city",
                "state",
                "postal_code",
                "country",
                "date_of_birth",
                "gov_id_number",
                "shipping_notes",
                "legal_name",
                "trade_name",
                "tax_id",
                "billing_email",
                "billing_phone",
                "iban",
                "bsb_account",
                "profile",
            ];
            let rows = vec![
                vec![
                    "card",
                    "example_corp_visa",
                    "Example Test Visa",
                    "Alex Morgan",
                    "4242424242424242",
                    "08",
                    "2029",
                    "123",
                    "10001",
                    "US",
                    "NY",
                    "New York",
                    "US",
                    "250.00",
                    "USD;AUD",
                    "stripe.com;shop.example.com",
                    "true",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                ],
                vec![
                    "personal",
                    "example_home",
                    "Home Shipping",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "Alex Morgan",
                    "alex@example.com",
                    "+1 555 010 9988",
                    "123 Market St",
                    "Suite 4B",
                    "San Francisco",
                    "CA",
                    "94105",
                    "US",
                    "1990-05-14",
                    "",
                    "Leave with concierge",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                ],
                vec![
                    "entity",
                    "example_acme",
                    "Acme Labs Pty Ltd",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "200 Collins St",
                    "Level 9",
                    "Melbourne",
                    "VIC",
                    "3000",
                    "AU",
                    "",
                    "",
                    "",
                    "Acme Labs Pty Ltd",
                    "Acme Cloud",
                    "ABN-12345678901",
                    "ap@acme.example.com",
                    "+61 3 5550 1200",
                    "",
                    "062-000 12345678",
                    "",
                ],
            ];
            (
                "hollow-vault-autofill-template.csv",
                format_csv(&headers, &rows),
            )
        }
    }
}

/// Bulk-imports encrypted autofill presets (`card`, `personal`, `entity`) from CSV.
pub async fn import_autofill_presets_csv(
    service: &Service,
    raw_csv: &str,
    default_kind: Option<AutofillPresetKind>,
    duplicate_mode: CsvDuplicateMode,
) -> Result<AutofillCsvImportResult, ApiError> {
    let table = parse_csv_table(raw_csv).map_err(ApiError::BadRequest)?;
    let headers = build_header_map(&table.headers);

    let profile_lookup = build_profile_lookup(service).await?;
    let existing_presets = service.list_autofill_presets(None).await?;
    let mut existing_by_alias: HashMap<String, (String, AutofillPresetKind)> = existing_presets
        .into_iter()
        .map(|p| (p.alias, (p.id, p.kind)))
        .collect();
    let mut seen_in_csv: HashSet<String> = HashSet::new();

    let total_rows = table.rows.len();
    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();

    for row in table.rows {
        let explicit_alias = cell_for(&headers, &row, &["alias", "handle"]);
        let raw_kind = cell_for(&headers, &row, &["kind", "type", "preset_kind"]);
        let card_num_present = cell_for(
            &headers,
            &row,
            &["card_number", "number", "pan", "card_pan"],
        )
        .is_some();
        let legal_present =
            cell_for(&headers, &row, &["legal_name", "company", "entity_name"]).is_some();
        let personal_present = cell_for(
            &headers,
            &row,
            &[
                "full_name",
                "first_name",
                "email",
                "address_line1",
                "address",
            ],
        )
        .is_some();

        let kind = match raw_kind {
            Some(k) => match AutofillPresetKind::from_str_strict(k) {
                Ok(parsed) => {
                    if parsed == AutofillPresetKind::Document {
                        errors.push(VaultCsvRowIssue {
                            line: row.line,
                            alias: explicit_alias.map(str::to_string),
                            message: "document presets contain binary files and must be added individually".into(),
                        });
                        continue;
                    }
                    parsed
                }
                Err(_) => {
                    errors.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: explicit_alias.map(str::to_string),
                        message: format!(
                            "unsupported preset kind {k:?} (use card, personal, or entity)"
                        ),
                    });
                    continue;
                }
            },
            None => {
                // Mixed multi-type CSVs (the flagship use case) usually omit the
                // `kind` column entirely, so each row's content must decide its
                // kind before any caller-supplied default is considered. The
                // Mac app always sends the currently selected tab as
                // `default_kind`; letting it outrank inference would silently
                // seal every row of a mixed file as that tab's preset kind.
                if card_num_present {
                    AutofillPresetKind::Card
                } else if legal_present {
                    AutofillPresetKind::Entity
                } else if personal_present {
                    AutofillPresetKind::Personal
                } else if let Some(dk) = default_kind.filter(|k| *k != AutofillPresetKind::Document)
                {
                    dk
                } else {
                    errors.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: explicit_alias.map(str::to_string),
                        message: "kind is required (card, personal, or entity)".into(),
                    });
                    continue;
                }
            }
        };

        let profile_id = match resolve_profile_cell(
            cell_for(&headers, &row, &["profile", "profile_id", "profile_name"]),
            &profile_lookup,
        ) {
            Ok(pid) => pid,
            Err(msg) => {
                errors.push(VaultCsvRowIssue {
                    line: row.line,
                    alias: explicit_alias.map(str::to_string),
                    message: msg,
                });
                continue;
            }
        };

        let mut input = match build_autofill_input_from_row(&headers, &row, kind, profile_id) {
            Ok(inp) => inp,
            Err(msg) => {
                errors.push(VaultCsvRowIssue {
                    line: row.line,
                    alias: explicit_alias.map(str::to_string),
                    message: msg,
                });
                continue;
            }
        };

        let alias_key = input.alias.clone();
        if !seen_in_csv.insert(alias_key.clone()) && duplicate_mode != CsvDuplicateMode::Update {
            zeroize_autofill_input(&mut input);
            let issue = VaultCsvRowIssue {
                line: row.line,
                alias: Some(alias_key),
                message: "duplicate alias earlier in this CSV".into(),
            };
            match duplicate_mode {
                CsvDuplicateMode::Skip => skipped.push(issue),
                CsvDuplicateMode::Error => errors.push(issue),
                CsvDuplicateMode::Update => unreachable!(),
            }
            continue;
        }

        if let Some((existing_id, existing_kind)) = existing_by_alias.get(&alias_key).cloned() {
            match duplicate_mode {
                CsvDuplicateMode::Skip => {
                    zeroize_autofill_input(&mut input);
                    skipped.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: Some(alias_key),
                        message: "autofill preset alias already exists".into(),
                    });
                    continue;
                }
                CsvDuplicateMode::Error => {
                    zeroize_autofill_input(&mut input);
                    errors.push(VaultCsvRowIssue {
                        line: row.line,
                        alias: Some(alias_key),
                        message: "autofill preset alias already exists".into(),
                    });
                    continue;
                }
                CsvDuplicateMode::Update => {
                    if existing_kind != kind {
                        zeroize_autofill_input(&mut input);
                        errors.push(VaultCsvRowIssue {
                            line: row.line,
                            alias: Some(alias_key),
                            message: format!(
                                "cannot overwrite existing {:?} preset with {:?}",
                                existing_kind.as_str(),
                                kind.as_str()
                            ),
                        });
                        continue;
                    }
                    let res = service.update_autofill_preset(&existing_id, input).await;
                    match res {
                        Ok(view) => updated.push(view),
                        Err(e) => errors.push(VaultCsvRowIssue {
                            line: row.line,
                            alias: Some(alias_key),
                            message: e.to_string(),
                        }),
                    }
                    continue;
                }
            }
        }

        let res = service.create_autofill_preset(input).await;
        match res {
            Ok(view) => {
                existing_by_alias.insert(view.alias.clone(), (view.id.clone(), view.kind));
                created.push(view);
            }
            Err(e) => errors.push(VaultCsvRowIssue {
                line: row.line,
                alias: Some(alias_key),
                message: e.to_string(),
            }),
        }
    }

    Ok(AutofillCsvImportResult {
        total_rows,
        created,
        updated,
        skipped,
        errors,
    })
}

fn build_autofill_input_from_row(
    headers: &HashMap<&str, usize>,
    row: &ParsedCsvRow,
    kind: AutofillPresetKind,
    profile_id: Option<ProfileId>,
) -> Result<AutofillPresetInput, String> {
    let raw_label = cell_raw_opt(headers, row, &["label", "nickname", "title", "name"]);
    let raw_alias = cell_raw_opt(headers, row, &["alias", "handle"]);

    let card_number = cell_raw_opt(headers, row, &["card_number", "number", "pan", "card_pan"]);
    let card_cvv = cell_raw_opt(headers, row, &["card_cvv", "cvv", "cvc", "security_code"]);
    let cardholder_name = cell_raw_opt(
        headers,
        row,
        &["cardholder_name", "cardholder", "name_on_card"],
    );

    let (mut card_exp_month, mut card_exp_year) = (None::<u8>, None::<u16>);
    if let Some(exp_combo) = cell_for(headers, row, &["card_exp", "exp", "expiry", "expiration"]) {
        let (m, y) = parse_expiry_pair(exp_combo)?;
        card_exp_month = Some(m);
        card_exp_year = Some(y);
    }
    if let Some(m_raw) = cell_for(headers, row, &["card_exp_month", "exp_month", "exp_mm"]) {
        if m_raw.contains('/') && card_exp_year.is_none() {
            let (m, y) = parse_expiry_pair(m_raw)?;
            card_exp_month = Some(m);
            card_exp_year = Some(y);
        } else {
            let m = m_raw
                .parse::<u8>()
                .map_err(|_| format!("invalid card_exp_month {m_raw:?}"))?;
            card_exp_month = Some(m);
        }
    }
    if let Some(y_raw) = cell_for(
        headers,
        row,
        &["card_exp_year", "exp_year", "exp_yy", "exp_yyyy"],
    ) {
        let y = y_raw
            .parse::<u16>()
            .map_err(|_| format!("invalid card_exp_year {y_raw:?}"))?;
        card_exp_year = Some(y);
    }

    let billing_postal_code = cell_raw_opt(
        headers,
        row,
        &["billing_postal_code", "billing_zip", "billing_postcode"],
    );
    let billing_country = cell_raw_opt(headers, row, &["billing_country", "country_code"]);
    let billing_region = cell_raw_opt(headers, row, &["billing_region", "billing_state"]);
    let billing_city = cell_raw_opt(headers, row, &["billing_city"]);
    let issuer_country = cell_raw_opt(headers, row, &["issuer_country", "bin_country"]);

    let max_amount_cents = if let Some(cents_raw) = cell_for(headers, row, &["max_amount_cents"]) {
        Some(
            cents_raw
                .parse::<u64>()
                .map_err(|_| format!("invalid max_amount_cents {cents_raw:?}"))?,
        )
    } else if let Some(dollars_raw) = cell_for(
        headers,
        row,
        &["max_amount_dollars", "max_amount", "spend_cap"],
    ) {
        let cleaned = dollars_raw.trim().trim_start_matches('$');
        let dollars: f64 = cleaned
            .parse()
            .map_err(|_| format!("invalid max_amount_dollars {dollars_raw:?}"))?;
        if !dollars.is_finite() || dollars < 0.0 {
            return Err(format!("invalid max_amount_dollars {dollars_raw:?}"));
        }
        Some((dollars * 100.0).round() as u64)
    } else {
        None
    };

    let allowed_currencies = cell_for(headers, row, &["allowed_currencies", "currencies"])
        .map(split_multi_value)
        .unwrap_or_default();
    let allowed_merchants = cell_for(
        headers,
        row,
        &["allowed_merchants", "merchants", "merchant_domains"],
    )
    .map(split_multi_value)
    .unwrap_or_default();
    let allowed_origins = cell_for(headers, row, &["allowed_origins"])
        .map(split_multi_value)
        .unwrap_or_default();
    let require_known_psp_iframe = match cell_for(
        headers,
        row,
        &["require_known_psp_iframe", "require_known_psp"],
    ) {
        Some(raw_b) => Some(parse_bool_cell(raw_b)?),
        None => None,
    };

    let full_name = cell_raw_opt(headers, row, &["full_name"]);
    let first_name = cell_raw_opt(headers, row, &["first_name"]);
    let last_name = cell_raw_opt(headers, row, &["last_name"]);
    let email = cell_raw_opt(headers, row, &["email"]);
    let phone = cell_raw_opt(headers, row, &["phone"]);
    let address_line1 = cell_raw_opt(headers, row, &["address_line1", "address", "street"]);
    let address_line2 = cell_raw_opt(headers, row, &["address_line2", "apt", "unit"]);
    let city = cell_raw_opt(headers, row, &["city"]);
    let state = cell_raw_opt(headers, row, &["state", "region", "province"]);
    let postal_code = cell_raw_opt(headers, row, &["postal_code", "zip", "postcode"]);
    let country = cell_raw_opt(headers, row, &["country"]);
    let date_of_birth = cell_raw_opt(headers, row, &["date_of_birth", "dob"]);
    let gov_id_number = cell_raw_opt(headers, row, &["gov_id_number", "gov_id", "passport_id"]);
    let shipping_notes = cell_raw_opt(headers, row, &["shipping_notes", "notes"]);

    let legal_name = cell_raw_opt(headers, row, &["legal_name", "company", "entity_name"]);
    let trade_name = cell_raw_opt(headers, row, &["trade_name", "dba"]);
    let tax_id = cell_raw_opt(headers, row, &["tax_id", "abn", "ein", "vat"]);
    let billing_email = cell_raw_opt(headers, row, &["billing_email"]);
    let billing_phone = cell_raw_opt(headers, row, &["billing_phone"]);
    let iban = cell_raw_opt(headers, row, &["iban"]);
    let bsb_account = cell_raw_opt(headers, row, &["bsb_account", "bank_account"]);

    let digits = card_number
        .as_deref()
        .map(|s| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .unwrap_or_default();

    let label = match raw_label {
        Some(l) => l,
        None => match kind {
            AutofillPresetKind::Card => {
                if digits.len() >= 4 {
                    format!("Card •••• {}", &digits[digits.len() - 4..])
                } else if let Some(ref ch) = cardholder_name {
                    ch.clone()
                } else {
                    format!("Card {}", row.line)
                }
            }
            AutofillPresetKind::Personal => full_name
                .clone()
                .or_else(|| email.clone())
                .or_else(|| address_line1.clone())
                .unwrap_or_else(|| format!("Personal {}", row.line)),
            AutofillPresetKind::Entity => legal_name
                .clone()
                .or_else(|| trade_name.clone())
                .unwrap_or_else(|| format!("Entity {}", row.line)),
            AutofillPresetKind::Document => format!("Document {}", row.line),
        },
    };

    let alias = match raw_alias {
        Some(a) => a,
        None => match kind {
            AutofillPresetKind::Card => {
                let last4 = if digits.len() >= 4 {
                    &digits[digits.len() - 4..]
                } else {
                    ""
                };
                if !last4.is_empty() {
                    slugify_alias(&format!("{label}_{last4}"), "card", row.line)
                } else {
                    slugify_alias(&label, "card", row.line)
                }
            }
            AutofillPresetKind::Personal => slugify_alias(&label, "personal", row.line),
            AutofillPresetKind::Entity => slugify_alias(&label, "entity", row.line),
            AutofillPresetKind::Document => slugify_alias(&label, "doc", row.line),
        },
    };

    let country_code = billing_country
        .clone()
        .or_else(|| country.clone())
        .map(|c| c.to_ascii_uppercase());

    Ok(AutofillPresetInput {
        kind: kind.as_str().to_string(),
        alias,
        label,
        tier: None,
        profile_id,
        country_code,
        max_amount_cents,
        allowed_currencies,
        allowed_merchants,
        require_known_psp_iframe,
        allowed_origins,
        card_number,
        card_cvv,
        card_exp_month,
        card_exp_year,
        cardholder_name,
        billing_postal_code,
        billing_country,
        billing_region,
        billing_city,
        issuer_country,
        card_status: None,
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
        legal_name,
        trade_name,
        tax_id,
        billing_email,
        billing_phone,
        iban,
        bsb_account,
        doc_filename: None,
        doc_mime: None,
        doc_type: None,
        doc_base64: None,
        expires_at: None,
    })
}

fn parse_expiry_pair(raw: &str) -> Result<(u8, u16), String> {
    let (m_str, y_str) = raw
        .trim()
        .split_once('/')
        .ok_or_else(|| format!("invalid card_exp {raw:?} (use MM/YY or MM/YYYY)"))?;
    let m = m_str
        .trim()
        .parse::<u8>()
        .map_err(|_| format!("invalid expiry month in {raw:?}"))?;
    let y = y_str
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid expiry year in {raw:?}"))?;
    Ok((m, y))
}

fn zeroize_autofill_input(input: &mut AutofillPresetInput) {
    for opt in [
        &mut input.card_number,
        &mut input.card_cvv,
        &mut input.cardholder_name,
        &mut input.billing_postal_code,
        &mut input.full_name,
        &mut input.first_name,
        &mut input.last_name,
        &mut input.email,
        &mut input.phone,
        &mut input.address_line1,
        &mut input.address_line2,
        &mut input.postal_code,
        &mut input.date_of_birth,
        &mut input.gov_id_number,
        &mut input.shipping_notes,
        &mut input.legal_name,
        &mut input.trade_name,
        &mut input.tax_id,
        &mut input.billing_email,
        &mut input.billing_phone,
        &mut input.iban,
        &mut input.bsb_account,
    ]
    .into_iter()
    .flatten()
    {
        opt.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_service() -> Service {
        use hollow_store::MasterKey;
        use std::sync::Arc;
        let secrets = Arc::new(hollow_store::SecretBox::new(&MasterKey::from_bytes(
            [9u8; 32],
        )));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        Service::new(
            conn,
            secrets,
            Arc::new(crate::appearance::Appearance::transient()),
        )
    }

    #[test]
    fn parses_rfc4180_quoted_fields_bom_and_comments() {
        let raw = "\u{FEFF}# comment row\n\"alias\",\"primary_origin\",\"username\",\"password\"\r\nwork_gh,https://github.com,\"user,one@example.com\",\"pa\"\"ss,word\"\r\n";
        let table = parse_csv_table(raw).unwrap();
        assert_eq!(
            table.headers,
            vec!["alias", "primary_origin", "username", "password"]
        );
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0].line, 3);
        assert_eq!(
            table.rows[0].cells,
            vec![
                "work_gh",
                "https://github.com",
                "user,one@example.com",
                "pa\"ss,word"
            ]
        );
    }

    #[tokio::test]
    async fn vault_logins_template_round_trips_and_handles_duplicates() {
        let service = test_service();
        let (filename, template_csv) = vault_logins_template_csv();
        assert_eq!(filename, "hollow-vault-logins-template.csv");

        let first = import_vault_secrets_csv(&service, &template_csv, CsvDuplicateMode::Skip)
            .await
            .unwrap();
        assert_eq!(first.total_rows, 2);
        assert_eq!(first.created.len(), 2);
        assert!(first.updated.is_empty());
        assert!(first.errors.is_empty());

        let portal = &first.created[0];
        assert_eq!(portal.alias, "example_portal");
        assert_eq!(portal.primary_origin, "https://portal.example.com");
        assert_eq!(
            portal.allowed_origins,
            vec![
                "https://sso.example.com".to_string(),
                "https://auth.example.com".to_string()
            ]
        );
        assert!(portal.has_username && portal.has_password && portal.has_totp);

        // Re-importing with skip preserves existing and reports skipped.
        let second = import_vault_secrets_csv(&service, &template_csv, CsvDuplicateMode::Skip)
            .await
            .unwrap();
        assert!(second.created.is_empty());
        assert_eq!(second.skipped.len(), 2);

        // Re-importing with update updates rows without failing.
        let updated_csv = "alias,primary_origin,username,password\nexample_portal,https://portal.example.com,new-ops@example.com,\n";
        let third = import_vault_secrets_csv(&service, updated_csv, CsvDuplicateMode::Update)
            .await
            .unwrap();
        assert_eq!(third.updated.len(), 1);
        assert!(third.updated[0].has_password);
    }

    #[tokio::test]
    async fn vault_logins_import_never_leaks_secret_values_in_errors() {
        let service = test_service();
        let csv = "alias,primary_origin,username,password,totp_secret\nbad_http,http://insecure.example.com,alice,SuperSecretPassword999,INVALID_TOTP_SEED\n";
        let res = import_vault_secrets_csv(&service, csv, CsvDuplicateMode::Skip)
            .await
            .unwrap();
        assert!(res.created.is_empty());
        assert_eq!(res.errors.len(), 1);
        let msg = &res.errors[0].message;
        assert!(!msg.contains("SuperSecretPassword999"));
        assert!(!msg.contains("INVALID_TOTP_SEED"));
    }

    #[tokio::test]
    async fn autofill_templates_round_trip_cards_personal_and_entity() {
        let service = test_service();
        for kind in [
            None,
            Some(AutofillPresetKind::Card),
            Some(AutofillPresetKind::Personal),
            Some(AutofillPresetKind::Entity),
        ] {
            let (_name, csv) = autofill_presets_template_csv(kind);
            let mode = if kind.is_none() {
                CsvDuplicateMode::Skip
            } else {
                CsvDuplicateMode::Update
            };
            let res = import_autofill_presets_csv(&service, &csv, kind, mode)
                .await
                .unwrap();
            assert!(
                res.errors.is_empty(),
                "unexpected template errors for {:?}: {:?}",
                kind,
                res.errors
            );
            assert!(
                !res.created.is_empty() || !res.updated.is_empty(),
                "expected template rows to import for {:?}",
                kind
            );
        }

        let all = service.list_autofill_presets(None).await.unwrap();
        assert!(all.iter().any(|p| p.kind == AutofillPresetKind::Card));
        assert!(all.iter().any(|p| p.kind == AutofillPresetKind::Personal));
        assert!(all.iter().any(|p| p.kind == AutofillPresetKind::Entity));
        let serialized = serde_json::to_string(&all).unwrap();
        assert!(!serialized.contains("4242424242424242"));
        assert!(!serialized.contains("ABN-12345678901"));
    }

    /// A mixed CSV without a `kind` column must still split into the three
    /// preset kinds by content, even when the caller supplies a `default_kind`
    /// (the Mac app always sends the selected tab). Prior to this guarantee the
    /// default outranked inference and sealed every row as one kind.
    #[tokio::test]
    async fn autofill_mixed_rows_without_kind_column_infer_each_kind_over_default() {
        let csv = "\
alias,label,cardholder_name,card_number,card_exp,card_cvv,full_name,email,legal_name,tax_id\n\
mixed_card,My Visa,Alex Morgan,4242424242424242,08/2029,123,,,,\n\
mixed_personal,Home Shipping,,,,,Alex Morgan,alex@example.com,,\n\
mixed_entity,Acme,,,,,,,Acme Labs Pty Ltd,ABN-12345678901\n";

        // Every tab is exercised: the default must never override row content.
        for default_kind in [
            AutofillPresetKind::Card,
            AutofillPresetKind::Personal,
            AutofillPresetKind::Entity,
        ] {
            let service = test_service();
            let res = import_autofill_presets_csv(
                &service,
                &csv,
                Some(default_kind),
                CsvDuplicateMode::Skip,
            )
            .await
            .unwrap();

            assert!(
                res.errors.is_empty(),
                "unexpected errors with default {:?}: {:?}",
                default_kind,
                res.errors
            );
            assert_eq!(res.created.len(), 3);

            let kind_of = |alias: &str| {
                res.created
                    .iter()
                    .find(|p| p.alias == alias)
                    .unwrap_or_else(|| panic!("row {alias} was not imported"))
                    .kind
            };
            assert_eq!(kind_of("mixed_card"), AutofillPresetKind::Card);
            assert_eq!(kind_of("mixed_personal"), AutofillPresetKind::Personal);
            assert_eq!(kind_of("mixed_entity"), AutofillPresetKind::Entity);
        }
    }

    /// `default_kind` still applies when a row carries no kind signal at all.
    #[tokio::test]
    async fn autofill_default_kind_applies_when_row_has_no_kind_signal() {
        let service = test_service();
        // `phone` is a personal field but not one of the inference triggers, so
        // only `default_kind` can classify this row; personal presets accept a
        // single populated field.
        let csv = "alias,label,phone\nbare_row,Just A Label,+1 555 010 0000\n";
        let res = import_autofill_presets_csv(
            &service,
            csv,
            Some(AutofillPresetKind::Personal),
            CsvDuplicateMode::Skip,
        )
        .await
        .unwrap();
        assert!(res.errors.is_empty(), "unexpected errors: {:?}", res.errors);
        assert_eq!(res.created.len(), 1);
        assert_eq!(res.created[0].kind, AutofillPresetKind::Personal);
    }

    /// With neither a kind column, a content signal, nor a default, the row is
    /// rejected with an actionable message instead of being guessed.
    #[tokio::test]
    async fn autofill_ambiguous_row_without_kind_or_default_is_rejected() {
        let service = test_service();
        let res = import_autofill_presets_csv(
            &service,
            "alias,label\nmystery_row,Just A Label\n",
            None,
            CsvDuplicateMode::Skip,
        )
        .await
        .unwrap();
        assert!(res.created.is_empty());
        assert_eq!(res.errors.len(), 1);
        assert_eq!(res.errors[0].line, 2);
        assert!(res.errors[0].message.contains("kind is required"));
    }

    #[tokio::test]
    async fn autofill_csv_card_errors_never_leak_pan_or_cvv() {
        let service = test_service();
        let csv = "kind,alias,cardholder_name,card_number,card_exp,card_cvv\ncard,bad_card,Pat Lee,4111111111111112,08/2029,987\n";
        let res = import_autofill_presets_csv(
            &service,
            csv,
            Some(AutofillPresetKind::Card),
            CsvDuplicateMode::Skip,
        )
        .await
        .unwrap();
        assert_eq!(res.errors.len(), 1);
        assert!(res.errors[0].message.contains("Luhn"));
        assert!(!res.errors[0].message.contains("4111111111111112"));
        assert!(!res.errors[0].message.contains("987"));
    }
}
