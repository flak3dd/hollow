//! The control panel document.
//!
//! # Why this route does not need a token
//!
//! The panel is the one route the [`crate::auth`] middleware admits on the
//! `Host` check alone, because it is the only way a user can *get* the token:
//! it is served with the token already in its body. Asking someone to paste 64
//! characters of hex out of a file before the page does anything is how a
//! control panel ends up unused.
//!
//! So the trade is worth naming rather than glossing:
//!
//! * **What is given up.** A page that has reached this document can read the
//!   token. Same-origin policy is what makes that acceptable: another origin
//!   cannot read the body, because no CORS header is sent, and it cannot become
//!   this origin either, because the `Host` check rejects a rebound name before
//!   anything is served.
//! * **What is not given up.** The `Host` check. A page at `evil.com` that
//!   resolves to `127.0.0.1` gets a `403` and never sees this document. That is
//!   why the exemption is scoped to this one route rather than made general.
//! * **What this does not defend.** A script running *inside* the panel. The
//!   document is ours and is served with a `no-store`, so the practical exposure
//!   is a bug in this file, which is why it uses `textContent` throughout and
//!   never `innerHTML`, and why the only two substituted values are constrained
//!   at the point of substitution below. Malware as the user is unchanged - it
//!   could always read the token file.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use hollow_core::Skin;

/// The document, verbatim.
///
/// Two markers, each replaced exactly once. They appear once in the file and
/// [`render`] asserts that, so a stray copy fails a test rather than shipping.
const TEMPLATE: &str = include_str!("panel.html");

const SKIN_MARKER: &str = "/*__HOLLOW_SKIN__*/";
const TOKEN_MARKER: &str = "__HOLLOW_TOKEN__";

/// Renders the panel for a given skin and token.
///
/// Returns `None` rather than serving a partially substituted document if a
/// marker is missing or the token is not the shape this module expects. A
/// substituted-once-garbage document is worse than a `500`: it would be served
/// as `200 OK` and a user would be looking at a broken page wondering why.
pub fn render(skin: &Skin, token: &str) -> Option<String> {
    if !is_lower_hex(token) {
        // The token is interpolated into a JS string literal. It is generated
        // as hex today, so this is unreachable, and that is the point: the day
        // someone changes the token's alphabet, this route stops serving rather
        // than serving something that terminates the literal early.
        tracing::error!("refusing to render the panel: the token is not lower hex");
        return None;
    }
    if TEMPLATE.matches(SKIN_MARKER).count() != 1 || TEMPLATE.matches(TOKEN_MARKER).count() != 1 {
        tracing::error!("refusing to render the panel: a substitution marker moved");
        return None;
    }
    if skin.css_rule().contains(TOKEN_MARKER) || skin.css_rule().contains(SKIN_MARKER) {
        // A skin value is a fixed set of constants, so this is unreachable.
        // Asserted anyway: it is the failure that would turn a cosmetic
        // preference into a way to rewrite the document.
        tracing::error!("refusing to render the panel: a skin value collides with a marker");
        return None;
    }

    Some(
        TEMPLATE
            .replacen(SKIN_MARKER, &skin.css_rule(), 1)
            .replacen(TOKEN_MARKER, token, 1),
    )
}

/// True for a non-empty string of lower-case hex, which is what
/// [`crate::auth`] generates.
fn is_lower_hex(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Builds the response for the document.
///
/// Every header here is a consequence of the token being in the body:
/// `no-store` so it does not sit in a disk or shared cache, `nosniff` so a
/// `<script src>` on a hostile page cannot get the browser to run the document
/// as script, `no-referrer` so a URL a user pasted somewhere is not sent on, and
/// `x-frame-options` so the panel cannot be framed by a page that did manage to
/// reach it.
pub fn into_response(body: String) -> Response {
    let mut resp = Response::new(axum::body::Body::from(body));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    resp
}

pub fn error_response() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "the panel could not be rendered",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hollow_core::{Accent, Density, Radius, Theme};

    #[test]
    fn a_rendered_panel_carries_the_token_and_the_skin() {
        let skin = Skin {
            theme: Theme::Dark,
            accent: Accent::Rose,
            ..Default::default()
        };
        let out = render(&skin, "abc123").unwrap();
        assert!(out.contains("const TOKEN = \"abc123\";"));
        assert!(out.contains("--accent:#c4577a"));
        assert!(!out.contains(SKIN_MARKER));
        assert!(!out.contains(TOKEN_MARKER));
    }

    #[test]
    fn a_token_that_is_not_hex_is_refused() {
        // The one value that is interpolated as text rather than as CSS. A
        // token carrying a quote would close the string literal it sits in.
        for hostile in [
            "",
            "abc\";alert(1);//",
            "abc</script>",
            "ABCDEF",
            "abc-def",
            "ab c",
        ] {
            assert!(
                render(&Skin::default(), hostile).is_none(),
                "accepted {hostile:?}"
            );
        }
    }

    #[test]
    fn every_skin_renders_a_well_formed_document() {
        for &accent in &Accent::ALL {
            for &theme in &[Theme::Light, Theme::Dark, Theme::Auto] {
                for &radius in &[Radius::Sharp, Radius::Rounded, Radius::Pill] {
                    for &density in &[Density::Compact, Density::Comfortable] {
                        let s = Skin {
                            theme,
                            accent,
                            radius,
                            density,
                        };
                        let out = render(&s, "0123456789abcdef").unwrap();
                        // Exactly one substitution each, and the style block
                        // survived: the marker is inside <style>, so a failed
                        // substitution would leave the page unstyled.
                        assert_eq!(out.matches("const TOKEN = ").count(), 1);
                        assert!(out.contains("prefers-color-scheme") || theme != Theme::Auto);
                        assert!(out.contains("--accent:#"));
                    }
                }
            }
        }
    }

    #[test]
    fn a_dark_skin_does_not_pick_both_backgrounds() {
        let s = Skin {
            theme: Theme::Dark,
            ..Default::default()
        };
        let out = render(&s, "0123456789abcdef").unwrap();
        assert!(
            !out.contains("--bg:#f6f6f4"),
            "got {}",
            &out[..200.min(out.len())]
        );
    }

    #[test]
    fn the_document_never_uses_an_html_sink() {
        // The panel is served with the token in it. Any path from a stored value
        // to an HTML sink would exfiltrate it, and `textContent` is the only
        // thing that makes that structurally impossible.
        //
        // Comments are stripped first, because the file documents this rule and
        // a comment *has* to name the sinks to be useful. Scanning the prose
        // would mean the rule could never be explained in the place someone
        // would go looking for it.
        let code = strip_comments(TEMPLATE);
        for sink in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
            "createContextualFragment",
            "eval(",
            "new Function",
        ] {
            assert!(!code.contains(sink), "panel uses {sink}");
        }
    }

    /// Removes HTML comments and whole-line JS comments.
    ///
    /// Deliberately crude and deliberately only applied to this test: a real
    /// parser is not worth adding to the build to check a string, and the shapes
    /// removed here are the only two the template uses.
    fn strip_comments(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut rest = src;
        // HTML comments.
        while let Some(start) = rest.find("<!--") {
            let end = rest[start..]
                .find("-->")
                .map(|i| i + 3)
                .unwrap_or(rest.len() - start);
            rest = &rest[start + end..];
        }
        // Whole-line `//` comments, which is the only form the script uses.
        for line in rest.lines() {
            let t = line.trim_start();
            if !t.starts_with("//") {
                out.push_str(line);
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn the_template_carries_exactly_one_of_each_marker() {
        assert_eq!(TEMPLATE.matches(SKIN_MARKER).count(), 1);
        assert_eq!(TEMPLATE.matches(TOKEN_MARKER).count(), 1);
    }

    #[test]
    fn the_proxy_form_offers_only_valid_proxy_kinds() {
        assert!(TEMPLATE.contains(r#"<option value="http">http</option>"#));
        assert!(TEMPLATE.contains(r#"<option value="socks5">socks5</option>"#));
        assert!(TEMPLATE.contains(r#"<option value="wire_guard">wire_guard</option>"#));
        assert!(!TEMPLATE.contains(r#"<option value="https">"#));
    }

    #[test]
    fn the_response_is_not_cacheable_or_framable() {
        let resp = into_response("<!doctype html>".into());
        let h = resp.headers();
        assert_eq!(h[header::CACHE_CONTROL], "no-store");
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(h[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(h[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(h["x-frame-options"], "DENY");
    }
}
