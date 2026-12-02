//! The control panel document.
//!
//! # Security boundary
//!
//! `GET /` serves only the static panel shell and the saved CSS skin — **never**
//! the API bearer token. Another local OS user or unauthenticated local process
//! connecting to the loopback port therefore receives zero credentials from `/`.
//!
//! To act against protected API routes, the panel either:
//! 1. Exchanges a single-use, 30-second bootstrap nonce (`#bootstrap=<nonce>`,
//!    minted by an already-authenticated native client via `POST /panel/bootstrap`)
//!    at `POST /panel/exchange` for an ephemeral in-memory session token, or
//! 2. Prompts the user to paste the contents of `<data_root>/api.token` into
//!    the tab's `sessionStorage`.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use hollow_core::Skin;

const TEMPLATE: &str = include_str!("panel.html");
const SKIN_MARKER: &str = "/*__HOLLOW_SKIN__*/";

/// Renders the panel shell for a given skin, with no embedded credentials.
pub fn render(skin: &Skin) -> Option<String> {
    if TEMPLATE.matches(SKIN_MARKER).count() != 1 {
        tracing::error!("refusing to render the panel: the skin marker moved");
        return None;
    }
    if skin.css_rule().contains(SKIN_MARKER) {
        tracing::error!("refusing to render the panel: a skin value collides with the marker");
        return None;
    }

    Some(TEMPLATE.replacen(SKIN_MARKER, &skin.css_rule(), 1))
}

/// Builds the response for the document with strict caching, framing, and CSP headers.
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
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'",
        ),
    );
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
    fn a_rendered_panel_carries_the_skin_and_no_embedded_token() {
        let skin = Skin {
            theme: Theme::Dark,
            accent: Accent::Rose,
            ..Default::default()
        };
        let out = render(&skin).unwrap();
        assert!(out.contains("--accent:#c4577a"));
        assert!(!out.contains(SKIN_MARKER));
        assert!(!out.contains("__HOLLOW_TOKEN__"));
        assert!(!out.contains("const TOKEN ="));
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
                        let out = render(&s).unwrap();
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
        let out = render(&s).unwrap();
        assert!(
            !out.contains("--bg:#f1f5f9"),
            "got {}",
            &out[..200.min(out.len())]
        );
    }

    #[test]
    fn the_document_never_uses_an_html_sink() {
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

    fn strip_comments(src: &str) -> String {
        let mut out = String::new();
        let mut rest = src;
        while let Some(start) = rest.find("<!--") {
            let end = rest[start..]
                .find("-->")
                .map(|i| i + 3)
                .unwrap_or(rest.len() - start);
            rest = &rest[start + end..];
        }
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
    fn the_template_carries_exactly_one_skin_marker_and_no_token_marker() {
        assert_eq!(TEMPLATE.matches(SKIN_MARKER).count(), 1);
        assert_eq!(TEMPLATE.matches("__HOLLOW_TOKEN__").count(), 0);
    }

    #[test]
    fn the_proxy_form_offers_only_valid_proxy_kinds() {
        assert!(TEMPLATE.contains(r#"<option value="http">http</option>"#));
        assert!(TEMPLATE.contains(r#"<option value="socks5">socks5</option>"#));
        assert!(!TEMPLATE.contains(r#"<option value="wire_guard">"#));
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
        assert!(h.contains_key(header::CONTENT_SECURITY_POLICY));
    }

    #[test]
    fn profile_and_proxy_deletes_require_confirmation_dialog() {
        assert!(TEMPLATE.contains(r#"<dialog id="confirm-dialog""#));
        assert!(TEMPLATE.contains("function confirmDestructive("));

        for (route, label) in [
            (
                r#"api("DELETE", "/profiles/""#,
                r#"confirmLabel: "Delete profile""#,
            ),
            (
                r#"api("DELETE", "/proxies/""#,
                r#"confirmLabel: "Delete proxy""#,
            ),
        ] {
            let delete_idx = TEMPLATE
                .find(route)
                .unwrap_or_else(|| panic!("missing delete call {route}"));
            let window = &TEMPLATE[delete_idx.saturating_sub(650)..delete_idx];
            assert!(
                window.contains("await confirmDestructive(") && window.contains(label),
                "delete call {route} must be gated by confirmDestructive with {label}"
            );
        }
    }

    #[test]
    fn the_lock_screen_leads_with_the_app_and_keeps_token_paste_as_advanced() {
        let gate_start = TEMPLATE
            .find(r#"<section id="auth-gate""#)
            .expect("auth gate");
        let gate_end = gate_start + TEMPLATE[gate_start..].find("</section>").expect("gate end");
        let gate = &TEMPLATE[gate_start..gate_end];
        let app_idx = gate
            .find("Open this panel from the Hollow app")
            .expect("app-first heading");
        let advanced_idx = gate
            .find(r#"<details class="advanced">"#)
            .expect("advanced disclosure");
        let form_idx = gate.find(r#"id="auth-form""#).expect("token form");
        assert!(
            app_idx < advanced_idx && advanced_idx < form_idx,
            "token paste must sit inside Advanced, after the app route"
        );
        assert!(
            TEMPLATE.contains("Remote lite"),
            "the panel labels its reduced scope"
        );
    }

    #[test]
    fn destructive_confirmation_never_falls_back_to_window_confirm() {
        assert!(!strip_comments(TEMPLATE).contains("window.confirm("));
    }

    #[test]
    fn profiles_show_folders_and_tags_and_save_them_only_when_changed() {
        assert!(
            TEMPLATE.contains(r#"id="profile-folder-filter""#),
            "folder filter"
        );
        assert!(
            TEMPLATE.contains("groupProfilesByFolder(profiles)"),
            "grouped by folder"
        );
        assert!(TEMPLATE.contains(r#"class: "badge tag""#), "tag badges");
        assert!(
            TEMPLATE.contains(r#"name: "folder""#) && TEMPLATE.contains(r#"name: "tags""#),
            "drawer fields"
        );
        assert!(
            TEMPLATE.contains("body.tags = nextTags")
                && TEMPLATE.contains("body.folder = nextFolder")
        );
        assert!(TEMPLATE.contains("if (nextFolder !== (p.folder || null))"));
    }

    #[test]
    fn proxies_panel_exposes_live_server_proxy_test() {
        assert!(
            TEMPLATE.contains(r#"api("POST", "/proxies/" + encodeURIComponent(p.id) + "/test")"#)
        );
    }
}
