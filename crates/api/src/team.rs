//! Local team roster and launch audit for a Hollow node.
//!
//! When `team.json` is absent, Hollow behaves as a single-operator install.
//! When it exists, `X-Hollow-Operator` names who launched a profile. An
//! `operator` may launch and inspect. Deleting a profile or exporting an
//! archive stays with an `owner`. The root token with no header is treated as
//! the owner at the keyboard.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::service::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    Owner,
    Operator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub name: String,
    pub role: TeamRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TeamFile {
    pub operators: Vec<TeamMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchAuditRow {
    pub at: String,
    pub profile_id: String,
    pub profile_name: String,
    pub operator: String,
}

fn team_path(root: &Path) -> PathBuf {
    root.join("team.json")
}

fn audit_path(root: &Path) -> PathBuf {
    root.join("launch-audit.jsonl")
}

pub fn load(root: &Path) -> Result<Option<TeamFile>, ApiError> {
    let path = team_path(root);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| ApiError::Internal(format!("reading team.json: {e}")))?;
    let file: TeamFile = serde_json::from_str(&raw)
        .map_err(|e| ApiError::BadRequest(format!("team.json is not valid: {e}")))?;
    Ok(Some(file))
}

pub fn save(root: &Path, file: &TeamFile) -> Result<(), ApiError> {
    validate(file)?;
    std::fs::create_dir_all(root)
        .map_err(|e| ApiError::Internal(format!("creating data root: {e}")))?;
    let raw = serde_json::to_vec_pretty(file)
        .map_err(|e| ApiError::Internal(format!("encoding team.json: {e}")))?;
    let path = team_path(root);
    std::fs::write(&path, raw)
        .map_err(|e| ApiError::Internal(format!("writing team.json: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn validate(file: &TeamFile) -> Result<(), ApiError> {
    if file.operators.is_empty() {
        return Err(ApiError::BadRequest(
            "a team needs at least one owner".into(),
        ));
    }
    if !file.operators.iter().any(|m| m.role == TeamRole::Owner) {
        return Err(ApiError::BadRequest(
            "a team needs at least one owner".into(),
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for member in &file.operators {
        let name = member.name.trim();
        if name.is_empty() || name.len() > 64 || name.contains(['\n', '\r', '\0', ',']) {
            return Err(ApiError::BadRequest(format!(
                "operator name {name:?} is empty or too long"
            )));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(ApiError::BadRequest(format!(
                "operator {name:?} is listed twice"
            )));
        }
    }
    Ok(())
}

/// Operators cannot delete profiles or export archives. Missing team file, or
/// a request with no operator header, is the owner at this machine.
pub fn authorize_destructive(root: &Path, operator: Option<&str>) -> Result<(), ApiError> {
    let Some(team) = load(root)? else {
        return Ok(());
    };
    let Some(name) = operator.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    match team
        .operators
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
    {
        Some(member) if member.role == TeamRole::Owner => Ok(()),
        Some(_) => Err(ApiError::Conflict {
            message: format!("{name} is an operator and cannot delete profiles or export archives"),
            detail: None,
        }),
        None => Err(ApiError::BadRequest(format!(
            "{name} is not on this node's team"
        ))),
    }
}

pub fn check_operator(root: &Path, operator: Option<&str>) -> Result<String, ApiError> {
    let name = operator
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("owner");
    if let Some(team) = load(root)? {
        if !team
            .operators
            .iter()
            .any(|m| m.name.eq_ignore_ascii_case(name))
            && name != "owner"
        {
            return Err(ApiError::BadRequest(format!(
                "{name} is not on this node's team"
            )));
        }
    }
    Ok(name.to_string())
}

pub fn record_launch(
    root: &Path,
    profile_id: &str,
    profile_name: &str,
    operator: Option<&str>,
) -> Result<(), ApiError> {
    let name = check_operator(root, operator)?;
    let row = LaunchAuditRow {
        at: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| "unknown".into()),
        profile_id: profile_id.to_string(),
        profile_name: profile_name.to_string(),
        operator: name,
    };
    let line = serde_json::to_string(&row)
        .map_err(|e| ApiError::Internal(format!("encoding launch audit: {e}")))?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(audit_path(root))
        .map_err(|e| ApiError::Internal(format!("opening launch audit: {e}")))?;
    writeln!(file, "{line}")
        .map_err(|e| ApiError::Internal(format!("writing launch audit: {e}")))?;
    Ok(())
}

pub fn recent_launches(root: &Path, limit: usize) -> Result<Vec<LaunchAuditRow>, ApiError> {
    let path = audit_path(root);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| ApiError::Internal(format!("reading launch audit: {e}")))?;
    let mut rows: Vec<LaunchAuditRow> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    if rows.len() > limit {
        rows = rows.split_off(rows.len() - limit);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operators_cannot_export_and_unknown_names_are_refused() {
        let root = std::env::temp_dir().join(format!("hollow-team-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        save(
            &root,
            &TeamFile {
                operators: vec![
                    TeamMember {
                        name: "Ada".into(),
                        role: TeamRole::Owner,
                    },
                    TeamMember {
                        name: "Bea".into(),
                        role: TeamRole::Operator,
                    },
                ],
            },
        )
        .unwrap();
        assert!(authorize_destructive(&root, None).is_ok());
        assert!(authorize_destructive(&root, Some("Ada")).is_ok());
        assert!(authorize_destructive(&root, Some("Bea")).is_err());
        assert!(authorize_destructive(&root, Some("Cara")).is_err());
        record_launch(&root, "id", "Store", Some("Bea")).unwrap();
        let rows = recent_launches(&root, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].operator, "Bea");
        let _ = std::fs::remove_dir_all(&root);
    }
}
