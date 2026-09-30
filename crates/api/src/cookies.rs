//! Cookie jar operations against a running profile's browser.
//!
//! Mirrors [`crate::fingerprint`]: resolve the debug port through [`Launcher`]
//! (reap-aware), attach over CDP, then call the Network-domain helpers in
//! `hollow-cdp`. A stopped profile is a conflict (`NotRunning`), not a fault —
//! the remedy is to launch it.

use hollow_cdp::CdpClient;
use hollow_core::cookie::{
    check_size, parse, to_json, to_netscape, Cookie, CookieError as ParseError, CookieFormat,
    SkippedCookie,
};
use hollow_core::ProfileId;

use crate::launch::Launcher;

/// Why a cookie operation could not complete.
#[derive(Debug, thiserror::Error)]
pub enum CookieOpError {
    /// The profile is not running, so there is no jar to talk to.
    #[error("this profile is not running; launch it first")]
    NotRunning,

    #[error("could not attach to the browser: {0}")]
    Attach(String),

    #[error("cookie operation failed: {0}")]
    Cdp(String),

    #[error("{0}")]
    BadRequest(String),
}

impl From<ParseError> for CookieOpError {
    fn from(e: ParseError) -> Self {
        CookieOpError::BadRequest(e.to_string())
    }
}

/// Outcome of importing a cookie file into a running profile.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieImportResult {
    /// Cookies that were accepted and set in the browser.
    pub cookies: Vec<Cookie>,
    /// Cookies (or lines) the parser or the browser refused.
    pub skipped: Vec<SkippedCookie>,
}

/// Attaches to the profile's first page and enables the Network domain.
async fn attach(launcher: &Launcher, id: &ProfileId) -> Result<CdpClient, CookieOpError> {
    let port = launcher
        .debug_port(id)
        .await
        .ok_or(CookieOpError::NotRunning)?;

    let target = hollow_cdp::attach_first_page(port, std::time::Duration::from_secs(20))
        .await
        .map_err(|e| CookieOpError::Attach(e.to_string()))?;
    let client = CdpClient::connect(&target.ws_url)
        .await
        .map_err(|e| CookieOpError::Attach(e.to_string()))?;
    hollow_cdp::enable_network(&client)
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()))?;
    Ok(client)
}

/// Lists every cookie visible to the running profile.
pub async fn list(launcher: &Launcher, id: &ProfileId) -> Result<Vec<Cookie>, CookieOpError> {
    let client = attach(launcher, id).await?;
    hollow_cdp::get_all_cookies(&client)
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()))
}

/// Imports a Netscape or JSON cookie file into the running profile.
///
/// Format is detected from content. Per-cookie refusals are reported in
/// `skipped`; a wholly unreadable body is a bad request.
pub async fn import(
    launcher: &Launcher,
    id: &ProfileId,
    body: &[u8],
) -> Result<CookieImportResult, CookieOpError> {
    check_size(body.len())?;
    let text = std::str::from_utf8(body)
        .map_err(|e| CookieOpError::from(ParseError::NotUtf8(e.to_string())))?;
    let parsed = parse(text)?;

    let client = attach(launcher, id).await?;
    let mut accepted = Vec::new();
    let mut skipped = parsed.skipped;

    for cookie in parsed.cookies {
        if let Err(e) = cookie.validate() {
            skipped.push(SkippedCookie {
                line: None,
                name: Some(cookie.name.clone()),
                reason: e.to_string(),
            });
            continue;
        }
        match hollow_cdp::set_cookie(&client, &cookie).await {
            Ok(()) => accepted.push(cookie),
            Err(e) => skipped.push(SkippedCookie {
                line: None,
                name: Some(cookie.name.clone()),
                reason: e.to_string(),
            }),
        }
    }

    Ok(CookieImportResult {
        cookies: accepted,
        skipped,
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
    let cookies = hollow_cdp::get_all_cookies(&client)
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()))?;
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
        return Ok(());
    }
    for cookie in matches {
        hollow_cdp::delete_cookie(
            &client,
            &cookie.name,
            &cookie.cdp_domain(),
            Some(cookie.path.as_str()),
        )
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()))?;
    }
    Ok(())
}

/// Clears every cookie in the profile's browser jar.
pub async fn clear(launcher: &Launcher, id: &ProfileId) -> Result<(), CookieOpError> {
    let client = attach(launcher, id).await?;
    hollow_cdp::clear_cookies(&client)
        .await
        .map_err(|e| CookieOpError::Cdp(e.to_string()))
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
