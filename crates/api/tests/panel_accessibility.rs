//! Accessibility checks on the served control panel template.
//!
//! These read `src/panel.html` directly so they need no server.

const PANEL: &str = include_str!("../src/panel.html");

/// Every `<tag ...>` opening tag in the template, as the text between `<` and `>`.
fn opening_tags<'a>(html: &'a str, tag: &str) -> Vec<&'a str> {
    let needle = format!("<{tag}");
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find(&needle) {
        let after = &rest[start + needle.len()..];
        // Only whole tag names (`<input ` not `<inputs`).
        if after.starts_with(|c: char| c.is_whitespace() || c == '>') {
            let end = after.find('>').expect("unterminated tag");
            out.push(&after[..end]);
            rest = &after[end..];
        } else {
            rest = after;
        }
    }
    out
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

#[test]
fn every_form_control_has_a_label() {
    let mut controls = Vec::new();
    for t in ["input", "select", "textarea"] {
        controls.extend(opening_tags(PANEL, t));
    }
    assert!(
        controls.len() >= 14,
        "expected the panel's form controls, found {}",
        controls.len()
    );
    let mut missing = Vec::new();
    for c in controls {
        if attr(c, "type") == Some("hidden") || attr(c, "aria-label").is_some() {
            continue;
        }
        let labelled =
            attr(c, "id").is_some_and(|id| PANEL.contains(&format!("<label for=\"{id}\"")));
        if !labelled {
            missing.push(c.trim().to_string());
        }
    }
    assert!(
        missing.is_empty(),
        "form controls without a <label for> or aria-label: {missing:#?}"
    );
}

#[test]
fn status_messages_are_announced() {
    let statuses: Vec<_> = opening_tags(PANEL, "p")
        .into_iter()
        .filter(|t| attr(t, "class").is_some_and(|c| c.split(' ').any(|x| x == "status")))
        .collect();
    assert!(statuses.len() >= 5, "expected the panel's status lines");
    for s in statuses {
        assert_eq!(
            attr(s, "aria-live"),
            Some("polite"),
            "status line not announced: {s}"
        );
        assert_eq!(
            attr(s, "role"),
            Some("status"),
            "status line lacks role=status: {s}"
        );
    }
}

#[test]
fn lists_have_loading_empty_and_error_states() {
    assert!(PANEL.contains(r#"<div id="profiles"><p class="empty">Loading&hellip;</p></div>"#));
    assert!(PANEL.contains(r#"<div id="proxies"><p class="empty">Loading&hellip;</p></div>"#));
    assert!(PANEL.contains("No profiles yet."));
    assert!(PANEL.contains("No proxies yet."));
    assert!(PANEL.contains("function renderLoadError("));
    assert!(PANEL.contains(r#"renderLoadError("profiles""#));
    assert!(PANEL.contains(r#"renderLoadError("proxies""#));
}

#[test]
fn sign_in_uses_plain_words() {
    assert!(!PANEL.contains("Paste bearer token"));
    // The lock screen leads with the app route; token paste stays, in plain words.
    assert!(PANEL.contains("Open this panel from the Hollow app"));
    assert!(PANEL.contains("Advanced: unlock with the API token"));
}

/// Controls the script builds (`el("select", {...})`) never reach the static
/// check above, and the Configure drawer's selects shipped unlabelled.
#[test]
fn every_script_built_control_has_an_aria_label() {
    let mut missing = Vec::new();
    for tag in ["input", "select", "textarea"] {
        let needle = format!("el(\"{tag}\", {{");
        let mut rest = PANEL;
        while let Some(start) = rest.find(&needle) {
            let after = &rest[start + needle.len()..];
            let end = after.find('}').expect("unterminated props");
            let props = &after[..end];
            if !props.contains("\"aria-label\"") {
                missing.push(format!("{tag}: {{{}}}", props.trim()));
            }
            rest = &after[end..];
        }
    }
    assert!(
        missing.is_empty(),
        "script-built controls without an aria-label: {missing:#?}"
    );
}

/// The vault, token and schedule screens exist, and secrets only ever go
/// one way: into a password field and out in a request body.
#[test]
fn management_screens_keep_secrets_write_only() {
    for id in ["sec-vault", "sec-tokens", "sec-schedules"] {
        assert!(PANEL.contains(&format!("<section id=\"{id}\"")), "{id}");
    }
    for field in ["vault-password", "vault-totp", "vault-token"] {
        let tag = opening_tags(PANEL, "input")
            .into_iter()
            .find(|t| attr(t, "id") == Some(field))
            .unwrap_or_else(|| panic!("{field} missing"));
        assert_eq!(
            attr(tag, "type"),
            Some("password"),
            "{field} must be masked"
        );
    }
    let render = &PANEL[PANEL.find("function renderVault(").unwrap()..];
    let render = &render[..render.find("\n}\n").unwrap()];
    for leak in [".password", ".totp_secret", ".api_token", ".username"] {
        assert!(!render.contains(leak), "renderVault reads {leak}");
    }
    // The freshly minted token is masked, never rendered as text.
    let minted = opening_tags(PANEL, "input")
        .into_iter()
        .find(|t| attr(t, "id") == Some("token-minted-value"))
        .unwrap();
    assert_eq!(attr(minted, "type"), Some("password"));
}
