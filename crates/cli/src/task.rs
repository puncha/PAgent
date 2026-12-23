//! Task-management subcommands (`pagent task ...`).

use std::path::Path;

use chrono::{Duration, NaiveDate};
use clap::{Args, Subcommand};
use pagent_core::labels::normalize_label_list;
use pagent_core::model::{
    CheckIssue, CheckReport, DeletedTask, Label, ListScope, NewTask, Task, TaskChanges,
};
use pagent_core::timeutil::{format_date_cn, parse_date, parse_time, today};
use pagent_core::{AppError, Result, VaultStore};
use serde_json::json;

use crate::{emit_json, open_store, resolve_config};

#[derive(Subcommand, Debug)]
pub(crate) enum TaskCmd {
    /// 新建任务（默认放入 Inbox）
    Add(AddArgs),
    /// 列出任务（默认：今天 + Inbox）
    Ls(LsArgs),
    /// 查看任务详情（含备注与文件路径）
    Show(IdArg),
    /// 修改任务
    Update(UpdateArgs),
    /// 标记为已完成
    Done(IdArg),
    /// 重新打开已完成的任务
    Reopen(IdArg),
    /// 归档任务
    Archive(IdArg),
    /// 从归档恢复任务
    Restore(IdArg),
    /// 永久删除任务（文件移入 .pagent/trash/）；--json 模式需要 --yes
    Rm(RmArgs),
    /// 规则检查（超载日、Inbox 积压、陈旧任务、vault 文件问题）
    Check,
    /// 查看或管理标签与颜色
    Labels(LabelsArgs),
}

#[derive(Args, Debug)]
pub(crate) struct IdArg {
    /// 任务 ID 或其唯一前缀（至少 4 位）
    id: String,
}

#[derive(Args, Debug)]
pub(crate) struct AddArgs {
    /// 任务标题
    title: String,
    /// 日期（YYYY-MM-DD，也支持 today/tomorrow/yesterday）；不指定则进 Inbox
    #[arg(long, value_name = "DATE", conflicts_with = "inbox")]
    date: Option<String>,
    /// 直接放入 Inbox（默认行为）
    #[arg(long)]
    inbox: bool,
    /// 显示用时间（HH:MM）
    #[arg(long, value_name = "TIME")]
    time: Option<String>,
    /// 优先级：0 无，1 低，2 中，3 高
    #[arg(long, value_name = "0-3")]
    priority: Option<String>,
    /// 标签（可重复；也可以逗号分隔）
    #[arg(long = "label", value_name = "LABEL")]
    labels: Vec<String>,
    /// Markdown 备注正文
    #[arg(long, value_name = "MARKDOWN")]
    notes: Option<String>,
}

#[derive(Args, Debug)]
pub(crate) struct LsArgs {
    /// 今天的任务
    #[arg(long)]
    today: bool,
    /// 本周（周一到周日）的任务
    #[arg(long)]
    week: bool,
    /// 起始日期（含）
    #[arg(long, value_name = "DATE")]
    from: Option<String>,
    /// 结束日期（含）
    #[arg(long, value_name = "DATE")]
    to: Option<String>,
    /// 仅 Inbox（无日期）任务
    #[arg(long)]
    inbox: bool,
    /// 按标签筛选（多个标签需同时具备）
    #[arg(long = "label", value_name = "LABEL")]
    labels: Vec<String>,
    /// 仅已完成
    #[arg(long, conflicts_with = "undone")]
    done: bool,
    /// 仅未完成
    #[arg(long, conflicts_with = "done")]
    undone: bool,
    /// 归档列表
    #[arg(long)]
    archived: bool,
}

#[derive(Args, Debug)]
pub(crate) struct UpdateArgs {
    /// 任务 ID 或其唯一前缀
    id: String,
    /// 新标题
    #[arg(long, value_name = "TITLE")]
    title: Option<String>,
    /// 新日期（YYYY-MM-DD）；`none` 表示移入 Inbox
    #[arg(long, value_name = "DATE")]
    date: Option<String>,
    /// 新时间（HH:MM）；`none` 表示清空
    #[arg(long, value_name = "TIME")]
    time: Option<String>,
    /// 新优先级（0–3）
    #[arg(long, value_name = "0-3")]
    priority: Option<String>,
    /// 整体替换标签（可重复）
    #[arg(long = "label", value_name = "LABEL", conflicts_with = "clear_labels")]
    labels: Vec<String>,
    /// 清空所有标签
    #[arg(long)]
    clear_labels: bool,
    /// 替换备注正文
    #[arg(long, value_name = "MARKDOWN")]
    notes: Option<String>,
}

#[derive(Args, Debug)]
pub(crate) struct RmArgs {
    /// 任务 ID 或其唯一前缀
    id: String,
    /// 确认删除（--json 模式必填）
    #[arg(long)]
    yes: bool,
}

#[derive(Args, Debug)]
pub(crate) struct LabelsArgs {
    #[command(subcommand)]
    command: Option<LabelsCmd>,
}

#[derive(Subcommand, Debug)]
enum LabelsCmd {
    /// 列出标签与颜色
    List,
    /// 在 labels.yaml 中新建标签
    Add {
        name: String,
        /// 颜色 #rrggbb（默认由标签名确定性生成）
        #[arg(long)]
        color: Option<String>,
    },
    /// 重命名标签（同步更新所有任务文件）
    Rename {
        old: String,
        new: String,
        /// 同时指定新颜色 #rrggbb
        #[arg(long)]
        color: Option<String>,
    },
    /// 修改标签颜色
    SetColor { name: String, color: String },
    /// 删除标签（从所有任务文件和 labels.yaml 中移除）
    Remove { name: String },
}

/// Dispatch a `pagent task ...` subcommand.
pub(crate) fn run(cmd: TaskCmd, vault: Option<&Path>, json: bool) -> Result<()> {
    match cmd {
        TaskCmd::Add(args) => {
            let config = resolve_config(vault)?;
            let date = match args.date.as_deref() {
                Some(raw) => Some(parse_date_arg(raw)?),
                None => None,
            };
            let priority = parse_priority(args.priority.as_deref())?;
            let labels = flatten_labels(&args.labels)?;
            let mut store = open_store(&config)?;
            let task = store.add(NewTask {
                title: args.title,
                notes: args.notes.unwrap_or_default(),
                date,
                time: args.time,
                priority,
                labels,
            })?;
            if json {
                emit_json(&task)?;
            } else {
                println!("已添加 {} {}", task.id, task.title);
                println!("  {}", task_summary_line(&task));
            }
            Ok(())
        }
        TaskCmd::Ls(args) => {
            let config = resolve_config(vault)?;
            let labels = flatten_labels(&args.labels)?;
            let scope = ListScope {
                today: args.today,
                week: args.week,
                from: match args.from.as_deref() {
                    Some(raw) => Some(parse_date_arg(raw)?),
                    None => None,
                },
                to: match args.to.as_deref() {
                    Some(raw) => Some(parse_date_arg(raw)?),
                    None => None,
                },
                inbox: args.inbox,
                archived: args.archived,
                labels,
                done: if args.done {
                    Some(true)
                } else if args.undone {
                    Some(false)
                } else {
                    None
                },
            };
            let mut store = open_store(&config)?;
            let tasks = store.list(&scope)?;
            if json {
                emit_json(&tasks)?;
            } else {
                let all_ids = store.all_task_ids()?;
                if tasks.is_empty() {
                    println!("没有符合条件的任务。");
                } else {
                    for task in &tasks {
                        let prefix = short_prefix(&task.id, &all_ids);
                        println!("{}", human_ls_line(&prefix, task));
                    }
                    println!("\n共 {} 个任务", tasks.len());
                }
            }
            Ok(())
        }
        TaskCmd::Show(IdArg { id }) => {
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            let task = store.show(&id)?;
            if json {
                emit_json(&task)?;
            } else {
                print_task_human(&task);
            }
            Ok(())
        }
        TaskCmd::Update(args) => {
            let config = resolve_config(vault)?;
            let mut changes = TaskChanges::default();
            if let Some(title) = args.title {
                changes.title = Some(title);
            }
            if let Some(raw) = args.date.as_deref() {
                if raw.trim().eq_ignore_ascii_case("none")
                    || raw.trim().eq_ignore_ascii_case("inbox")
                {
                    changes.date = Some(None);
                } else {
                    changes.date = Some(Some(parse_date_arg(raw)?));
                }
            }
            if let Some(raw) = args.time.as_deref() {
                if raw.trim().eq_ignore_ascii_case("none") {
                    changes.time = Some(None);
                } else {
                    let t = parse_time(raw).ok_or_else(|| {
                        AppError::validation(format!("时间必须是 HH:MM 或 none：{raw}"))
                    })?;
                    changes.time = Some(Some(t));
                }
            }
            if let Some(raw) = args.priority.as_deref() {
                changes.priority = Some(parse_priority(Some(raw))?);
            }
            if args.clear_labels {
                changes.labels = Some(Vec::new());
            } else if !args.labels.is_empty() {
                changes.labels = Some(flatten_labels(&args.labels)?);
            }
            if let Some(notes) = args.notes {
                changes.notes = Some(notes);
            }
            if changes.title.is_none()
                && changes.date.is_none()
                && changes.time.is_none()
                && changes.priority.is_none()
                && changes.labels.is_none()
                && changes.notes.is_none()
            {
                return Err(AppError::validation("没有指定要修改的字段（可用 --title/--date/--time/--priority/--label/--clear-labels/--notes）"));
            }
            let mut store = open_store(&config)?;
            let task = store.update(&args.id, changes)?;
            if json {
                emit_json(&task)?;
            } else {
                println!("已更新 {} {}", task.id, task.title);
                println!("  {}", task_summary_line(&task));
            }
            Ok(())
        }
        TaskCmd::Done(IdArg { id }) => {
            simple_task_op(vault, json, "已完成", |s| s.set_done(&id, true))
        }
        TaskCmd::Reopen(IdArg { id }) => {
            simple_task_op(vault, json, "已重新打开", |s| s.set_done(&id, false))
        }
        TaskCmd::Archive(IdArg { id }) => {
            simple_task_op(vault, json, "已归档", |s| s.archive(&id))
        }
        TaskCmd::Restore(IdArg { id }) => {
            simple_task_op(vault, json, "已恢复", |s| s.restore(&id))
        }
        TaskCmd::Rm(args) => {
            if json && !args.yes {
                return Err(AppError::validation(
                    "--json 模式下删除任务必须同时提供 --yes 确认",
                ));
            }
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            let deleted: DeletedTask = store.delete(&args.id)?;
            if json {
                let value = json!({
                    "deleted": true,
                    "id": deleted.id,
                    "path": deleted.path,
                    "trash_path": deleted.trash_path,
                });
                emit_json(&value)?;
            } else {
                println!("已删除 {}（文件已移入 {}）", deleted.id, deleted.trash_path);
            }
            Ok(())
        }
        TaskCmd::Check => {
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            let report = store.check()?;
            if json {
                emit_json(&report)?;
            } else {
                print_check_human(&report);
            }
            Ok(())
        }
        TaskCmd::Labels(LabelsArgs { command }) => {
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            match command.unwrap_or(LabelsCmd::List) {
                LabelsCmd::List => {
                    let labels = store.labels()?;
                    if json {
                        emit_json(&labels)?;
                    } else if labels.is_empty() {
                        println!("还没有标签。");
                    } else {
                        for label in &labels {
                            println!("{}\t{}", label.name, label.color);
                        }
                    }
                }
                LabelsCmd::Add { name, color } => {
                    let color = color.as_deref().filter(|c| !c.trim().is_empty());
                    let label = store.create_label(&name, color)?;
                    emit_label_result(&label, json, "已创建标签")?;
                }
                LabelsCmd::Rename { old, new, color } => {
                    let color = color.as_deref().filter(|c| !c.trim().is_empty());
                    let label = store.update_label(&old, Some(&new), color)?;
                    emit_label_result(&label, json, "已重命名标签")?;
                }
                LabelsCmd::SetColor { name, color } => {
                    let label = store.update_label(&name, None, Some(&color))?;
                    emit_label_result(&label, json, "已修改标签颜色")?;
                }
                LabelsCmd::Remove { name } => {
                    store.delete_label(&name)?;
                    if json {
                        emit_json(&json!({ "deleted": true, "name": name }))?;
                    } else {
                        println!("已删除标签 {name}");
                    }
                }
            }
            Ok(())
        }
    }
}

fn emit_label_result(label: &Label, json: bool, verb: &str) -> Result<()> {
    if json {
        emit_json(label)
    } else {
        println!("{verb} {} {}", label.name, label.color);
        Ok(())
    }
}

fn simple_task_op(
    vault: Option<&Path>,
    json: bool,
    verb: &str,
    op: impl FnOnce(&mut VaultStore) -> Result<Task>,
) -> Result<()> {
    let config = resolve_config(vault)?;
    let mut store = open_store(&config)?;
    let task = op(&mut store)?;
    if json {
        emit_json(&task)?;
    } else {
        println!("{verb} {} {}", task.id, task.title);
        println!("  {}", task_summary_line(&task));
    }
    Ok(())
}

fn parse_date_arg(raw: &str) -> Result<NaiveDate> {
    let text = raw.trim();
    match text.to_ascii_lowercase().as_str() {
        "today" => Ok(today()),
        "tomorrow" => Ok(today() + Duration::days(1)),
        "yesterday" => Ok(today() - Duration::days(1)),
        _ => parse_date(text).ok_or_else(|| {
            AppError::validation(format!(
                "日期必须是 YYYY-MM-DD（或 today/tomorrow/yesterday）：{raw}"
            ))
        }),
    }
}

fn parse_priority(raw: Option<&str>) -> Result<u8> {
    match raw {
        None => Ok(0),
        Some(text) => match text.trim() {
            "0" => Ok(0),
            "1" => Ok(1),
            "2" => Ok(2),
            "3" => Ok(3),
            other => Err(AppError::validation(format!(
                "priority 必须是 0–3 的整数：{other}"
            ))),
        },
    }
}

/// Flatten repeated `--label` values, also allowing comma-separated shortcuts.
fn flatten_labels(values: &[String]) -> Result<Vec<String>> {
    let mut flattened: Vec<&str> = Vec::new();
    for value in values {
        for part in value.split(',') {
            if !part.trim().is_empty() {
                flattened.push(part);
            }
        }
    }
    normalize_label_list(flattened)
}

fn short_prefix(id: &str, all_ids: &[String]) -> String {
    if !id.is_ascii() {
        return id.to_string();
    }
    for len in 6..=id.len() {
        let prefix = &id[..len];
        if all_ids
            .iter()
            .filter(|other| other.starts_with(prefix))
            .count()
            == 1
        {
            return prefix.to_string();
        }
    }
    id.to_string()
}

fn priority_marks(priority: u8) -> &'static str {
    match priority {
        1 => "!",
        2 => "!!",
        3 => "!!!",
        _ => "",
    }
}

fn priority_name(priority: u8) -> &'static str {
    match priority {
        1 => "低",
        2 => "中",
        3 => "高",
        _ => "无",
    }
}

fn task_when(task: &Task) -> String {
    match (task.date, task.time.as_deref()) {
        (Some(d), Some(t)) => format!("{d} {t}"),
        (Some(d), None) => d.format("%Y-%m-%d").to_string(),
        (None, Some(t)) => format!("Inbox {t}"),
        (None, None) => "Inbox".to_string(),
    }
}

fn task_summary_line(task: &Task) -> String {
    let mut parts = vec![task_when(task)];
    let marks = priority_marks(task.priority);
    if !marks.is_empty() {
        parts.push(marks.to_string());
    }
    if task.done {
        parts.push("已完成".to_string());
    }
    if task.archived {
        parts.push("已归档".to_string());
    }
    let labels = if task.labels.is_empty() {
        String::new()
    } else {
        format!(
            "  {}",
            task.labels
                .iter()
                .map(|l| format!("#{l}"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    format!("{}  {}{}", task.title, parts.join("  "), labels)
}

fn human_ls_line(prefix: &str, task: &Task) -> String {
    let check = if task.done { "[x]" } else { "[ ]" };
    let marks = priority_marks(task.priority);
    let prio = if marks.is_empty() {
        String::new()
    } else {
        format!(" {marks}")
    };
    let labels = if task.labels.is_empty() {
        String::new()
    } else {
        format!(
            "  {}",
            task.labels
                .iter()
                .map(|l| format!("#{l}"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let archived = if task.archived { "  (归档)" } else { "" };
    format!(
        "{prefix}  {check} {}{prio}  {}{labels}{archived}",
        task.title,
        task_when(task)
    )
}

fn print_task_human(task: &Task) {
    println!("ID:       {}", task.id);
    println!("标题:     {}", task.title);
    match task.date {
        Some(d) => println!(
            "日期:     {}（{}）",
            d.format("%Y-%m-%d"),
            format_date_cn(d)
        ),
        None => println!("日期:     Inbox"),
    }
    println!("时间:     {}", task.time.as_deref().unwrap_or("—"));
    println!(
        "优先级:   {}（{}）",
        priority_name(task.priority),
        task.priority
    );
    if task.done {
        match &task.done_at {
            Some(at) => println!("状态:     已完成（{}）", at.to_rfc3339()),
            None => println!("状态:     已完成"),
        }
    } else {
        println!("状态:     未完成");
    }
    println!("归档:     {}", if task.archived { "是" } else { "否" });
    if task.labels.is_empty() {
        println!("标签:     —");
    } else {
        println!(
            "标签:     {}",
            task.labels
                .iter()
                .map(|l| format!("#{l}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    println!("位置:     {}", task.position);
    println!("创建:     {}", task.created_at.to_rfc3339());
    println!("更新:     {}", task.updated_at.to_rfc3339());
    println!("文件:     {}", task.path);
    println!("备注:");
    if task.notes.is_empty() {
        println!("  （无）");
    } else {
        for line in task.notes.lines() {
            println!("  {line}");
        }
    }
}

fn print_check_human(report: &CheckReport) {
    if report.issues.is_empty() {
        println!("一切正常，没有发现问题。");
        return;
    }
    for CheckIssue {
        kind,
        message,
        task_id,
        path,
    } in &report.issues
    {
        let mut extra = String::new();
        if let Some(id) = task_id {
            extra.push_str(&format!(" [任务 {id}]"));
        }
        if let Some(path) = path {
            extra.push_str(&format!(" [{path}]"));
        }
        println!("- [{kind}] {message}{extra}");
    }
    println!("\n共 {} 个问题", report.issues.len());
}
