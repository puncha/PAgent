//! Trash management subcommands (`pagent trash ...`).

use std::path::Path;

use clap::{Args, Subcommand};
use pagent_core::model::{TrashEntry, TrashPurgeInfo};
use pagent_core::{AppError, Result};

use crate::{emit_json, open_store, resolve_config};

#[derive(Subcommand, Debug)]
pub(crate) enum TrashCmd {
    /// 列出回收站中的文件
    List,
    /// 恢复回收站中的任务（文件名、任务 ID 或唯一前缀）
    Restore(RestoreArgs),
    /// 永久清空回收站（需要 --yes 显式确认）
    Purge(PurgeArgs),
}

#[derive(Args, Debug)]
pub(crate) struct RestoreArgs {
    /// 回收站文件名、`.pagent/trash/` 相对路径，或任务 ID / 唯一前缀（至少 4 位）
    target: String,
}

#[derive(Args, Debug)]
pub(crate) struct PurgeArgs {
    /// 确认永久清空回收站（必填）
    #[arg(long)]
    yes: bool,
}

/// Dispatch a `pagent trash ...` subcommand.
pub(crate) fn run(cmd: TrashCmd, vault: Option<&Path>, json: bool) -> Result<()> {
    match cmd {
        TrashCmd::List => {
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            let entries = store.trash()?;
            if json {
                emit_json(&entries)?;
            } else {
                print_trash_human(&entries);
            }
        }
        TrashCmd::Restore(args) => {
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            let task = store.restore_trash(&args.target)?;
            if json {
                emit_json(&task)?;
            } else {
                println!("已恢复 {} {}", task.id, task.title);
                println!("  文件：{}", task.path);
                if task.archived {
                    println!("  状态：已归档");
                }
                if task.done {
                    println!("  状态：已完成");
                }
            }
        }
        TrashCmd::Purge(args) => {
            if !args.yes {
                return Err(AppError::validation(
                    "清空回收站会永久删除全部条目，必须同时提供 --yes 确认",
                ));
            }
            let config = resolve_config(vault)?;
            let mut store = open_store(&config)?;
            let info = TrashPurgeInfo {
                purged: store.purge_trash()?,
            };
            if json {
                emit_json(&info)?;
            } else if info.purged == 0 {
                println!("回收站已经是空的。");
            } else {
                println!("已清空回收站（{} 个文件）。", info.purged);
            }
        }
    }
    Ok(())
}

fn print_trash_human(entries: &[TrashEntry]) {
    if entries.is_empty() {
        println!("回收站是空的。");
        return;
    }
    for entry in entries {
        if !entry.valid {
            println!(
                "{}  [无效] {}",
                entry.name,
                entry.error.as_deref().unwrap_or("不是有效任务文件")
            );
            continue;
        }
        let title = entry.title.as_deref().unwrap_or(&entry.name);
        let when = match (entry.date, entry.time.as_deref()) {
            (Some(d), Some(t)) => format!("{d} {t}"),
            (Some(d), None) => d.format("%Y-%m-%d").to_string(),
            (None, Some(t)) => format!("Inbox {t}"),
            (None, None) => "Inbox".to_string(),
        };
        let mut flags = String::new();
        if entry.done == Some(true) {
            flags.push_str("  已完成");
        }
        if entry.archived == Some(true) {
            flags.push_str("  已归档");
        }
        let labels = if entry.labels.is_empty() {
            String::new()
        } else {
            format!(
                "  {}",
                entry
                    .labels
                    .iter()
                    .map(|l| format!("#{l}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        println!("{}  {}  {}{}{}", entry.name, title, when, flags, labels);
    }
    println!("\n共 {} 个文件", entries.len());
}
