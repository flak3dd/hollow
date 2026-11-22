//! Cookies: the model, and the two import/export file formats.
//!
//! # What this module is and is not
//!
//! This is pure data plus text parsing. Nothing here talks to a browser,
//! touches a data directory, or knows whether a profile is running. That is
//! deliberate: every rule about what a *valid* cookie is, and about how a
//! Netscape or JSON file maps onto one, is decidable without a browser, so it
//! is decided here and unit tested here rather than discovered later through a
//! CDP round trip.
//!
//! Actually moving cookies in and out of a running browser is
//! [`crate::cdp`]'s problem, and Hollow's own per-profile storage is the
//! store's problem. This module hands both a validated [`Cookie`].
//!
//! # Why parsing skips instead of failing
//!
//! A real `cookies.txt` from an exporter routinely contains a few lines that
//! are not cookies: a stray header, a truncated final line, an entry with an
//! empty domain. If one bad line rejected the whole file, the failure would be
//! total and the user would have no way to tell which part was wrong.
//!
//! So a parse returns both what it understood ([`CookieParse::cookies`]) and
//! what it refused, with a reason per entry ([`CookieParse::skipped`]).
//! Refusing silently is the failure mode that actually matters here: a user
//! who uploads a 400-cookie file and gets 397 with no explanation will sit
//! staring at a browser that is mysteriously not logged in. The report is the
//! feature.
//!
//! The one case that *is* an error is a file where nothing at all was
//! recognised, because that is nearly always the wrong file entirely, and
//! importing zero cookies should never look like success.
//!
//! # Why the domain is validated, and what that does not buy
//!
//! [`Cookie::validate`] rejects domains that are structurally impossible:
//! empty, whitespace-bearing, over-long, or with empty/over-long/illegal
//! labels. It also rejects a single-label domain unless it is `localhost`,
//! which is what stops a bare `com` from being set as a cookie for the entire
//! top-level domain - a mistake that would put an imported session token in
//! front of every site under it.
//!
//! What it deliberately does *not* do is consult a public suffix list, so
//! `co.uk` is accepted as a domain cookie. A complete answer needs a
//! maintained PSL, and a hand-rolled subset of the common multi-part suffixes
//! is worse than none: it looks authoritative and silently misses new
//! suffixes, which is the same failure as having no check at all. This is a
//! structural check, and it is described as one.
//!
//! That is the right boundary for this feature anyway. Profile isolation -
//! one profile's jar never visible in another - is enforced where cookies are
//! *stored and looked up*, not by policing what domain the user asked for. A
//! user who deliberately imports a wide cookie is making a choice, not
//! attacking themselves; the thing Hollow must not do is leak that choice
//! sideways into a different profile.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Longest accepted cookie name, in bytes.
pub const MAX_COOKIE_NAME_BYTES: usize = 1_024;
/// Longest accepted cookie value, in bytes.
pub const MAX_COOKIE_VALUE_BYTES: usize = 8_192;
/// Longest accepted cookie domain, in bytes. Matches the DNS limit.
pub const MAX_COOKIE_DOMAIN_BYTES: usize = 253;
/// Most cookies accepted from one file.
///
/// A real browser jar runs to hundreds. The cap exists so that a hostile or
/// simply broken multi-gigabyte upload cannot exhaust memory during the parse,
/// before any of it has been validated. Excess entries land in
/// [`CookieParse::skipped`] like any other refusal.
pub const MAX_COOKIES_PER_IMPORT: usize = 10_000;

/// Cross-site request policy for a cookie.
///
/// Spelled the way the popular JSON exporters spell it, because that is the
/// wire format this has to interoperate with. [`SameSite::cdp`] is the one-way
/// bridge to Chrome's own vocabulary, which is capitalised differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum SameSite {
    /// Not set. Chrome applies its own default, which is usually `Lax`.
    #[default]
    Unspecified,
    Lax,
    Strict,
    /// Fully unrestricted. Chrome requires `Secure` alongside this, and
    /// rejects the pair otherwise.
    NoRestriction,
}

impl SameSite {
    /// The value Chrome's `Network.setCookie` expects, or `None` when the
    /// field should be omitted so Chrome picks its own default.
    ///
    /// The mapping is not mechanical: `no_restriction` is `None` in Chrome's
    /// vocabulary, and `None` there is an accepted literal string rather than
    /// JSON null, which is why this returns `Option<&str>` rather than
    /// serialising the enum directly.
    pub fn cdp(self) -> Option<&'static str> {
        match self {
            Self::Unspecified => None,
            Self::Lax => Some("Lax"),
            Self::Strict => Some("Strict"),
            Self::NoRestriction => Some("None"),
        }
    }

    /// Parses any of the spellings seen in the wild, case-insensitively.
    ///
    /// Exporters are inconsistent here - `no_restriction`, `None`, and
    /// `no-restriction` all occur - and an unrecognised value is treated as
    /// [`SameSite::Unspecified`] rather than an error, because the attribute
    /// has a safe default and refusing the whole cookie over it would be a
    /// worse outcome than importing it slightly looser than intended.
    fn parse_lenient(raw: &str) -> Self {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        match key.as_str() {
            "lax" => Self::Lax,
            "strict" => Self::Strict,
            "no_restriction" | "none" => Self::NoRestriction,
            _ => Self::Unspecified,
        }
    }
}

/// One cookie, as Hollow carries it.
///
/// Field names follow the popular JSON export shape, so a `Cookie`
/// serialises to something other tools can import. The leading-dot
/// convention of the Netscape format is *not* carried in `domain`: the dot is
/// an encoding of `host_only`, and keeping both would let them disagree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Host, without a leading dot. See [`Cookie::host_only`].
    pub domain: String,
    /// Defaults to `/` on import when the file omits it.
    #[serde(default = "root_path")]
    pub path: String,
    /// Unix seconds, or `None` for a session cookie.
    ///
    /// `None` is a real distinction, not missing data: a session cookie lives
    /// only in the browser process and is never written to the profile's
    /// database, so it will not survive a restart. Callers that persist
    /// cookies have to treat these two cases differently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expiration_date: Option<i64>,
    /// Set together, so a session cookie is `expires: null` *and*
    /// `session: true`, which is what the common export shape expects.
    #[serde(default)]
    pub session: bool,
    /// False for a domain cookie, which Chrome reports as `.example.com`.
    #[serde(default)]
    pub host_only: bool,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub same_site: SameSite,
}

fn root_path() -> String {
    "/".to_string()
}

impl Cookie {
    /// The domain in the form Chrome wants: a leading dot exactly when the
    /// cookie is a domain cookie.
    ///
    /// Chrome treats a bare domain as host-only and a dotted one as
    /// including subdomains, so this is the whole of what `host_only` means
    /// on the wire. Kept here rather than in the CDP client so the rule is
    /// testable without a browser.
    pub fn cdp_domain(&self) -> String {
        if self.host_only || self.domain.starts_with('.') {
            self.domain.clone()
        } else {
            format!(".{}", self.domain)
        }
    }

    /// The origin this cookie is sent to, for display and for the CDP `url`
    /// fallback.
    ///
    /// Only valid for a host-only cookie: a domain cookie covers subdomains
    /// that have no single origin to name, so this returns `None` for those
    /// rather than inventing a misleading one.
    pub fn origin(&self) -> Option<String> {
        if !self.host_only {
            return None;
        }
        Some(if self.secure {
            format!("https://{}{}", self.domain, self.path)
        } else {
            format!("http://{}{}", self.domain, self.path)
        })
    }

    /// A short human label, for a list row.
    pub fn label(&self) -> String {
        format!("{} · {}", self.domain, self.name)
    }

    /// Checks the field rules described in the module docs.
    ///
    /// Returns the reason as a `String` rather than a dedicated error enum
    /// because these messages are shown verbatim in the import report, and a
    /// separate type per failure would only add a layer of translation between
    /// the check and the sentence the user reads.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() {
            return Err("cookie name is empty".into());
        }
        if self.name.len() > MAX_COOKIE_NAME_BYTES {
            return Err(format!(
                "cookie name is {} bytes, over the {MAX_COOKIE_NAME_BYTES}-byte limit",
                self.name.len()
            ));
        }
        if self.value.len() > MAX_COOKIE_VALUE_BYTES {
            return Err(format!(
                "cookie value is {} bytes, over the {MAX_COOKIE_VALUE_BYTES}-byte limit",
                self.value.len()
            ));
        }
        validate_field("cookie name", &self.name)?;
        validate_field("cookie value", &self.value)?;
        validate_domain(&self.domain)?;

        if self.path.is_empty() {
            return Err("cookie path is empty".into());
        }
        if !self.path.starts_with('/') {
            return Err(format!("cookie path {:?} is not absolute", self.path));
        }
        if self.path.contains(';') {
            // Allowed by RFC 6265, but it is a strong signal the file is not
            // a cookie file and it has no legitimate use here.
            return Err("cookie path contains `;`".into());
        }

        if self.same_site == SameSite::NoRestriction && !self.secure {
            // Chrome rejects this pair outright, so catching it here turns a
            // silent no-op into an import report line.
            return Err("a `no_restriction` cookie must also be secure".into());
        }
        Ok(())
    }
}

/// Rejects the characters that would corrupt a Netscape line.
///
/// A tab is the field separator and a newline ends the record, so a name or
/// value carrying one cannot round trip: it would silently split into extra
/// fields on the next parse, producing a wrong cookie rather than a loud
/// failure. Same reasoning as rejecting a `}` in CSS in
/// [`crate::skin`].
fn validate_field(what: &str, value: &str) -> Result<(), String> {
    if value.contains('\t') {
        return Err(format!(
            "{what} contains a tab, which would split the record"
        ));
    }
    if value.contains('\n') || value.contains('\r') {
        return Err(format!("{what} contains a line break"));
    }
    Ok(())
}

/// Structural domain check. See the module docs for what this does not cover.
fn validate_domain(domain: &str) -> Result<(), String> {
    if domain.is_empty() {
        return Err("cookie domain is empty".into());
    }
    if domain.len() > MAX_COOKIE_DOMAIN_BYTES {
        return Err(format!(
            "cookie domain is {} bytes, over the {MAX_COOKIE_DOMAIN_BYTES}-byte DNS limit",
            domain.len()
        ));
    }
    if domain.starts_with('.') || domain.ends_with('.') {
        return Err(format!(
            "cookie domain {domain:?} has a leading or trailing dot"
        ));
    }
    if domain.chars().any(char::is_whitespace) {
        return Err(format!("cookie domain {domain:?} contains whitespace"));
    }
    if domain.contains('/') || domain.contains(':') {
        return Err(format!(
            "cookie domain {domain:?} looks like a URL; expected a bare host"
        ));
    }

    for label in domain.split('.') {
        if label.is_empty() {
            return Err(format!("cookie domain {domain:?} has an empty label"));
        }
        if label.len() > 63 {
            return Err(format!(
                "cookie domain {domain:?} has a label over 63 bytes"
            ));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(format!(
                "cookie domain {domain:?} has a label starting or ending with `-`"
            ));
        }
        if !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!(
                "cookie domain {domain:?} has an illegal character in {label:?}"
            ));
        }
    }

    // The single-label rule is what keeps a bare TLD out. `localhost` is the
    // one legitimate single-label host, and it is a real target for local
    // development cookies.
    if !domain.contains('.') && !domain.eq_ignore_ascii_case("localhost") {
        return Err(format!(
            "cookie domain {domain:?} is a single label; a bare top-level domain would \
             apply the cookie to every site under it"
        ));
    }
    Ok(())
}

/// A cookie the parser refused, with the reason and where it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCookie {
    /// 1-based line number for the line-oriented formats, absent for JSON,
    /// where an entry's position in the array is all there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// The cookie's name, when the line was far enough along to have one.
    /// Without it the report is a list of bare reasons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub reason: String,
}

/// The outcome of a parse: what was understood, and what was not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CookieParse {
    pub cookies: Vec<Cookie>,
    pub skipped: Vec<SkippedCookie>,
}

impl CookieParse {
    /// Merges a refusal into the report.
    fn skip(&mut self, line: Option<usize>, name: Option<&str>, reason: impl Into<String>) {
        self.skipped.push(SkippedCookie {
            line,
            name: name.map(str::to_string),
            reason: reason.into(),
        });
    }
}

/// Why a cookie file could not be read at all.
///
/// Distinct from a per-cookie refusal, which is reported rather than raised.
#[derive(Debug, thiserror::Error)]
pub enum CookieError {
    #[error("cookie file is not valid UTF-8: {0}")]
    NotUtf8(String),

    #[error("no cookies recognised in the {format} input ({count} entries refused, first: {first_reason})")]
    NoCookiesRecognized {
        format: &'static str,
        count: usize,
        /// The first refusal reason, so the message says what went wrong
        /// instead of only how much. A plain `String` rather than an `Option`
        /// because it is always in the message, and a file with nothing in it
        /// at all still has to explain itself.
        first_reason: String,
    },

    #[error("cookie file is too large (max {max} bytes, got {got})")]
    TooLarge { max: usize, got: usize },
}

/// The two supported import/export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename_all = "snake_case")]
pub enum CookieFormat {
    /// `cookies.txt`, as written by curl, wget, and most exporters.
    Netscape,
    /// The JSON array written by browser cookie editors.
    Json,
}

impl CookieFormat {
    /// The format's name, as shown in the import report.
    pub fn label(self) -> &'static str {
        match self {
            Self::Netscape => "netscape",
            Self::Json => "json",
        }
    }

    /// Guesses the format from the content of a file.
    ///
    /// Guessing exists because the user uploading the file usually does not
    /// know or care which of the two it is, and asking them to pick is a worse
    /// experience than being right. The heuristic is shape-based, not
    /// extension-based, because a `.txt` with JSON in it is common enough that
    /// trusting the extension would be wrong.
    ///
    /// A leading `[` or `{` is the JSON signal. Anything else is treated as
    /// Netscape, including the leading `#HttpOnly_` prefix that curl writes,
    /// since the line-oriented parser handles that prefix and the JSON parser
    /// would not.
    pub fn detect(text: &str) -> Self {
        match text.trim_start().chars().next() {
            Some('[') | Some('{') => Self::Json,
            _ => Self::Netscape,
        }
    }
}

/// Parses a cookie file in either format, choosing by content.
pub fn parse(text: &str) -> Result<CookieParse, CookieError> {
    match CookieFormat::detect(text) {
        CookieFormat::Netscape => parse_netscape(text),
        CookieFormat::Json => parse_json(text),
    }
}

/// Largest upload accepted, to bound the parse.
pub const MAX_COOKIE_FILE_BYTES: usize = 32 * 1024 * 1024;

/// Checks the size cap, for callers holding bytes rather than text.
pub fn check_size(len: usize) -> Result<(), CookieError> {
    if len > MAX_COOKIE_FILE_BYTES {
        return Err(CookieError::TooLarge {
            max: MAX_COOKIE_FILE_BYTES,
            got: len,
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Netscape `cookies.txt`
// ---------------------------------------------------------------------------

/// Parses the tab-separated Netscape format.
///
/// The header block and every `#`-prefixed line are comments. curl's
/// `#HttpOnly_` prefix is a comment as far as this reader is concerned, but it
/// marks a cookie that is also `httpOnly`, so it is read for that one field
/// rather than skipped outright - otherwise every `HttpOnly` cookie would
/// import with the flag cleared, which is a real (if subtle) way to hand a
/// session token to `document.cookie`.
pub fn parse_netscape(text: &str) -> Result<CookieParse, CookieError> {
    let mut out = CookieParse::default();

    for (index, raw_line) in text.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim_end_matches(['\r', '\n']);

        if line.trim().is_empty() {
            continue;
        }

        // Both comment forms. Note this runs before the `HttpOnly_` strip, so
        // a prefixed cookie is read below instead of skipped here.
        if line.starts_with('#') && !line.starts_with("#HttpOnly_") {
            continue;
        }

        let (forced_http_only, line) = match line.strip_prefix("#HttpOnly_") {
            Some(rest) => (true, rest),
            None => (false, line),
        };

        // Tab is the real separator. Some exporters substitute spaces, so
        // fall back to whitespace - but only when the tab split came up
        // short, because a value may legitimately contain a space and a
        // whitespace split would tear it in half.
        let tabbed: Vec<&str> = line.split('\t').collect();
        let fields: Vec<&str> = if tabbed.len() >= 7 {
            tabbed
        } else {
            let spaced: Vec<&str> = line.split_whitespace().collect();
            if spaced.len() >= 7 {
                spaced
            } else {
                tabbed
            }
        };

        if fields.len() < 7 {
            out.skip(Some(line_no), None, "expected 7 tab-separated fields");
            continue;
        }

        let raw_domain = fields[0];
        let include_subdomains = fields[1].eq_ignore_ascii_case("true");
        // A leading dot is authoritative. Modern writers also set the flag
        // column, but some set one without the other, and the dot is the older
        // and more widely honoured of the two.
        let had_dot = raw_domain.starts_with('.');
        let domain = raw_domain.trim_start_matches('.').to_string();
        let host_only = if had_dot { false } else { !include_subdomains };

        let path = if fields[2].is_empty() {
            root_path()
        } else {
            fields[2].to_string()
        };
        let secure = fields[3].eq_ignore_ascii_case("true");
        // `0` means session in this format, not "expired at the epoch".
        let expires = fields[4].parse::<i64>().ok().filter(|e| *e > 0);
        let name = fields[5].to_string();
        let value = fields[6..].join("\t");

        let cookie = Cookie {
            name: name.clone(),
            value,
            domain: domain.clone(),
            path,
            expiration_date: expires,
            session: expires.is_none(),
            host_only,
            http_only: forced_http_only,
            secure,
            same_site: SameSite::Unspecified,
        };

        finish(&mut out, Some(line_no), Some(&name), cookie);
    }

    if out.cookies.is_empty() {
        return Err(CookieError::NoCookiesRecognized {
            format: "netscape",
            count: out.skipped.len(),
            first_reason: out.skipped.first().map_or_else(
                || "the file contained no cookie records at all".to_string(),
                |s| s.reason.clone(),
            ),
        });
    }
    Ok(out)
}

/// Writes the Netscape format.
///
/// The `includeSubdomains` column is derived from `host_only` so the dot and
/// the flag can never disagree, `None` is written as `0` because that is what
/// every reader in the wild expects for a session cookie, and `#HttpOnly_`
/// preserves the `httpOnly` flag per curl/libcurl conventions so round-trips do
/// not strip protection from session cookies.
pub fn to_netscape(cookies: &[Cookie]) -> String {
    let mut out = String::from(
        "# Netscape HTTP Cookie File\n\
         # Generated by Hollow. Session cookies are written with an expiry of 0.\n\
         \n",
    );
    for cookie in cookies {
        if cookie.http_only {
            out.push_str("#HttpOnly_");
        }
        out.push_str(&sanitize_netscape_field(&cookie.cdp_domain())); // leading dot exactly when a domain cookie
        out.push('\t');
        out.push_str(if cookie.host_only { "FALSE" } else { "TRUE" });
        out.push('\t');
        out.push_str(&sanitize_netscape_field(&cookie.path));
        out.push('\t');
        out.push_str(if cookie.secure { "TRUE" } else { "FALSE" });
        out.push('\t');
        out.push_str(&cookie.expiration_date.unwrap_or(0).to_string());
        out.push('\t');
        out.push_str(&sanitize_netscape_field(&cookie.name));
        out.push('\t');
        out.push_str(&sanitize_netscape_field(&cookie.value));
        out.push('\n');
    }
    out
}

fn sanitize_netscape_field(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\r' | '\n' | '\0') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// A number that may arrive as an integer or a float.
///
/// `expirationDate` is an integer in some exporters and a float in others, and
/// `serde` will not read one from the other without this. A float is only
/// accepted when it is a whole non-negative value, so a fractional or
/// nonsensical expiry is reported rather than silently truncated to something
/// plausible-looking.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    /// Reads the value as an expiry, distinguishing three outcomes that look
    /// alike but are not.
    ///
    /// * `None` - absent, zero, or negative: a session cookie.
    /// * `Some(None)` - a positive value that is not a whole number of
    ///   seconds, which is refused rather than quietly treated as "no expiry".
    ///   Downgrading garbage to a session cookie would import a cookie that
    ///   silently dies at the end of the session, which is the kind of thing a
    ///   user discovers days later as a mysteriously logged-out profile.
    /// * `Some(Some(i))` - a usable expiry.
    fn to_expiry(self) -> Option<Option<i64>> {
        match self {
            Self::Int(i) if i <= 0 => None,
            Self::Int(i) => Some(Some(i)),
            Self::Float(f) if !f.is_finite() || f <= 0.0 => None,
            Self::Float(f) if f.fract() == 0.0 => Some(Some(f as i64)),
            Self::Float(_) => Some(None),
        }
    }
}

/// The wire shape, tolerant of what exporters actually omit.
///
/// Every optional field defaults, because a partial entry is common and the
/// right reading of a missing `secure` is "not secure", not "reject the
/// cookie".
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCookie {
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default, alias = "host_only")]
    host_only: Option<bool>,
    #[serde(default, alias = "http_only")]
    http_only: Option<bool>,
    #[serde(default)]
    secure: Option<bool>,
    #[serde(default, alias = "same_site")]
    same_site: Option<String>,
    #[serde(default, alias = "expiration_date", alias = "expires")]
    expiration_date: Option<Num>,
    #[serde(default)]
    session: Option<bool>,
}

/// Accepts a bare array, or an object wrapping the array under `cookies`.
///
/// Both are in circulation: the array is what the editors write, and the
/// wrapped object is what several programmatic exporters write.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum JsonRoot {
    List(Vec<RawCookie>),
    Wrapped { cookies: Vec<RawCookie> },
}

/// Parses the JSON format.
pub fn parse_json(text: &str) -> Result<CookieParse, CookieError> {
    let mut out = CookieParse::default();

    let root: JsonRoot =
        serde_json::from_str(text).map_err(|e| CookieError::NotUtf8(e.to_string()))?;
    let entries = match root {
        JsonRoot::List(v) => v,
        JsonRoot::Wrapped { cookies } => cookies,
    };

    for (index, raw) in entries.into_iter().enumerate() {
        // JSON has no line numbering per entry, so the array index is the
        // only position a user can act on.
        let position = Some(index + 1);
        let name = raw.name.clone();

        let mut bad_expiry = None;
        let expiry = match raw.expiration_date {
            Some(n) => match n.to_expiry() {
                Some(Some(i)) => Some(i),
                Some(None) => {
                    bad_expiry = Some("expiry is not a whole number of seconds".to_string());
                    None
                }
                None => None,
            },
            None => None,
        };
        if let Some(reason) = bad_expiry {
            out.skip(position, Some(&name), reason);
            continue;
        }
        // An explicit `session: true` wins over a stray expiry.
        let expiry = if raw.session == Some(true) {
            None
        } else {
            expiry
        };

        // A leading dot implies a domain cookie, same rule as the Netscape
        // reader, and it is what an exporter writes when `hostOnly` is
        // absent but the domain is dotted.
        let dotted = raw.domain.starts_with('.');
        let domain = raw.domain.trim_start_matches('.').to_string();
        let host_only = raw.host_only.unwrap_or(!dotted) && !dotted;

        let cookie = Cookie {
            name: name.clone(),
            value: raw.value,
            domain,
            path: raw.path.unwrap_or_else(root_path),
            expiration_date: expiry,
            session: expiry.is_none(),
            host_only,
            http_only: raw.http_only.unwrap_or(false),
            secure: raw.secure.unwrap_or(false),
            same_site: raw
                .same_site
                .as_deref()
                .map(SameSite::parse_lenient)
                .unwrap_or_default(),
        };

        finish(&mut out, position, Some(&name), cookie);
    }

    if out.cookies.is_empty() {
        return Err(CookieError::NoCookiesRecognized {
            format: "json",
            count: out.skipped.len(),
            first_reason: out.skipped.first().map_or_else(
                || "the file contained no cookie entries at all".to_string(),
                |s| s.reason.clone(),
            ),
        });
    }
    Ok(out)
}

/// Writes the JSON format, matching the shape this module parses.
pub fn to_json(cookies: &[Cookie]) -> String {
    let list: Vec<Cookie> = cookies
        .iter()
        .map(|c| {
            let mut c = c.clone();
            // Keep the two redundant flags consistent, whatever a caller
            // built the cookie with.
            c.session = c.expiration_date.is_none();
            c
        })
        .collect();
    serde_json::to_string_pretty(&list).expect("a Vec<Cookie> always serialises")
}

/// Validates, applies the cap, and records a refusal if it does not pass.
fn finish(out: &mut CookieParse, position: Option<usize>, name: Option<&str>, cookie: Cookie) {
    if let Err(reason) = cookie.validate() {
        out.skip(position, name, reason);
        return;
    }
    if out.cookies.len() >= MAX_COOKIES_PER_IMPORT {
        out.skip(
            position,
            name,
            format!("past the {MAX_COOKIES_PER_IMPORT}-cookie import limit"),
        );
        return;
    }
    out.cookies.push(cookie);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABBED: &str = ".example.com\tTRUE\t/\tTRUE\t1735689600\tsid\tabc123\n";

    fn one(text: &str) -> Cookie {
        let parsed = parse_netscape(text).expect("should parse");
        assert!(
            parsed.skipped.is_empty(),
            "unexpected skips: {:?}",
            parsed.skipped
        );
        parsed.cookies.into_iter().next().expect("one cookie")
    }

    // -- Netscape reading ---------------------------------------------------

    #[test]
    fn reads_a_domained_tabbed_line() {
        let c = one(TABBED);
        assert_eq!(c.domain, "example.com");
        assert!(!c.host_only);
        assert_eq!(c.path, "/");
        assert!(c.secure);
        assert_eq!(c.expiration_date, Some(1_735_689_600));
        assert_eq!(c.name, "sid");
        assert_eq!(c.value, "abc123");
    }

    #[test]
    fn a_bare_domain_with_a_false_flag_is_host_only() {
        let c = one("example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
        assert!(c.host_only, "flag FALSE and no dot means host-only");
        assert_eq!(c.cdp_domain(), "example.com");
    }

    #[test]
    fn expiry_zero_means_session_not_epoch() {
        let c = one("example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
        assert_eq!(c.expiration_date, None);
        assert!(c.session);
    }

    #[test]
    fn reads_the_httponly_prefix_without_losing_the_flag() {
        // curl writes this. Skipping it outright would silently clear
        // httpOnly and hand the token to document.cookie.
        let c = one("#HttpOnly_.example.com\tTRUE\t/\tTRUE\t1735689600\tsid\tsecret\n");
        assert!(c.http_only, "the HttpOnly_ prefix must set the flag");
        assert_eq!(c.name, "sid");
        assert_eq!(c.value, "secret");
    }

    #[test]
    fn skips_ordinary_comments_and_blanks() {
        let text = format!(
            "# Netscape HTTP Cookie File\n\
             # Generated by an exporter\n\
             \n\
             {TABBED}"
        );
        let parsed = parse_netscape(&text).expect("should parse");
        assert_eq!(parsed.cookies.len(), 1);
        assert!(parsed.skipped.is_empty());
    }

    #[test]
    fn a_bad_line_is_skipped_and_the_good_one_survives() {
        // The important behaviour: one broken line must not cost the user the
        // rest of the file.
        let text = "garbage\n\
                    \tFALSE\t/\tFALSE\t0\tonlyname\n\
                    example.com\tFALSE\t/\tFALSE\t0\tgood\tvalue\n";
        let parsed = parse_netscape(text).expect("should parse");
        assert_eq!(parsed.cookies.len(), 1);
        assert_eq!(parsed.cookies[0].name, "good");
        assert_eq!(parsed.skipped.len(), 2);
        assert_eq!(parsed.skipped[0].line, Some(1));
    }

    #[test]
    fn a_space_separated_file_still_reads() {
        let c = one("example.com FALSE / FALSE 0 name value\n");
        assert_eq!(c.name, "name");
        assert_eq!(c.value, "value");
    }

    #[test]
    fn a_value_containing_a_space_survives_a_tabbed_file() {
        // The reason the tab split is tried first: a whitespace fallback on a
        // tabbed line would tear this value in half.
        let c = one("example.com\tFALSE\t/\tFALSE\t0\tname\ttwo words\n");
        assert_eq!(c.value, "two words");
    }

    #[test]
    fn a_tab_inside_a_value_is_refused() {
        // It cannot round trip, so it is reported instead of silently
        // becoming two fields on the next read.
        // The only entry, so the refusal is the whole-file error. The reason
        // has to survive into the error message or the user learns nothing.
        let err = parse_netscape("example.com\tFALSE\t/\tFALSE\t0\tname\ta\tb\n")
            .expect_err("a tab cannot round trip");
        assert!(err.to_string().contains("tab"), "{err}");
    }

    // -- Domain validation --------------------------------------------------

    #[test]
    fn a_bare_tld_is_refused() {
        // The single most damaging cookie to accept: this would be sent to
        // every site under the TLD.
        let err = parse_netscape("com\tFALSE\t/\tFALSE\t0\tsid\tv\n")
            .expect_err("a bare TLD must not be accepted");
        assert!(err.to_string().contains("single label"), "{err}");
    }

    #[test]
    fn localhost_is_allowed_despite_being_one_label() {
        let c = one("localhost\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
        assert_eq!(c.domain, "localhost");
    }

    #[test]
    fn underscored_and_hyphenated_domains_are_allowed() {
        one("my_app.example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
        one("a-b.example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
    }

    #[test]
    fn malformed_domains_are_refused() {
        for (domain, needle) in [
            ("", "empty"),
            ("example..com", "empty label"),
            ("exa mple.com", "whitespace"),
            ("https://example.com", "bare host"),
            ("-bad.example.com", "starting or ending"),
        ] {
            let cookie = Cookie {
                name: "n".into(),
                value: "v".into(),
                domain: domain.into(),
                path: "/".into(),
                expiration_date: None,
                session: true,
                host_only: true,
                http_only: false,
                secure: false,
                same_site: SameSite::Unspecified,
            };
            let err = cookie.validate().expect_err("should refuse");
            assert!(
                err.contains(needle),
                "{domain:?}: {err} should mention {needle:?}"
            );
        }
    }

    #[test]
    fn an_over_long_name_is_refused() {
        let cookie = Cookie {
            name: "n".repeat(MAX_COOKIE_NAME_BYTES + 1),
            value: "v".into(),
            domain: "example.com".into(),
            path: "/".into(),
            expiration_date: None,
            session: true,
            host_only: true,
            http_only: false,
            secure: false,
            same_site: SameSite::Unspecified,
        };
        assert!(cookie.validate().unwrap_err().contains("name is"));
    }

    // -- SameSite -----------------------------------------------------------

    #[test]
    fn same_site_maps_to_chromes_spelling() {
        // Not a mechanical rename: Chrome spells unrestricted as "None".
        assert_eq!(SameSite::NoRestriction.cdp(), Some("None"));
        assert_eq!(SameSite::Lax.cdp(), Some("Lax"));
        assert_eq!(SameSite::Strict.cdp(), Some("Strict"));
        assert_eq!(SameSite::Unspecified.cdp(), None);
    }

    #[test]
    fn same_site_reads_every_spelling_in_the_wild() {
        for (raw, want) in [
            ("lax", SameSite::Lax),
            ("LAX", SameSite::Lax),
            ("strict", SameSite::Strict),
            ("no_restriction", SameSite::NoRestriction),
            ("none", SameSite::NoRestriction),
            ("None", SameSite::NoRestriction),
            ("no-restriction", SameSite::NoRestriction),
        ] {
            assert_eq!(SameSite::parse_lenient(raw), want, "{raw}");
        }
    }

    #[test]
    fn an_unrecognised_same_site_falls_back_rather_than_failing() {
        // The attribute has a safe default, so refusing the whole cookie over
        // an unknown spelling would be the worse outcome.
        assert_eq!(SameSite::parse_lenient("nonsense"), SameSite::Unspecified);
    }

    #[test]
    fn no_restriction_without_secure_is_refused() {
        // Chrome rejects this pair outright, so catching it here turns a
        // silent no-op into a report line.
        let text = "example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n";
        let mut parsed = parse_netscape(text).expect("parses");
        parsed.cookies[0].same_site = SameSite::NoRestriction;
        let err = parsed.cookies[0].validate().expect_err("should refuse");
        assert!(err.contains("must also be secure"));
    }

    // -- JSON reading -------------------------------------------------------

    fn json_one(entries: &str) -> Cookie {
        let parsed = parse_json(&format!("[{entries}]")).expect("should parse");
        assert!(
            parsed.skipped.is_empty(),
            "unexpected: {:?}",
            parsed.skipped
        );
        parsed.cookies.into_iter().next().expect("one cookie")
    }

    #[test]
    fn reads_a_full_json_entry() {
        let c = json_one(
            r#"{"domain":".example.com","expirationDate":1735689600,"hostOnly":false,
                "httpOnly":true,"name":"sid","path":"/","sameSite":"no_restriction",
                "secure":true,"session":false,"value":"abc"}"#,
        );
        assert_eq!(c.domain, "example.com");
        assert!(!c.host_only);
        assert!(c.http_only && c.secure);
        assert_eq!(c.same_site, SameSite::NoRestriction);
        assert_eq!(c.expiration_date, Some(1_735_689_600));
        assert!(!c.session);
    }

    #[test]
    fn a_dotted_domain_implies_not_host_only_when_the_flag_is_absent() {
        let c = json_one(r#"{"domain":".example.com","name":"n","value":"v"}"#);
        assert!(!c.host_only);
        assert!(json_one(r#"{"domain":"example.com","name":"n","value":"v"}"#).host_only);
    }

    #[test]
    fn a_float_expiry_is_accepted() {
        // Some exporters write 1735689600.0; serde will not read that as an
        // integer without help.
        let c = json_one(
            r#"{"domain":"example.com","expirationDate":1735689600.0,"name":"n","value":"v"}"#,
        );
        assert_eq!(c.expiration_date, Some(1_735_689_600));
    }

    #[test]
    fn a_fractional_expiry_is_refused_rather_than_truncated() {
        // The only entry, so the refusal is the whole-file error. Downgrading
        // it to a session cookie instead would import something that dies at
        // the end of the session with nothing saying so.
        let err =
            parse_json(r#"[{"domain":"example.com","expirationDate":1.5,"name":"n","value":"v"}]"#)
                .expect_err("a fractional expiry must be refused");
        assert!(err.to_string().contains("whole number of seconds"), "{err}");
    }

    #[test]
    fn session_true_overrides_a_stray_expiry() {
        let c = json_one(
            r#"{"domain":"example.com","expirationDate":1735689600,"session":true,"name":"n","value":"v"}"#,
        );
        assert_eq!(c.expiration_date, None);
        assert!(c.session);
    }

    #[test]
    fn reads_a_wrapped_object_as_well_as_a_bare_array() {
        let parsed = parse_json(r#"{"cookies":[{"domain":"example.com","name":"n","value":"v"}]}"#)
            .expect("should parse");
        assert_eq!(parsed.cookies.len(), 1);
    }

    #[test]
    fn a_missing_secure_defaults_to_insecure_rather_than_failing() {
        let c = json_one(r#"{"domain":"example.com","name":"n","value":"v"}"#);
        assert!(!c.secure);
        assert!(!c.http_only);
        assert_eq!(c.path, "/");
    }

    // -- Format detection ---------------------------------------------------

    #[test]
    fn detection_is_by_shape_not_by_extension() {
        assert_eq!(
            CookieFormat::detect("[{\"name\":\"a\"}]"),
            CookieFormat::Json
        );
        assert_eq!(CookieFormat::detect("  \n ["), CookieFormat::Json);
        assert_eq!(
            CookieFormat::detect("#HttpOnly_.a.com\tTRUE\t/\tFALSE\t0\tn\tv\n"),
            CookieFormat::Netscape
        );
        assert_eq!(CookieFormat::detect("# comment\n"), CookieFormat::Netscape);
    }

    #[test]
    fn parse_dispatches_to_the_right_reader() {
        assert_eq!(
            parse("[{\"domain\":\"a.example.com\",\"name\":\"n\",\"value\":\"v\"}]")
                .unwrap()
                .cookies
                .len(),
            1
        );
        assert_eq!(
            parse("a.example.com\tFALSE\t/\tFALSE\t0\tn\tv\n")
                .unwrap()
                .cookies
                .len(),
            1
        );
    }

    // -- Round trips --------------------------------------------------------

    #[test]
    fn netscape_round_trips() {
        let original = one(TABBED);
        let text = to_netscape(std::slice::from_ref(&original));
        let again = one(&text);
        assert_eq!(original, again);

        let mut http_only_cookie = original.clone();
        http_only_cookie.http_only = true;
        let text_http_only = to_netscape(std::slice::from_ref(&http_only_cookie));
        assert!(text_http_only.contains("#HttpOnly_.example.com\t"));
        assert_eq!(one(&text_http_only), http_only_cookie);
    }

    #[test]
    fn a_session_cookie_writes_as_zero_and_reads_back_as_a_session() {
        let original = one("example.com\tFALSE\t/app\tFALSE\t0\tname\tvalue\n");
        assert!(original.session);
        let again = one(&to_netscape(std::slice::from_ref(&original)));
        assert!(again.session);
        assert_eq!(again, original);
    }

    #[test]
    fn json_round_trips() {
        let original = one(TABBED);
        // `to_json` already returns a complete array, so this must not go
        // through `json_one`, which wraps its argument again.
        let parsed = parse_json(&to_json(std::slice::from_ref(&original))).expect("round trip");
        assert!(parsed.skipped.is_empty());
        assert_eq!(parsed.cookies, vec![original]);
    }

    #[test]
    fn a_host_only_cookie_keeps_no_dot_through_a_netscape_round_trip() {
        // The dot and the flag must not be able to disagree.
        let original = one("example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
        let text = to_netscape(std::slice::from_ref(&original));
        // First record, after the two-line header and its blank line.
        let record = text.lines().nth(3).expect("a cookie record");
        // The first field is the domain: no leading dot, because host-only.
        assert_eq!(record.split('\t').next(), Some("example.com"));
        // And the flag column agrees with it.
        assert_eq!(record.split('\t').nth(1), Some("FALSE"));
        assert_eq!(one(&text), original);
    }

    #[test]
    fn cdp_domain_adds_a_dot_only_for_domain_cookies() {
        let mut c = one("example.com\tFALSE\t/\tFALSE\t0\tname\tvalue\n");
        assert_eq!(c.cdp_domain(), "example.com");
        c.host_only = false;
        assert_eq!(c.cdp_domain(), ".example.com");
    }

    #[test]
    fn origin_is_only_reported_for_host_only_cookies() {
        // A domain cookie covers subdomains with no single origin to name.
        let mut c = one("example.com\tFALSE\t/account\tTRUE\t0\tname\tvalue\n");
        assert_eq!(c.origin().as_deref(), Some("https://example.com/account"));
        c.host_only = false;
        assert_eq!(c.origin(), None);
    }

    // -- Whole-file failure -------------------------------------------------

    #[test]
    fn a_file_with_nothing_usable_is_an_error() {
        // Nearly always the wrong file entirely, and importing zero cookies
        // must not look like success.
        let err = parse_netscape("nothing here\nalso not\n").expect_err("should refuse");
        assert!(matches!(err, CookieError::NoCookiesRecognized { .. }));
        assert!(err.to_string().contains("expected 7 tab-separated fields"));
    }

    #[test]
    fn an_empty_json_array_is_an_error() {
        assert!(parse_json("[]").is_err());
    }

    #[test]
    fn the_import_limit_is_enforced_rather_than_ignored() {
        // A hostile multi-gigabyte upload must not exhaust memory during the
        // parse, before any of it is validated.
        let mut text = String::new();
        for i in 0..(MAX_COOKIES_PER_IMPORT + 5) {
            text.push_str(&format!("example.com\tFALSE\t/\tFALSE\t0\tn{i}\tv\n"));
        }
        let parsed = parse_netscape(&text).expect("parses");
        assert_eq!(parsed.cookies.len(), MAX_COOKIES_PER_IMPORT);
        assert_eq!(parsed.skipped.len(), 5);
        assert!(parsed.skipped[0].reason.contains("import limit"));
    }

    #[test]
    fn the_size_cap_is_reported_rather_than_enforced_by_panic() {
        assert!(check_size(MAX_COOKIE_FILE_BYTES).is_ok());
        assert!(check_size(MAX_COOKIE_FILE_BYTES + 1).is_err());
    }

    #[test]
    fn label_pairs_domain_and_name_for_a_list_row() {
        assert_eq!(one(TABBED).label(), "example.com · sid");
    }
}
