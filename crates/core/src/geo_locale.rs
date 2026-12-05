//! Best-effort locale defaults from an ISO 3166-1 alpha-2 country code.
//!
//! # What this is for
//!
//! A proxy stores an *expected egress country* ([`crate::ProxyConfig::expected_country`]).
//! When a profile opts in to auto-adjust, Hollow maps that country to a
//! timezone and an `Accept-Language` header so the browser's locale agrees
//! with where its traffic emerges — without requiring a full
//! [`crate::GeoIdentity`].
//!
//! # What this is not
//!
//! - Not a substitute for [`crate::GeoIdentity`]. An attached identity still
//!   wins at launch for timezone, languages, and geolocation.
//! - Not a live geo lookup. The input is the stored `expected_country` on the
//!   proxy (or nothing). Observed egress from a geo service is a launch-time
//!   *check*, not a source for these defaults.
//! - Not exhaustive. Multi-timezone countries get one representative zone
//!   (e.g. US → `America/New_York`). Unknown or blank countries yield
//!   [`None`] — callers must leave existing settings alone and must not invent
//!   a locale.
//!
//! # When geo is unknown
//!
//! Return [`None`] and do nothing when:
//! - the proxy has no `expected_country`,
//! - the country string is blank / not a recognisable alpha-2 code, or
//! - the country is not in the table below.
//!
//! In those cases free-form [`crate::BrowserSettings`] timezone / languages
//! stay as the user set them (or empty).

/// Locale defaults derived from a country code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountryLocale {
    /// IANA timezone id, e.g. `Europe/Berlin`.
    pub timezone: &'static str,
    /// `Accept-Language` header value, most-preferred first.
    pub accept_language: &'static str,
}

/// Looks up timezone + Accept-Language for an ISO 3166-1 alpha-2 country.
///
/// Matching is case-insensitive and trims whitespace. Returns [`None`] when
/// the country is unknown — see module docs.
pub fn locale_for_country(country: &str) -> Option<CountryLocale> {
    let code = country.trim();
    if code.len() != 2 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let upper = code.to_ascii_uppercase();
    TABLE
        .iter()
        .find(|(c, _)| *c == upper.as_str())
        .map(|(_, loc)| *loc)
}

/// Representative defaults. Prefer the capital / most-populated zone where a
/// country spans many. Keep the list small and explicit rather than shipping a
/// full tz database — callers that need precision should attach a GeoIdentity.
const TABLE: &[(&str, CountryLocale)] = &[
    (
        "AE",
        CountryLocale {
            timezone: "Asia/Dubai",
            accept_language: "ar-AE,ar;q=0.9,en;q=0.8",
        },
    ),
    (
        "AR",
        CountryLocale {
            timezone: "America/Argentina/Buenos_Aires",
            accept_language: "es-AR,es;q=0.9,en;q=0.8",
        },
    ),
    (
        "AT",
        CountryLocale {
            timezone: "Europe/Vienna",
            accept_language: "de-AT,de;q=0.9,en;q=0.8",
        },
    ),
    (
        "AU",
        CountryLocale {
            timezone: "Australia/Sydney",
            accept_language: "en-AU,en;q=0.9",
        },
    ),
    (
        "BE",
        CountryLocale {
            timezone: "Europe/Brussels",
            accept_language: "nl-BE,nl;q=0.9,fr-BE;q=0.8,fr;q=0.7,en;q=0.6",
        },
    ),
    (
        "BR",
        CountryLocale {
            timezone: "America/Sao_Paulo",
            accept_language: "pt-BR,pt;q=0.9,en;q=0.8",
        },
    ),
    (
        "CA",
        CountryLocale {
            timezone: "America/Toronto",
            accept_language: "en-CA,en;q=0.9,fr-CA;q=0.8,fr;q=0.7",
        },
    ),
    (
        "CH",
        CountryLocale {
            timezone: "Europe/Zurich",
            accept_language: "de-CH,de;q=0.9,fr-CH;q=0.8,it-CH;q=0.7,en;q=0.6",
        },
    ),
    (
        "CL",
        CountryLocale {
            timezone: "America/Santiago",
            accept_language: "es-CL,es;q=0.9,en;q=0.8",
        },
    ),
    (
        "CN",
        CountryLocale {
            timezone: "Asia/Shanghai",
            accept_language: "zh-CN,zh;q=0.9,en;q=0.8",
        },
    ),
    (
        "CO",
        CountryLocale {
            timezone: "America/Bogota",
            accept_language: "es-CO,es;q=0.9,en;q=0.8",
        },
    ),
    (
        "CZ",
        CountryLocale {
            timezone: "Europe/Prague",
            accept_language: "cs-CZ,cs;q=0.9,en;q=0.8",
        },
    ),
    (
        "DE",
        CountryLocale {
            timezone: "Europe/Berlin",
            accept_language: "de-DE,de;q=0.9,en;q=0.8",
        },
    ),
    (
        "DK",
        CountryLocale {
            timezone: "Europe/Copenhagen",
            accept_language: "da-DK,da;q=0.9,en;q=0.8",
        },
    ),
    (
        "ES",
        CountryLocale {
            timezone: "Europe/Madrid",
            accept_language: "es-ES,es;q=0.9,en;q=0.8",
        },
    ),
    (
        "FI",
        CountryLocale {
            timezone: "Europe/Helsinki",
            accept_language: "fi-FI,fi;q=0.9,sv;q=0.8,en;q=0.7",
        },
    ),
    (
        "FR",
        CountryLocale {
            timezone: "Europe/Paris",
            accept_language: "fr-FR,fr;q=0.9,en;q=0.8",
        },
    ),
    (
        "GB",
        CountryLocale {
            timezone: "Europe/London",
            accept_language: "en-GB,en;q=0.9",
        },
    ),
    (
        "UK",
        CountryLocale {
            timezone: "Europe/London",
            accept_language: "en-GB,en;q=0.9",
        },
    ),
    (
        "GR",
        CountryLocale {
            timezone: "Europe/Athens",
            accept_language: "el-GR,el;q=0.9,en;q=0.8",
        },
    ),
    (
        "HK",
        CountryLocale {
            timezone: "Asia/Hong_Kong",
            accept_language: "zh-HK,zh;q=0.9,en;q=0.8",
        },
    ),
    (
        "HU",
        CountryLocale {
            timezone: "Europe/Budapest",
            accept_language: "hu-HU,hu;q=0.9,en;q=0.8",
        },
    ),
    (
        "ID",
        CountryLocale {
            timezone: "Asia/Jakarta",
            accept_language: "id-ID,id;q=0.9,en;q=0.8",
        },
    ),
    (
        "IE",
        CountryLocale {
            timezone: "Europe/Dublin",
            accept_language: "en-IE,en;q=0.9",
        },
    ),
    (
        "IL",
        CountryLocale {
            timezone: "Asia/Jerusalem",
            accept_language: "he-IL,he;q=0.9,en;q=0.8",
        },
    ),
    (
        "IN",
        CountryLocale {
            timezone: "Asia/Kolkata",
            accept_language: "en-IN,hi;q=0.9,en;q=0.8",
        },
    ),
    (
        "IT",
        CountryLocale {
            timezone: "Europe/Rome",
            accept_language: "it-IT,it;q=0.9,en;q=0.8",
        },
    ),
    (
        "JP",
        CountryLocale {
            timezone: "Asia/Tokyo",
            accept_language: "ja-JP,ja;q=0.9,en;q=0.8",
        },
    ),
    (
        "KR",
        CountryLocale {
            timezone: "Asia/Seoul",
            accept_language: "ko-KR,ko;q=0.9,en;q=0.8",
        },
    ),
    (
        "MX",
        CountryLocale {
            timezone: "America/Mexico_City",
            accept_language: "es-MX,es;q=0.9,en;q=0.8",
        },
    ),
    (
        "MY",
        CountryLocale {
            timezone: "Asia/Kuala_Lumpur",
            accept_language: "ms-MY,ms;q=0.9,en;q=0.8",
        },
    ),
    (
        "NL",
        CountryLocale {
            timezone: "Europe/Amsterdam",
            accept_language: "nl-NL,nl;q=0.9,en;q=0.8",
        },
    ),
    (
        "NO",
        CountryLocale {
            timezone: "Europe/Oslo",
            accept_language: "nb-NO,nb;q=0.9,en;q=0.8",
        },
    ),
    (
        "NZ",
        CountryLocale {
            timezone: "Pacific/Auckland",
            accept_language: "en-NZ,en;q=0.9",
        },
    ),
    (
        "PH",
        CountryLocale {
            timezone: "Asia/Manila",
            accept_language: "en-PH,fil;q=0.9,en;q=0.8",
        },
    ),
    (
        "PL",
        CountryLocale {
            timezone: "Europe/Warsaw",
            accept_language: "pl-PL,pl;q=0.9,en;q=0.8",
        },
    ),
    (
        "PT",
        CountryLocale {
            timezone: "Europe/Lisbon",
            accept_language: "pt-PT,pt;q=0.9,en;q=0.8",
        },
    ),
    (
        "RO",
        CountryLocale {
            timezone: "Europe/Bucharest",
            accept_language: "ro-RO,ro;q=0.9,en;q=0.8",
        },
    ),
    (
        "RU",
        CountryLocale {
            timezone: "Europe/Moscow",
            accept_language: "ru-RU,ru;q=0.9,en;q=0.8",
        },
    ),
    (
        "SE",
        CountryLocale {
            timezone: "Europe/Stockholm",
            accept_language: "sv-SE,sv;q=0.9,en;q=0.8",
        },
    ),
    (
        "SG",
        CountryLocale {
            timezone: "Asia/Singapore",
            accept_language: "en-SG,en;q=0.9,zh;q=0.8",
        },
    ),
    (
        "TH",
        CountryLocale {
            timezone: "Asia/Bangkok",
            accept_language: "th-TH,th;q=0.9,en;q=0.8",
        },
    ),
    (
        "TR",
        CountryLocale {
            timezone: "Europe/Istanbul",
            accept_language: "tr-TR,tr;q=0.9,en;q=0.8",
        },
    ),
    (
        "TW",
        CountryLocale {
            timezone: "Asia/Taipei",
            accept_language: "zh-TW,zh;q=0.9,en;q=0.8",
        },
    ),
    (
        "UA",
        CountryLocale {
            timezone: "Europe/Kyiv",
            accept_language: "uk-UA,uk;q=0.9,ru;q=0.8,en;q=0.7",
        },
    ),
    (
        "US",
        CountryLocale {
            timezone: "America/New_York",
            accept_language: "en-US,en;q=0.9",
        },
    ),
    (
        "VN",
        CountryLocale {
            timezone: "Asia/Ho_Chi_Minh",
            accept_language: "vi-VN,vi;q=0.9,en;q=0.8",
        },
    ),
    (
        "ZA",
        CountryLocale {
            timezone: "Africa/Johannesburg",
            accept_language: "en-ZA,en;q=0.9,af;q=0.8",
        },
    ),
];

/// Applies proxy-country locale defaults onto browser settings in place.
///
/// Returns `true` when timezone and accept-languages were written. Returns
/// `false` (and leaves `settings` unchanged) when the toggle is off, the
/// country is missing, or the country is not in the table — see module docs
/// ("When geo is unknown").
/// Structured geo hint from a proxy upstream or live egress lookup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProxyGeoHint<'a> {
    pub country: Option<&'a str>,
    /// Exact IANA timezone observed by the geo service (e.g. `Australia/Perth`, `America/Los_Angeles`).
    pub timezone: Option<&'a str>,
    pub region: Option<&'a str>,
    pub city: Option<&'a str>,
}

/// True when `tz` is a syntactically valid IANA timezone identifier (e.g.
/// `Australia/Perth`, `America/Argentina/Buenos_Aires`, or `UTC`).
pub fn is_valid_iana_timezone(tz: &str) -> bool {
    let t = tz.trim();
    if t.is_empty() || t.len() > 64 {
        return false;
    }
    if t.eq_ignore_ascii_case("UTC") || t.eq_ignore_ascii_case("GMT") {
        return true;
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
    {
        return false;
    }
    let mut parts = t.split('/');
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(second) = parts.next() else {
        return false;
    };
    !first.is_empty() && !second.is_empty() && parts.all(|p| !p.is_empty())
}

/// Infers a city/region-specific IANA timezone for multi-timezone countries
/// (`AU`, `US`, `CA`, `BR`, `MX`, `ID`, `RU`) when a minimal geo provider
/// returns `country` + `city`/`region` without an explicit `timezone` field.
pub fn infer_iana_timezone_from_city_region(
    country: Option<&str>,
    region: Option<&str>,
    city: Option<&str>,
) -> Option<&'static str> {
    let cc = country?.trim().to_ascii_uppercase();
    let city_l = city.unwrap_or_default().trim().to_ascii_lowercase();
    let reg_l = region.unwrap_or_default().trim().to_ascii_lowercase();
    if city_l.is_empty() && reg_l.is_empty() {
        return None;
    }
    let has = |needle: &str| city_l.contains(needle) || reg_l.contains(needle);
    let eq_reg = |code: &str| reg_l == code;

    match cc.as_str() {
        "AU" => {
            if has("perth")
                || has("fremantle")
                || has("mandurah")
                || has("bunbury")
                || has("western australia")
                || eq_reg("wa")
            {
                Some("Australia/Perth")
            } else if has("darwin")
                || has("alice springs")
                || has("northern territory")
                || eq_reg("nt")
            {
                Some("Australia/Darwin")
            } else if has("adelaide") || has("south australia") || eq_reg("sa") {
                Some("Australia/Adelaide")
            } else if has("brisbane")
                || has("gold coast")
                || has("sunshine coast")
                || has("cairns")
                || has("townsville")
                || has("queensland")
                || eq_reg("qld")
            {
                Some("Australia/Brisbane")
            } else if has("hobart") || has("launceston") || has("tasmania") || eq_reg("tas") {
                Some("Australia/Hobart")
            } else if has("melbourne")
                || has("geelong")
                || has("ballarat")
                || has("victoria")
                || eq_reg("vic")
            {
                Some("Australia/Melbourne")
            } else if has("sydney")
                || has("newcastle")
                || has("wollongong")
                || has("canberra")
                || has("new south wales")
                || eq_reg("nsw")
                || eq_reg("act")
            {
                Some("Australia/Sydney")
            } else {
                None
            }
        }
        "US" => {
            if has("honolulu") || has("hawaii") || eq_reg("hi") {
                Some("Pacific/Honolulu")
            } else if has("anchorage")
                || has("juneau")
                || has("fairbanks")
                || has("alaska")
                || eq_reg("ak")
            {
                Some("America/Anchorage")
            } else if has("phoenix")
                || has("tucson")
                || has("scottsdale")
                || has("mesa")
                || has("arizona")
                || eq_reg("az")
            {
                Some("America/Phoenix")
            } else if has("los angeles")
                || has("san francisco")
                || has("san jose")
                || has("san diego")
                || has("sacramento")
                || has("oakland")
                || has("seattle")
                || has("portland")
                || has("las vegas")
                || has("california")
                || has("oregon")
                || has("nevada")
                || eq_reg("ca")
                || eq_reg("wa")
                || eq_reg("or")
                || eq_reg("nv")
                || (reg_l == "washington")
            {
                Some("America/Los_Angeles")
            } else if has("denver")
                || has("boulder")
                || has("salt lake")
                || has("albuquerque")
                || has("boise")
                || has("cheyenne")
                || has("colorado")
                || has("utah")
                || has("new mexico")
                || has("idaho")
                || has("montana")
                || has("wyoming")
                || eq_reg("co")
                || eq_reg("ut")
                || eq_reg("nm")
                || eq_reg("id")
                || eq_reg("mt")
                || eq_reg("wy")
            {
                Some("America/Denver")
            } else if has("chicago")
                || has("dallas")
                || has("houston")
                || has("austin")
                || has("san antonio")
                || has("minneapolis")
                || has("st. louis")
                || has("saint louis")
                || has("kansas city")
                || has("nashville")
                || has("memphis")
                || has("new orleans")
                || has("milwaukee")
                || has("oklahoma city")
                || has("omaha")
                || has("illinois")
                || has("texas")
                || has("minnesota")
                || has("missouri")
                || has("wisconsin")
                || has("louisiana")
                || has("tennessee")
                || has("alabama")
                || has("iowa")
                || has("kansas")
                || has("oklahoma")
                || has("arkansas")
                || has("mississippi")
                || has("nebraska")
                || eq_reg("il")
                || eq_reg("tx")
                || eq_reg("mn")
                || eq_reg("mo")
                || eq_reg("wi")
                || eq_reg("la")
                || eq_reg("tn")
            {
                Some("America/Chicago")
            } else if has("new york")
                || has("boston")
                || has("miami")
                || has("atlanta")
                || has("ashburn")
                || has("philadelphia")
                || has("charlotte")
                || has("detroit")
                || has("orlando")
                || has("tampa")
                || has("pittsburgh")
                || has("columbus")
                || has("cleveland")
                || has("indianapolis")
                || has("raleigh")
                || has("virginia")
                || has("florida")
                || has("georgia")
                || has("massachusetts")
                || has("pennsylvania")
                || has("new jersey")
                || has("north carolina")
                || has("michigan")
                || has("ohio")
                || has("maryland")
                || eq_reg("ny")
                || eq_reg("va")
                || eq_reg("fl")
                || eq_reg("ga")
                || eq_reg("ma")
                || eq_reg("pa")
                || eq_reg("nj")
                || eq_reg("nc")
                || eq_reg("mi")
                || eq_reg("oh")
                || (city_l == "washington" && (eq_reg("dc") || has("district of columbia")))
            {
                Some("America/New_York")
            } else {
                None
            }
        }
        "CA" => {
            if has("vancouver")
                || has("victoria")
                || has("surrey")
                || has("burnaby")
                || has("british columbia")
                || eq_reg("bc")
            {
                Some("America/Vancouver")
            } else if has("calgary") || has("edmonton") || has("alberta") || eq_reg("ab") {
                Some("America/Edmonton")
            } else if has("regina") || has("saskatoon") || has("saskatchewan") || eq_reg("sk") {
                Some("America/Regina")
            } else if has("winnipeg") || has("manitoba") || eq_reg("mb") {
                Some("America/Winnipeg")
            } else if has("halifax")
                || has("moncton")
                || has("nova scotia")
                || has("new brunswick")
                || eq_reg("ns")
                || eq_reg("nb")
            {
                Some("America/Halifax")
            } else if has("st. john") || has("newfoundland") || eq_reg("nl") {
                Some("America/St_Johns")
            } else if has("toronto")
                || has("ottawa")
                || has("montreal")
                || has("mississauga")
                || has("ontario")
                || has("quebec")
                || eq_reg("on")
                || eq_reg("qc")
            {
                Some("America/Toronto")
            } else {
                None
            }
        }
        "BR" => {
            if has("manaus") || has("amazonas") {
                Some("America/Manaus")
            } else if has("cuiaba") || has("campo grande") || has("mato grosso") {
                Some("America/Cuiaba")
            } else if has("recife")
                || has("fortaleza")
                || has("salvador")
                || has("pernambuco")
                || has("ceara")
                || has("bahia")
            {
                Some("America/Fortaleza")
            } else if has("sao paulo")
                || has("são paulo")
                || has("rio de janeiro")
                || has("brasilia")
                || has("belo horizonte")
                || has("curitiba")
            {
                Some("America/Sao_Paulo")
            } else {
                None
            }
        }
        "MX" => {
            if has("tijuana") || has("mexicali") || has("baja california") {
                Some("America/Tijuana")
            } else if has("cancun") || has("quintana roo") {
                Some("America/Cancun")
            } else if has("hermosillo") || has("sonora") {
                Some("America/Hermosillo")
            } else if has("mazatlan") || has("culiacan") || has("sinaloa") {
                Some("America/Mazatlan")
            } else if has("mexico city") || has("guadalajara") || has("monterrey") {
                Some("America/Mexico_City")
            } else {
                None
            }
        }
        "ID" => {
            if has("makassar") || has("denpasar") || has("bali") {
                Some("Asia/Makassar")
            } else if has("jayapura") || has("papua") {
                Some("Asia/Jayapura")
            } else if has("jakarta") || has("surabaya") || has("bandung") {
                Some("Asia/Jakarta")
            } else {
                None
            }
        }
        "RU" => {
            if has("vladivostok") {
                Some("Asia/Vladivostok")
            } else if has("novosibirsk") {
                Some("Asia/Novosibirsk")
            } else if has("yekaterinburg") || has("ekaterinburg") {
                Some("Asia/Yekaterinburg")
            } else if has("kaliningrad") {
                Some("Europe/Kaliningrad")
            } else if has("moscow") || has("petersburg") {
                Some("Europe/Moscow")
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Resolves the best `(timezone, accept_language)` pair from a [`ProxyGeoHint`],
/// preferring the exact probed city-level IANA timezone (e.g. `Australia/Perth`,
/// `America/Los_Angeles`) over the country-level capital fallback.
pub fn resolve_proxy_geo_locale(hint: ProxyGeoHint<'_>) -> Option<(String, Option<&'static str>)> {
    let country_locale = hint
        .country
        .filter(|c| !c.trim().is_empty())
        .and_then(locale_for_country);
    let exact_tz = hint
        .timezone
        .map(str::trim)
        .filter(|tz| is_valid_iana_timezone(tz))
        .map(str::to_string)
        .or_else(|| {
            infer_iana_timezone_from_city_region(hint.country, hint.region, hint.city)
                .map(str::to_string)
        })
        .or_else(|| country_locale.map(|l| l.timezone.to_string()))?;

    let accept_lang = country_locale.map(|l| l.accept_language).or_else(|| {
        if exact_tz.starts_with("Australia/") {
            Some("en-AU,en;q=0.9")
        } else if exact_tz == "Europe/London" || exact_tz == "Europe/Dublin" {
            Some("en-GB,en;q=0.9")
        } else if exact_tz.starts_with("America/") || exact_tz == "Pacific/Honolulu" {
            Some("en-US,en;q=0.9")
        } else {
            None
        }
    });
    Some((exact_tz, accept_lang))
}

/// Applies a [`ProxyGeoHint`] (preferring exact city-level IANA `timezone`) to
/// `settings` when `settings.auto_adjust_from_proxy_geo` is enabled.
pub fn apply_proxy_geo_hint_to_settings(
    settings: &mut crate::BrowserSettings,
    hint: ProxyGeoHint<'_>,
) -> bool {
    if !settings.auto_adjust_from_proxy_geo {
        return false;
    }
    let Some((tz, accept_lang)) = resolve_proxy_geo_locale(hint) else {
        return false;
    };
    settings.timezone = Some(tz);
    if let Some(lang) = accept_lang {
        settings.accept_languages = Some(lang.to_string());
    }
    true
}

/// Whether a profile timezone is plausible for an exit country.
///
/// Multi-zone countries accept any zone in the right region (`America/*` for
/// the US, `Australia/*` for Australia). Every other country must use the
/// representative zone from [`locale_for_country`]. An unknown country does
/// not invent a contradiction.
pub fn timezone_plausible_for_country(country: &str, timezone: &str) -> bool {
    let Some(loc) = locale_for_country(country) else {
        return true;
    };
    let tz = timezone.trim();
    if tz.is_empty() {
        return true;
    }
    if tz.eq_ignore_ascii_case(loc.timezone) {
        return true;
    }
    let cc = country.trim().to_ascii_uppercase();
    match cc.as_str() {
        "US" => tz.starts_with("America/") || tz.starts_with("Pacific/"),
        "CA" | "BR" | "MX" => tz.starts_with("America/"),
        "AU" => tz.starts_with("Australia/"),
        "RU" => tz.starts_with("Europe/") || tz.starts_with("Asia/"),
        "ID" => tz.starts_with("Asia/"),
        _ => false,
    }
}

/// Whether a language tag shares a language with the country's Accept-Language.
///
/// `en-GB` agrees with a US exit (`en` is in the list). `de-DE` does not.
/// An unknown country does not invent a contradiction.
pub fn language_agrees_with_country(country: &str, language: &str) -> bool {
    let Some(loc) = locale_for_country(country) else {
        return true;
    };
    let got = primary_language_subtag(language);
    if got.is_empty() {
        return true;
    }
    loc.accept_language.split(',').any(|part| {
        let tag = part.split(';').next().unwrap_or("").trim();
        primary_language_subtag(tag).eq_ignore_ascii_case(&got)
    })
}

fn primary_language_subtag(raw: &str) -> String {
    raw.split(',')
        .next()
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .split('-')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

pub fn apply_proxy_geo_to_settings(
    settings: &mut crate::BrowserSettings,
    country: Option<&str>,
) -> bool {
    apply_proxy_geo_hint_to_settings(
        settings,
        ProxyGeoHint {
            country,
            timezone: None,
            region: None,
            city: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BrowserSettings;

    #[test]
    fn known_countries_resolve() {
        let de = locale_for_country("DE").unwrap();
        assert_eq!(de.timezone, "Europe/Berlin");
        assert!(de.accept_language.starts_with("de-DE"));

        let au = locale_for_country("au").unwrap();
        assert_eq!(au.timezone, "Australia/Sydney");
        assert!(au.accept_language.contains("en-AU"));
    }

    #[test]
    fn padding_and_case_are_ignored() {
        assert_eq!(
            locale_for_country("  us  ").unwrap().timezone,
            "America/New_York"
        );
    }

    #[test]
    fn unknown_geo_yields_none() {
        assert!(locale_for_country("").is_none());
        assert!(locale_for_country("   ").is_none());
        assert!(locale_for_country("USA").is_none());
        assert!(locale_for_country("X").is_none());
        assert!(locale_for_country("ZZ").is_none());
        assert!(locale_for_country("12").is_none());
    }

    #[test]
    fn uk_alias_maps_like_gb() {
        assert_eq!(
            locale_for_country("UK").unwrap(),
            locale_for_country("GB").unwrap()
        );
    }

    #[test]
    fn apply_writes_only_when_toggle_on_and_country_known() {
        let mut s = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            ..Default::default()
        };
        assert!(apply_proxy_geo_to_settings(&mut s, Some("DE")));
        assert_eq!(s.timezone.as_deref(), Some("Europe/Berlin"));
        assert!(s.accept_languages.as_deref().unwrap().starts_with("de-DE"));
    }

    #[test]
    fn apply_leaves_settings_alone_when_toggle_off() {
        let mut s = BrowserSettings {
            auto_adjust_from_proxy_geo: false,
            timezone: Some("UTC".into()),
            ..Default::default()
        };
        assert!(!apply_proxy_geo_to_settings(&mut s, Some("DE")));
        assert_eq!(s.timezone.as_deref(), Some("UTC"));
    }

    #[test]
    fn apply_leaves_settings_alone_when_geo_unknown() {
        let mut s = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            ..Default::default()
        };
        assert!(!apply_proxy_geo_to_settings(&mut s, None));
        assert!(!apply_proxy_geo_to_settings(&mut s, Some("ZZ")));
        assert_eq!(s.timezone.as_deref(), Some("UTC"));
        assert_eq!(s.accept_languages.as_deref(), Some("en"));
    }

    #[test]
    fn city_and_exact_iana_timezone_override_country_capital_fallback() {
        assert_eq!(
            infer_iana_timezone_from_city_region(
                Some("AU"),
                Some("Western Australia"),
                Some("Perth")
            ),
            Some("Australia/Perth")
        );
        assert_eq!(
            infer_iana_timezone_from_city_region(
                Some("US"),
                Some("California"),
                Some("Los Angeles")
            ),
            Some("America/Los_Angeles")
        );
        assert_eq!(
            infer_iana_timezone_from_city_region(Some("CA"), Some("BC"), Some("Vancouver")),
            Some("America/Vancouver")
        );

        let mut perth = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("Australia/Sydney".into()),
            ..Default::default()
        };
        assert!(apply_proxy_geo_hint_to_settings(
            &mut perth,
            ProxyGeoHint {
                country: Some("AU"),
                timezone: Some("Australia/Perth"),
                region: Some("Western Australia"),
                city: Some("Perth"),
            }
        ));
        assert_eq!(perth.timezone.as_deref(), Some("Australia/Perth"));
        assert_eq!(perth.accept_languages.as_deref(), Some("en-AU,en;q=0.9"));
    }

    #[test]
    fn exit_country_accepts_regional_zones_and_shared_languages() {
        assert!(timezone_plausible_for_country("US", "America/Los_Angeles"));
        assert!(timezone_plausible_for_country("AU", "Australia/Melbourne"));
        assert!(!timezone_plausible_for_country("US", "Europe/Berlin"));
        assert!(!timezone_plausible_for_country("GB", "Europe/Berlin"));
        assert!(timezone_plausible_for_country("GB", "Europe/London"));
        assert!(language_agrees_with_country("US", "en-AU"));
        assert!(language_agrees_with_country("CA", "fr-CA"));
        assert!(!language_agrees_with_country("US", "de-DE"));
        assert!(language_agrees_with_country("ZZ", "de-DE"));
    }
}
