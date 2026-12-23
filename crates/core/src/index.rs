//! SQLite index schema and connection setup.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::error::Result;

pub const SCHEMA_VERSION: i64 = 1;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE files (
    path    TEXT PRIMARY KEY,
    mtime   INTEGER NOT NULL,
    size    INTEGER NOT NULL,
    hash    TEXT NOT NULL,
    kind    TEXT NOT NULL,
    task_id TEXT NULL,
    message TEXT NULL
);

CREATE TABLE tasks (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL,
    notes      TEXT NOT NULL DEFAULT '',
    date       TEXT NULL,
    time       TEXT NULL,
    done       INTEGER NOT NULL DEFAULT 0,
    done_at    TEXT NULL,
    priority   INTEGER NOT NULL DEFAULT 0,
    position   REAL NOT NULL,
    archived   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    path       TEXT NOT NULL UNIQUE
);
CREATE INDEX idx_tasks_column ON tasks (archived, date, position);
CREATE INDEX idx_tasks_done   ON tasks (done);

CREATE TABLE labels (
    id      INTEGER PRIMARY KEY,
    name    TEXT UNIQUE NOT NULL,
    color   TEXT NOT NULL,
    in_yaml INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE task_labels (
    task_id  TEXT    NOT NULL REFERENCES tasks(id)  ON DELETE CASCADE,
    label_id INTEGER NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    PRIMARY KEY (task_id, label_id)
);
"#;

/// Open the index database with the required connection settings.
pub fn open_db(db_path: &Path) -> Result<Connection> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(db_path)?;
    conn.busy_timeout(Duration::from_millis(3000))?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    // journal_mode returns a row; execute_batch ignores it.
    Ok(conn)
}

/// Create (or reset, when the schema version differs) the index schema.
/// Returns `true` when the schema was created/reset and content must be imported.
/// The caller must hold the vault write lock; DDL runs in an IMMEDIATE transaction
/// so concurrent processes cannot observe a half-built schema.
pub fn ensure_schema(conn: &mut Connection) -> Result<bool> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let has_tasks: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'tasks'",
        [],
        |r| r.get(0),
    )?;
    if version == SCHEMA_VERSION && has_tasks > 0 {
        toggles(conn)?;
        return Ok(false);
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    reset_schema(&tx)?;
    tx.commit()?;
    Ok(true)
}

fn toggles(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(())
}

/// Drop and recreate all index tables, then set `user_version`.
/// Must be called inside an IMMEDIATE transaction (and under the write lock).
/// Drop order respects `task_labels` foreign keys, so `foreign_keys` stays ON.
pub fn reset_schema(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        r#"
        DROP TABLE IF EXISTS task_labels;
        DROP TABLE IF EXISTS labels;
        DROP TABLE IF EXISTS tasks;
        DROP TABLE IF EXISTS files;
        "#,
    )?;
    tx.execute_batch(SCHEMA_SQL)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}
