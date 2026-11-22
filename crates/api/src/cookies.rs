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
/// Taking is deliberately lossy on a crash: a take that completed and a
/// process that then died before re-staging loses those cookies. That is
/// accepted rather than building a two-phase commit around a cookie jar.
pub async fn apply_staged(service: &Service, launcher: &Launcher, profile_id: &ProfileId) {
    // Counted before attaching. Attaching is a CDP round trip on the launch
    // path, and against a browser that has not opened its port yet it costs the
    // full attach timeout - up to 20 seconds added to a launch that had nothing
    // to apply. The count reads the store and deletes nothing, so it cannot
    // disturb the ordering below.
    match service.staged_cookie_import_count(profile_id).await {
        Ok(0) => return,
        Ok(_) => {}
        // Not fatal: the take below reports the same failure, and a launch is
        // more useful than an error about a parked import.
        Err(e) => tracing::debug!(error = %e, "could not count staged cookie imports"),
    }

    // Attach before taking. Taking deletes the rows, so an attach failure
    // afterwards would drop every parked import with nothing applied; this
    // order leaves them parked for the next launch instead.
    let client = match attach(launcher, profile_id).await {
        Ok(client) => client,
        Err(e) => {
            tracing::warn!(error = %e, "could not attach to apply staged cookies");
            return;
        }
    };

    let staged = match service.take_staged_cookie_imports(profile_id).await {
        Ok(staged) => staged,
        Err(e) => {
            // A read failure leaves the imports parked for next time; the
            // launch itself must not fail because staging did.
            tracing::warn!(error = %e, "could not read staged cookie imports at launch");
            client.close().await;
            return;
        }
    };
    if staged.is_empty() {
        client.close().await;
        return;
    }

    for (batch_index, batch) in staged.iter().enumerate() {
        for (index, cookie) in batch.cookies.iter().enumerate() {
            match hollow_cdp::set_cookie(&client, cookie).await {
                Ok(()) => {}
                Err(e) if is_transport_break(&e) => {
                    // The websocket is gone, so nothing left in this drain can
                    // be applied. Park the rest of this batch and every batch
                    // not yet visited: the take deleted them all, so whatever
                    // is not re-staged here is lost.
                    stage_remainder(service, profile_id, &staged, batch_index, index).await;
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
    }
    client.close().await;
}

/// Parks everything a transport break left unapplied.
///
/// `staged` is what the take returned: batch `batch_index` from cookie `from`
/// onwards, plus every batch after it. All of it goes back as one import —
/// the original rows are gone either way, and the cap counts imports rather
/// than cookies, so one row is kinder to the next launch than several.
async fn stage_remainder(
    service: &Service,
    profile_id: &ProfileId,
    staged: &[StagedCookieImport],
    batch_index: usize,
    from: usize,
) {
    let mut remainder = Vec::new();
    let mut skipped = Vec::new();
    for (i, batch) in staged.iter().enumerate().skip(batch_index) {
        let start = if i == batch_index { from } else { 0 };
        skipped.extend(batch.skipped.iter().cloned());
        for cookie in &batch.cookies[start..] {
            remainder.push(cookie.clone());
            skipped.push(SkippedCookie {
                line: None,
                name: Some(cookie.name.clone()),
                reason: TRANSPORT_BREAK_REASON.to_string(),
            });
        }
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
