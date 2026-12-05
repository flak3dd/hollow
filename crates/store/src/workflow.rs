//! Operator-facing activity log storage (`agent_activity`).

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::StoreError;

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
