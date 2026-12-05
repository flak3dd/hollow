//! `@tab` and `@vault` prompt mention expansion and persona context rendering
//! for harness runs — strictly preserving opaque `{{secret:alias.field}}` handles
//! so plaintext credentials never enter prompts, ACP frames, or `.grok/` files.

use crate::launch::Launcher;
use crate::service::Service;
use hollow_core::ProfileId;

/// Extracts `@vault:<alias>` mentions from a task prompt (aliases only).
pub fn extract_vault_mentions(task: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in task.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| {
            matches!(c, ',' | '.' | ';' | ')' | '(' | '[' | ']' | '"' | '\'')
        });
        if let Some(alias) = cleaned
            .strip_prefix("@vault:")
            .or_else(|| cleaned.strip_prefix("@Vault:"))
        {
            let trimmed = alias.trim();
            if !trimmed.is_empty() && !out.iter().any(|e: &String| e.eq_ignore_ascii_case(trimmed))
            {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

/// Extracts 1-based `@Tab1`..`@Tab16` indices and `@tab:<query>` substrings from a prompt.
pub fn extract_tab_mentions(task: &str) -> (Vec<usize>, Vec<String>) {
    let mut indices = Vec::new();
    let mut queries = Vec::new();
    for raw in task.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| {
            matches!(c, ',' | '.' | ';' | ')' | '(' | '[' | ']' | '"' | '\'')
        });
        let lower = cleaned.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("@tab:") {
            if !rest.is_empty() && !queries.contains(&rest.to_string()) {
                queries.push(rest.to_string());
            }
        } else if let Some(num_str) = lower.strip_prefix("@tab") {
            if let Ok(idx) = num_str.parse::<usize>() {
                if (1..=16).contains(&idx) && !indices.contains(&idx) {
                    indices.push(idx);
                }
            }
        }
    }
    (indices, queries)
}

/// Expands `@tab` and `@vault` references into safe, secret-free context notes
/// appended to the prompt handed to the harness driver.
pub async fn expand_mentions(
    service: &Service,
    launcher: &Launcher,
    profile_id: ProfileId,
    prompt: &str,
    selected_text: Option<&str>,
    pinned_locator: Option<&str>,
    scope_selector: Option<&str>,
) -> String {
    let mut sections: Vec<String> = vec![prompt.trim().to_string()];

    if let Some(sel) = selected_text.map(str::trim).filter(|s| !s.is_empty()) {
        sections.push(format!("Selected page text:\n\"\"\"\n{sel}\n\"\"\""));
    }
    if let Some(pin) = pinned_locator.map(str::trim).filter(|s| !s.is_empty()) {
        sections.push(format!("Operator-pinned element locator: {pin}"));
    }
    if let Some(scope) = scope_selector.map(str::trim).filter(|s| !s.is_empty()) {
        sections.push(format!("Scope observation to CSS selector: {scope}"));
    }

    let vault_aliases = extract_vault_mentions(prompt);
    if !vault_aliases.is_empty() {
        if let Ok(secrets) = service.list_vault_secrets().await {
            let mut lines = Vec::new();
            for alias in &vault_aliases {
                if let Some(sec) = secrets.iter().find(|s| {
                    s.alias.eq_ignore_ascii_case(alias)
                        && s.profile_id.is_none_or(|pid| pid == profile_id)
                }) {
                    let mut handles = vec![
                        format!("{{{{secret:{}.username}}}}", sec.alias),
                        format!("{{{{secret:{}.password}}}}", sec.alias),
                    ];
                    if sec.has_totp {
                        handles.push(format!("{{{{secret:{}.totp}}}}", sec.alias));
                    }
                    lines.push(format!(
                        "- @vault:{} (origin {}): pass opaque handle(s) {} directly to session_act fill — never request plaintext.",
                        sec.alias,
                        sec.primary_origin,
                        handles.join(", ")
                    ));
                }
            }
            if !lines.is_empty() {
                sections.push(format!("Referenced Vault Handles:\n{}", lines.join("\n")));
            }
        }
    }

    let (tab_indices, tab_queries) = extract_tab_mentions(prompt);
    if !tab_indices.is_empty() || !tab_queries.is_empty() {
        if let Some(port) = launcher.debug_port(&profile_id).await {
            if let Ok(tabs) = hollow_cdp::list_tabs_on_port(port).await {
                let mut tab_lines = Vec::new();
                for (zero_idx, tab) in tabs.iter().enumerate() {
                    let one_idx = zero_idx + 1;
                    let matched_idx = tab_indices.contains(&one_idx);
                    let hay = format!(
                        "{} {}",
                        tab.title.to_ascii_lowercase(),
                        tab.url.to_ascii_lowercase()
                    );
                    let matched_q = tab_queries.iter().any(|q| hay.contains(q));
                    if matched_idx || matched_q {
                        tab_lines.push(format!(
                            "- @Tab{one_idx} (target_id={}): {} — {}",
                            tab.id, tab.title, tab.url
                        ));
                    }
                }
                if !tab_lines.is_empty() {
                    sections.push(format!("Referenced Open Tabs:\n{}", tab_lines.join("\n")));
                }
            }
        }
    }

    sections.join("\n\n")
}

/// Renders the per-profile `AGENTS.md` instructions written inside
/// `profiles/<profile_id>/grok_workspace/AGENTS.md`.
pub fn render_workspace_agents_md(
    profile_name: &str,
    expected_country: Option<&str>,
    timezone: Option<&str>,
    language: Option<&str>,
) -> String {
    let mut ctx = format!("# Hollow Browser Profile Workspace — {profile_name}\n\n");
    ctx.push_str(
        "You are operating inside an isolated Hollow browser profile via the `hollow` MCP server.\n\n\
         ## Mandatory Operating Rules\n\
         1. Drive the browser strictly through `hollow` MCP tools (`session_observe`, `session_act`, `session_tabs`, `session_watch_network`, `session_read_network`, `session_downloads`, `list_vault_secrets`, `request_autofill`, `request_human`, `replay_trace`, `propose_playbook_heal`, `profile_coherence_audit`).\n\
         2. Do NOT attempt host shell execution, external curl/fetch calls, or reading files outside this workspace. All network activity must stay inside the profile's browser session.\n\
         3. Prefer `session_observe` with `compact_delta = true` after the initial page snapshot to conserve context tokens, and only request `include_som = true` when visual layout coordinates are needed.\n\
         4. For site credentials, pass opaque `{{secret:<alias>.<field>}}` handles to `session_act` (`fill`) or call `request_autofill` for payment/identity frames. Never ask for or echo raw passwords.\n\
         5. If repairing a broken playbook selector, submit repairs via `propose_playbook_heal` rather than editing `skills/*/SKILL.md`.\n\
         6. If `session_observe` returns a non-null `challenge` (Cloudflare Turnstile, reCAPTCHA, hCaptcha, 3D Secure, or 2FA/OTP) or any form is gated by a CAPTCHA or email/SMS verification code, NEVER attempt to click, wait out, or inspect the challenge widget via DOM/JS (probing CAPTCHA widgets is disabled and triggers upstream 403 policy refusals). Immediately call `request_human` so the operator can complete verification in the open browser window and click Resume.\n\n",
    );
    ctx.push_str("## Profile Identity Context\n");
    ctx.push_str(&format!("- Profile name: `{profile_name}`\n"));
    if let Some(c) = expected_country.filter(|s| !s.trim().is_empty()) {
        ctx.push_str(&format!("- Expected exit country: `{c}`\n"));
    }
    if let Some(tz) = timezone.filter(|s| !s.trim().is_empty()) {
        ctx.push_str(&format!("- Timezone: `{tz}`\n"));
    }
    if let Some(lang) = language.filter(|s| !s.trim().is_empty()) {
        ctx.push_str(&format!("- Language: `{lang}`\n"));
    }
    ctx
}
