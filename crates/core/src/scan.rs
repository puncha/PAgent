//! Incremental vault scanning and label rebuilding. Callers must hold the
//! write lock and run inside an IMMEDIATE SQLite transaction.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::time::SystemTime;

use chrono::{DateTime, FixedOffset};
use rusqlite::{params, Transaction};
use walkdir::WalkDir;

use crate::db::{
    cleanup_orphan_labels, delete_file_row, delete_task_by_path, load_file_rows, load_task_by_path,
    upsert_file_row, upsert_task, FileRow,
};
use crate::error::{AppError, Result};
use crate::frontmatter::{inspect_markdown, update_task_markdown, Inspection, TaskMeta};
use crate::fsutil::{atomic_write, file_mtime_ms, rel_from_abs, sha256_hex};
use crate::labels::parse_labels_yaml;
use crate::store::{VaultPaths, LABELS_REL};
use crate::timeutil::system_time_to_local;

#[derive(Clone)]
struct DiskEntry {
    rel: String,
    abs: std::path::PathBuf,
    mtime: i64,
    size: i64,
    modified: SystemTime,
}

enum LabelsState {
    Missing,
    Valid(BTreeMap<String, String>),
    Invalid,
}

#[derive(Clone)]
struct ScanTask {
    meta: TaskMeta,
    notes: String,
    /// Whether `done` / `done_at` needs to be written back to disk. Deferred
    /// until duplicate resolution so non-canonical copies stay untouched.
    done_fix: bool,
    text: String,
}

enum TextOutcome {
    Note {
        hash: String,
    },
    Invalid {
        hash: String,
        message: String,
    },
    Task {
        task: Box<ScanTask>,
        hash: String,
        mtime: i64,
        size: i64,
    },
}

/// Write normalized `done` / `done_at` back to a canonical task file and
/// return the resulting `(hash, mtime, size)`.
fn write_done_normalization(
    abs: &std::path::Path,
    text: &str,
    meta: &TaskMeta,
    fallback: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
) -> Result<(String, i64, i64)> {
    let new_text = update_task_markdown(text, meta, None, fallback, now)?;
    atomic_write(abs, new_text.as_bytes())?;
    let md = fs::metadata(abs)?;
    Ok((
        sha256_hex(new_text.as_bytes()),
        file_mtime_ms(&md),
        md.len() as i64,
    ))
}

fn process_text(
    text: String,
    mtime: i64,
    size: i64,
    fallback: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
) -> Result<TextOutcome> {
    match inspect_markdown(&text, fallback, now) {
        Inspection::Note => Ok(TextOutcome::Note {
            hash: sha256_hex(text.as_bytes()),
        }),
        Inspection::Invalid(message) => Ok(TextOutcome::Invalid {
            hash: sha256_hex(text.as_bytes()),
            message,
        }),
        Inspection::Task(parsed) => {
            let mut meta = parsed.meta;
            if parsed.done_fix {
                // Keep done_at consistent with what will be written for the
                // canonical file; the write itself happens after deduplication.
                if meta.done && meta.done_at.is_none() {
                    meta.done_at = Some(now);
                }
                if !meta.done {
                    meta.done_at = None;
                }
            }
            Ok(TextOutcome::Task {
                task: Box::new(ScanTask {
                    meta,
                    notes: parsed.notes,
                    done_fix: parsed.done_fix,
                    text: text.clone(),
                }),
                hash: sha256_hex(text.as_bytes()),
                mtime,
                size,
            })
        }
    }
}

fn collect_disk_entries(
    paths: &VaultPaths,
    now: DateTime<FixedOffset>,
) -> Result<(Vec<DiskEntry>, HashMap<String, DiskEntry>)> {
    let mut entries: Vec<DiskEntry> = Vec::new();
    let walker = WalkDir::new(&paths.vault)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'));
    for item in walker {
        let entry = item.map_err(|e| AppError::other(format!("遍历 vault 失败：{e}")))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let is_md = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("md"))
            .unwrap_or(false);
        if !is_md {
            continue;
        }
        let Some(rel) = rel_from_abs(&paths.vault, entry.path()) else {
            continue;
        };
        let meta = entry.metadata().map_err(|e| {
            AppError::other(format!("无法读取文件信息 {}：{e}", entry.path().display()))
        })?;
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        entries.push(DiskEntry {
            rel,
            abs: entry.path().to_path_buf(),
            mtime: file_mtime_ms(&meta),
            size: meta.len() as i64,
            modified,
        });
    }
    entries.sort_by(|a, b| a.rel.cmp(&b.rel));
    let _ = now;
    let map = entries
        .iter()
        .cloned()
        .map(|e| (e.rel.clone(), e))
        .collect();
    Ok((entries, map))
}

fn load_labels_state(
    paths: &VaultPaths,
    tx: &Transaction<'_>,
    rows: &mut HashMap<String, FileRow>,
) -> Result<LabelsState> {
    match fs::metadata(&paths.labels_path) {
        Ok(md) if md.is_file() => {
            let mtime = file_mtime_ms(&md);
            let size = md.len() as i64;
            let bytes = fs::read(&paths.labels_path)?;
            let hash = sha256_hex(&bytes);
            let state = match String::from_utf8(bytes) {
                Ok(text) => match parse_labels_yaml(&text) {
                    Ok(map) => LabelsState::Valid(map),
                    Err(_) => LabelsState::Invalid,
                },
                Err(_) => LabelsState::Invalid,
            };
            let row = FileRow {
                path: LABELS_REL.to_string(),
                mtime,
                size,
                hash,
                kind: "note".to_string(),
                task_id: None,
                message: None,
            };
            let unchanged = rows
                .get(LABELS_REL)
                .map(|old| {
                    old.mtime == row.mtime
                        && old.size == row.size
                        && old.hash == row.hash
                        && old.kind == "note"
                })
                .unwrap_or(false);
            if !unchanged {
                upsert_file_row(tx, &row)?;
                rows.insert(LABELS_REL.to_string(), row);
            }
            Ok(state)
        }
        Ok(_) => {
            // A directory at labels.yaml is unusable for labels; treat as missing.
            delete_file_row(tx, LABELS_REL)?;
            rows.remove(LABELS_REL);
            Ok(LabelsState::Missing)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            delete_file_row(tx, LABELS_REL)?;
            rows.remove(LABELS_REL);
            Ok(LabelsState::Missing)
        }
        Err(e) => Err(AppError::other(format!("无法读取 labels.yaml：{e}"))),
    }
}

fn rebuild_labels(tx: &Transaction<'_>, state: &LabelsState) -> Result<()> {
    type PrevMap = HashMap<String, (String, bool)>;
    let prev: PrevMap = {
        let mut stmt = tx.prepare("SELECT name, color, in_yaml FROM labels")?;
        let mapped = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, String>(1)?, row.get::<_, i64>(2)? != 0),
            ))
        })?;
        let mut map = HashMap::new();
        for item in mapped {
            let (name, value) = item?;
            map.insert(name, value);
        }
        map
    };
    let task_label_pairs: Vec<(String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT tl.task_id, l.name FROM task_labels tl JOIN labels l ON l.id = tl.label_id
             ORDER BY tl.task_id ASC, tl.rowid ASC",
        )?;
        let mapped = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for item in mapped {
            out.push(item?);
        }
        out
    };
    tx.execute("DELETE FROM task_labels", [])?;
    tx.execute("DELETE FROM labels", [])?;

    let mut names: BTreeSet<String> = BTreeSet::new();
    match state {
        LabelsState::Missing => {}
        LabelsState::Valid(map) => names.extend(map.keys().cloned()),
        LabelsState::Invalid => names.extend(prev.keys().cloned()),
    }
    for (_, name) in &task_label_pairs {
        names.insert(name.clone());
    }

    let mut id_map: HashMap<String, i64> = HashMap::new();
    for name in &names {
        let (color, in_yaml) = match state {
            LabelsState::Valid(map) => match map.get(name) {
                Some(color) => (color.clone(), 1i64),
                None => (crate::labels::derived_color(name), 0i64),
            },
            LabelsState::Missing => (crate::labels::derived_color(name), 0i64),
            LabelsState::Invalid => match prev.get(name) {
                Some((color, in_yaml)) => (color.clone(), if *in_yaml { 1i64 } else { 0i64 }),
                None => (crate::labels::derived_color(name), 0i64),
            },
        };
        tx.execute(
            "INSERT INTO labels (name, color, in_yaml) VALUES (?1, ?2, ?3)",
            params![name, color, in_yaml],
        )?;
        id_map.insert(name.clone(), tx.last_insert_rowid());
    }
    for (task_id, name) in task_label_pairs {
        if let Some(label_id) = id_map.get(&name) {
            tx.execute(
                "INSERT OR IGNORE INTO task_labels (task_id, label_id) VALUES (?1, ?2)",
                params![task_id, label_id],
            )?;
        }
    }
    Ok(())
}

/// Incrementally synchronize the index with the vault.
pub(crate) fn scan_inner(
    paths: &VaultPaths,
    tx: &Transaction<'_>,
    full_hash: bool,
    now: DateTime<FixedOffset>,
) -> Result<()> {
    let rows_before = load_file_rows(tx)?;
    let mut rows = rows_before;
    let (_entries, disk_map) = collect_disk_entries(paths, now)?;

    // 1. Handle deleted files.
    let labels_exists = fs::metadata(&paths.labels_path)
        .map(|m| m.is_file())
        .unwrap_or(false);
    let existing_paths: Vec<String> = rows.keys().cloned().collect();
    for path in existing_paths {
        let still_there = disk_map.contains_key(&path) || (path == LABELS_REL && labels_exists);
        if !still_there {
            delete_task_by_path(tx, &path)?;
            delete_file_row(tx, &path)?;
            rows.remove(&path);
        }
    }

    // 2. labels.yaml
    let labels_state = load_labels_state(paths, tx, &mut rows)?;

    // 3. Markdown files
    let mut pending: HashMap<String, ScanTask> = HashMap::new();
    for entry in disk_map.values() {
        let existing = rows.get(&entry.rel).cloned();
        let stat_changed = existing
            .as_ref()
            .map(|r| r.mtime != entry.mtime || r.size != entry.size)
            .unwrap_or(true);
        let file_name = entry
            .abs
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let is_conflict = file_name.contains("-conflict");

        if is_conflict {
            let existing_is_conflict = existing
                .as_ref()
                .map(|r| r.kind == "conflict")
                .unwrap_or(false);
            if !full_hash && !stat_changed && existing_is_conflict {
                continue;
            }
            let bytes = fs::read(&entry.abs)?;
            if !existing_is_conflict {
                delete_task_by_path(tx, &entry.rel)?;
                pending.remove(&entry.rel);
            }
            let row = FileRow {
                path: entry.rel.clone(),
                mtime: entry.mtime,
                size: entry.size,
                hash: sha256_hex(&bytes),
                kind: "conflict".to_string(),
                task_id: None,
                message: Some("同步冲突副本".to_string()),
            };
            upsert_file_row(tx, &row)?;
            rows.insert(entry.rel.clone(), row);
            continue;
        }

        if !stat_changed && !full_hash {
            continue;
        }

        let bytes = match fs::read(&entry.abs) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(AppError::other(format!(
                    "无法读取 {}：{e}",
                    entry.abs.display()
                )))
            }
        };
        let hash = sha256_hex(&bytes);

        if let Some(row) = &existing {
            if !full_hash && !stat_changed {
                continue;
            }
            if full_hash && !stat_changed && row.hash == hash && row.kind != "conflict" {
                continue;
            }
            if stat_changed && row.hash == hash && row.kind != "conflict" {
                // Content identical, only metadata changed.
                let updated = FileRow {
                    mtime: entry.mtime,
                    size: entry.size,
                    ..row.clone()
                };
                upsert_file_row(tx, &updated)?;
                rows.insert(entry.rel.clone(), updated);
                continue;
            }
        }

        let fallback = system_time_to_local(entry.modified);
        let outcome = match String::from_utf8(bytes) {
            Ok(text) => process_text(text, entry.mtime, entry.size, fallback, now)?,
            Err(_) => TextOutcome::Invalid {
                hash,
                message: "文件不是有效的 UTF-8".to_string(),
            },
        };
        match outcome {
            TextOutcome::Note { hash } => {
                delete_task_by_path(tx, &entry.rel)?;
                pending.remove(&entry.rel);
                let row = FileRow {
                    path: entry.rel.clone(),
                    mtime: entry.mtime,
                    size: entry.size,
                    hash,
                    kind: "note".to_string(),
                    task_id: None,
                    message: None,
                };
                upsert_file_row(tx, &row)?;
                rows.insert(entry.rel.clone(), row);
            }
            TextOutcome::Invalid { hash, message } => {
                delete_task_by_path(tx, &entry.rel)?;
                pending.remove(&entry.rel);
                let row = FileRow {
                    path: entry.rel.clone(),
                    mtime: entry.mtime,
                    size: entry.size,
                    hash,
                    kind: "invalid".to_string(),
                    task_id: None,
                    message: Some(message),
                };
                upsert_file_row(tx, &row)?;
                rows.insert(entry.rel.clone(), row);
            }
            TextOutcome::Task {
                task,
                hash,
                mtime,
                size,
            } => {
                delete_task_by_path(tx, &entry.rel)?;
                let row = FileRow {
                    path: entry.rel.clone(),
                    mtime,
                    size,
                    hash,
                    kind: "task".to_string(),
                    task_id: Some(task.meta.id.clone()),
                    message: None,
                };
                upsert_file_row(tx, &row)?;
                rows.insert(entry.rel.clone(), row);
                pending.insert(entry.rel.clone(), *task);
            }
        }
    }

    // 4. Resolve duplicate IDs. The lexicographically smallest relative path wins.
    let groups: BTreeMap<String, Vec<(String, String)>> = {
        let mut stmt = tx.prepare(
            "SELECT path, kind, task_id FROM files
             WHERE kind IN ('task', 'duplicate') AND task_id IS NOT NULL
             ORDER BY path ASC",
        )?;
        let mapped = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for item in mapped {
            let (path, kind, task_id) = item?;
            groups.entry(task_id).or_default().push((path, kind));
        }
        groups
    };

    for (task_id, original_candidates) in groups {
        let mut candidates = original_candidates.clone();
        let mut canonical: Option<String> = None;
        while !candidates.is_empty() {
            let (path, kind) = candidates.remove(0);
            // Case A: a changed/new file with parsed data for this id.
            if let Some(scan_task) = pending.get(&path).cloned() {
                if scan_task.meta.id != task_id {
                    continue;
                }
                let mut normalized_stats = None;
                if scan_task.done_fix {
                    if let Some(entry) = disk_map.get(&path) {
                        let fallback = system_time_to_local(entry.modified);
                        normalized_stats = Some(write_done_normalization(
                            &entry.abs,
                            &scan_task.text,
                            &scan_task.meta,
                            fallback,
                            now,
                        )?);
                    }
                }
                let task = scan_task
                    .meta
                    .to_task(scan_task.notes.clone(), path.clone());
                upsert_task(tx, &task)?;
                if let Some(row) = rows.get_mut(&path) {
                    row.kind = "task".to_string();
                    row.message = None;
                    row.task_id = Some(task_id.clone());
                    if let Some((hash, mtime, size)) = normalized_stats {
                        row.hash = hash;
                        row.mtime = mtime;
                        row.size = size;
                    }
                }
                canonical = Some(path);
                break;
            }
            // Case B: unchanged canonical already in the index.
            if kind == "task" && load_task_by_path(tx, &path)?.is_some() {
                canonical = Some(path);
                break;
            }
            // Case C: previously duplicate (or stale row) — parse it from disk now.
            let Some(entry) = disk_map.get(&path) else {
                continue;
            };
            let bytes = match fs::read(&entry.abs) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    return Err(AppError::other(format!(
                        "无法读取 {}：{e}",
                        entry.abs.display()
                    )))
                }
            };
            let fallback = system_time_to_local(entry.modified);
            let outcome = match String::from_utf8(bytes.clone()) {
                Ok(text) => process_text(text, entry.mtime, entry.size, fallback, now)?,
                Err(_) => TextOutcome::Invalid {
                    hash: sha256_hex(&bytes),
                    message: "文件不是有效的 UTF-8".to_string(),
                },
            };
            match outcome {
                TextOutcome::Task {
                    task,
                    hash,
                    mtime,
                    size,
                } if task.meta.id == task_id => {
                    let mut final_stats = (hash, mtime, size);
                    if task.done_fix {
                        final_stats = write_done_normalization(
                            &entry.abs, &task.text, &task.meta, fallback, now,
                        )?;
                    }
                    pending.insert(path.clone(), (*task).clone());
                    let (hash, mtime, size) = final_stats;
                    let row = FileRow {
                        path: path.clone(),
                        mtime,
                        size,
                        hash,
                        kind: "task".to_string(),
                        task_id: Some(task_id.clone()),
                        message: None,
                    };
                    upsert_file_row(tx, &row)?;
                    rows.insert(path.clone(), row);
                    let t = task.meta.to_task(task.notes.clone(), path.clone());
                    upsert_task(tx, &t)?;
                    canonical = Some(path);
                    break;
                }
                TextOutcome::Task {
                    task,
                    hash,
                    mtime,
                    size,
                } => {
                    // File id changed underneath the scan; store it as a new task row so a
                    // subsequent scan resolves its group deterministically.
                    pending.insert(path.clone(), (*task).clone());
                    let row = FileRow {
                        path: path.clone(),
                        mtime,
                        size,
                        hash,
                        kind: "duplicate".to_string(),
                        task_id: Some(task.meta.id.clone()),
                        message: Some("扫描期间任务发生变化，将在下次扫描时重新归并".to_string()),
                    };
                    upsert_file_row(tx, &row)?;
                    rows.insert(path.clone(), row);
                }
                TextOutcome::Note { hash } => {
                    let row = FileRow {
                        path: path.clone(),
                        mtime: entry.mtime,
                        size: entry.size,
                        hash,
                        kind: "note".to_string(),
                        task_id: None,
                        message: None,
                    };
                    upsert_file_row(tx, &row)?;
                    rows.insert(path.clone(), row);
                }
                TextOutcome::Invalid { hash, message } => {
                    let row = FileRow {
                        path: path.clone(),
                        mtime: entry.mtime,
                        size: entry.size,
                        hash,
                        kind: "invalid".to_string(),
                        task_id: None,
                        message: Some(message),
                    };
                    upsert_file_row(tx, &row)?;
                    rows.insert(path.clone(), row);
                }
            }
        }

        let Some(canonical_path) = canonical else {
            continue;
        };
        for (path, _kind) in original_candidates {
            if path == canonical_path {
                continue;
            }
            delete_task_by_path(tx, &path)?;
            if let Some(mut row) = rows.get(&path).cloned() {
                row.kind = "duplicate".to_string();
                row.task_id = Some(task_id.clone());
                row.message = Some(format!("重复 id，正本：{canonical_path}"));
                upsert_file_row(tx, &row)?;
                rows.insert(path, row);
            }
        }
    }

    // 5. Remove orphaned task rows (defensive) and rebuild labels.
    tx.execute(
        "DELETE FROM tasks WHERE NOT EXISTS (
            SELECT 1 FROM files f WHERE f.kind = 'task' AND f.path = tasks.path AND f.task_id = tasks.id
        )",
        [],
    )?;
    cleanup_orphan_labels(tx).ok();
    rebuild_labels(tx, &labels_state)?;
    Ok(())
}
