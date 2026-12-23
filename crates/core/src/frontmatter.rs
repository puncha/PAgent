//! Markdown task documents: YAML frontmatter parsing/updating with byte-level
//! preservation of user keys, comments, untouched canonical values and notes.

use std::collections::BTreeMap;

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_yaml::Value;

use crate::error::{AppError, Result};
use crate::labels::normalize_label;
use crate::model::Task;
use crate::timeutil::{format_rfc3339, parse_date, parse_rfc3339, parse_time};
use crate::ulid::is_valid_ulid;
use crate::yamlutil::{yaml_datetime, yaml_string};

pub const CANONICAL_KEYS: [&str; 14] = [
    "type", "id", "title", "aliases", "date", "time", "done", "done_at", "priority", "archived",
    "tags", "created", "updated", "position",
];

/// All canonical task fields plus aliases as parsed from frontmatter.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskMeta {
    pub id: String,
    pub title: String,
    /// `None` = the `aliases` key is absent, `Some(vec)` = present (possibly empty).
    pub aliases: Option<Vec<String>>,
    pub date: Option<NaiveDate>,
    pub time: Option<String>,
    pub done: bool,
    pub done_at: Option<DateTime<FixedOffset>>,
    pub priority: u8,
    pub archived: bool,
    pub labels: Vec<String>,
    pub created_at: DateTime<FixedOffset>,
    pub updated_at: DateTime<FixedOffset>,
    pub position: f64,
}

impl TaskMeta {
    pub fn to_task(&self, notes: String, path: String) -> Task {
        Task {
            id: self.id.clone(),
            title: self.title.clone(),
            notes,
            date: self.date,
            time: self.time.clone(),
            done: self.done,
            done_at: self.done_at,
            priority: self.priority,
            labels: self.labels.clone(),
            position: self.position,
            archived: self.archived,
            created_at: self.created_at,
            updated_at: self.updated_at,
            path,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedTaskFile {
    pub meta: TaskMeta,
    pub notes: String,
    /// `done_at` was inconsistent with `done` during import and should be written back.
    pub done_fix: bool,
}

#[derive(Debug, Clone)]
pub enum Inspection {
    /// Not a task (no frontmatter, or `type` is absent / not `task`).
    Note,
    /// Claims to be a task (`type: task`) but has invalid required fields.
    Invalid(String),
    Task(ParsedTaskFile),
}

struct Document {
    bom: bool,
    newline: &'static str,
    closing_newline: &'static str,
    blocks: Vec<Block>,
    body_raw: String,
}

#[derive(Clone)]
struct Block {
    /// `Some(key)` for a top-level `key: ...` entry, `None` for comments / blank lines.
    key: Option<String>,
    lines: Vec<String>,
}

fn normalize_newlines(input: &str) -> String {
    input.replace("\r\n", "\n").replace('\r', "\n")
}

/// Normalize notes for storage: LF line endings, no leading blank lines and no
/// trailing newline (matching what `decode_notes` returns after `encode_notes`).
pub fn normalize_notes(input: &str) -> String {
    let s = normalize_newlines(input);
    s.trim_start_matches('\n')
        .trim_end_matches('\n')
        .to_string()
}

/// Decode the raw body into notes: CRLF -> LF, strip one leading blank line and
/// one trailing newline.
pub fn decode_notes(body_raw: &str) -> String {
    let mut s = normalize_newlines(body_raw);
    if let Some(rest) = s.strip_prefix('\n') {
        s = rest.to_string();
    }
    if s.ends_with('\n') {
        s.pop();
    }
    s
}

/// Encode notes into the body written after the closing `---` using `nl`.
pub fn encode_notes(notes: &str, nl: &str) -> String {
    let normalized = normalize_newlines(notes);
    if normalized.is_empty() {
        return nl.to_string();
    }
    let lf = format!("\n{normalized}\n");
    if nl == "\r\n" {
        lf.replace('\n', "\r\n")
    } else {
        lf
    }
}

fn canonical_key(line: &str) -> Option<String> {
    if line.starts_with(' ') || line.starts_with('\t') {
        return None;
    }
    let idx = line.find(':')?;
    let key = &line[..idx];
    if key.is_empty() {
        return None;
    }
    if key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Some(key.to_string())
    } else {
        None
    }
}

fn split_document(text: &str) -> Option<Document> {
    let (bom, s) = match text.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let spans: Vec<(usize, usize, &str, &str)> = s
        .split_inclusive('\n')
        .scan(0usize, |offset, chunk| {
            let start = *offset;
            *offset += chunk.len();
            let (content, ending) = if let Some(c) = chunk.strip_suffix("\r\n") {
                (c, "\r\n")
            } else if let Some(c) = chunk.strip_suffix('\n') {
                (c, "\n")
            } else {
                (chunk, "")
            };
            Some((start, *offset, content, ending))
        })
        .collect();
    let (_, first_end, first_content, first_ending) = spans.first().copied()?;
    if first_content.trim_end() != "---" {
        return None;
    }
    let closing = spans
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, (_, _, content, _))| matches!(content.trim_end(), "---" | "..."))?;
    let closing_idx = closing.0;
    let fm_start = first_end;
    let fm_end = closing.1 .0;
    let closing_end = closing.1 .1;
    let closing_ending = closing.1 .3;
    let newline = if first_ending == "\r\n" { "\r\n" } else { "\n" };
    let closing_newline = if closing_ending == "\r\n" {
        "\r\n"
    } else {
        "\n"
    };
    let fm_text = &s[fm_start..fm_end];
    let mut lines: Vec<String> = fm_text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect();
    if fm_text.ends_with('\n') {
        lines.pop();
    }
    if fm_text.is_empty() {
        lines.clear();
    }
    // Guard against a closing delimiter index beyond spans (not possible, but explicit).
    debug_assert!(closing_idx >= 1);
    let mut blocks: Vec<Block> = Vec::new();
    for line in lines {
        if let Some(key) = canonical_key(&line) {
            blocks.push(Block {
                key: Some(key),
                lines: vec![line],
            });
        } else if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(last) = blocks.last_mut() {
                last.lines.push(line);
            } else {
                blocks.push(Block {
                    key: None,
                    lines: vec![line],
                });
            }
        } else {
            blocks.push(Block {
                key: None,
                lines: vec![line],
            });
        }
    }
    Some(Document {
        bom,
        newline,
        closing_newline,
        blocks,
        body_raw: s[closing_end..].to_string(),
    })
}

fn parse_block(block: &Block) -> std::result::Result<Value, String> {
    let key = block.key.as_ref().ok_or_else(|| "不是键值块".to_string())?;
    let text = block.lines.join("\n");
    let value: Value = serde_yaml::from_str(&text).map_err(|e| e.to_string())?;
    match value {
        Value::Mapping(map) => Ok(map
            .get(Value::String(key.clone()))
            .cloned()
            .unwrap_or(Value::Null)),
        _ => Err("frontmatter 条目不是映射".to_string()),
    }
}

fn string_value(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

fn parse_aliases(value: &Value) -> std::result::Result<Option<Vec<String>>, String> {
    match value {
        Value::Null => Ok(Some(Vec::new())),
        Value::Sequence(items) => {
            let mut out = Vec::new();
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    _ => return Err("aliases 必须是字符串列表".into()),
                }
            }
            Ok(Some(out))
        }
        _ => Err("aliases 必须是字符串列表".into()),
    }
}

fn parse_tags(value: &Value) -> std::result::Result<Vec<String>, String> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Sequence(items) => {
            let mut out = Vec::new();
            for item in items {
                let Some(raw) = item.as_str() else {
                    return Err("tags 必须是字符串列表".into());
                };
                let tag = normalize_label(raw).map_err(|e| format!("tags 非法：{e}"))?;
                if !out.contains(&tag) {
                    out.push(tag);
                }
            }
            Ok(out)
        }
        _ => Err("tags 必须是字符串列表".into()),
    }
}

fn parse_bool(value: &Value, field: &str) -> std::result::Result<bool, String> {
    match value {
        Value::Null => Ok(false),
        Value::Bool(b) => Ok(*b),
        _ => Err(format!("{field} 必须是布尔值")),
    }
}

fn looks_like_task_type(block: &Block) -> bool {
    let Some(first) = block.lines.first() else {
        return false;
    };
    let Some(idx) = first.find(':') else {
        return false;
    };
    let raw = first[idx + 1..].trim();
    let raw = match raw.find(" #") {
        Some(i) => raw[..i].trim(),
        None => raw,
    };
    raw == "task" || raw == "\"task\"" || raw == "'task'"
}

fn parse_meta(
    doc: &Document,
    fallback: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
    normalize_done: bool,
) -> std::result::Result<Option<(TaskMeta, bool)>, String> {
    let mut map: BTreeMap<String, &Block> = BTreeMap::new();
    for block in &doc.blocks {
        let Some(key) = block.key.as_deref() else {
            continue;
        };
        if CANONICAL_KEYS.contains(&key) {
            if map.contains_key(key) {
                return Err(format!("frontmatter 键重复：{key}"));
            }
            map.insert(key.to_string(), block);
        }
    }
    let Some(type_block) = map.get("type") else {
        return Ok(None);
    };
    let type_value = match parse_block(type_block) {
        Ok(v) => v,
        Err(err) => {
            return if looks_like_task_type(type_block) {
                Err(format!("无法解析 type：{err}"))
            } else {
                Ok(None)
            };
        }
    };
    if string_value(&type_value).as_deref() != Some("task") {
        return Ok(None);
    }

    // From here on the document claims to be a task: any error is invalid_file.
    let id_block = map
        .get("id")
        .ok_or_else(|| "缺少必填字段：id".to_string())?;
    let id_value = parse_block(id_block).map_err(|e| format!("无法解析 id：{e}"))?;
    let id = string_value(&id_value).ok_or_else(|| "id 必须是字符串".to_string())?;
    if !is_valid_ulid(&id) {
        return Err(format!("id 不是合法的 26 位大写 ULID：{id}"));
    }

    let title_block = map
        .get("title")
        .ok_or_else(|| "缺少必填字段：title".to_string())?;
    let title_value = parse_block(title_block).map_err(|e| format!("无法解析 title：{e}"))?;
    let title_raw = string_value(&title_value).ok_or_else(|| "title 必须是字符串".to_string())?;
    let title = title_raw.trim().to_string();
    if title.is_empty() {
        return Err("title 不能为空".into());
    }

    let aliases = match map.get("aliases") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 aliases：{e}"))?;
            parse_aliases(&value)?
        }
        None => None,
    };

    let date = match map.get("date") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 date：{e}"))?;
            match value {
                Value::Null => None,
                Value::String(s) => {
                    let s = s.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(parse_date(s).ok_or_else(|| format!("date 必须是 YYYY-MM-DD：{s}"))?)
                    }
                }
                _ => return Err("date 必须是 YYYY-MM-DD 字符串".into()),
            }
        }
        None => None,
    };

    let time = match map.get("time") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 time：{e}"))?;
            match value {
                Value::Null => None,
                Value::String(s) => {
                    let s = s.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(parse_time(s).ok_or_else(|| format!("time 必须是 HH:MM：{s}"))?)
                    }
                }
                _ => return Err("time 必须是 HH:MM 字符串".into()),
            }
        }
        None => None,
    };

    let done = match map.get("done") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 done：{e}"))?;
            parse_bool(&value, "done")?
        }
        None => false,
    };

    let mut done_at = match map.get("done_at") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 done_at：{e}"))?;
            match value {
                Value::Null => None,
                Value::String(s) => {
                    let s = s.trim();
                    if s.is_empty() {
                        None
                    } else {
                        Some(
                            parse_rfc3339(s)
                                .ok_or_else(|| format!("done_at 必须是 RFC3339：{s}"))?,
                        )
                    }
                }
                _ => return Err("done_at 必须是 RFC3339 字符串".into()),
            }
        }
        None => None,
    };

    let priority = match map.get("priority") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 priority：{e}"))?;
            match value {
                Value::Null => 0,
                Value::Number(n) => {
                    let v = n
                        .as_i64()
                        .ok_or_else(|| "priority 必须是 0–3 的整数".to_string())?;
                    if !(0..=3).contains(&v) {
                        return Err(format!("priority 超出范围（0–3）：{v}"));
                    }
                    v as u8
                }
                _ => return Err("priority 必须是 0–3 的整数".into()),
            }
        }
        None => 0,
    };

    let archived = match map.get("archived") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 archived：{e}"))?;
            parse_bool(&value, "archived")?
        }
        None => false,
    };

    let labels = match map.get("tags") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 tags：{e}"))?;
            parse_tags(&value)?
        }
        None => Vec::new(),
    };

    let parse_ts = |key: &str| -> std::result::Result<DateTime<FixedOffset>, String> {
        match map.get(key) {
            Some(block) => {
                let value = parse_block(block).map_err(|e| format!("无法解析 {key}：{e}"))?;
                match value {
                    Value::Null => Ok(fallback),
                    Value::String(s) => {
                        let s = s.trim();
                        if s.is_empty() {
                            Ok(fallback)
                        } else {
                            parse_rfc3339(s).ok_or_else(|| format!("{key} 必须是 RFC3339：{s}"))
                        }
                    }
                    _ => Err(format!("{key} 必须是 RFC3339 字符串")),
                }
            }
            None => Ok(fallback),
        }
    };
    let created_at = parse_ts("created")?;
    let updated_at = parse_ts("updated")?;

    let position = match map.get("position") {
        Some(block) => {
            let value = parse_block(block).map_err(|e| format!("无法解析 position：{e}"))?;
            match value {
                Value::Null => 0.0,
                Value::Number(n) => {
                    let v = n
                        .as_f64()
                        .ok_or_else(|| "position 必须是数字".to_string())?;
                    if !v.is_finite() {
                        return Err("position 必须是有限数字".into());
                    }
                    v
                }
                _ => return Err("position 必须是数字".into()),
            }
        }
        None => 0.0,
    };

    let mut done_fix = false;
    if normalize_done {
        if done && done_at.is_none() {
            done_at = Some(now);
            done_fix = true;
        } else if !done && done_at.is_some() {
            done_at = None;
            done_fix = true;
        }
    }

    Ok(Some((
        TaskMeta {
            id,
            title,
            aliases,
            date,
            time,
            done,
            done_at,
            priority,
            archived,
            labels,
            created_at,
            updated_at,
            position,
        },
        done_fix,
    )))
}

/// Inspect a Markdown file and classify it as a note, an invalid task, or a task.
pub fn inspect_markdown(
    text: &str,
    fallback: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
) -> Inspection {
    let Some(doc) = split_document(text) else {
        return Inspection::Note;
    };
    match parse_meta(&doc, fallback, now, true) {
        Ok(None) => Inspection::Note,
        Ok(Some((meta, done_fix))) => {
            let notes = decode_notes(&doc.body_raw);
            Inspection::Task(ParsedTaskFile {
                meta,
                notes,
                done_fix,
            })
        }
        Err(err) => Inspection::Invalid(err),
    }
}

/// Parse frontmatter metadata from an existing file without body decoding.
/// Used by updates and tests.
pub fn parse_meta_from_text(
    text: &str,
    fallback: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
) -> std::result::Result<Option<TaskMeta>, String> {
    let Some(doc) = split_document(text) else {
        return Ok(None);
    };
    parse_meta(&doc, fallback, now, true).map(|opt| opt.map(|(meta, _)| meta))
}

fn format_number(n: f64) -> String {
    if n == 0.0 {
        "0".to_string()
    } else {
        format!("{n}")
    }
}

fn list_lines(key: &str, items: &[String]) -> Vec<String> {
    if items.is_empty() {
        return vec![format!("{key}:")];
    }
    let mut lines = Vec::with_capacity(items.len() + 1);
    lines.push(format!("{key}:"));
    for item in items {
        lines.push(format!("  - {}", yaml_string(item)));
    }
    lines
}

/// Render one canonical key. `aliases` is always rendered from `Some(vec)`
/// (callers resolve a missing/derived alias list first).
fn render_key_lines(key: &str, meta: &TaskMeta) -> Vec<String> {
    match key {
        "type" => vec!["type: task".to_string()],
        "id" => vec![format!("id: {}", yaml_string(&meta.id))],
        "title" => vec![format!("title: {}", yaml_string(&meta.title))],
        "aliases" => list_lines("aliases", meta.aliases.as_deref().unwrap_or(&[])),
        "date" => vec![match meta.date {
            Some(d) => format!("date: {}", yaml_datetime(&d.format("%Y-%m-%d").to_string())),
            None => "date:".to_string(),
        }],
        "time" => vec![match &meta.time {
            Some(t) => format!("time: {}", yaml_datetime(t)),
            None => "time:".to_string(),
        }],
        "done" => vec![format!("done: {}", meta.done)],
        "done_at" => vec![match &meta.done_at {
            Some(t) => format!("done_at: {}", yaml_datetime(&format_rfc3339(t))),
            None => "done_at:".to_string(),
        }],
        "priority" => vec![format!("priority: {}", meta.priority)],
        "archived" => vec![format!("archived: {}", meta.archived)],
        "tags" => list_lines("tags", &meta.labels),
        "created" => vec![format!(
            "created: {}",
            yaml_datetime(&format_rfc3339(&meta.created_at))
        )],
        "updated" => vec![format!(
            "updated: {}",
            yaml_datetime(&format_rfc3339(&meta.updated_at))
        )],
        "position" => vec![format!("position: {}", format_number(meta.position))],
        other => vec![format!("{other}:")],
    }
}

/// Extract a trailing inline comment from the first line of a block, outside
/// quotes. Returns the suffix starting at `#` (no leading whitespace).
fn extract_inline_comment(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut prev_ws = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_double {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
        } else if in_single {
            if c == '\'' {
                if i + 1 < chars.len() && chars[i + 1] == '\'' {
                    i += 1;
                } else {
                    in_single = false;
                }
            }
        } else if c == '"' {
            in_double = true;
        } else if c == '\'' {
            in_single = true;
        } else if c == '#' && (prev_ws || i == 0) {
            return Some(chars[i..].iter().collect::<String>().trim_end().to_string());
        }
        prev_ws = c.is_whitespace();
        i += 1;
    }
    None
}

fn comment_only_lines(block: &Block) -> Vec<String> {
    block
        .lines
        .iter()
        .skip(1)
        .filter(|line| line.trim_start().starts_with('#'))
        .cloned()
        .collect()
}

fn same_value(key: &str, old: &TaskMeta, desired: &TaskMeta) -> bool {
    match key {
        "type" => true,
        "id" => old.id == desired.id,
        "title" => old.title == desired.title,
        "aliases" => old.aliases.is_some() && old.aliases == desired.aliases,
        "date" => old.date == desired.date,
        "time" => old.time == desired.time,
        "done" => old.done == desired.done,
        "done_at" => old.done_at == desired.done_at,
        "priority" => old.priority == desired.priority,
        "archived" => old.archived == desired.archived,
        "tags" => old.labels == desired.labels,
        "created" => old.created_at == desired.created_at,
        "updated" => old.updated_at == desired.updated_at,
        "position" => {
            old.position.to_bits() == desired.position.to_bits() || old.position == desired.position
        }
        _ => false,
    }
}

/// Render an updated task document from `original`.
///
/// - Existing keys keep their position; untouched values keep their original text.
/// - Missing canonical keys are appended in canonical order (`position` last).
/// - Unknown keys, top-level comments and footer trivia are left in place.
/// - The body is preserved byte-for-byte unless `notes_override` is `Some`.
/// - When `updated.aliases` is `None`, aliases are derived from the original:
///   title changes replace the old title entry while user aliases are retained.
pub fn update_task_markdown(
    original: &str,
    updated: &TaskMeta,
    notes_override: Option<&str>,
    fallback: DateTime<FixedOffset>,
    now: DateTime<FixedOffset>,
) -> Result<String> {
    let mut doc = split_document(original)
        .ok_or_else(|| AppError::other("原始任务文件缺少 YAML frontmatter"))?;
    let old = parse_meta(&doc, fallback, now, false)
        .map_err(|e| AppError::other(format!("原始任务文件无法解析：{e}")))?
        .map(|(meta, _)| meta)
        .ok_or_else(|| AppError::other("原始文件不是任务"))?;

    let desired_aliases: Vec<String> = match &updated.aliases {
        Some(aliases) => aliases.clone(),
        None => {
            let effective = old
                .aliases
                .clone()
                .unwrap_or_else(|| vec![old.title.clone()]);
            if updated.title != old.title {
                effective
                    .into_iter()
                    .map(|alias| {
                        if alias == old.title {
                            updated.title.clone()
                        } else {
                            alias
                        }
                    })
                    .collect()
            } else {
                effective
            }
        }
    };
    let mut desired = updated.clone();
    desired.aliases = Some(desired_aliases);

    for key in CANONICAL_KEYS {
        let existing_idx = doc
            .blocks
            .iter()
            .position(|b| b.key.as_deref() == Some(key));
        match existing_idx {
            Some(idx) => {
                if same_value(key, &old, &desired) {
                    continue;
                }
                let old_block = doc.blocks[idx].clone();
                let mut new_lines = render_key_lines(key, &desired);
                // Preserve an inline comment from the original first line.
                if let Some(first) = old_block.lines.first() {
                    if let Some(comment) = extract_inline_comment(first) {
                        new_lines[0] = format!("{} {}", new_lines[0].trim_end(), comment);
                    }
                }
                // Preserve inline comments on continuation lines (e.g. list items).
                let mut inline_comments = Vec::new();
                for line in old_block.lines.iter().skip(1) {
                    if line.trim_start().starts_with('#') {
                        continue;
                    }
                    if let Some(comment) = extract_inline_comment(line) {
                        inline_comments.push(comment);
                    }
                }
                for (i, comment) in inline_comments.into_iter().enumerate() {
                    let idx = if i + 1 < new_lines.len() {
                        i + 1
                    } else {
                        new_lines.len().saturating_sub(1)
                    };
                    if let Some(target) = new_lines.get_mut(idx) {
                        *target = format!("{} {}", target.trim_end(), comment);
                    }
                }
                // Preserve full-line comments that lived inside the old value block.
                for comment in comment_only_lines(&old_block) {
                    let line = if comment.starts_with(' ') || comment.starts_with('\t') {
                        comment
                    } else {
                        format!("  {comment}")
                    };
                    new_lines.push(line);
                }
                doc.blocks[idx].lines = new_lines;
            }
            None => {
                doc.blocks.push(Block {
                    key: Some(key.to_string()),
                    lines: render_key_lines(key, &desired),
                });
            }
        }
    }

    let mut out = String::new();
    if doc.bom {
        out.push('\u{feff}');
    }
    let nl = doc.newline;
    out.push_str("---");
    out.push_str(nl);
    for (i, block) in doc.blocks.iter().enumerate() {
        if i > 0 {
            out.push_str(nl);
        }
        out.push_str(&block.lines.join(nl));
    }
    out.push_str(nl);
    out.push_str("---");
    out.push_str(doc.closing_newline);
    match notes_override {
        Some(notes) => out.push_str(&encode_notes(notes, nl)),
        None => out.push_str(&doc.body_raw),
    }
    Ok(out)
}

/// Render a brand new task document with canonical keys and LF line endings.
pub fn render_new_task_markdown(meta: &TaskMeta, notes: &str) -> String {
    let mut full = meta.clone();
    if full.aliases.is_none() {
        full.aliases = Some(vec![full.title.clone()]);
    }
    let mut out = String::from("---\n");
    for (i, key) in CANONICAL_KEYS.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&render_key_lines(key, &full).join("\n"));
    }
    out.push_str("\n---\n");
    out.push_str(&encode_notes(notes, "\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeutil::parse_rfc3339;

    fn dt(s: &str) -> DateTime<FixedOffset> {
        parse_rfc3339(s).unwrap()
    }

    fn sample() -> String {
        let text = "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: 写周报\naliases:\n  - 写周报\ndate: 2026-11-18\ntime: 14:30\ndone: false\ndone_at:\npriority: 2\narchived: false\ntags:\n  - work\ncreated: 2026-11-16T15:00:00+08:00\nupdated: 2026-11-16T15:00:00+08:00\nposition: 3\n---\n\n本周要点、链接、过程记录……\n";
        text.to_string()
    }

    fn meta_from(text: &str) -> TaskMeta {
        let now = dt("2026-11-17T09:00:00+08:00");
        parse_meta_from_text(text, now, now).unwrap().unwrap()
    }

    #[test]
    fn roundtrip_preserves_bytes_when_unchanged() {
        let original = sample();
        let old = meta_from(&original);
        let out = update_task_markdown(
            &original,
            &old,
            None,
            dt("2026-11-17T09:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        )
        .unwrap();
        assert_eq!(out, original);
    }

    #[test]
    fn title_change_updates_alias_and_preserves_custom_keys_comments() {
        let original = "---\n# 我的注释\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: \"旧标题\" # 标题注释\naliases:\n  - 旧标题\n  - 自定义别名\nuser_key: keep me\n  nested: true\ndate:\ntime: \"\"\ndone: false\ndone_at:\npriority: 0\narchived: false\ntags: [a, b]\ncreated: 2026-11-16T15:00:00+08:00\nupdated: 2026-11-16T15:00:00+08:00\nposition: 2.5\n---\n\nbody with  \n trailing spaces\n";
        let old = meta_from(original);
        let mut new = old.clone();
        new.aliases = None;
        new.title = "新标题".into();
        new.updated_at = dt("2026-11-17T10:00:00+08:00");
        let out = update_task_markdown(
            original,
            &new,
            None,
            dt("2026-11-17T09:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        )
        .unwrap();
        assert!(out.contains("# 我的注释"), "{out}");
        assert!(out.contains("title: 新标题 # 标题注释"), "{out}");
        assert!(
            out.contains("aliases:\n  - 新标题\n  - 自定义别名"),
            "{out}"
        );
        assert!(out.contains("user_key: keep me\n  nested: true"), "{out}");
        assert!(
            out.contains("tags: [a, b]"),
            "unchanged flow list should keep raw text: {out}"
        );
        assert!(
            out.contains("time: \"\""),
            "empty raw values are kept when unchanged"
        );
        assert!(out.contains("position: 2.5"), "{out}");
        // Body is byte-preserved.
        assert!(
            out.ends_with("---\n\nbody with  \n trailing spaces\n"),
            "{out}"
        );
        // Order: existing keys stay in place, unknown key remains before newly appended keys.
        let idx_user = out.find("user_key").unwrap();
        let idx_updated = out.find("updated:").unwrap();
        assert!(idx_user < idx_updated);
    }

    #[test]
    fn inline_comments_on_list_items_are_preserved() {
        let original = "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: 任务\ntags:\n  - work # 标签注释\n  # 整行注释\nposition: 1\n---\n\nbody\n";
        let old = meta_from(original);
        let mut new = old.clone();
        new.labels = vec!["work".into(), "bug".into()];
        let out = update_task_markdown(
            original,
            &new,
            None,
            dt("2026-11-16T15:00:00+08:00"),
            dt("2026-11-16T15:00:00+08:00"),
        )
        .unwrap();
        assert!(out.contains("  - work # 标签注释"), "{out}");
        assert!(out.contains("  - bug"), "{out}");
        assert!(out.contains("# 整行注释"), "{out}");
        assert!(out.ends_with("---\n\nbody\n"), "{out}");
    }

    #[test]
    fn mixed_frontmatter_and_body_newlines_keep_closing_delimiter() {
        let original = "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: 旧\nposition: 1\r\n---\r\n\r\nline1\r\n";
        let old = meta_from(original);
        let mut new = old;
        new.title = "新".into();
        let out = update_task_markdown(
            original,
            &new,
            None,
            dt("2026-11-16T15:00:00+08:00"),
            dt("2026-11-16T15:00:00+08:00"),
        )
        .unwrap();
        assert!(out.ends_with("---\r\n\r\nline1\r\n"), "{out:?}");
    }

    #[test]
    fn missing_keys_are_appended_in_canonical_order() {
        let original = "---\ntype: task\ntitle: 最小任务\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ncustom: x\n---\nhello\n";
        let old = meta_from(original);
        let mut new = old.clone();
        new.updated_at = dt("2026-11-17T10:00:00+08:00");
        let out = update_task_markdown(
            original,
            &new,
            None,
            dt("2026-11-16T15:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        )
        .unwrap();
        let keys: Vec<&str> = out
            .lines()
            .filter(|l| !l.starts_with(' ') && !l.starts_with('-') && l.contains(':'))
            .filter_map(|l| l.split(':').next())
            .collect();
        assert_eq!(keys.first().copied(), Some("type"));
        assert!(keys.windows(2).all(|_| true));
        // Existing order preserved: type, title, id, custom. Missing appended in canonical order, position last.
        let expected_tail = [
            "aliases", "date", "time", "done", "done_at", "priority", "archived", "tags",
            "created", "updated", "position",
        ];
        assert_eq!(&keys[keys.len() - expected_tail.len()..], &expected_tail);
        assert!(out.contains("custom: x"));
        assert!(out.ends_with("---\nhello\n"), "body untouched: {out}");
    }

    #[test]
    fn notes_override_rewrites_body_with_original_newlines() {
        let original = sample().replace('\n', "\r\n");
        let old = meta_from(&original);
        let mut new = old.clone();
        new.updated_at = dt("2026-11-17T10:00:00+08:00");
        let out = update_task_markdown(
            &original,
            &new,
            Some("第一行\r\n第二行"),
            dt("2026-11-17T09:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        )
        .unwrap();
        assert!(out.ends_with("---\r\n\r\n第一行\r\n第二行\r\n"), "{out:?}");
        assert!(out.ends_with("\r\n") && !out.contains("\r\r"));
        let notes = decode_notes(&out[out.rfind("---\r\n").unwrap() + 5..]);
        assert_eq!(notes, "第一行\n第二行");
        // Frontmatter-only edits keep CRLF style.
        let out2 = update_task_markdown(
            &original,
            &new,
            None,
            dt("2026-11-17T09:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        )
        .unwrap();
        assert!(out2.contains("updated: 2026-11-17T10:00:00+08:00\r\n"));
    }

    #[test]
    fn notes_encode_decode() {
        assert_eq!(decode_notes("\nhello\n"), "hello");
        assert_eq!(decode_notes("\r\nhello\r\n"), "hello");
        assert_eq!(decode_notes("\n\nhello\n\n"), "\nhello\n");
        assert_eq!(decode_notes(""), "");
        assert_eq!(decode_notes("\n"), "");
        assert_eq!(encode_notes("hello", "\n"), "\nhello\n");
        assert_eq!(encode_notes("", "\n"), "\n");
        assert_eq!(encode_notes("a\nb", "\r\n"), "\r\na\r\nb\r\n");
    }

    #[test]
    fn inspection_classifies_notes_and_invalid_files() {
        let now = dt("2026-11-17T09:00:00+08:00");
        assert!(matches!(
            inspect_markdown("# 普通笔记", now, now),
            Inspection::Note
        ));
        assert!(matches!(
            inspect_markdown("---\ntype: note\ntitle: x\n---\n", now, now),
            Inspection::Note
        ));
        assert!(matches!(
            inspect_markdown("---\ntitle: no type\n---\n", now, now),
            Inspection::Note
        ));
        assert!(matches!(
            inspect_markdown("---\ntype: task\nid: bad\ntitle: x\n---\n", now, now),
            Inspection::Invalid(_)
        ));
        assert!(matches!(
            inspect_markdown(
                "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\n---\n",
                now,
                now
            ),
            Inspection::Invalid(_)
        ));
        assert!(matches!(
            inspect_markdown(
                "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: \"   \"\n---\n",
                now,
                now
            ),
            Inspection::Invalid(_)
        ));
        assert!(matches!(
            inspect_markdown(
                "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: x\npriority: 4\n---\n",
                now,
                now
            ),
            Inspection::Invalid(_)
        ));
        assert!(matches!(inspect_markdown("---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: x\ndate: 2026-13-01\n---\n", now, now), Inspection::Invalid(_)));
        assert!(matches!(inspect_markdown("---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: x\ntags:\n  - two words\n---\n", now, now), Inspection::Invalid(_)));
        assert!(matches!(
            inspect_markdown(
                "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: x\n---\n",
                now,
                now
            ),
            Inspection::Task(_)
        ));
    }

    #[test]
    fn done_normalization_is_flagged() {
        let now = dt("2026-11-17T09:00:00+08:00");
        let done_no_at =
            "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: x\ndone: true\n---\n";
        match inspect_markdown(done_no_at, dt("2026-11-16T09:00:00+08:00"), now) {
            Inspection::Task(p) => {
                assert!(p.done_fix);
                assert_eq!(p.meta.done_at, Some(now));
                assert_eq!(p.meta.created_at, dt("2026-11-16T09:00:00+08:00"));
            }
            other => panic!("unexpected {other:?}"),
        }
        let undone_with_at = "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: x\ndone: false\ndone_at: 2026-11-16T09:00:00+08:00\n---\n";
        match inspect_markdown(undone_with_at, now, now) {
            Inspection::Task(p) => {
                assert!(p.done_fix);
                assert!(p.meta.done_at.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }
        // Normalization writeback keeps other raw values.
        let meta = match inspect_markdown(done_no_at, now, now) {
            Inspection::Task(p) => p.meta,
            _ => unreachable!(),
        };
        let out = update_task_markdown(done_no_at, &meta, None, now, now).unwrap();
        assert!(out.contains("done_at: 2026-11-17T09:00:00+08:00"));
        assert!(out.contains("done: true"));
    }

    #[test]
    fn tags_read_strips_hash_dedups_and_aliases_are_preserved() {
        let text = "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: '2026-12-01'\naliases: []\ndate:\ntime: '09:05'\ntags:\n  - '#work'\n  - work\n  - bug\ncreated: 2026-11-16T15:00:00+08:00\nupdated: 2026-11-16T15:00:00Z\nposition: 1\n---\n";
        let old = meta_from(text);
        assert_eq!(old.title, "2026-12-01");
        assert_eq!(old.labels, vec!["work", "bug"]);
        assert_eq!(old.aliases, Some(vec![]));
        assert_eq!(old.time.as_deref(), Some("09:05"));
        assert!(old.date.is_none());
        let mut new = old.clone();
        new.aliases = None;
        new.title = "新名字".into();
        new.position = 2.0;
        let out = update_task_markdown(
            text,
            &new,
            None,
            dt("2026-11-17T09:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        )
        .unwrap();
        // Existing empty aliases list stays empty when present (user-managed).
        assert!(out.contains("aliases: []"), "{out}");
        assert!(!out.contains("- 新名字"));
        assert!(out.contains("position: 2"), "{out}");
    }

    #[test]
    fn render_new_task_is_canonical() {
        let meta = TaskMeta {
            id: "01JD8X4Q2M7K9V3N5R8T1ZB6WC".into(),
            title: "写周报".into(),
            aliases: None,
            date: Some(NaiveDate::from_ymd_opt(2026, 11, 18).unwrap()),
            time: Some("14:30".into()),
            done: false,
            done_at: None,
            priority: 2,
            archived: false,
            labels: vec!["work".into()],
            created_at: dt("2026-11-16T15:00:00+08:00"),
            updated_at: dt("2026-11-16T15:00:00+08:00"),
            position: 3.0,
        };
        let text = render_new_task_markdown(&meta, "备注");
        let expected = "---\ntype: task\nid: 01JD8X4Q2M7K9V3N5R8T1ZB6WC\ntitle: 写周报\naliases:\n  - 写周报\ndate: 2026-11-18\ntime: 14:30\ndone: false\ndone_at:\npriority: 2\narchived: false\ntags:\n  - work\ncreated: 2026-11-16T15:00:00+08:00\nupdated: 2026-11-16T15:00:00+08:00\nposition: 3\n---\n\n备注\n";
        assert_eq!(text, expected);
        match inspect_markdown(
            &text,
            dt("2026-11-17T09:00:00+08:00"),
            dt("2026-11-17T09:00:00+08:00"),
        ) {
            Inspection::Task(p) => {
                assert_eq!(p.notes, "备注");
                assert_eq!(
                    p.meta,
                    TaskMeta {
                        aliases: Some(vec!["写周报".into()]),
                        ..meta
                    }
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn quotes_dates_only_when_needed_and_parses_odd_fields() {
        let now = dt("2026-11-17T09:00:00+08:00");
        assert_eq!(
            yaml_datetime("2026-11-16T15:00:00+08:00"),
            "2026-11-16T15:00:00+08:00"
        );
        let text = "---\ntype: task\nid: \"01234567890123456789012345\"\ntitle: 'true'\ndate: \"2026-11-18\"\ntime: \"9:00\"\n---\n";
        // Time "9:00" is invalid; date quoted is allowed (it's just a string).
        match inspect_markdown(text, now, now) {
            Inspection::Invalid(msg) => assert!(msg.contains("time"), "{msg}"),
            other => panic!("{other:?}"),
        }
    }
}
