//! Spreadsheet fleet create, the exit-country launch gate, and the
//! plain-language fingerprint lab / coherence receipt.
//!
//! A sheet is `name,proxy,country,blueprint` (header required). Proxy cells
//! accept `socks5://user:pass@host:port`, `http://user:pass@host:port`,
//! `host:port:user:pass`, or the name of a proxy already in the library.
//! Country is an ISO alpha-2 code. Blueprint is `macos`, `windows`, or `linux`.

use hollow_core::{
    language_agrees_with_country, locale_for_country, timezone_plausible_for_country,
    BrowserSettings, ClaimedOs, GeoIdentity, Profile, ProxyConfig, ProxyKind,
};
use serde::{Deserialize, Serialize};

/// Body of `POST /profiles/import-sheet`.
#[derive(Debug, Clone, Deserialize)]
pub struct SheetBody {
    pub csv: String,
}

use crate::service::{ApiError, IdentityInput, ProfileSpec, ProxyInput, Service};

const MAX_ROWS: usize = 100;

#[derive(Debug, Clone, Serialize)]
pub struct SheetRowError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SheetImportResult {
    pub created: Vec<Profile>,
    pub errors: Vec<SheetRowError>,
}

#[derive(Debug, Clone)]
struct SheetRow {
    line: usize,
    name: String,
    proxy: String,
    country: String,
    blueprint: String,
}

/// Why a launch must stop, or `None` when the exit country, timezone, and
/// language agree (or the profile has not claimed a locale yet).
pub fn geo_launch_conflict(
    profile: &Profile,
    upstream: Option<&ProxyConfig>,
    identity: Option<&GeoIdentity>,
) -> Option<String> {
    if profile.settings.allow_geo_mismatch {
        return None;
    }
    let country = upstream
        .and_then(|p| p.expected_country.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    if locale_for_country(country).is_none() {
        return None;
    }

    let (tz, lang) = effective_locale(profile, identity, country);
    let mut problems = Vec::new();
    if let Some(tz) = tz.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if !timezone_plausible_for_country(country, tz) {
            problems.push(format!(
                "timezone {tz} does not match exit country {country}"
            ));
        }
    }
    if let Some(lang) = lang.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if !language_agrees_with_country(country, lang) {
            problems.push(format!(
                "language {lang} does not match exit country {country}"
            ));
        }
    }
    if problems.is_empty() {
        None
    } else {
        Some(problems.join("; "))
    }
}

fn effective_locale(
    profile: &Profile,
    identity: Option<&GeoIdentity>,
    country: &str,
) -> (Option<String>, Option<String>) {
    if let Some(ident) = identity {
        return (Some(ident.timezone.clone()), Some(ident.language.clone()));
    }
    if profile.settings.auto_adjust_from_proxy_geo {
        if let Some(loc) = locale_for_country(country) {
            return (
                Some(loc.timezone.to_string()),
                Some(loc.accept_language.to_string()),
            );
        }
    }
    (
        profile.settings.timezone.clone(),
        profile.settings.accept_languages.clone(),
    )
}

pub async fn import_sheet(service: &Service, csv: &str) -> Result<SheetImportResult, ApiError> {
    let rows = parse_sheet(csv).map_err(ApiError::BadRequest)?;
    let mut created = Vec::new();
    let mut errors = Vec::new();
    for row in rows {
        match import_one(service, &row).await {
            Ok(profile) => created.push(profile),
            Err(e) => errors.push(SheetRowError {
                line: row.line,
                message: e.to_string(),
            }),
        }
    }
    Ok(SheetImportResult { created, errors })
}

async fn import_one(service: &Service, row: &SheetRow) -> Result<Profile, ApiError> {
    let os = parse_blueprint(&row.blueprint)?;
    let country = row.country.trim().to_ascii_uppercase();
    let loc = locale_for_country(&country).ok_or_else(|| {
        ApiError::BadRequest(format!(
            "country {country:?} is not in the locale table; use an ISO alpha-2 code such as US or GB"
        ))
    })?;
    let (lat, lon) = capital_point(&country).unwrap_or((0.0, 0.0));
    let language = loc
        .accept_language
        .split(',')
        .next()
        .unwrap_or("en")
        .split(';')
        .next()
        .unwrap_or("en")
        .trim()
        .to_string();
    let offset = hollow_core::identity::current_utc_offset_minutes(loc.timezone).unwrap_or(0);

    let identities = service.list_identities().await?;
    let identity_id = if let Some(existing) = identities
        .iter()
        .find(|i| i.timezone == loc.timezone && i.language == language && i.claimed_os == os)
    {
        existing.id
    } else {
        let created = service
            .create_identity(IdentityInput {
                timezone: loc.timezone.to_string(),
                timezone_offset_minutes: offset,
                language: language.clone(),
                languages: vec![language],
                latitude: lat,
                longitude: lon,
                accuracy_metres: 5_000,
                claimed_os: os,
            })
            .await?;
        created.id
    };

    let proxies = service.list_proxies().await?;
    let proxy_id = if row.proxy.trim().is_empty() {
        None
    } else {
        Some(resolve_proxy(service, &proxies, &row.proxy, &country).await?)
    };

    let mut settings = BrowserSettings::default();
    settings.user_agent = Some(os.default_user_agent().to_string());
    settings.webgl_vendor = Some(os.default_webgl_vendor().to_string());
    settings.webgl_renderer = Some(os.default_webgl_renderer().to_string());
    settings.hardware_concurrency = Some(os.default_hardware_concurrency());
    settings.device_memory = Some(os.default_device_memory());
    let (w, h) = os.default_screen_size();
    settings.screen_width = Some(w);
    settings.screen_height = Some(h);
    settings.canvas_noise = true;
    settings.audio_noise = true;
    settings.client_rects_noise = true;
    settings.media_devices_spoof = true;
    settings.noise_seed = Some(uuid::Uuid::new_v4().as_u64_pair().0);
    settings.hide_automation = true;
    settings.auto_adjust_from_proxy_geo = true;
    settings.auto_purge_waf_on_egress_change = proxy_id.is_some();

    service
        .create_profile_spec(ProfileSpec {
            name: row.name.clone(),
            settings: Some(settings),
            proxy_id: proxy_id.map(Some),
            identity_id: Some(Some(identity_id)),
            proxy_required: Some(proxy_id.is_some()),
            ..Default::default()
        })
        .await
}

async fn resolve_proxy(
    service: &Service,
    proxies: &[crate::service::ProxyView],
    raw: &str,
    country: &str,
) -> Result<hollow_core::ProxyId, ApiError> {
    let parsed = parse_proxy_cell(raw, country)?;
    if let Some(found) = proxies.iter().find(|p| {
        p.host.eq_ignore_ascii_case(&parsed.host) && p.port == parsed.port && p.kind == parsed.kind
    }) {
        return Ok(found.id);
    }
    if let Some(found) = proxies
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(raw.trim()))
    {
        return Ok(found.id);
    }
    let view = service.create_proxy(parsed).await?;
    Ok(view.id)
}

fn parse_blueprint(raw: &str) -> Result<ClaimedOs, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "macos" | "mac" | "osx" => Ok(ClaimedOs::Macos),
        "windows" | "win" | "win32" => Ok(ClaimedOs::Windows),
        "linux" => Ok(ClaimedOs::Linux),
        other => Err(ApiError::BadRequest(format!(
            "blueprint {other:?} must be macos, windows, or linux"
        ))),
    }
}

fn parse_proxy_cell(raw: &str, country: &str) -> Result<ProxyInput, ApiError> {
    let raw = raw.trim();
    let (kind, rest) = if let Some(rest) = raw
        .strip_prefix("socks5h://")
        .or_else(|| raw.strip_prefix("socks5://"))
    {
        (ProxyKind::Socks5, rest)
    } else if let Some(rest) = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
    {
        (ProxyKind::Http, rest)
    } else if raw.contains("://") {
        return Err(ApiError::BadRequest(
            "proxy must be socks5://, http://, host:port, or host:port:user:pass".into(),
        ));
    } else {
        return parse_colon_proxy(raw, country);
    };

    let (creds, hostport) = if let Some((creds, hostport)) = rest.rsplit_once('@') {
        (Some(creds), hostport)
    } else {
        (None, rest)
    };
    let (host, port) = split_host_port(hostport)?;
    let (username, password) = match creds {
        Some(c) => {
            let (u, p) = c.split_once(':').ok_or_else(|| {
                ApiError::BadRequest("proxy credentials must be user:pass".into())
            })?;
            (Some(u.to_string()), Some(p.to_string()))
        }
        None => (None, None),
    };
    Ok(ProxyInput {
        name: format!("{country} {host}:{port}"),
        kind,
        host,
        port,
        username,
        password,
        socks_remote_dns: Some(kind == ProxyKind::Socks5),
        expected_country: Some(country.to_string()),
        expected_ip: None,
        preserve_credentials: false,
    })
}

fn parse_colon_proxy(raw: &str, country: &str) -> Result<ProxyInput, ApiError> {
    let parts: Vec<&str> = raw.split(':').collect();
    let (host, port, username, password) = match parts.as_slice() {
        [host, port] => (*host, *port, None, None),
        [host, port, user, pass] => (
            *host,
            *port,
            Some((*user).to_string()),
            Some((*pass).to_string()),
        ),
        _ => {
            return Err(ApiError::BadRequest(
                "proxy must be host:port or host:port:user:pass".into(),
            ))
        }
    };
    let port: u16 = port
        .parse()
        .map_err(|_| ApiError::BadRequest(format!("proxy port {port:?} is not a number")))?;
    if host.is_empty() {
        return Err(ApiError::BadRequest("proxy host is empty".into()));
    }
    Ok(ProxyInput {
        name: format!("{country} {host}:{port}"),
        kind: ProxyKind::Socks5,
        host: host.to_string(),
        port,
        username,
        password,
        socks_remote_dns: Some(true),
        expected_country: Some(country.to_string()),
        expected_ip: None,
        preserve_credentials: false,
    })
}

fn split_host_port(hostport: &str) -> Result<(String, u16), ApiError> {
    let (host, port) = hostport
        .rsplit_once(':')
        .ok_or_else(|| ApiError::BadRequest("proxy must include a port, as host:port".into()))?;
    let host = host.trim_matches(|c| c == '[' || c == ']');
    if host.is_empty() {
        return Err(ApiError::BadRequest("proxy host is empty".into()));
    }
    let port: u16 = port
        .parse()
        .map_err(|_| ApiError::BadRequest(format!("proxy port {port:?} is not a number")))?;
    Ok((host.to_string(), port))
}

fn parse_sheet(csv: &str) -> Result<Vec<SheetRow>, String> {
    let mut lines = csv.lines().enumerate().filter(|(_, line)| {
        let t = line.trim();
        !t.is_empty() && !t.starts_with('#')
    });
    let Some((header_line, header)) = lines.next() else {
        return Err(
            "the sheet is empty; the first row must be name,proxy,country,blueprint".into(),
        );
    };
    let header_cells = split_csv_line(header);
    let idx = |name: &str| {
        header_cells
            .iter()
            .position(|c| c.eq_ignore_ascii_case(name))
    };
    let (Some(name_i), Some(proxy_i), Some(country_i), Some(blueprint_i)) =
        (idx("name"), idx("proxy"), idx("country"), idx("blueprint"))
    else {
        return Err(format!(
            "line {}: header must include name, proxy, country, and blueprint",
            header_line + 1
        ));
    };
    let mut rows = Vec::new();
    for (idx0, line) in lines {
        if rows.len() >= MAX_ROWS {
            return Err(format!("a sheet can create at most {MAX_ROWS} profiles"));
        }
        let cells = split_csv_line(line);
        let get = |i: usize| {
            cells
                .get(i)
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let name = get(name_i);
        if name.is_empty() {
            return Err(format!("line {}: name is empty", idx0 + 1));
        }
        rows.push(SheetRow {
            line: idx0 + 1,
            name,
            proxy: get(proxy_i),
            country: get(country_i),
            blueprint: get(blueprint_i),
        });
    }
    if rows.is_empty() {
        return Err("the sheet has a header and no profiles".into());
    }
    Ok(rows)
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    out.push(cur.trim().to_string());
    out
}

/// Approximate capital coordinates so a sheet row can attach a geo identity
/// without asking for latitude. Operators can edit the identity afterwards.
fn capital_point(country: &str) -> Option<(f64, f64)> {
    Some(match country {
        "AE" => (24.45, 54.38),
        "AR" => (-34.60, -58.38),
        "AT" => (48.21, 16.37),
        "AU" => (-33.87, 151.21),
        "BE" => (50.85, 4.35),
        "BR" => (-15.79, -47.88),
        "CA" => (45.42, -75.70),
        "CH" => (46.95, 7.45),
        "CL" => (-33.45, -70.67),
        "CN" => (39.90, 116.41),
        "CO" => (4.71, -74.07),
        "CZ" => (50.08, 14.44),
        "DE" => (52.52, 13.40),
        "DK" => (55.68, 12.57),
        "ES" => (40.42, -3.70),
        "FI" => (60.17, 24.94),
        "FR" => (48.86, 2.35),
        "GB" | "UK" => (51.51, -0.13),
        "GR" => (37.98, 23.73),
        "HK" => (22.32, 114.17),
        "HU" => (47.50, 19.04),
        "ID" => (-6.21, 106.85),
        "IE" => (53.35, -6.26),
        "IL" => (31.77, 35.21),
        "IN" => (28.61, 77.21),
        "IT" => (41.90, 12.50),
        "JP" => (35.68, 139.69),
        "KR" => (37.57, 126.98),
        "MX" => (19.43, -99.13),
        "MY" => (3.14, 101.69),
        "NL" => (52.37, 4.90),
        "NO" => (59.91, 10.75),
        "NZ" => (-41.29, 174.78),
        "PH" => (14.60, 120.98),
        "PL" => (52.23, 21.01),
        "PT" => (38.72, -9.14),
        "RO" => (44.43, 26.10),
        "RU" => (55.76, 37.62),
        "SE" => (59.33, 18.07),
        "SG" => (1.35, 103.82),
        "TH" => (13.76, 100.50),
        "TR" => (39.93, 32.86),
        "TW" => (25.03, 121.57),
        "UA" => (50.45, 30.52),
        "US" => (38.91, -77.04),
        "VN" => (21.03, 105.85),
        "ZA" => (-25.75, 28.19),
        _ => return None,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct LabSignal {
    pub label: String,
    pub value: String,
    pub plain: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FingerprintLab {
    pub profile_name: String,
    pub signals: Vec<LabSignal>,
    /// Sentences a person can read without opening a public test page.
    pub plain: Vec<String>,
}

pub fn fingerprint_lab(
    profile: &Profile,
    identity: Option<&GeoIdentity>,
    country: Option<&str>,
) -> FingerprintLab {
    let mut signals = Vec::new();
    let ua = profile
        .settings
        .user_agent
        .clone()
        .unwrap_or_else(|| "the browser's own user agent".into());
    signals.push(LabSignal {
        label: "User-Agent".into(),
        value: ua.clone(),
        plain: format!("The profile claims this browser: {ua}"),
    });
    let tz = identity
        .map(|i| i.timezone.clone())
        .or_else(|| profile.settings.timezone.clone())
        .unwrap_or_else(|| "not set".into());
    signals.push(LabSignal {
        label: "Timezone".into(),
        value: tz.clone(),
        plain: format!("Timezone a page can read: {tz}"),
    });
    let lang = identity
        .map(|i| i.language.clone())
        .or_else(|| profile.settings.accept_languages.clone())
        .unwrap_or_else(|| "not set".into());
    signals.push(LabSignal {
        label: "Language".into(),
        value: lang.clone(),
        plain: format!("Language a page can read: {lang}"),
    });
    if let Some(gpu) = profile.settings.webgl_renderer.clone() {
        signals.push(LabSignal {
            label: "WebGL renderer".into(),
            value: gpu.clone(),
            plain: format!("Graphics chip a page can read: {gpu}"),
        });
    }
    if let Some(cc) = country.map(str::trim).filter(|s| !s.is_empty()) {
        signals.push(LabSignal {
            label: "Exit country".into(),
            value: cc.to_string(),
            plain: format!("Proxy exit country on file: {cc}"),
        });
    }
    let plain = signals.iter().map(|s| s.plain.clone()).collect();
    FingerprintLab {
        profile_name: profile.name.clone(),
        signals,
        plain,
    }
}

/// Redacts dotted IPv4 addresses so a receipt can be pasted into chat.
pub fn redact_ips(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            if let Some(len) = ipv4_len(&bytes[i..]) {
                out.push_str("x.x.x.x");
                i += len;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\u{FFFD}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn ipv4_len(bytes: &[u8]) -> Option<usize> {
    let mut parts = 0;
    let mut idx = 0;
    while parts < 4 {
        if idx >= bytes.len() || !bytes[idx].is_ascii_digit() {
            return None;
        }
        let start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx - start > 3 {
            return None;
        }
        let n: u16 = std::str::from_utf8(&bytes[start..idx]).ok()?.parse().ok()?;
        if n > 255 {
            return None;
        }
        parts += 1;
        if parts == 4 {
            break;
        }
        if idx >= bytes.len() || bytes[idx] != b'.' {
            return None;
        }
        idx += 1;
    }
    Some(idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::GeoIdentity;

    #[test]
    fn sheet_header_and_quotes_parse() {
        let rows = parse_sheet(
            "name,proxy,country,blueprint\nStore UK,socks5://a:b@exit.example:1080,GB,windows\n",
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Store UK");
        assert_eq!(rows[0].country, "GB");
        assert_eq!(rows[0].blueprint, "windows");
    }

    #[test]
    fn us_exit_rejects_a_berlin_timezone() {
        let mut profile = Profile::new("qa".into()).unwrap();
        profile.settings.timezone = Some("Europe/Berlin".into());
        profile.settings.accept_languages = Some("de-DE".into());
        let mut proxy = ProxyConfig::new("exit", ProxyKind::Socks5, "proxy.example", 1080);
        proxy.expected_country = Some("US".into());
        let why = geo_launch_conflict(&profile, Some(&proxy), None).unwrap();
        assert!(why.contains("Europe/Berlin"), "{why}");
        assert!(why.contains("de-DE"), "{why}");
        profile.settings.allow_geo_mismatch = true;
        assert!(geo_launch_conflict(&profile, Some(&proxy), None).is_none());
    }

    #[test]
    fn identity_in_australia_agrees_with_an_au_exit() {
        let profile = Profile::new("au".into()).unwrap();
        let ident = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8, 144.9);
        let mut proxy = ProxyConfig::new("exit", ProxyKind::Socks5, "proxy.example", 1080);
        proxy.expected_country = Some("AU".into());
        assert!(geo_launch_conflict(&profile, Some(&proxy), Some(&ident)).is_none());
    }

    #[test]
    fn receipt_redacts_ipv4() {
        assert_eq!(
            redact_ips("exit 203.0.113.10 is fine"),
            "exit x.x.x.x is fine"
        );
    }

    #[tokio::test]
    async fn a_sheet_creates_a_profile_proxy_and_identity() {
        use hollow_store::MasterKey;
        use std::sync::Arc;
        let secrets = Arc::new(hollow_store::SecretBox::new(&MasterKey::from_bytes(
            [9u8; 32],
        )));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        let service = Service::new(
            conn,
            secrets,
            Arc::new(crate::appearance::Appearance::transient()),
        );
        let csv =
            "name,proxy,country,blueprint\nStore UK,exit.example:1080:ada:secret,GB,windows\n";
        let result = import_sheet(&service, csv).await.unwrap();
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_eq!(result.created.len(), 1);
        assert_eq!(result.created[0].name, "Store UK");
        assert!(result.created[0].proxy_id.is_some());
        assert!(result.created[0].identity_id.is_some());
        assert!(result.created[0].proxy_required);
        let rendered = serde_json::to_string(&service.list_proxies().await.unwrap()).unwrap();
        assert!(!rendered.contains("secret"));
    }
}
