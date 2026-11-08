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
pub fn apply_proxy_geo_to_settings(
    settings: &mut crate::BrowserSettings,
    country: Option<&str>,
) -> bool {
    if !settings.auto_adjust_from_proxy_geo {
        return false;
    }
    let Some(country) = country.filter(|c| !c.trim().is_empty()) else {
        return false;
    };
    let Some(locale) = locale_for_country(country) else {
        return false;
    };
    settings.timezone = Some(locale.timezone.to_string());
    settings.accept_languages = Some(locale.accept_language.to_string());
    true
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
}
