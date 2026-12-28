use crate::error::Result;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{path::Path, sync::Mutex};

/// Local application data: JSON documents grouped by kind, plus an append-only
/// audit log. Virtual disks are *not* stored here; they are ordinary files.
pub struct Store {
    db: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    pub id: i64,
    pub at: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub outcome: String,
    pub detail: String,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(db: Connection) -> Result<Self> {
        // The CLI and the desktop app may use the same database concurrently.
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS docs(
                kind TEXT NOT NULL, id TEXT NOT NULL, json TEXT NOT NULL, updated TEXT NOT NULL,
                PRIMARY KEY(kind,id));
             CREATE TABLE IF NOT EXISTS audit(
                id INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, actor TEXT NOT NULL,
                action TEXT NOT NULL, target TEXT NOT NULL, outcome TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TRIGGER IF NOT EXISTS audit_no_update BEFORE UPDATE ON audit
                BEGIN SELECT RAISE(ABORT,'audit log is append-only'); END;",
        )?;
        Ok(Store { db: Mutex::new(db) })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn put<T: Serialize>(&self, kind: &str, id: &str, value: &T) -> Result<()> {
        self.db().execute(
            "INSERT INTO docs VALUES(?1,?2,?3,?4)
             ON CONFLICT(kind,id) DO UPDATE SET json=excluded.json, updated=excluded.updated",
            params![kind, id, serde_json::to_string(value)?, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get<T: DeserializeOwned>(&self, kind: &str, id: &str) -> Result<Option<T>> {
        let json: Option<String> = self
            .db()
            .query_row("SELECT json FROM docs WHERE kind=?1 AND id=?2", params![kind, id], |r| r.get(0))
            .optional()?;
        Ok(json.map(|j| serde_json::from_str(&j)).transpose()?)
    }

    pub fn list<T: DeserializeOwned>(&self, kind: &str) -> Result<Vec<T>> {
        let db = self.db();
        let mut st = db.prepare("SELECT json FROM docs WHERE kind=?1 ORDER BY updated DESC")?;
        let rows = st.query_map([kind], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }

    pub fn delete(&self, kind: &str, id: &str) -> Result<bool> {
        Ok(self.db().execute("DELETE FROM docs WHERE kind=?1 AND id=?2", params![kind, id])? > 0)
    }

    pub fn audit(&self, actor: &str, action: &str, target: &str, outcome: &str, detail: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO audit(at,actor,action,target,outcome,detail) VALUES(?1,?2,?3,?4,?5,?6)",
            params![Utc::now().to_rfc3339(), actor, action, target, outcome, detail],
        )?;
        Ok(())
    }

    pub fn audit_log(&self, limit: u32) -> Result<Vec<AuditEntry>> {
        let db = self.db();
        let mut st = db.prepare(
            "SELECT id,at,actor,action,target,outcome,detail FROM audit ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit], |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                at: r.get(1)?,
                actor: r.get(2)?,
                action: r.get(3)?,
                target: r.get(4)?,
                outcome: r.get(5)?,
                detail: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_round_trip_and_audit_is_append_only() {
        let s = Store::in_memory().unwrap();
        s.put("k", "a", &vec![1, 2]).unwrap();
        s.put("k", "a", &vec![3]).unwrap();
        assert_eq!(s.get::<Vec<i32>>("k", "a").unwrap(), Some(vec![3]));
        assert_eq!(s.list::<Vec<i32>>("k").unwrap().len(), 1);
        assert!(s.delete("k", "a").unwrap());
        s.audit("user", "x", "t", "ok", "").unwrap();
        assert!(s.db().execute("UPDATE audit SET actor='z'", []).is_err());
        assert_eq!(s.audit_log(5).unwrap()[0].actor, "user");
    }
}
