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
        // A label counts however its attributes are ordered - a wrapping
        // `<label class=... for="id">` labels its control just as well as
        // the minimal `<label for="id">`.
        let labelled = attr(c, "id").is_some_and(|id| {
            let needle = format!("for=\"{id}\"");
            opening_tags(PANEL, "label")
                .iter()
                .any(|l| l.contains(&needle))
        });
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

#[test]
fn advanced_hardware_and_webgl_controls_are_editable() {
    for id in [
        "stage1-webgl-vendor",
        "stage1-webgl-renderer",
        "stage1-ua",
        "stage1-cpu",
        "stage1-ram",
        "stage1-screen-w",
        "stage1-screen-h",
        "stage1-canvas-noise",
        "stage1-audio-noise",
        "stage1-rects-noise",
        "stage1-media-spoof",
        "stage1-hide-automation",
        "stage1-headless",
    ] {
        assert!(
            PANEL.contains(&format!("id=\"{id}\"")),
            "expected editable advanced hardware/WebGL control #{id} in panel.html"
        );
    }
}

#[test]
fn task_recipes_popover_and_catalog_are_present() {
    for needle in [
        "id=\"btn-toggle-recipes\"",
        "id=\"tray-recipes\"",
        "id=\"recipe-search-input\"",
        "id=\"composer-placeholders\"",
        "id=\"activity-result-box\"",
        "id=\"edit-task-btn\"",
        "id=\"rerun-task-btn\"",
        "const TASK_RECIPE_FAMILIES =",
        "const TASK_RECIPES =",
        "id: \"buy-cart-checkout\"",
        "id: \"gather-page-links-brief\"",
    ] {
        assert!(
            PANEL.contains(needle),
            "expected Task Recipes element {needle} in panel.html"
        );
    }
}
