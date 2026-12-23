//! Low-level index helpers shared by the scanner and the store.

use std::collections::HashMap;

use chrono::NaiveDate;
use rusqlite::{params, OptionalExtension, Transaction};

use crate::error::{AppError, Result};
use crate::labels::derived_color;
use crate::model::{Label, LabelInfo, Task};
use crate::timeutil::{format_rfc3339, parse_date, parse_rfc3339, parse_time};

pub(crate) const TASK_COLUMNS: &str =
    "id, title, notes, date, time, done, done_at, priority, position, archived, created_at, updated_at, path";

pub(crate) const TASK_ORDER: &str = " ORDER BY (date IS NULL) DESC, date ASC, position ASC, id ASC";

#[derive(Debug, Clone)]
pub(crate) struct FileRow {
    pub path: String,
    pub mtime: i64,
    pub size: i64,
    pub hash: String,
    pub kind: String,
    pub task_id: Option<String>,
    pub message: Option<String>,
}

pub(crate) fn load_file_rows(tx: &Transaction<'_>) -> Result<HashMap<String, FileRow>> {
    let mut stmt =
        tx.prepare("SELECT path, mtime, size, hash, kind, task_id, message FROM files")?;
    let rows = stmt.query_map([], |row| {
        Ok(FileRow {
            path: row.get(0)?,
            mtime: row.get(1)?,
            size: row.get(2)?,
            hash: row.get(3)?,
            kind: row.get(4)?,
            task_id: row.get(5)?,
            message: row.get(6)?,
        })
    })?;
    let mut out = HashMap::new();
    for row in rows {
        let row = row?;
        out.insert(row.path.clone(), row);
    }
    Ok(out)
}

pub(crate) fn upsert_file_row(tx: &Transaction<'_>, row: &FileRow) -> Result<()> {
    tx.execute(
        "INSERT INTO files (path, mtime, size, hash, kind, task_id, message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(path) DO UPDATE SET
            mtime = excluded.mtime, size = excluded.size, hash = excluded.hash,
            kind = excluded.kind, task_id = excluded.task_id, message = excluded.message",
        params![
            row.path,
            row.mtime,
            row.size,
            row.hash,
            row.kind,
            row.task_id,
            row.message
        ],
    )?;
    Ok(())
}

pub(crate) fn delete_file_row(tx: &Transaction<'_>, path: &str) -> Result<()> {
    tx.execute("DELETE FROM files WHERE path = ?1", params![path])?;
    Ok(())
}

pub(crate) fn load_label(tx: &Transaction<'_>, name: &str) -> Result<Option<Label>> {
    Ok(tx
        .query_row(
            "SELECT name, color FROM labels WHERE name = ?1",
            params![name],
            |row| {
                Ok(Label {
                    name: row.get(0)?,
                    color: row.get(1)?,
                })
            },
        )
        .optional()?)
}

pub(crate) fn list_labels(tx: &Transaction<'_>) -> Result<Vec<Label>> {
    let mut stmt = tx.prepare("SELECT name, color FROM labels ORDER BY name ASC")?;
    let rows = stmt.query_map([], |row| {
        Ok(Label {
            name: row.get(0)?,
            color: row.get(1)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn label_info_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LabelInfo> {
    let count: i64 = row.get(2)?;
    Ok(LabelInfo {
        name: row.get(0)?,
        color: row.get(1)?,
        task_count: count.max(0) as usize,
    })
}

/// Labels with task counts (archived included; labels never used count 0).
pub(crate) fn list_label_infos(tx: &Transaction<'_>) -> Result<Vec<LabelInfo>> {
    let mut stmt = tx.prepare(
        "SELECT l.name, l.color, COUNT(tl.task_id)
         FROM labels l
         LEFT JOIN task_labels tl ON tl.label_id = l.id
         GROUP BY l.id, l.name, l.color
         ORDER BY l.name ASC",
    )?;
    let rows = stmt.query_map([], label_info_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(crate) fn load_label_info(tx: &Transaction<'_>, name: &str) -> Result<Option<LabelInfo>> {
    let mut stmt = tx.prepare(
        "SELECT l.name, l.color, COUNT(tl.task_id)
         FROM labels l
         LEFT JOIN task_labels tl ON tl.label_id = l.id
         WHERE l.name = ?1
         GROUP BY l.id, l.name, l.color",
    )?;
    Ok(stmt
        .query_row(params![name], label_info_from_row)
        .optional()?)
}

pub(crate) fn cleanup_orphan_labels(tx: &Transaction<'_>) -> Result<()> {
    tx.execute(
        "DELETE FROM labels WHERE in_yaml = 0 AND id NOT IN (SELECT label_id FROM task_labels)",
        [],
    )?;
    Ok(())
}

fn ensure_label(tx: &Transaction<'_>, name: &str) -> Result<i64> {
    tx.execute(
        "INSERT OR IGNORE INTO labels (name, color, in_yaml) VALUES (?1, ?2, 0)",
        params![name, derived_color(name)],
    )?;
    let id: i64 = tx.query_row(
        "SELECT id FROM labels WHERE name = ?1",
        params![name],
        |row| row.get(0),
    )?;
    Ok(id)
}

/// Insert or update a task and its label links in the index.
pub(crate) fn upsert_task(tx: &Transaction<'_>, task: &Task) -> Result<()> {
    let date = task.date.map(|d| d.format("%Y-%m-%d").to_string());
    let done_at = task.done_at.as_ref().map(format_rfc3339);
    let created = format_rfc3339(&task.created_at);
    let updated = format_rfc3339(&task.updated_at);
    tx.execute(
        "INSERT INTO tasks (id, title, notes, date, time, done, done_at, priority, position, archived, created_at, updated_at, path)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            title = excluded.title, notes = excluded.notes, date = excluded.date, time = excluded.time,
            done = excluded.done, done_at = excluded.done_at, priority = excluded.priority,
            position = excluded.position, archived = excluded.archived,
            created_at = excluded.created_at, updated_at = excluded.updated_at, path = excluded.path",
        params![
            task.id,
            task.title,
            task.notes,
            date,
            task.time,
            task.done as i64,
            done_at,
            task.priority as i64,
            task.position,
            task.archived as i64,
            created,
            updated,
            task.path
        ],
    )?;
    tx.execute(
        "DELETE FROM task_labels WHERE task_id = ?1",
        params![task.id],
    )?;
    for label in &task.labels {
        let label_id = ensure_label(tx, label)?;
        tx.execute(
            "INSERT OR IGNORE INTO task_labels (task_id, label_id) VALUES (?1, ?2)",
            params![task.id, label_id],
        )?;
    }
    Ok(())
}

/// Delete the task located at `path`, if any. Label links cascade.
pub(crate) fn delete_task_by_path(tx: &Transaction<'_>, path: &str) -> Result<()> {
    tx.execute("DELETE FROM tasks WHERE path = ?1", params![path])?;
    Ok(())
}

fn raw_to_task(tx: &Transaction<'_>, raw: RawTask) -> Result<Task> {
    let id_for_err = raw.id.clone();
    let map_err = |what: &str, value: &str| {
        AppError::other(format!(
            "索引数据损坏：{what} 无法解析（{value}）task={id_for_err}"
        ))
    };
    let date = match raw.date.as_deref() {
        Some(s) => Some(parse_date(s).ok_or_else(|| map_err("date", s))?),
        None => None,
    };
    let time = match raw.time.as_deref() {
        Some(s) => Some(parse_time(s).ok_or_else(|| map_err("time", s))?),
        None => None,
    };
    let done_at = match raw.done_at.as_deref() {
        Some(s) => Some(parse_rfc3339(s).ok_or_else(|| map_err("done_at", s))?),
        None => None,
    };
    let created_at =
        parse_rfc3339(&raw.created_at).ok_or_else(|| map_err("created_at", &raw.created_at))?;
    let updated_at =
        parse_rfc3339(&raw.updated_at).ok_or_else(|| map_err("updated_at", &raw.updated_at))?;
    if !(0..=3).contains(&raw.priority) {
        return Err(AppError::other(format!(
            "索引数据损坏：priority 超出范围 task={id_for_err}"
        )));
    }
    if !raw.position.is_finite() {
        return Err(AppError::other(format!(
            "索引数据损坏：position 非有限数字 task={id_for_err}"
        )));
    }
    let labels = labels_for_task(tx, &raw.id)?;
    Ok(Task {
        id: raw.id,
        title: raw.title,
        notes: raw.notes,
        date,
        time,
        done: raw.done != 0,
        done_at,
        priority: raw.priority as u8,
        labels,
        position: raw.position,
        archived: raw.archived != 0,
        created_at,
        updated_at,
        path: raw.path,
    })
}

struct RawTask {
    id: String,
    title: String,
    notes: String,
    date: Option<String>,
    time: Option<String>,
    done: i64,
    done_at: Option<String>,
    priority: i64,
    position: f64,
    archived: i64,
    created_at: String,
    updated_at: String,
    path: String,
}

fn raw_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawTask> {
    Ok(RawTask {
        id: row.get(0)?,
        title: row.get(1)?,
        notes: row.get(2)?,
        date: row.get(3)?,
        time: row.get(4)?,
        done: row.get(5)?,
        done_at: row.get(6)?,
        priority: row.get(7)?,
        position: row.get(8)?,
        archived: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        path: row.get(12)?,
    })
}

pub(crate) fn labels_for_task(tx: &Transaction<'_>, task_id: &str) -> Result<Vec<String>> {
    let mut stmt = tx.prepare(
        "SELECT l.name FROM task_labels tl JOIN labels l ON l.id = tl.label_id
         WHERE tl.task_id = ?1 ORDER BY tl.rowid ASC",
    )?;
    let rows = stmt.query_map(params![task_id], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Load tasks using a query that selects exactly [`TASK_COLUMNS`].
pub(crate) fn load_tasks(
    tx: &Transaction<'_>,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Task>> {
    let mut stmt = tx.prepare(sql)?;
    let raws = stmt
        .query_map(params, raw_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(raws.len());
    for raw in raws {
        out.push(raw_to_task(tx, raw)?);
    }
    Ok(out)
}

pub(crate) fn load_task_by_id(tx: &Transaction<'_>, id: &str) -> Result<Option<Task>> {
    let sql = format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1");
    Ok(load_tasks(tx, &sql, &[&id])?.into_iter().next())
}

pub(crate) fn load_task_by_path(tx: &Transaction<'_>, path: &str) -> Result<Option<Task>> {
    let sql = format!("SELECT {TASK_COLUMNS} FROM tasks WHERE path = ?1");
    Ok(load_tasks(tx, &sql, &[&path])?.into_iter().next())
}

pub(crate) fn load_all_tasks_sorted(tx: &Transaction<'_>) -> Result<Vec<Task>> {
    let sql = format!("SELECT {TASK_COLUMNS} FROM tasks{TASK_ORDER}");
    load_tasks(tx, &sql, &[])
}

/// Active (non-archived) tasks in a column ordered by position, id.
pub(crate) fn column_tasks(tx: &Transaction<'_>, date: Option<NaiveDate>) -> Result<Vec<Task>> {
    match date {
        Some(d) => {
            let key = d.format("%Y-%m-%d").to_string();
            let sql = format!(
                "SELECT {TASK_COLUMNS} FROM tasks WHERE archived = 0 AND date = ?1 ORDER BY position ASC, id ASC"
            );
            load_tasks(tx, &sql, &[&key])
        }
        None => {
            let sql = format!(
                "SELECT {TASK_COLUMNS} FROM tasks WHERE archived = 0 AND date IS NULL ORDER BY position ASC, id ASC"
            );
            load_tasks(tx, &sql, &[])
        }
    }
}

/// Position for appending to the end of a column (`last + 1`, or `1` when empty).
pub(crate) fn end_position(
    tx: &Transaction<'_>,
    date: Option<NaiveDate>,
    exclude_id: Option<&str>,
) -> Result<f64> {
    let tasks = column_tasks(tx, date)?;
    let last = tasks
        .iter()
        .filter(|t| Some(t.id.as_str()) != exclude_id)
        .map(|t| t.position)
        .fold(None::<f64>, |acc, p| {
            Some(match acc {
                Some(a) if a >= p => a,
                _ => p,
            })
        });
    Ok(match last {
        Some(p) => p + 1.0,
        None => 1.0,
    })
}
