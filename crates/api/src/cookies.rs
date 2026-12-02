//! Cookie jar operations against a profile's browser, running or not.
//!
//! Mirrors [`crate::fingerprint`]: resolve the debug port through [`Launcher`]
//! (reap-aware), attach over CDP, then call the Network-domain helpers in
//! `hollow-cdp`. When the profile is stopped there is no jar to talk to, so
//! imports are staged instead ([`hollow_store::CookieStagingStore`]) and the
//! next launch drains them — see [`apply_staged`].
//!
//! The rule for every operation is one source of truth per branch: when the
//! browser is up, the CDP jar is the truth; when it is down, the staging table
//! is the truth. Both front ends call these, so they stay one contract.

use hollow_cdp::CdpClient;
use hollow_core::cookie::{
    check_size, parse, to_json, to_netscape, Cookie, CookieError as ParseError, CookieFormat,
    SkippedCookie,
};
use hollow_core::ProfileId;
use hollow_store::StagedCookieImport;

use crate::launch::Launcher;
use crate::service::Service;

/// Why a cookie parked by an interrupted drain is still parked.
const TRANSPORT_BREAK_REASON: &str = "the browser closed before the cookie was stored";

/// Why a cookie operation could not complete.
#[derive(Debug, thiserror::Error)]
pub enum CookieOpError {
    /// The profile is not running, so there is no jar to talk to. Only the
    /// read-and-prune operations can produce this; an import stages instead.
    #[error("this profile is not running; launch it first")]
    NotRunning,

    #[error("could not attach to the browser: {0}")]
    Attach(String),

    #[error("cookie operation failed: {0}")]
    Cdp(String),

    /// Parking the import for a stopped profile failed. Distinct from the CDP
    /// failures so a caller never dresses a storage fault up as a browser one.
    #[error("could not stage the cookie import: {0}")]
    Staging(String),

    #[error("{0}")]
    BadRequest(String),

    /// The upload is past [`hollow_core::cookie::MAX_COOKIE_FILE_BYTES`]. Its
    /// own variant so the route can answer 413 rather than folding it into
    /// `BadRequest`'s 400: the body was a cookie file, just a too-large one,
    /// and a client that should truncate and retry needs to tell those apart
    /// from garbage.
    #[error("{0}")]
    TooLarge(String),
}

impl CookieOpError {
    /// Stable machine code for the `{"error", "code"}` error shape.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotRunning => "profile_not_running",
            Self::Attach(_) => "browser_attach_failed",
            Self::Cdp(_) => "cookie_operation_failed",
            Self::Staging(_) => "cookie_staging_failed",
            Self::BadRequest(_) => "bad_request",
            Self::TooLarge(_) => "payload_too_large",
        }
    }
}

impl From<ParseError> for CookieOpError {
    fn from(e: ParseError) -> Self {
        CookieOpError::BadRequest(e.to_string())
    }
}

/// True when the error means the websocket to the browser broke mid-operation,
/// as opposed to the browser answering "no".
fn is_transport_break(e: &hollow_cdp::CdpError) -> bool {
    e.is_fatal()
}

/// Outcome of importing a cookie file into a profile.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieImportResult {
    /// Cookies that were accepted — set in the browser when it is running, or
    /// staged for the next launch when it is not (an empty list then).
    pub cookies: Vec<Cookie>,
    /// Cookies (or lines) the parser or the browser refused.
    pub skipped: Vec<SkippedCookie>,
    /// Whether the import was staged for the next launch rather than injected
    /// into a running browser.
    pub staged: bool,
}

/// Attaches to the profile's first page and enables the Network domain.
async fn attach(launcher: &Launcher, id: &ProfileId) -> Result<CdpClient, CookieOpError> {
    let port = launcher
        .debug_port(id)
        .await
        .ok_or(CookieOpError::NotRunning)?;

    let attach_timeout = launcher.attach_timeout(id).await;
    let target = hollow_cdp::attach_first_page(port, attach_timeout)
        .await
        .map_err(|e| CookieOpError::Attach(e.to_string()))?;
    let client = CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| CookieOpError::Attach(e.to_string()))?;
    if let Err(e) = hollow_cdp::enable_network(&client).await {
        client.close().await;
        return Err(CookieOpError::Cdp(e.to_string()));
    }
    Ok(client)
}

/// Lists every cookie visible to the running profile.
pub async fn list(launcher: &Launcher, id: &ProfileId) -> Result<Vec<Cookie>, CookieOpError> {
    let client = attach(launcher, id).await?;
    let res = hollow_cdp::get_all_cookies(&client)
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()));
    client.close().await;
    res
}

/// Imports a Netscape or JSON cookie file into a profile, running or not.
///
/// Format is detected from content. Per-cookie refusals are reported in
/// `skipped`; a wholly unreadable body is a bad request. When the browser is
/// up the cookies are injected over CDP and the jar is the truth; when it is
/// down the validated cookies are staged for the next launch and the staging
/// table is the truth — same report shape either way, with `staged` saying
/// which happened.
pub async fn import(
    service: &Service,
    launcher: &Launcher,
    id: &ProfileId,
    body: &[u8],
) -> Result<CookieImportResult, CookieOpError> {
    check_size(body.len())?;
    let text = std::str::from_utf8(body)
        .map_err(|e| CookieOpError::from(ParseError::NotUtf8(e.to_string())))?;
    let parsed = parse(text)?;
    let mut skipped = parsed.skipped;

    let mut validated = Vec::new();
    for cookie in parsed.cookies {
        if let Err(e) = cookie.validate() {
            skipped.push(SkippedCookie {
                line: None,
                name: Some(cookie.name.clone()),
                reason: e.to_string(),
            });
            continue;
        }
        validated.push(cookie);
    }

    if launcher.debug_port(id).await.is_none() {
        // The profile is stopped: park the import instead of refusing it. An
        // empty report (nothing validated, nothing refused) means there is
        // nothing worth a launch, so nothing is staged - and `staged` then
        // reports the truth instead of claiming a park that did not happen.
        let parked = !validated.is_empty() || !skipped.is_empty();
        if parked {
            service
                // Cloned: the same refusals are staged (for the drain report)
                // and returned here (the caller sees the report immediately).
                .stage_cookie_import(id, validated, skipped.clone())
                .await
                .map_err(|e| CookieOpError::Staging(e.to_string()))?;
        }
        return Ok(CookieImportResult {
            cookies: vec![],
            skipped,
            staged: parked,
        });
    }

    let client = attach(launcher, id).await?;
    let mut accepted = Vec::new();

    for cookie in validated {
        match hollow_cdp::set_cookie(&client, &cookie).await {
            Ok(()) => accepted.push(cookie),
            Err(e) => skipped.push(SkippedCookie {
                line: None,
                name: Some(cookie.name.clone()),
                reason: e.to_string(),
            }),
        }
    }

    client.close().await;
    Ok(CookieImportResult {
        cookies: accepted,
        skipped,
        staged: false,
    })
}

/// Deletes one cookie by name and (bare) domain.
///
/// Looks up matching cookies in the jar so the CDP domain form (with or
/// without a leading dot) matches what Chrome actually stored.
pub async fn delete(
    launcher: &Launcher,
    id: &ProfileId,
    name: &str,
    domain: &str,
) -> Result<(), CookieOpError> {
    let client = attach(launcher, id).await?;
    let bare = domain.trim_start_matches('.');
    let cookies = match hollow_cdp::get_all_cookies(&client).await {
        Ok(cookies) => cookies,
        Err(e) => {
            client.close().await;
            return Err(CookieOpError::Cdp(e.to_string()));
        }
    };
    let matches: Vec<_> = cookies
        .into_iter()
        .filter(|c| c.name == name && c.domain == bare)
        .collect();
    if matches.is_empty() {
        // Still attempt a direct delete so a missing jar entry is a no-op
        // rather than a 404: the caller's intent ("this cookie should not
        // exist") is already satisfied.
        let _ = hollow_cdp::delete_cookie(&client, name, bare, None).await;
        let dotted = format!(".{bare}");
        let _ = hollow_cdp::delete_cookie(&client, name, &dotted, None).await;
        client.close().await;
        return Ok(());
    }
    for cookie in matches {
        if let Err(e) = hollow_cdp::delete_cookie(
            &client,
            &cookie.name,
            &cookie.cdp_domain(),
            Some(cookie.path.as_str()),
        )
        .await
        {
            client.close().await;
            return Err(CookieOpError::Cdp(e.to_string()));
        }
    }
    client.close().await;
    Ok(())
}

/// Clears every cookie in the profile's browser jar.
pub async fn clear(launcher: &Launcher, id: &ProfileId) -> Result<(), CookieOpError> {
    let client = attach(launcher, id).await?;
    let res = hollow_cdp::clear_cookies(&client)
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()));
    client.close().await;
    res
}

/// One WAF clearance cookie removed by [`purge_waf_tokens`].
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub struct PurgedWafToken {
    pub name: String,
    pub domain: String,
    pub vendor: String,
}

/// Outcome of selectively purging WAF clearance cookies while preserving site logins.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub struct WafPurgeResult {
    pub purged: Vec<PurgedWafToken>,
    pub preserved_cookie_count: usize,
    /// `"live_cdp"` when purged from a running browser, or `"offline_db"` when purged from SQLite.
    pub mode: String,
}

/// Selectively removes known WAF clearance tokens (`cf_clearance`, `_abck`, `datadome`,
/// `_px3`, `reese84`, `aws-waf-token`, etc.) without touching authenticated login cookies.
///
/// Works on both running profiles (over CDP) and stopped profiles (against the profile's
/// Chromium `Cookies` SQLite database).
pub async fn purge_waf_tokens(
    launcher: &Launcher,
    id: &ProfileId,
) -> Result<WafPurgeResult, CookieOpError> {
    if launcher.debug_port(id).await.is_some() {
        let client = attach(launcher, id).await?;
        let cookies = match hollow_cdp::get_all_cookies(&client).await {
            Ok(c) => c,
            Err(e) => {
                client.close().await;
                return Err(CookieOpError::Cdp(e.to_string()));
            }
        };

        let mut purged = Vec::new();
        let mut preserved = 0usize;
        for cookie in cookies {
            if let Some(vendor) = hollow_validator::coherence::waf_clearance_vendor(&cookie.name) {
                if hollow_cdp::delete_cookie(
                    &client,
                    &cookie.name,
                    &cookie.cdp_domain(),
                    Some(cookie.path.as_str()),
                )
                .await
                .is_ok()
                {
                    purged.push(PurgedWafToken {
                        name: cookie.name,
                        domain: cookie.domain,
                        vendor: vendor.into(),
                    });
                }
            } else {
                preserved += 1;
            }
        }
        client.close().await;
        return Ok(WafPurgeResult {
            purged,
            preserved_cookie_count: preserved,
            mode: "live_cdp".into(),
        });
    }

    // Stopped profile: remove matching WAF token rows directly from Chromium's Cookies SQLite DB.
    let user_data_dir = launcher
        .data_root()
        .join("profiles")
        .join(id.to_string())
        .join("data");
    let Some(db_path) = hollow_validator::coherence::find_cookies_db(&user_data_dir) else {
        return Ok(WafPurgeResult {
            purged: vec![],
            preserved_cookie_count: 0,
            mode: "offline_db".into(),
        });
    };

    let conn = rusqlite::Connection::open(&db_path)
        .map_err(|e| CookieOpError::Staging(format!("could not open offline Cookies DB: {e}")))?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(500));

    let mut stmt = conn
        .prepare("SELECT rowid, name, host_key FROM cookies")
        .map_err(|e| CookieOpError::Staging(format!("could not read offline Cookies DB: {e}")))?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| CookieOpError::Staging(e.to_string()))?
        .flatten()
        .collect();
    drop(stmt);

    let mut purged = Vec::new();
    let mut preserved = 0usize;
    for (rowid, name, host_key) in rows {
        if let Some(vendor) = hollow_validator::coherence::waf_clearance_vendor(&name) {
            if conn
                .execute("DELETE FROM cookies WHERE rowid = ?1", [rowid])
                .is_ok()
            {
                purged.push(PurgedWafToken {
                    name,
                    domain: host_key.trim_start_matches('.').to_string(),
                    vendor: vendor.into(),
                });
            }
        } else {
            preserved += 1;
        }
    }

    Ok(WafPurgeResult {
        purged,
        preserved_cookie_count: preserved,
        mode: "offline_db".into(),
    })
}

/// Pre-import diagnostic grade and hygiene summary for a Netscape or JSON cookie file.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieJarInspection {
    /// Detected file format: `"netscape"` or `"json"`.
    pub format: String,
    /// Readiness grade: `"A"`, `"B"`, `"C"`, or `"D"`.
    pub grade: String,
    /// Numeric readiness score in `0.0..=100.0`.
    pub score: f64,
    pub total_cookies: usize,
    pub valid_cookies: usize,
    pub skipped_count: usize,
    pub expired_count: usize,
    pub session_cookie_count: usize,
    pub persistent_cookie_count: usize,
    pub distinct_domains: usize,
    pub top_domains: Vec<String>,
    /// WAF clearance cookies present in the jar that may conflict with a new proxy IP.
    pub waf_tokens: Vec<PurgedWafToken>,
    /// True when >= 15 persistent cookies share nearly identical expiry timestamps.
    pub uniform_ttl_burst_suspect: bool,
    pub warnings: Vec<String>,
    /// Optional Netscape export with expired and WAF clearance cookies stripped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sanitized_netscape: Option<String>,
    pub skipped: Vec<SkippedCookie>,
}

/// Inspects and grades a Netscape or JSON cookie file (`A`–`D`) without mutating
/// any profile or browser jar. When `strip_waf` is `true`, also produces a
/// cleaned `sanitized_netscape` payload with expired and WAF clearance cookies
/// removed.
pub fn inspect_cookie_jar(
    body: &[u8],
    strip_waf: bool,
) -> Result<CookieJarInspection, CookieOpError> {
    check_size(body.len())?;
    let text = std::str::from_utf8(body)
        .map_err(|e| CookieOpError::from(ParseError::NotUtf8(e.to_string())))?;
    let trimmed = text.trim_start();
    let format = if trimmed.starts_with('[') || trimmed.starts_with('{') {
        "json"
    } else {
        "netscape"
    };
    let parsed = parse(text)?;
    let mut skipped = parsed.skipped;
    let total_cookies = parsed.cookies.len() + skipped.len();

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    let mut validated = Vec::new();
    let mut sanitized = Vec::new();
    let mut expired_count = 0usize;
    let mut session_cookie_count = 0usize;
    let mut persistent_cookie_count = 0usize;
    let mut waf_tokens = Vec::new();
    let mut domain_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut expiry_buckets: std::collections::HashMap<i64, usize> =
        std::collections::HashMap::new();

    for cookie in parsed.cookies {
        if let Err(e) = cookie.validate() {
            skipped.push(SkippedCookie {
                line: None,
                name: Some(cookie.name.clone()),
                reason: e.to_string(),
            });
            continue;
        }
        let is_expired = !cookie.session
            && cookie
                .expiration_date
                .is_some_and(|exp| exp > 0 && exp < now_unix as i64);
        if is_expired {
            expired_count += 1;
        }
        match cookie.expiration_date {
            Some(exp) if !cookie.session && exp > 0 => {
                persistent_cookie_count += 1;
                *expiry_buckets.entry(exp / 60).or_insert(0) += 1;
            }
            _ => {
                session_cookie_count += 1;
            }
        }
        let clean_domain = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
        if !clean_domain.is_empty() {
            *domain_counts.entry(clean_domain.clone()).or_insert(0) += 1;
        }
        let is_waf =
            if let Some(vendor) = hollow_validator::coherence::waf_clearance_vendor(&cookie.name) {
                waf_tokens.push(PurgedWafToken {
                    name: cookie.name.clone(),
                    domain: clean_domain,
                    vendor: vendor.into(),
                });
                true
            } else {
                false
            };

        if !is_expired && !is_waf {
            sanitized.push(cookie.clone());
        }
        validated.push(cookie);
    }

    let valid_cookies = validated.len();
    let skipped_count = skipped.len();
    let distinct_domains = domain_counts.len();
    let max_bucket = expiry_buckets.values().copied().max().unwrap_or(0);
    let uniform_ttl_burst_suspect = max_bucket >= 15;

    let mut domain_vec: Vec<(String, usize)> = domain_counts.into_iter().collect();
    domain_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_domains: Vec<String> = domain_vec.into_iter().take(8).map(|(d, _)| d).collect();

    let mut score = 100.0_f64;
    let mut warnings = Vec::new();

    if valid_cookies == 0 {
        score = 0.0;
        warnings.push("No valid cookies found in file.".into());
    } else {
        let expired_ratio = expired_count as f64 / valid_cookies as f64;
        if expired_count > 0 {
            let penalty = (expired_ratio * 45.0).min(45.0);
            score -= penalty;
            warnings.push(format!(
                "{expired_count} of {valid_cookies} cookies are already expired ({:.0}%).",
                expired_ratio * 100.0
            ));
        }
        if !waf_tokens.is_empty() {
            score -= (waf_tokens.len() as f64 * 6.0).min(20.0);
            warnings.push(format!(
                "{} WAF clearance cookie(s) detected — strip before importing onto a new proxy IP.",
                waf_tokens.len()
            ));
        }
        if uniform_ttl_burst_suspect {
            score -= 18.0;
            warnings.push(format!(
                "Uniform TTL burst pattern: {max_bucket} persistent cookies expire within the same 60-second window."
            ));
        }
        if skipped_count > 0 {
            score -= ((skipped_count as f64 / total_cookies.max(1) as f64) * 20.0).min(15.0);
            warnings.push(format!(
                "{skipped_count} malformed or oversized cookie entry(s) will be skipped."
            ));
        }
        if persistent_cookie_count == 0 && session_cookie_count > 0 {
            score -= 10.0;
            warnings.push("All cookies are session-only (no persistent expiry timestamps).".into());
        }
    }

    let score = (score.clamp(0.0, 100.0) * 10.0).round() / 10.0;
    let grade = if score >= 85.0 {
        "A"
    } else if score >= 70.0 {
        "B"
    } else if score >= 50.0 {
        "C"
    } else {
        "D"
    };

    Ok(CookieJarInspection {
        format: format.into(),
        grade: grade.into(),
        score,
        total_cookies,
        valid_cookies,
        skipped_count,
        expired_count,
        session_cookie_count,
        persistent_cookie_count,
        distinct_domains,
        top_domains,
        waf_tokens,
        uniform_ttl_burst_suspect,
        warnings,
        sanitized_netscape: strip_waf.then(|| to_netscape(&sanitized)),
        skipped,
    })
}

/// Returns `true` when both egress IPs are non-empty and differ, indicating
/// that the profile's exit route rotated since its previous launch.
pub fn egress_route_rotated(previous_ip: Option<&str>, current_ip: Option<&str>) -> bool {
    match (previous_ip, current_ip) {
        (Some(prev), Some(curr)) => {
            let p = prev.trim();
            let c = curr.trim();
            !p.is_empty() && !c.is_empty() && p != c
        }
        _ => false,
    }
}

/// Automatically purges IP/TLS-bound WAF clearance tokens (`cf_clearance`,
/// `_abck`, `datadome`, `_px3`, etc.) when a profile launches onto a different
/// egress IP than its prior launch, while preserving all login/session cookies.
///
/// Returns the number of stale WAF tokens purged (`0` when the exit IP did not
/// rotate or no WAF tokens were present).
pub async fn purge_stale_waf_on_route_rotation(
    launcher: &Launcher,
    id: &ProfileId,
    previous_ip: Option<&str>,
    current_ip: Option<&str>,
) -> usize {
    if !egress_route_rotated(previous_ip, current_ip) {
        return 0;
    }
    match purge_waf_tokens(launcher, id).await {
        Ok(res) if !res.purged.is_empty() => {
            tracing::info!(
                profile = %id,
                previous_ip = ?previous_ip,
                current_ip = ?current_ip,
                purged = res.purged.len(),
                preserved = res.preserved_cookie_count,
                mode = %res.mode,
                "auto-purged stale cross-IP WAF clearance tokens on egress route rotation"
            );
            res.purged.len()
        }
        Ok(_) => 0,
        Err(err) => {
            tracing::debug!(
                profile = %id,
                %err,
                "skipped automatic WAF clearance purge on route rotation"
            );
            0
        }
    }
}

/// Exports the jar as Netscape text or a JSON array.
pub async fn export(
    launcher: &Launcher,
    id: &ProfileId,
    format: CookieFormat,
) -> Result<String, CookieOpError> {
    let cookies = list(launcher, id).await?;
    Ok(match format {
        CookieFormat::Netscape => to_netscape(&cookies),
        CookieFormat::Json => to_json(&cookies),
    })
}

/// Parses the `format` query / MCP argument for export.
pub fn parse_export_format(raw: &str) -> Result<CookieFormat, CookieOpError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "netscape" => Ok(CookieFormat::Netscape),
        "json" => Ok(CookieFormat::Json),
        other => Err(CookieOpError::BadRequest(format!(
            "unknown cookie export format {other:?}; use netscape or json"
        ))),
    }
}

/// Applies every staged import to a profile that has just started.
///
/// Called after a successful launch by every launch caller — the HTTP route,
/// the MCP tool, and the agent runner — so there is one drain contract. Two
/// properties are load-bearing:
///
/// * Refusals are dropped. The take already deleted the rows, so by the time
///   the browser says "no" there is nothing left to report against; the
///   refusal is logged and the cookie dropped, because a cookie the running
///   browser will not accept has nowhere better to go.
/// * A transport break re-stages *everything not yet applied*. If the websocket
///   dies mid-drain, the rest of the current batch and every batch after it go
///   back into the staging table (the newest-evicts cap still applies) so the
///   next launch tries again. A break that re-staged only the current batch
///   would silently drop the ones already taken and not yet visited.
///
/// Drains staged cookie imports into a newly launched browser using crash-safe
/// peek-and-acknowledge semantics: rows remain sealed in SQLite until their
/// cookies have been handed to CDP, so a crash or transport break never drops
/// unapplied batches.
pub async fn apply_staged(service: &Service, launcher: &Launcher, profile_id: &ProfileId) {
    // Counted before attaching. Attaching is a CDP round trip on the launch
    // path, and against a browser that has not opened its port yet it costs the
    // full attach timeout - up to 20 seconds added to a launch that had nothing
    // to apply. The count reads the store and deletes nothing, so it cannot
    // disturb the ordering below.
    match service.staged_cookie_import_count(profile_id).await {
        Ok(0) => return,
        Ok(_) => {}
        // Not fatal: the peek below reports the same failure, and a launch is
        // more useful than an error about a parked import.
        Err(e) => tracing::debug!(error = %e, "could not count staged cookie imports"),
    }

    let client = match attach(launcher, profile_id).await {
        Ok(client) => client,
        Err(e) => {
            tracing::warn!(error = %e, "could not attach to apply staged cookies");
            return;
        }
    };

    let staged = match service.peek_staged_cookie_imports(profile_id).await {
        Ok(staged) => staged,
        Err(e) => {
            tracing::warn!(error = %e, "could not read staged cookie imports at launch");
            client.close().await;
            return;
        }
    };
    if staged.is_empty() {
        client.close().await;
        return;
    }

    for (row_id, batch) in &staged {
        for (index, cookie) in batch.cookies.iter().enumerate() {
            match hollow_cdp::set_cookie(&client, cookie).await {
                Ok(()) => {}
                Err(e) if is_transport_break(&e) => {
                    // Unvisited batches remain untouched in SQLite. If we made
                    // partial progress within this batch, persist its unapplied
                    // slice first and only then retire `row_id`.
                    if index > 0 {
                        stage_batch_remainder(service, profile_id, batch, index).await;
                        if let Err(ack_err) = service
                            .ack_staged_cookie_imports(profile_id, &[*row_id])
                            .await
                        {
                            tracing::warn!(error = %ack_err, "could not retire partially applied cookie batch");
                        }
                    }
                    client.close().await;
                    return;
                }
                Err(e) => {
                    tracing::warn!(
                        cookie = %cookie.name,
                        error = %e,
                        "browser refused a staged cookie at launch"
                    );
                }
            }
        }
        if let Err(e) = service
            .ack_staged_cookie_imports(profile_id, &[*row_id])
            .await
        {
            tracing::warn!(error = %e, "could not acknowledge applied staged cookie batch");
        }
    }
    client.close().await;
}

/// Parks the unapplied tail of a single partially-drained batch after a
/// transport break. Later untouched batches remain in SQLite verbatim.
async fn stage_batch_remainder(
    service: &Service,
    profile_id: &ProfileId,
    batch: &StagedCookieImport,
    from: usize,
) {
    let mut remainder = Vec::new();
    let mut skipped = batch.skipped.clone();
    for cookie in &batch.cookies[from..] {
        remainder.push(cookie.clone());
        skipped.push(SkippedCookie {
            line: None,
            name: Some(cookie.name.clone()),
            reason: TRANSPORT_BREAK_REASON.to_string(),
        });
    }
    if remainder.is_empty() && skipped.is_empty() {
        return;
    }
    if let Err(e) = service
        .stage_cookie_import(profile_id, remainder, skipped)
        .await
    {
        tracing::warn!(error = %e, "could not re-stage cookies after a transport break");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Launcher;

    #[test]
    fn inspect_cookie_jar_grades_healthy_jar_and_strips_waf_and_expired_entries() {
        let future_exp = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 86_400 * 30) as i64;
        let netscape = format!(
            "# Netscape HTTP Cookie File\n\
             .example.com\tTRUE\t/\tTRUE\t{future_exp}\tsite_pref\tdark\n\
             .shop.example.com\tTRUE\t/\tTRUE\t{}\tcart_id\tabc123\n",
            future_exp + 3_600
        );
        let clean = inspect_cookie_jar(netscape.as_bytes(), false).unwrap();
        assert_eq!(clean.format, "netscape");
        assert_eq!(clean.grade, "A");
        assert!(clean.score >= 85.0, "got score {}", clean.score);
        assert_eq!(clean.valid_cookies, 2);
        assert_eq!(clean.expired_count, 0);
        assert!(clean.waf_tokens.is_empty());
        assert!(clean.sanitized_netscape.is_none());

        let mixed_json = serde_json::json!([
            {
                "name": "app_locale",
                "value": "en-AU",
                "domain": "portal.example.org",
                "path": "/",
                "expirationDate": future_exp,
                "session": false,
                "hostOnly": true,
                "httpOnly": false,
                "secure": true,
                "sameSite": "lax"
            },
            {
                "name": "cf_clearance",
                "value": "bound_to_old_ip",
                "domain": ".portal.example.org",
                "path": "/",
                "expirationDate": future_exp,
                "session": false,
                "hostOnly": false,
                "httpOnly": true,
                "secure": true,
                "sameSite": "no_restriction"
            },
            {
                "name": "_abck",
                "value": "sensor_token",
                "domain": ".portal.example.org",
                "path": "/",
                "expirationDate": future_exp,
                "session": false,
                "hostOnly": false,
                "httpOnly": false,
                "secure": true,
                "sameSite": "unspecified"
            },
            {
                "name": "stale_token",
                "value": "expired",
                "domain": "portal.example.org",
                "path": "/",
                "expirationDate": 1_000_000,
                "session": false,
                "hostOnly": true,
                "httpOnly": true,
                "secure": true,
                "sameSite": "lax"
            }
        ]);
        let graded = inspect_cookie_jar(mixed_json.to_string().as_bytes(), true).unwrap();
        assert_eq!(graded.format, "json");
        assert_eq!(graded.valid_cookies, 4);
        assert_eq!(graded.expired_count, 1);
        assert_eq!(graded.waf_tokens.len(), 2);
        assert!(
            graded.score < 85.0,
            "expected penalty, got {}",
            graded.score
        );
        let sanitized = graded
            .sanitized_netscape
            .expect("strip_waf=true returns sanitized_netscape");
        assert!(sanitized.contains("app_locale"));
        assert!(!sanitized.contains("cf_clearance"));
        assert!(!sanitized.contains("_abck"));
        assert!(!sanitized.contains("stale_token"));
    }

    #[test]
    fn egress_route_rotated_distinguishes_rotation_from_same_ip_and_missing() {
        assert!(egress_route_rotated(
            Some("198.51.100.1"),
            Some("203.0.113.9")
        ));
        assert!(!egress_route_rotated(
            Some("198.51.100.1"),
            Some("198.51.100.1")
        ));
        assert!(!egress_route_rotated(None, Some("203.0.113.9")));
        assert!(!egress_route_rotated(Some("198.51.100.1"), None));
        assert!(!egress_route_rotated(Some(""), Some("203.0.113.9")));
    }

    #[tokio::test]
    async fn route_rotation_purges_waf_tokens_and_preserves_login_cookies() {
        let tmp = std::env::temp_dir().join(format!(
            "hollow-waf-purge-{}-{}",
            std::process::id(),
            ProfileId::new()
        ));
        let launcher = Launcher::new(tmp.clone());
        let pid = ProfileId::new();
        let db_dir = tmp
            .join("profiles")
            .join(pid.to_string())
            .join("data")
            .join("Default");
        std::fs::create_dir_all(&db_dir).unwrap();
        let db_path = db_dir.join("Cookies");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE cookies (name TEXT, host_key TEXT, value TEXT)",
            [],
        )
        .unwrap();
        for (name, host) in [
            ("cf_clearance", ".example.com"),
            ("_abck", ".shop.example"),
            ("datadome", ".tickets.example"),
            ("_px3", ".portal.example"),
            ("session_id", ".example.com"),
            ("auth_token", ".shop.example"),
        ] {
            conn.execute(
                "INSERT INTO cookies (name, host_key, value) VALUES (?1, ?2, 'v')",
                [name, host],
            )
            .unwrap();
        }
        drop(conn);

        // Same IP relaunch must NOT purge anything.
        let same = purge_stale_waf_on_route_rotation(
            &launcher,
            &pid,
            Some("198.51.100.10"),
            Some("198.51.100.10"),
        )
        .await;
        assert_eq!(same, 0);

        // Rotated IP must purge all 4 WAF tokens while preserving the 2 login cookies.
        let rotated = purge_stale_waf_on_route_rotation(
            &launcher,
            &pid,
            Some("198.51.100.10"),
            Some("203.0.113.42"),
        )
        .await;
        assert_eq!(rotated, 4);

        let verify = rusqlite::Connection::open(&db_path).unwrap();
        let mut stmt = verify
            .prepare("SELECT name FROM cookies ORDER BY name")
            .unwrap();
        let remaining: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(remaining, vec!["auth_token", "session_id"]);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
