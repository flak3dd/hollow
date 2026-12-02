//! Recipes, activity log, and cross-process task commands for the agent
//! workflow surface.
//!
//! These tables are additive (migration v11). They are the durable control
//! channel between `hollow-api` and `hollow-mcp` when a task lives in one
//! process and a cancel/resume/pause arrives in the other.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{now_rfc3339, StoreError};

/// A saved task recipe, with optional `{{variable}}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredRecipe {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub variables_json: String,
    pub guardrails_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// One row in the operator-facing activity log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredActivity {
    pub id: String,
    pub source: String,
    pub profile_id: Option<String>,
    pub task_id: Option<String>,
    pub action: String,
    pub page: Option<String>,
    pub detail: Option<String>,
    pub created_at: String,
}

/// A command written by any process for the process that owns a live task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTaskCommand {
    pub id: String,
    pub task_id: String,
    pub command: String,
    pub payload_json: Option<String>,
    pub created_at: String,
    pub consumed_at: Option<String>,
}

pub struct RecipeStore<'a> {
    conn: &'a Connection,
}

impl<'a> RecipeStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn upsert(&self, row: &StoredRecipe) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO agent_recipes (
                id, name, prompt, variables_json, guardrails_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                prompt = excluded.prompt,
                variables_json = excluded.variables_json,
                guardrails_json = excluded.guardrails_json,
                updated_at = excluded.updated_at",
            params![
                row.id,
                row.name,
                row.prompt,
                row.variables_json,
                row.guardrails_json,
                row.created_at,
                row.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<StoredRecipe>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, name, prompt, variables_json, guardrails_json, created_at, updated_at
                 FROM agent_recipes WHERE id = ?1",
                [id],
                Self::map_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<StoredRecipe>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, prompt, variables_json, guardrails_json, created_at, updated_at
             FROM agent_recipes ORDER BY name COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], Self::map_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete(&self, id: &str) -> Result<bool, StoreError> {
        let n = self
            .conn
            .execute("DELETE FROM agent_recipes WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredRecipe> {
        Ok(StoredRecipe {
            id: r.get(0)?,
            name: r.get(1)?,
            prompt: r.get(2)?,
            variables_json: r.get(3)?,
            guardrails_json: r.get(4)?,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
        })
    }
}

pub struct ActivityStore<'a> {
    conn: &'a Connection,
}

impl<'a> ActivityStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn insert(&self, row: &StoredActivity) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO agent_activity (
                id, source, profile_id, task_id, action, page, detail, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                row.id,
                row.source,
                row.profile_id,
                row.task_id,
                row.action,
                row.page,
                row.detail,
                row.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list(
        &self,
        limit: usize,
        source: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<Vec<StoredActivity>, StoreError> {
        let limit = limit.clamp(1, 1000) as i64;
        let mut sql = String::from(
            "SELECT id, source, profile_id, task_id, action, page, detail, created_at
             FROM agent_activity WHERE 1=1",
        );
        if source.is_some() {
            sql.push_str(" AND source = ?");
        }
        if profile_id.is_some() {
            sql.push_str(" AND profile_id = ?");
        }
        sql.push_str(" ORDER BY created_at DESC LIMIT ?");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut idx = 1;
        if let Some(s) = source {
            stmt.raw_bind_parameter(idx, s)?;
            idx += 1;
        }
        if let Some(p) = profile_id {
            stmt.raw_bind_parameter(idx, p)?;
            idx += 1;
        }
        stmt.raw_bind_parameter(idx, limit)?;
        let mut rows = stmt.raw_query();
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(StoredActivity {
                id: r.get(0)?,
                source: r.get(1)?,
                profile_id: r.get(2)?,
                task_id: r.get(3)?,
                action: r.get(4)?,
                page: r.get(5)?,
                detail: r.get(6)?,
                created_at: r.get(7)?,
            });
        }
        Ok(out)
    }
}

pub struct TaskCommandStore<'a> {
    conn: &'a Connection,
}

impl<'a> TaskCommandStore<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn enqueue(
        &self,
        task_id: &str,
        command: &str,
        payload_json: Option<&str>,
    ) -> Result<StoredTaskCommand, StoreError> {
        let id = uuid::Uuid::new_v4().to_string();
        let created = now_rfc3339();
        self.conn.execute(
            "INSERT INTO task_commands (id, task_id, command, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, task_id, command, payload_json, created],
        )?;
        Ok(StoredTaskCommand {
            id,
            task_id: task_id.to_string(),
            command: command.to_string(),
            payload_json: payload_json.map(str::to_string),
            created_at: created,
            consumed_at: None,
        })
    }

    /// Unconsumed commands for one task, oldest first, marked consumed.
    pub fn take_pending(&self, task_id: &str) -> Result<Vec<StoredTaskCommand>, StoreError> {
        let now = now_rfc3339();
        let mut stmt = self.conn.prepare(
            "SELECT id, task_id, command, payload_json, created_at
             FROM task_commands
             WHERE task_id = ?1 AND consumed_at IS NULL
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([task_id], |r| {
            Ok(StoredTaskCommand {
                id: r.get(0)?,
                task_id: r.get(1)?,
                command: r.get(2)?,
                payload_json: r.get(3)?,
                created_at: r.get(4)?,
                consumed_at: None,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        if !out.is_empty() {
            let ids: Vec<String> = out.iter().map(|c| c.id.clone()).collect();
            for id in &ids {
                self.conn.execute(
                    "UPDATE task_commands SET consumed_at = ?1 WHERE id = ?2",
                    params![now, id],
                )?;
            }
            for c in &mut out {
                c.consumed_at = Some(now.clone());
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open, MasterKey, SecretBox};

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("hollow-wf-{tag}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn conn() -> (TempDir, rusqlite::Connection) {
        let dir = TempDir::new("store");
        let secrets = SecretBox::new(&MasterKey::from_bytes([7u8; 32]));
        let c = open(&dir.0.join("hollow.db"), &secrets).unwrap();
        (dir, c)
    }

    #[test]
    fn recipes_round_trip() {
        let (_dir, c) = conn();
        let store = RecipeStore::new(&c);
        let now = now_rfc3339();
        store
            .upsert(&StoredRecipe {
                id: "r1".into(),
                name: "Verify egress".into(),
                prompt: "Open {{url}} and report the country.".into(),
                variables_json: r#"["url"]"#.into(),
                guardrails_json: None,
                created_at: now.clone(),
                updated_at: now,
            })
            .unwrap();
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Verify egress");
        assert!(store.delete("r1").unwrap());
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn commands_are_taken_once() {
        let (_dir, c) = conn();
        let store = TaskCommandStore::new(&c);
        store.enqueue("t1", "cancel", None).unwrap();
        store
            .enqueue("t1", "message", Some(r#"{"text":"wait"}"#))
            .unwrap();
        let first = store.take_pending("t1").unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].command, "cancel");
        assert!(store.take_pending("t1").unwrap().is_empty());
    }
}
