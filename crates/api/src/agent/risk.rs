//! Upload sandbox containment and `SinkReversibility × Taint` risk classification.

use super::decision::Decision;
use hollow_cdp::PageSnapshot;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkRiskTier {
    ReadSilent,
    LocalReversible,
    HighStakesCommit,
}

/// Enforces that `upload_file` paths resolve strictly inside `<data_root>/task-uploads/`
/// so prompt injection on an untrusted page can never attach arbitrary host files (`~/.ssh/*`).
pub fn validate_sandboxed_upload_paths(
    sandbox_dir: &Path,
    files: &[String],
) -> Result<Vec<String>, String> {
    if files.is_empty() {
        return Err("upload_file requires at least one file".into());
    }
    std::fs::create_dir_all(sandbox_dir)
        .map_err(|e| format!("could not initialize upload sandbox: {e}"))?;
    let canon_root = sandbox_dir
        .canonicalize()
        .map_err(|e| format!("could not canonicalize upload sandbox: {e}"))?;
    let mut resolved = Vec::with_capacity(files.len());
    for raw in files {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("upload_file path must not be empty".into());
        }
        let candidate = Path::new(trimmed);
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            canon_root.join(candidate)
        };
        let canon_file = joined.canonicalize().map_err(|_| {
            format!(
                "upload_file refused {trimmed:?}: file must exist inside the profile's task-uploads sandbox"
            )
        })?;
        if !canon_file.starts_with(&canon_root) {
            return Err(format!(
                "upload_file refused {trimmed:?}: path escapes the task-uploads sandbox"
            ));
        }
        if !canon_file.is_file() {
            return Err(format!(
                "upload_file refused {trimmed:?}: not a regular file"
            ));
        }
        resolved.push(canon_file.to_string_lossy().to_string());
    }
    Ok(resolved)
}

const HIGH_STAKES_SINK_PHRASES: &[&str] = &[
    "pay now",
    "confirm payment",
    "place order",
    "complete purchase",
    "buy now",
    "wire transfer",
    "send money",
    "delete account",
    "delete repository",
    "permanently delete",
    "destroy",
    "revoke key",
];

/// Classifies a [`Decision`] along `SinkReversibility × Taint` (`#10` Graduated Autonomy).
pub fn classify_sink_risk(
    decision: &Decision,
    page: &PageSnapshot,
    taint_active: bool,
) -> SinkRiskTier {
    match decision {
        Decision::UploadFile { .. } | Decision::RequestAutofill { .. } => {
            SinkRiskTier::HighStakesCommit
        }
        Decision::Navigate { url, .. } | Decision::NewTab { url: Some(url), .. } => {
            if taint_active {
                let cur_host = extract_host_lower(&page.url);
                let next_host = extract_host_lower(url);
                if cur_host.is_some() && next_host.is_some() && cur_host != next_host {
                    return SinkRiskTier::HighStakesCommit;
                }
            }
            SinkRiskTier::ReadSilent
        }
        Decision::Click { reference, .. }
        | Decision::Press {
            reference: Some(reference),
            ..
        } => {
            if let Some(el) = page.elements.iter().find(|r| r.id == *reference) {
                let hay = format!(
                    "{} {}",
                    el.name.to_ascii_lowercase(),
                    el.value.as_deref().unwrap_or("").to_ascii_lowercase()
                );
                if HIGH_STAKES_SINK_PHRASES.iter().any(|p| hay.contains(p)) {
                    return SinkRiskTier::HighStakesCommit;
                }
            }
            SinkRiskTier::LocalReversible
        }
        Decision::Fill { .. }
        | Decision::Press { .. }
        | Decision::Select { .. }
        | Decision::Toggle { .. }
        | Decision::CloseTab { .. }
        | Decision::HandleDialog { .. }
        | Decision::InvokePlaybook { .. } => SinkRiskTier::LocalReversible,
        Decision::Extract { expression, .. }
            if crate::workflow::touches_sensitive_storage(expression) =>
        {
            SinkRiskTier::HighStakesCommit
        }
        Decision::StageFills { .. }
        | Decision::Hover { .. }
        | Decision::Scroll { .. }
        | Decision::Wait { .. }
        | Decision::SwitchTab { .. }
        | Decision::NewTab { url: None, .. }
        | Decision::UpdateWorkspace { .. }
        | Decision::Extract { .. }
        | Decision::Read { .. }
        | Decision::Screenshot { .. }
        | Decision::RequestHuman { .. }
        | Decision::Done { .. }
        | Decision::Fail { .. } => SinkRiskTier::ReadSilent,
    }
}

pub(crate) fn extract_host_lower(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_scheme = if let Some(idx) = trimmed.find("://") {
        let scheme = &trimmed[..idx];
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        &trimmed[idx + 3..]
    } else {
        trimmed
    };
    let authority = after_scheme
        .split(&['/', '?', '#'][..])
        .next()
        .unwrap_or("")
        .trim();
    if authority.is_empty() {
        return None;
    }
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    let normalized = host.trim_end_matches('.').to_ascii_lowercase();
    let normalized = normalized
        .strip_prefix("www.")
        .unwrap_or(&normalized)
        .to_string();
    (!normalized.is_empty()).then_some(normalized)
}
