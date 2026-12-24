use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::{Deserialize, Serialize};

/// A task in the data model. Field names match the JSON contract used by the
/// CLI and the HTTP API. File-facing names (`tags`, `created`, `updated`) map
/// to `labels`, `created_at`, `updated_at` respectively.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub notes: String,
    pub date: Option<NaiveDate>,
    pub time: Option<String>,
    pub done: bool,
    pub done_at: Option<DateTime<FixedOffset>>,
    pub priority: u8,
    pub labels: Vec<String>,
    pub position: f64,
    pub archived: bool,
    pub created_at: DateTime<FixedOffset>,
    pub updated_at: DateTime<FixedOffset>,
    pub path: String,
}

/// A label as exposed to callers. Integer label ids never leave the index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    pub color: String,
}

/// A label together with the number of tasks (archived included) that use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelInfo {
    pub name: String,
    pub color: String,
    pub task_count: usize,
}

/// Input for creating a task.
#[derive(Debug, Clone, Default)]
pub struct NewTask {
    pub title: String,
    pub notes: String,
    pub date: Option<NaiveDate>,
    pub time: Option<String>,
    pub priority: u8,
    pub labels: Vec<String>,
}

/// Input for patching a task.
///
/// Every field is optional; for nullable fields `Some(None)` means "clear",
/// `Some(Some(v))` means "set", and `None` means "leave unchanged".
#[derive(Debug, Clone, Default)]
pub struct TaskChanges {
    pub title: Option<String>,
    pub notes: Option<String>,
    pub date: Option<Option<NaiveDate>>,
    pub time: Option<Option<String>>,
    pub priority: Option<u8>,
    pub labels: Option<Vec<String>>,
    pub done: Option<bool>,
    pub archived: Option<bool>,
    pub before_id: Option<String>,
    pub after_id: Option<String>,
}

/// Filters accepted by the `ls` query.
#[derive(Debug, Clone, Default)]
pub struct ListScope {
    pub today: bool,
    pub week: bool,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub inbox: bool,
    pub archived: bool,
    pub labels: Vec<String>,
    /// `None` = both, `Some(true)` = done only, `Some(false)` = undone only.
    pub done: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BoardTasks {
    pub tasks: Vec<Task>,
    pub inbox: Vec<Task>,
}

/// Result of moving a task to the trash.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletedTask {
    pub id: String,
    pub path: String,
    pub trash_path: String,
}

/// A file stored in `.pagent/trash/` (not part of the SQLite index).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrashEntry {
    /// File name inside `.pagent/trash/` (accepted by restore / purge).
    pub name: String,
    /// Vault-relative path (`.pagent/trash/<name>`).
    pub trash_path: String,
    /// Parsed task fields; `None` when the file is not a valid task document.
    pub id: Option<String>,
    pub title: Option<String>,
    pub notes: Option<String>,
    pub date: Option<NaiveDate>,
    pub time: Option<String>,
    pub done: Option<bool>,
    pub priority: Option<u8>,
    pub labels: Vec<String>,
    pub archived: Option<bool>,
    pub updated_at: Option<DateTime<FixedOffset>>,
    pub size: u64,
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Result of emptying the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashPurgeInfo {
    pub purged: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckIssue {
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckReport {
    pub issues: Vec<CheckIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReindexInfo {
    pub tasks: usize,
    pub files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitInfo {
    pub vault: String,
    pub tasks_dir: String,
    pub config_path: String,
}
