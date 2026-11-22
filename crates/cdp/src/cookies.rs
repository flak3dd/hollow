//! Network-domain cookie helpers.
//!
//! Moving cookies in and out of a running browser is a CDP concern, not a
//! parsing concern. [`hollow_core::cookie`] already knows what a valid cookie
//! looks like and how to round-trip Netscape / JSON files; this module is the
//! thin bridge that turns those values into `Network.*` commands and back.
//!
//! The mapping is deliberate about two Chrome quirks:
//!
//! 1. **Domain dots.** Chrome treats a bare domain as host-only and a leading
//!    dot as "include subdomains". Hollow stores the bare host plus
//!    [`Cookie::host_only`], so [`Cookie::cdp_domain`] is the single place the
//!    wire form is decided.
//! 2. **SameSite omission.** Chrome's vocabulary has no "unspecified" literal;
//!    omitting the field lets Chrome pick its default. [`SameSite::cdp`]
//!    returns `None` exactly for that case, and [`cookie_to_set_params`]
//!    respects it.

use hollow_core::cookie::{Cookie, SameSite};
use serde_json::{json, Value};

use crate::client::CdpClient;
use crate::error::{CdpError, Code, Result};

/// Enables the Network domain so cookie commands are accepted.
pub async fn enable_network(client: &CdpClient) -> Result<()> {
    client.send("Network.enable", json!({})).await?;
    Ok(())
}

/// Every cookie visible to the attached target.
pub async fn get_all_cookies(client: &CdpClient) -> Result<Vec<Cookie>> {
    let out = client.send("Network.getAllCookies", json!({})).await?;
    let cookies = out
        .get("cookies")
        .and_then(|c| c.as_array())
        .ok_or_else(|| CdpError::Protocol {
            method: "Network.getAllCookies".into(),
            message: "no cookies array in response".into(),
            code: Code(None),
            data: None,
        })?;
    cookies.iter().map(cookie_from_cdp).collect()
}

/// Sets one cookie, overwriting any equivalent entry.
pub async fn set_cookie(client: &CdpClient, cookie: &Cookie) -> Result<()> {
    let out = client
        .send("Network.setCookie", cookie_to_set_params(cookie))
        .await?;
    if out.get("success").and_then(|v| v.as_bool()) != Some(true) {
        return Err(CdpError::Protocol {
            method: "Network.setCookie".into(),
            message: format!(
                "browser refused cookie {} on {}",
                cookie.name, cookie.domain
            ),
            code: Code(None),
            data: None,
        });
    }
    Ok(())
}

/// Deletes a cookie identified by name and domain (and optional path).
pub async fn delete_cookie(
    client: &CdpClient,
    name: &str,
    domain: &str,
    path: Option<&str>,
) -> Result<()> {
    let mut params = json!({
        "name": name,
        "domain": domain,
    });
    if let Some(path) = path {
        params["path"] = json!(path);
    }
    client.send("Network.deleteCookies", params).await?;
    Ok(())
}

/// Clears every cookie in the browser cookie store for this profile.
pub async fn clear_cookies(client: &CdpClient) -> Result<()> {
    client
        .send("Network.clearBrowserCookies", json!({}))
        .await?;
    Ok(())
}

/// Maps a CDP `Network.Cookie` object onto Hollow's [`Cookie`].
fn cookie_from_cdp(v: &Value) -> Result<Cookie> {
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| CdpError::Protocol {
            method: "Network.Cookie".into(),
            message: "cookie is missing name".into(),
            code: Code(None),
            data: None,
        })?
        .to_string();
    let value = v
        .get("value")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let raw_domain = v
        .get("domain")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    // Chrome encodes host-only vs domain-cookie in the leading dot.
    let host_only = !raw_domain.starts_with('.');
    let domain = raw_domain.trim_start_matches('.').to_string();
    let path = v
        .get("path")
        .and_then(|x| x.as_str())
        .unwrap_or("/")
        .to_string();

    let expires_raw = v
        .get("expires")
        .and_then(|x| x.as_f64().map(|f| f as i64).or_else(|| x.as_i64()));
    let session_flag = v.get("session").and_then(|x| x.as_bool()).unwrap_or(false);
    let (expiration_date, session) = match (session_flag, expires_raw) {
        (true, _) => (None, true),
        (_, Some(e)) if e <= 0 => (None, true),
        (_, None) => (None, true),
        (_, Some(e)) => (Some(e), false),
    };

    let http_only = v.get("httpOnly").and_then(|x| x.as_bool()).unwrap_or(false);
    let secure = v.get("secure").and_then(|x| x.as_bool()).unwrap_or(false);
    let same_site = match v.get("sameSite").and_then(|x| x.as_str()) {
        Some(s) => same_site_from_cdp(s),
        None => SameSite::Unspecified,
    };

    Ok(Cookie {
        name,
        value,
        domain,
        path,
        expiration_date,
        session,
        host_only,
        http_only,
        secure,
        same_site,
    })
}

/// CDP's SameSite vocabulary is capitalised and uses `None` for unrestricted.
fn same_site_from_cdp(raw: &str) -> SameSite {
    match raw {
        "Strict" | "strict" => SameSite::Strict,
        "Lax" | "lax" => SameSite::Lax,
        "None" | "none" => SameSite::NoRestriction,
        _ => SameSite::Unspecified,
    }
}

/// Builds `Network.setCookie` params from a Hollow cookie.
///
/// Always supplies `"url"`, and only supplies `"domain"` for subdomain
/// (`!host_only`) non-`__Host-` cookies: Chromium treats any explicit `domain`
/// parameter as a subdomain cookie (`hostOnly = false`) and rejects `__Host-`
/// cookies unless `domain` is omitted.
fn cookie_to_set_params(c: &Cookie) -> Value {
    let url = c.origin().unwrap_or_else(|| {
        let scheme = if c.secure { "https" } else { "http" };
        let bare = c.domain.trim_start_matches('.');
        format!("{scheme}://{bare}{}", c.path)
    });
    let mut params = json!({
        "name": c.name,
        "value": c.value,
        "url": url,
        "path": c.path,
        "secure": c.secure,
        "httpOnly": c.http_only,
    });
    if !c.host_only && !c.name.starts_with("__Host-") {
        params["domain"] = json!(c.cdp_domain());
    }
    if let Some(expires) = c.expiration_date {
        params["expires"] = json!(expires as f64);
    }
    if let Some(same_site) = c.same_site.cdp() {
        params["sameSite"] = json!(same_site);
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::cookie::SameSite;

    fn sample(host_only: bool, same_site: SameSite) -> Cookie {
        Cookie {
            name: "sid".into(),
            value: "abc".into(),
            domain: "example.com".into(),
            path: "/".into(),
            expiration_date: Some(1_735_689_600),
            session: false,
            host_only,
            http_only: true,
            secure: true,
            same_site,
        }
    }

    #[test]
    fn cookie_to_set_params_emits_dotted_domain_for_non_host_only() {
        let params = cookie_to_set_params(&sample(false, SameSite::Lax));
        assert_eq!(params["domain"], json!(".example.com"));
        assert_eq!(params["sameSite"], json!("Lax"));
        assert_eq!(params["name"], json!("sid"));
        assert_eq!(params["httpOnly"], json!(true));
        assert_eq!(params["expires"], json!(1_735_689_600.0));
    }

    #[test]
    fn cookie_to_set_params_omits_domain_and_sets_url_for_host_only() {
        let params = cookie_to_set_params(&sample(true, SameSite::Strict));
        assert!(params.get("domain").is_none(), "got {params}");
        assert_eq!(params["url"], json!("https://example.com/"));
        assert_eq!(params["sameSite"], json!("Strict"));
    }

    #[test]
    fn cookie_to_set_params_omits_domain_for_host_prefix_even_if_flag_unset() {
        let mut c = sample(false, SameSite::Lax);
        c.name = "__Host-session".into();
        let params = cookie_to_set_params(&c);
        assert!(params.get("domain").is_none(), "got {params}");
        assert_eq!(params["url"], json!("https://example.com/"));
    }

    #[test]
    fn cookie_to_set_params_omits_same_site_when_unspecified() {
        let params = cookie_to_set_params(&sample(true, SameSite::Unspecified));
        assert!(
            params.get("sameSite").is_none(),
            "sameSite must be omitted when SameSite::cdp() is None, got {params}"
        );
    }

    #[test]
    fn cookie_to_set_params_maps_no_restriction_to_none() {
        let params = cookie_to_set_params(&sample(false, SameSite::NoRestriction));
        assert_eq!(params["sameSite"], json!("None"));
        assert_eq!(params["domain"], json!(".example.com"));
    }

    #[test]
    fn cookie_from_cdp_strips_leading_dot_and_sets_host_only() {
        let domain_cookie = json!({
            "name": "a",
            "value": "1",
            "domain": ".example.com",
            "path": "/",
            "expires": 1735689600.0,
            "httpOnly": false,
            "secure": true,
            "session": false,
            "sameSite": "None",
        });
        let c = cookie_from_cdp(&domain_cookie).unwrap();
        assert_eq!(c.domain, "example.com");
        assert!(!c.host_only);
        assert_eq!(c.same_site, SameSite::NoRestriction);
        assert_eq!(c.expiration_date, Some(1_735_689_600));
        assert!(!c.session);

        let host = json!({
            "name": "b",
            "value": "2",
            "domain": "www.example.com",
            "path": "/app",
            "expires": -1,
            "httpOnly": true,
            "secure": false,
            "session": true,
        });
        let c = cookie_from_cdp(&host).unwrap();
        assert_eq!(c.domain, "www.example.com");
        assert!(c.host_only);
        assert!(c.session);
        assert_eq!(c.expiration_date, None);
        assert_eq!(c.same_site, SameSite::Unspecified);
        assert!(c.http_only);
    }
}
