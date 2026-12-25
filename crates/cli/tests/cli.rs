//! End-to-end CLI tests using the compiled `pagent` binary.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, Local};
use serde_json::{json, Value};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pagent")
}

fn today_str() -> String {
    Local::now().date_naive().format("%Y-%m-%d").to_string()
}

fn offset_day(days: i64) -> String {
    (Local::now().date_naive() + ChronoDuration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

/// Extract the subcommand names listed in a `--help` screen's `Commands:` block.
fn listed_subcommands(help: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_commands = false;
    for line in help.lines() {
        let trimmed = line.trim();
        if trimmed == "Commands:" {
            in_commands = true;
            continue;
        }
        if in_commands {
            if trimmed.is_empty() {
                break;
            }
            if let Some(first) = trimmed.split_whitespace().next() {
                out.push(first.to_string());
            }
        }
    }
    out
}

struct Env {
    _dir: tempfile::TempDir,
    vault: PathBuf,
    appdata: PathBuf,
    localappdata: PathBuf,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("MyVault");
        let appdata = dir.path().join("appdata");
        let localappdata = dir.path().join("localappdata");
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&localappdata).unwrap();
        Self {
            _dir: dir,
            vault,
            appdata,
            localappdata,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(bin());
        cmd.env("APPDATA", &self.appdata)
            .env("LOCALAPPDATA", &self.localappdata)
            .env("XDG_CONFIG_HOME", &self.appdata)
            .env("XDG_CACHE_HOME", &self.localappdata);
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn init(&self) -> Value {
        let out = self.run(&["vault", "init", self.vault.to_str().unwrap(), "--json"]);
        assert!(
            out.status.success(),
            "init failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn ok_json(&self, args: &[&str]) -> Value {
        let mut full = args.to_vec();
        full.push("--json");
        let out = self.run(&full);
        assert!(
            out.status.success(),
            "command {args:?} failed (status {:?}): stdout={} stderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "invalid JSON output for {args:?}: {e}: {}",
                String::from_utf8_lossy(&out.stdout)
            )
        })
    }

    fn fail_json(&self, args: &[&str]) -> (i32, Value) {
        let mut full = args.to_vec();
        full.push("--json");
        let out = self.run(&full);
        let code = out.status.code().unwrap_or(-1);
        assert_ne!(code, 0, "expected failure for {args:?}");
        let value: Value = serde_json::from_slice(&out.stdout)
            .or_else(|_| serde_json::from_slice(&out.stderr))
            .unwrap_or_else(|e| {
                panic!(
                    "error output is not JSON for {args:?}: {e}; stderr={}",
                    String::from_utf8_lossy(&out.stderr)
                )
            });
        // Errors must go to stderr, never stdout.
        assert!(
            out.stdout.is_empty(),
            "error leaked to stdout for {args:?}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        (code, value)
    }

    fn ok_text(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "command {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

#[test]
fn vault_init_creates_structure_and_supports_tasks_dir() {
    let env = Env::new();
    let info = env.init();
    assert_eq!(
        info["vault"].as_str().unwrap().to_lowercase(),
        fs::canonicalize(&env.vault)
            .unwrap()
            .to_string_lossy()
            .to_lowercase()
    );
    assert_eq!(info["tasks_dir"], "Tasks");
    let config_path = PathBuf::from(info["config_path"].as_str().unwrap());
    assert!(config_path.is_file());
    let config_text = fs::read_to_string(&config_path).unwrap();
    assert!(
        config_text.contains("tasks_dir = \"Tasks\""),
        "{config_text}"
    );
    assert!(env.vault.join(".pagent").join("labels.yaml").is_file());
    assert!(env.vault.join("Tasks").join("Tasks.base").is_file());
    assert!(env.vault.join("Tasks").join("Tasks.base").is_file());
    let base = fs::read_to_string(env.vault.join("Tasks").join("Tasks.base")).unwrap();
    assert!(
        base.contains("今天") && base.contains("本周") && base.contains("Inbox"),
        "{base}"
    );
    // The index cache lives under LOCALAPPDATA in a hashed vault directory.
    let vaults_dir = env.localappdata.join("pagent").join("vaults");
    let entries: Vec<_> = fs::read_dir(&vaults_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].file_name().unwrap().to_string_lossy().len(), 16);
    assert!(entries[0].join("index.db").is_file());
    assert!(
        entries[0].join("write.lock").exists(),
        "lock file created on first write"
    );

    // Re-initializing never overwrites Tasks.base or existing task files.
    fs::write(
        env.vault.join("Tasks").join("Tasks.base"),
        "user customized base\n",
    )
    .unwrap();
    let out = env.run(&[
        "vault",
        "init",
        env.vault.to_str().unwrap(),
        "--tasks-dir",
        "Work/Tasks",
        "--json",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let info: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(info["tasks_dir"], "Work/Tasks");
    assert!(env.vault.join("Work/Tasks/Tasks.base").is_file());
    assert_eq!(
        fs::read_to_string(env.vault.join("Tasks/Tasks.base")).unwrap(),
        "user customized base\n"
    );
    // Tasks added afterwards live under the configured tasks dir.
    let task = env.ok_json(&["task", "add", "新目录下的任务"]);
    assert!(
        task["path"].as_str().unwrap().starts_with("Work/Tasks/"),
        "{task}"
    );

    // Invalid tasks_dir value fails with validation error + exit code 3.
    let (code, err) = env.fail_json(&[
        "vault",
        "init",
        env.vault.to_str().unwrap(),
        "--tasks-dir",
        "../outside",
    ]);
    assert_eq!(code, 3, "{err}");
    assert_eq!(err["error"]["kind"], "validation");
}

#[test]
fn add_ls_show_update_done_archive_rm_json() {
    let env = Env::new();
    env.init();
    let t = env.ok_json(&[
        "task",
        "add",
        "写周报",
        "--date",
        &today_str(),
        "--time",
        "09:30",
        "--priority",
        "2",
        "--label",
        "work",
        "--label",
        "#urgent,bug",
        "--notes",
        "本周要点\n- 链接",
    ]);
    let id = t["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(), 26);
    assert_eq!(t["title"], "写周报");
    assert_eq!(t["notes"], "本周要点\n- 链接");
    assert_eq!(t["date"], today_str());
    assert_eq!(t["time"], "09:30");
    assert_eq!(t["priority"], 2);
    assert_eq!(t["labels"], json!(["work", "urgent", "bug"]));
    assert_eq!(t["done"], false);
    assert_eq!(t["archived"], false);
    let path = t["path"].as_str().unwrap().to_string();
    assert!(
        path.starts_with("Tasks/") && path.ends_with(&format!("{id}.md")),
        "{path}"
    );
    assert!(env.vault.join(&path).is_file());

    // add defaults to Inbox.
    let inbox = env.ok_json(&["task", "add", "随手记"]);
    assert!(inbox["date"].is_null());
    assert_eq!(inbox["priority"], 0);
    assert_eq!(inbox["labels"], json!([]));

    // ls default: today + inbox.
    let list = env.ok_json(&["task", "ls"]);
    let arr = list.as_array().unwrap();
    assert_eq!(arr.len(), 2, "{list}");
    let listed_titles: Vec<&str> = arr.iter().map(|x| x["title"].as_str().unwrap()).collect();
    assert!(listed_titles.contains(&"写周报") && listed_titles.contains(&"随手记"));
    // Full ids in JSON output.
    assert!(arr.iter().any(|x| x["id"] == id));

    // Filters.
    assert_eq!(
        env.ok_json(&["task", "ls", "--inbox"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        env.ok_json(&["task", "ls", "--today"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        env.ok_json(&["task", "ls", "--label", "work"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        env.ok_json(&["task", "ls", "--label", "work", "--undone"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        env.ok_json(&["task", "ls", "--label", "work", "--done"])
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        env.ok_json(&["task", "ls", "--week"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        env.ok_json(&["task", "ls", "--archived"])
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // show by lowercase prefix.
    let prefix = id.to_lowercase();
    let shown = env.ok_json(&["task", "show", &prefix]);
    assert_eq!(shown["id"], id);
    assert_eq!(shown["notes"], "本周要点\n- 链接");
    assert_eq!(shown["path"], path);

    // update: change fields, move to Inbox with `--date none`, clear time with `--time none`.
    let updated = env.ok_json(&[
        "task",
        "update",
        &prefix,
        "--title",
        "写月报",
        "--date",
        "none",
        "--time",
        "none",
        "--priority",
        "3",
        "--clear-labels",
    ]);
    assert_eq!(updated["id"], id);
    assert_eq!(updated["title"], "写月报");
    assert!(updated["date"].is_null());
    assert!(updated["time"].is_null());
    assert_eq!(updated["priority"], 3);
    assert_eq!(updated["labels"], json!([]));
    assert_eq!(updated["notes"], "本周要点\n- 链接");
    // update: set date/time/labels/notes.
    let updated = env.ok_json(&[
        "task",
        "update",
        &prefix,
        "--date",
        &offset_day(2),
        "--time",
        "14:05",
        "--label",
        "deep",
        "--notes",
        "新备注",
    ]);
    assert_eq!(updated["date"], offset_day(2));
    assert_eq!(updated["time"], "14:05");
    assert_eq!(updated["labels"], json!(["deep"]));
    assert_eq!(updated["notes"], "新备注");
    // update with no fields → validation.
    let (code, err) = env.fail_json(&["task", "update", &prefix]);
    assert_eq!(code, 3);
    assert_eq!(err["error"]["kind"], "validation");
    assert!(err["error"]["message"].is_string());
    // ls default (today + inbox) no longer includes it; date range does.
    assert!(env
        .ok_json(&["task", "ls"])
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["id"] != id));
    let ranged = env.ok_json(&[
        "task",
        "ls",
        "--from",
        &offset_day(2),
        "--to",
        &offset_day(2),
    ]);
    assert_eq!(ranged.as_array().unwrap().len(), 1);

    // done → done_at set, ls --today --done; reopen → done_at null.
    let done = env.ok_json(&["task", "done", &prefix]);
    assert_eq!(done["done"], true);
    assert!(done["done_at"].is_string());
    let reopened = env.ok_json(&["task", "reopen", &prefix]);
    assert_eq!(reopened["done"], false);
    assert!(reopened["done_at"].is_null());

    // archive → hidden from default ls, appears in --archived with filters working.
    let archived = env.ok_json(&["task", "archive", &prefix]);
    assert_eq!(archived["archived"], true);
    assert!(env
        .ok_json(&["task", "ls"])
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["id"] != id));
    let archived_list = env.ok_json(&["task", "ls", "--archived"]);
    assert_eq!(archived_list.as_array().unwrap().len(), 1);
    assert_eq!(archived_list[0]["id"], id);
    // restore → back in the date range.
    let restored = env.ok_json(&["task", "restore", &prefix]);
    assert_eq!(restored["archived"], false);
    assert_eq!(
        env.ok_json(&["task", "ls", "--archived"])
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // rm human mode needs no --yes.
    let inbox_id = inbox["id"].as_str().unwrap();
    let out = env.run(&["task", "rm", inbox_id]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("已删除"));
    // File went to .pagent/trash with the original file name.
    let trash: Vec<_> = fs::read_dir(env.vault.join(".pagent/trash"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(trash.len(), 1);
    assert!(trash[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with(inbox_id));
    let (code, err) = env.fail_json(&["task", "show", inbox_id]);
    assert_eq!(code, 2);
    assert_eq!(err["error"]["kind"], "not_found");
}

#[test]
fn error_exit_codes_and_json_error_shape() {
    let env = Env::new();
    env.init();
    let ok = env.ok_json(&["task", "add", "正常任务", "--date", &today_str()]);
    let id = ok["id"].as_str().unwrap().to_string();

    // not_found → 2
    let (code, err) = env.fail_json(&["task", "show", "01ZZZZZZ"]);
    assert_eq!(code, 2, "{err}");
    assert_eq!(err["error"]["kind"], "not_found");
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("01ZZZZZZ"));

    // validation → 3
    let cases: Vec<Vec<&str>> = vec![
        vec!["task", "add", "   "],
        vec!["task", "add", "x", "--time", "9:00"],
        vec!["task", "add", "x", "--date", "2026-02-30"],
        vec!["task", "add", "x", "--priority", "4"],
        vec!["task", "add", "x", "--priority", "high"],
        vec!["task", "add", "x", "--label", "bad label"],
        vec!["task", "show", "ab"],
        vec!["task", "show", "bad!"],
        vec!["task", "update", &id, "--priority", "9"],
        vec!["task", "update", &id, "--time", "25:00"],
        vec!["task", "update", &id, "--date", "tomorrow-ish"],
        vec!["task", "ls", "--from", "2026-12-31", "--to", "2026-01-01"],
        vec!["task", "ls", "--from", "bad"],
        vec!["task", "labels", "add", "bad name"],
        vec!["task", "labels", "add", "good", "--color", "red"],
        vec!["task", "labels", "remove", "missing"],
    ];
    for args in cases {
        let (code, err) = env.fail_json(&args);
        let is_missing_label = args.first() == Some(&"task")
            && args.get(1) == Some(&"labels")
            && args.get(2) == Some(&"remove");
        let expected_kind = if is_missing_label {
            "not_found"
        } else {
            "validation"
        };
        let expected_code = if is_missing_label { 2 } else { 3 };
        assert_eq!(code, expected_code, "args={args:?} err={err}");
        assert_eq!(err["error"]["kind"], expected_kind, "args={args:?}");
        assert!(
            err["error"]["message"]
                .as_str()
                .map(|m| !m.is_empty())
                .unwrap_or(false),
            "args={args:?}"
        );
    }
    // conflict → 4 (duplicate label creation).
    env.ok_json(&["task", "labels", "add", "dup", "--color", "#112233"]);
    let (code, err) = env.fail_json(&["task", "labels", "add", "dup"]);
    assert_eq!(code, 4, "{err}");
    assert_eq!(err["error"]["kind"], "conflict");

    // Human mode errors go to stderr as text, no JSON.
    let out = env.run(&["task", "show", "01ZZZZZZ"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("找不到任务"), "{stderr}");
    assert!(!stderr.trim_start().starts_with('{'), "{stderr}");

    // Malformed CLI usage in JSON mode still yields a JSON validation error (exit 3).
    let out = env.run(&["task", "add", "--json"]);
    assert_eq!(
        out.status.code(),
        Some(3),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "validation");
    assert!(out.stdout.is_empty());
    // Human mode usage errors exit 2 with clap text.
    let out = env.run(&["task", "add"]);
    assert_eq!(out.status.code(), Some(2));

    // Missing vault configuration → exit 1, other.
    let bare = tempfile::tempdir().unwrap();
    let out = Command::new(bin())
        .args(["task", "ls", "--json"])
        .env("APPDATA", bare.path().join("empty-appdata"))
        .env("LOCALAPPDATA", bare.path().join("empty-local"))
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "other");
    // Nonexistent vault via --vault → not_found (2).
    let out = env.run(&[
        "task",
        "ls",
        "--vault",
        bare.path().join("nope").to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "not_found");
}

#[test]
fn rm_json_requires_yes() {
    let env = Env::new();
    env.init();
    let task = env.ok_json(&["task", "add", "要删除的任务"]);
    let id = task["id"].as_str().unwrap().to_string();
    let (code, err) = env.fail_json(&["task", "rm", &id]);
    assert_eq!(code, 3, "{err}");
    assert_eq!(err["error"]["kind"], "validation");
    assert!(err["error"]["message"].as_str().unwrap().contains("--yes"));
    // Task is still there.
    assert_eq!(env.ok_json(&["task", "show", &id])["id"], id);

    let out = env.run(&["task", "rm", &id, "--yes", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let deleted: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(deleted["deleted"], true);
    assert_eq!(deleted["id"], id);
    assert_eq!(deleted["path"], task["path"]);
    assert!(deleted["trash_path"]
        .as_str()
        .unwrap()
        .starts_with(".pagent/trash/"));
    assert!(env
        .vault
        .join(deleted["trash_path"].as_str().unwrap())
        .is_file());
    assert!(!env.vault.join(task["path"].as_str().unwrap()).exists());
}

#[test]
fn labels_list_add_rename_color_remove() {
    let env = Env::new();
    env.init();
    let task = env.ok_json(&[
        "task",
        "add",
        "带标签的任务",
        "--label",
        "work",
        "--label",
        "bug",
    ]);
    let id = task["id"].as_str().unwrap().to_string();
    let labels = env.ok_json(&["task", "labels"]);
    let names: Vec<&str> = labels
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["bug", "work"]);
    for label in labels.as_array().unwrap() {
        assert!(label["color"].as_str().unwrap().starts_with('#'));
        assert!(
            label.get("id").is_none(),
            "integer ids never exposed: {label}"
        );
    }

    let spare = env.ok_json(&["task", "labels", "add", "spare", "--color", "#445566"]);
    assert_eq!(spare["name"], "spare");
    assert_eq!(spare["color"], "#445566");
    let auto = env.ok_json(&["task", "labels", "add", "auto"]);
    assert!(auto["color"].as_str().unwrap().starts_with('#'));

    let renamed = env.ok_json(&[
        "task", "labels", "rename", "work", "job", "--color", "#AABBCC",
    ]);
    assert_eq!(renamed["name"], "job");
    assert_eq!(renamed["color"], "#aabbcc");
    let shown = env.ok_json(&["task", "show", &id]);
    assert_eq!(shown["labels"], json!(["job", "bug"]));
    let file = fs::read_to_string(env.vault.join(shown["path"].as_str().unwrap())).unwrap();
    assert!(
        file.contains("  - job") && !file.contains("  - work"),
        "{file}"
    );

    // Rename to existing label merges and keeps target color unless overridden.
    let merged = env.ok_json(&["task", "labels", "rename", "bug", "job"]);
    assert_eq!(merged["name"], "job");
    assert_eq!(merged["color"], "#aabbcc");
    let shown = env.ok_json(&["task", "show", &id]);
    assert_eq!(shown["labels"], json!(["job"]));

    let recolored = env.ok_json(&["task", "labels", "set-color", "job", "#010203"]);
    assert_eq!(recolored["color"], "#010203");
    assert_eq!(recolored["name"], "job");

    let removed = env.ok_json(&["task", "labels", "remove", "job"]);
    assert_eq!(removed["deleted"], true);
    let shown = env.ok_json(&["task", "show", &id]);
    assert_eq!(shown["labels"], json!([]));
    let labels = env.ok_json(&["task", "labels"]);
    let names: Vec<&str> = labels
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert!(
        !names.contains(&"job") && names.contains(&"spare") && names.contains(&"auto"),
        "{names:?}"
    );

    // Human list output.
    let text = env.ok_text(&["task", "labels"]);
    assert!(text.contains("spare") && text.contains("#445566"), "{text}");
}

#[test]
fn check_and_reindex_and_human_output() {
    let env = Env::new();
    env.init();
    // Human add/ls/show output.
    let add_text = env.ok_text(&[
        "task",
        "add",
        "手写标题",
        "--date",
        &today_str(),
        "--priority",
        "2",
        "--label",
        "work",
        "--notes",
        "第一行\n第二行",
    ]);
    assert!(
        add_text.contains("已添加") && add_text.contains("手写标题"),
        "{add_text}"
    );
    let added = env.ok_json(&["task", "ls", "--today"]);
    let id = added[0]["id"].as_str().unwrap().to_string();

    let ls_text = env.ok_text(&["task", "ls"]);
    let first_line = ls_text.lines().next().unwrap();
    let shown_prefix = first_line.split_whitespace().next().unwrap();
    assert!(
        id.starts_with(shown_prefix),
        "human ls shows id prefix: {first_line}"
    );
    assert!(
        shown_prefix.len() >= 6,
        "prefix at least 6 chars: {shown_prefix}"
    );
    assert!(
        first_line.contains("手写标题")
            && first_line.contains("!!")
            && first_line.contains("#work"),
        "{first_line}"
    );
    // Two tasks in the same millisecond bucket still get unique prefixes.
    let second = env.ok_json(&["task", "add", "第二件事", "--date", &today_str()]);
    let ls_text = env.ok_text(&["task", "ls"]);
    let prefixes: Vec<&str> = ls_text
        .lines()
        .filter(|l| l.len() > 20 && !l.starts_with("共 "))
        .map(|l| l.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(prefixes.len(), 2, "{ls_text}");
    assert_ne!(prefixes[0], prefixes[1]);
    assert!(prefixes.iter().all(|p| p.len() >= 6));
    let second_id = second["id"].as_str().unwrap().to_string();
    let _ = second;

    let show_text = env.ok_text(&["task", "show", &id]);
    assert!(
        show_text.contains(&id)
            && show_text.contains("手写标题")
            && show_text.contains("第一行")
            && show_text.contains("第二行"),
        "{show_text}"
    );
    assert!(show_text.contains("Tasks/"), "{show_text}");

    // check: empty-ish → no issues; then 9 tasks today → overloaded_day; 21 inbox → inbox_backlog.
    let check = env.ok_json(&["task", "check"]);
    assert_eq!(check["issues"], json!([]));
    assert!(env.ok_text(&["task", "check"]).contains("一切正常"));
    let mut today_ids = vec![id.clone(), second_id];
    for i in 0..8 {
        let t = env.ok_json(&[
            "task",
            "add",
            &format!("今日任务{i}"),
            "--date",
            &today_str(),
        ]);
        today_ids.push(t["id"].as_str().unwrap().to_string());
    }
    for i in 0..21 {
        env.ok_json(&["task", "add", &format!("收件任务{i}")]);
    }
    let check = env.ok_json(&["task", "check"]);
    let kinds: Vec<&str> = check["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"overloaded_day"), "{kinds:?}");
    assert!(kinds.contains(&"inbox_backlog"), "{kinds:?}");

    // Add a vault file issue: an invalid task file and a conflict copy.
    fs::create_dir_all(env.vault.join("Tasks/2026-12")).unwrap();
    fs::write(
        env.vault.join("Tasks/2026-12/broken.md"),
        "---\ntype: task\nid: nope\ntitle: 坏\n---\n",
    )
    .unwrap();
    fs::write(
        env.vault.join("Tasks/2026-12/note-Conflict.md"),
        "---\ntype: task\nid: 01ZZZZZZZZZZZZZZZZZZZZZZZZ\ntitle: 冲突\n---\n",
    )
    .unwrap();
    let check = env.ok_json(&["task", "check"]);
    let kinds: Vec<&str> = check["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"invalid_file"), "{kinds:?}");
    assert!(kinds.contains(&"sync_conflict"), "{kinds:?}");
    let issue = check["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "invalid_file")
        .unwrap();
    assert_eq!(issue["path"], "Tasks/2026-12/broken.md");
    let human_check = env.ok_text(&["task", "check"]);
    assert!(
        human_check.contains("overloaded_day") && human_check.contains("invalid_file"),
        "{human_check}"
    );

    // reindex reports counts, keeps data intact, and check still works afterwards.
    let info = env.ok_json(&["reindex"]);
    let count = info["tasks"].as_u64().unwrap();
    assert_eq!(count, today_ids.len() as u64 + 21);
    assert!(info["files"].as_u64().unwrap() >= count);
    assert_eq!(env.ok_json(&["task", "show", &id])["title"], "手写标题");
    let text = env.ok_text(&["reindex"]);
    assert!(text.contains("索引已重建"), "{text}");

    // --vault override works without a saved config.
    let bare = tempfile::tempdir().unwrap();
    let out = Command::new(bin())
        .args([
            "task",
            "ls",
            "--today",
            "--json",
            "--vault",
            env.vault.to_str().unwrap(),
        ])
        .env("APPDATA", bare.path().join("a"))
        .env("LOCALAPPDATA", &env.localappdata)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(list.as_array().unwrap().iter().any(|t| t["id"] == id));

    // Human update/done/archive/restore messages.
    assert!(env.ok_text(&["task", "done", &id]).contains("已完成"));
    assert!(env.ok_text(&["task", "reopen", &id]).contains("已重新打开"));
    assert!(env.ok_text(&["task", "archive", &id]).contains("已归档"));
    assert!(env.ok_text(&["task", "restore", &id]).contains("已恢复"));
    assert!(env
        .ok_text(&["task", "update", &id, "--title", "改名后"])
        .contains("已更新"));
}

#[test]
fn rollover_via_cli_moves_overdue_tasks() {
    let env = Env::new();
    env.init();
    let yesterday = offset_day(-1);
    let overdue = env.ok_json(&["task", "add", "昨天没做完", "--date", &yesterday]);
    let overdue_id = overdue["id"].as_str().unwrap().to_string();
    let done = env.ok_json(&["task", "add", "昨天做完了", "--date", &yesterday]);
    let done_id = done["id"].as_str().unwrap().to_string();
    // Mark done before rollover can happen: run in the same order as a user would,
    // noting that `done` itself triggers rollover first.
    let done_now = env.ok_json(&["task", "done", &done_id]);
    assert!(done_now["done"].as_bool().unwrap());
    // Overdue undone task was rolled over to today by that command.
    let shown = env.ok_json(&["task", "show", &overdue_id]);
    assert_eq!(shown["date"], today_str(), "{shown}");
    assert_eq!(shown["path"], overdue["path"], "file stays in place");
    // Today's list contains the rolled-over task.
    let today_list = env.ok_json(&["task", "ls", "--today"]);
    assert!(today_list
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == overdue_id));
}

#[test]
fn serve_prints_json_url_and_serves_api_and_frontend() {
    let env = Env::new();
    env.init();
    env.ok_json(&["task", "add", "服务里的任务", "--date", &today_str()]);

    let mut child = env
        .command()
        .args(["serve", "--json", "--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    // Wait for the JSON ready line.
    let start = Instant::now();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).unwrap();
        if n > 0 {
            break;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            panic!("serve did not print its URL in time");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let ready: Value = serde_json::from_str(line.trim())
        .unwrap_or_else(|e| panic!("bad ready line {line:?}: {e}"));
    let url = ready["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    let addr = url.trim_start_matches("http://");

    let get = |path: &str| -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    };

    let api = get("/api/tasks");
    assert!(api.starts_with("HTTP/1.1 200"), "{api}");
    assert!(api.contains("服务里的任务"), "{api}");
    let index = get("/");
    assert!(
        index.starts_with("HTTP/1.1 200"),
        "{}",
        &index[..index.len().min(200)]
    );
    assert!(
        index.to_lowercase().contains("<html"),
        "{}",
        &index[..index.len().min(200)]
    );
    let check = get("/api/check");
    assert!(
        check.starts_with("HTTP/1.1 200") && check.contains("issues"),
        "{check}"
    );

    // POST through the running server: create a task over HTTP.
    let body = r#"{"title":"通过 HTTP 创建","date":null}"#;
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "POST /api/tasks HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 201"), "{response}");
    assert!(response.contains("通过 HTTP 创建"), "{response}");

    // The CLI sees the HTTP-created task (shared vault + index).
    let all = env.ok_json(&["task", "ls", "--inbox"]);
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .any(|t| t["title"] == "通过 HTTP 创建"),
        "{all}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn cli_groups_task_commands_under_task_subcommand() {
    let env = Env::new();

    // Top level only exposes modules / system commands, not individual task actions.
    let top_help = env.ok_text(&["--help"]);
    let top_cmds = listed_subcommands(&top_help);
    assert_eq!(
        top_cmds,
        vec!["task", "trash", "vault", "reindex", "serve", "update"],
        "{top_help}"
    );
    assert!(top_help.contains("个人助理"), "{top_help}");

    // All task management commands live under `pagent task`.
    let task_help = env.ok_text(&["task", "--help"]);
    let task_cmds = listed_subcommands(&task_help);
    assert_eq!(
        task_cmds,
        vec![
            "add", "ls", "show", "update", "done", "reopen", "archive", "restore", "rm", "check",
            "labels"
        ],
        "{task_help}"
    );
    assert!(
        task_help.contains("task [OPTIONS] <COMMAND>"),
        "{task_help}"
    );

    // Labels are managed by `pagent task labels ...`.
    let labels_help = env.ok_text(&["task", "labels", "--help"]);
    let label_cmds = listed_subcommands(&labels_help);
    for expected in ["list", "add", "rename", "set-color", "remove"] {
        assert!(
            label_cmds.contains(&expected.to_string()),
            "missing {expected} in {labels_help}"
        );
    }

    // Bare `pagent task` prints usage instead of running anything.
    let out = env.run(&["task"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(combined.contains("task [OPTIONS] <COMMAND>"), "{combined}");
    assert!(
        listed_subcommands(&combined).contains(&"add".to_string()),
        "{combined}"
    );

    // Human help for a nested task command still works.
    let add_help = env.ok_text(&["task", "add", "--help"]);
    assert!(
        add_help.contains("task add") && add_help.contains("--priority"),
        "{add_help}"
    );

    // Vault init points users at the new command path.
    let init_text = env.ok_text(&["vault", "init", env.vault.to_str().unwrap()]);
    assert!(init_text.contains("pagent task add"), "{init_text}");

    // Trash commands live under `pagent trash`.
    let trash_help = env.ok_text(&["trash", "--help"]);
    assert_eq!(
        listed_subcommands(&trash_help),
        vec!["list", "restore", "purge"],
        "{trash_help}"
    );
    let out = env.run(&["trash"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(combined.contains("trash [OPTIONS] <COMMAND>"), "{combined}");
}

#[test]
fn trash_list_restore_and_purge_json_human() {
    let env = Env::new();
    env.init();
    let first = env.ok_json(&[
        "task",
        "add",
        "回收任务一",
        "--date",
        &today_str(),
        "--time",
        "09:30",
        "--priority",
        "2",
        "--label",
        "work",
        "--notes",
        "备注一",
    ]);
    let first_id = first["id"].as_str().unwrap().to_string();
    let second = env.ok_json(&["task", "add", "回收任务二"]);
    let second_id = second["id"].as_str().unwrap().to_string();

    assert!(env
        .ok_json(&["trash", "list"])
        .as_array()
        .unwrap()
        .is_empty());
    assert!(env.ok_text(&["trash", "list"]).contains("空的"));

    for id in [&first_id, &second_id] {
        let out = env.run(&["task", "rm", id, "--yes", "--json"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let listed = env.ok_json(&["trash", "list"]);
    let entries = listed.as_array().unwrap();
    assert_eq!(entries.len(), 2, "{listed}");
    let first_entry = entries
        .iter()
        .find(|e| e["id"] == first_id.as_str())
        .unwrap();
    assert_eq!(first_entry["title"], "回收任务一");
    assert_eq!(first_entry["notes"], "备注一");
    assert_eq!(first_entry["priority"], 2);
    assert_eq!(first_entry["labels"], json!(["work"]));
    assert_eq!(first_entry["time"], "09:30");
    assert_eq!(first_entry["valid"], true);
    assert_eq!(first_entry["archived"], false);
    assert!(first_entry["trash_path"]
        .as_str()
        .unwrap()
        .starts_with(".pagent/trash/"));
    let first_name = first_entry["name"].as_str().unwrap().to_string();

    let human = env.ok_text(&["trash", "list"]);
    assert!(
        human.contains("回收任务一") && human.contains("回收任务二"),
        "{human}"
    );
    assert!(human.contains("2 个文件"), "{human}");

    // Restore by trash file name in human mode, then by ID prefix in JSON mode.
    let human_restore = env.ok_text(&["trash", "restore", &first_name]);
    assert!(human_restore.contains("已恢复") && human_restore.contains("回收任务一"));
    let restored = env.ok_json(&["trash", "restore", &second_id[..8]]);
    assert_eq!(restored["id"], second_id);
    assert_eq!(restored["title"], "回收任务二");
    assert_eq!(
        env.ok_json(&["task", "show", restored["id"].as_str().unwrap()])["id"],
        restored["id"]
    );
    assert!(env.vault.join(first["path"].as_str().unwrap()).is_file());
    assert!(env
        .ok_json(&["trash", "list"])
        .as_array()
        .unwrap()
        .is_empty());

    // Purge --json requires --yes and leaves the trash untouched on failure.
    let out = env.run(&["task", "rm", &second_id, "--yes", "--json"]);
    assert!(out.status.success());
    let (code, err) = env.fail_json(&["trash", "purge"]);
    assert_eq!(code, 3, "{err}");
    assert_eq!(err["error"]["kind"], "validation");
    assert!(err["error"]["message"].as_str().unwrap().contains("--yes"));
    assert_eq!(env.ok_json(&["trash", "list"]).as_array().unwrap().len(), 1);

    let out = env.run(&["trash", "purge", "--yes", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let purged: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(purged, json!({"purged": 1}));
    assert!(env
        .ok_json(&["trash", "list"])
        .as_array()
        .unwrap()
        .is_empty());

    // Missing target is not_found (2); human purge also requires --yes.
    let (code, err) = env.fail_json(&["trash", "restore", "missing.md"]);
    assert_eq!(code, 2, "{err}");
    assert_eq!(err["error"]["kind"], "not_found");
    let out = env.run(&["trash", "purge"]);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("--yes"));
    assert!(env.ok_text(&["trash", "purge", "--yes"]).contains("空的"));
}

#[test]
fn old_top_level_task_commands_are_rejected() {
    let env = Env::new();
    env.init();

    // Human mode: clap usage error (exit 2), nothing written.
    let out = env.run(&["add", "旧用法"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.to_lowercase().contains("unrecognized subcommand") && stderr.contains("add"),
        "{stderr}"
    );
    assert!(env.vault.join("Tasks").is_dir());
    let task_files = |dir: &std::path::Path| -> usize {
        fn walk(dir: &std::path::Path, count: &mut usize) {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        walk(&path, count);
                    } else if path.extension().map(|e| e == "md").unwrap_or(false) {
                        *count += 1;
                    }
                }
            }
        }
        let mut count = 0;
        walk(dir, &mut count);
        count
    };
    assert_eq!(task_files(&env.vault.join("Tasks")), 0);

    // JSON mode: malformed usage is still a validation JSON error (exit 3).
    let out = env.run(&["add", "旧用法", "--json"]);
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "validation");
    assert!(err["error"]["message"].as_str().unwrap().contains("add"));

    // No aliases: neither `tasks` nor `t` is accepted.
    for alias in ["tasks", "t"] {
        let out = env.run(&[alias, "ls"]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "alias {alias} should not exist: {out:?}"
        );
    }
    // Global options still work before the module name.
    let added_leading = env.ok_json_leading(&["--json", "task", "add", "前置全局选项"]);
    assert_eq!(added_leading["title"], "前置全局选项");
    let listed = env.ok_text(&["task", "ls", "--inbox"]);
    assert!(listed.contains("前置全局选项"), "{listed}");
}

impl Env {
    /// Like [`Env::ok_json`], but `--json` is already included in `args` (e.g. leading).
    fn ok_json_leading(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "command {args:?} failed: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
            panic!(
                "invalid JSON output for {args:?}: {e}: {}",
                String::from_utf8_lossy(&out.stdout)
            )
        })
    }
}

#[test]
fn vault_flag_names_root_and_tasks_live_in_tasks_subdir() {
    let env = Env::new();
    fs::create_dir_all(&env.vault).unwrap();
    fs::write(env.vault.join("existing-note.md"), "keep me").unwrap();
    let bare = tempfile::tempdir().unwrap();
    let appdata = bare.path().join("appdata");

    // `--vault` is the Obsidian vault root; no prior config exists.
    let out = env
        .command()
        .env("APPDATA", &appdata)
        .env("XDG_CONFIG_HOME", &appdata)
        .args([
            "--vault",
            env.vault.to_str().unwrap(),
            "task",
            "add",
            "根目录下的任务",
            "--date",
            &today_str(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let task: Value = serde_json::from_slice(&out.stdout).unwrap();
    let rel = task["path"].as_str().unwrap();
    let month = &today_str()[..7];
    assert_eq!(
        rel,
        format!("Tasks/{month}/{}.md", task["id"].as_str().unwrap()),
        "{task}"
    );
    // The file really lives under <vault>/Tasks, not in the vault root or a nested Tasks/Tasks.
    assert!(env.vault.join(rel).is_file());
    assert!(!env.vault.join("Tasks").join("Tasks").exists());
    // Notes elsewhere in the vault root are untouched and never mistaken for tasks.
    let root_md: Vec<String> = fs::read_dir(&env.vault)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.path().is_file())
        .filter(|e| e.path().extension().map(|x| x == "md").unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(root_md, vec!["existing-note.md".to_string()]);
    assert_eq!(
        fs::read_to_string(env.vault.join("existing-note.md")).unwrap(),
        "keep me"
    );
    // PAgent's own state also lives under the vault root.
    assert!(env.vault.join(".pagent").is_dir());

    // Same root via leading global options reads the task back.
    let shown = env.ok_json_leading(&[
        "--json",
        "--vault",
        env.vault.to_str().unwrap(),
        "task",
        "show",
        task["id"].as_str().unwrap(),
    ]);
    assert_eq!(shown["id"], task["id"]);
    assert_eq!(shown["path"], rel);
    // Reindex is a vault-level command and accepts the same root.
    let reindexed =
        env.ok_json_leading(&["--json", "--vault", env.vault.to_str().unwrap(), "reindex"]);
    assert_eq!(reindexed["tasks"], 1);

    // The saved config from `vault init` is not touched by --vault runs.
    let _ = appdata;
}

#[test]
fn json_flag_detection_ignores_positional_values() {
    let env = Env::new();
    // `--json` appears only as a positional value after `--`, not as a flag.
    let out = env.run(&["task", "add", "--", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.trim_start().starts_with('{'), "{stderr}");
    assert!(stderr.contains("尚未配置 vault"), "{stderr}");

    env.init();
    // `--json` in an option value position must not turn a clap parse error
    // into a validation JSON error.
    let out = env.run(&["task", "add", "标题", "--notes", "--json"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.trim_start().starts_with('{'), "{stderr}");
    assert!(stderr.contains("a value is required"), "{stderr}");
}

#[test]
fn broken_config_is_not_silently_ignored_by_vault_flag() {
    let env = Env::new();
    env.init();
    let config_path = env.appdata.join("pagent").join("config.toml");
    fs::create_dir_all(config_path.parent().unwrap()).unwrap();
    fs::write(&config_path, "vault = [broken").unwrap();

    let out = env.run(&[
        "--vault",
        env.vault.to_str().unwrap(),
        "task",
        "ls",
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "other");
}

#[test]
fn empty_label_color_matches_http_behavior() {
    let env = Env::new();
    env.init();
    let created = env.ok_json(&["task", "labels", "add", "foo", "--color", ""]);
    assert_eq!(created["name"], "foo");
    assert!(created["color"].as_str().unwrap().starts_with('#'));

    let out = env.run(&["task", "labels", "set-color", "foo", ""]);
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn update_installs_archive_over_copied_binary() {
    use sha2::{Digest, Sha256};

    let env = Env::new();
    let platform = test_platform_key();
    let exe_dir = tempfile::tempdir().unwrap();
    let exe_name = if cfg!(windows) {
        "pagent.exe"
    } else {
        "pagent"
    };
    let exe = exe_dir.path().join(exe_name);
    fs::copy(bin(), &exe).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let payload = b"new pagent binary payload".to_vec();
    let archive_bytes = if cfg!(windows) {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("README.md", options).unwrap();
            writer.write_all(b"readme").unwrap();
            writer.start_file("pagent.exe", options).unwrap();
            writer.write_all(&payload).unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    } else {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        {
            let mut builder = tar::Builder::new(&mut encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "pagent", payload.as_slice())
                .unwrap();
            builder.finish().unwrap();
        }
        encoder.finish().unwrap()
    };
    let asset_sha = {
        let digest = Sha256::digest(&archive_bytes);
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    };

    let (listener, port) = bind_mock_http();
    let base = format!("http://127.0.0.1:{port}");
    let asset_path = if cfg!(windows) {
        "/asset.zip"
    } else {
        "/asset.tar.gz"
    };
    let asset_url = format!("{base}{asset_path}");
    let manifest = json!({
        "version": "99.0.0",
        "notes_url": "https://github.com/puncha/PAgent/releases/tag/v99.0.0",
        "assets": {
            platform: {
                "url": asset_url,
                "sha256": asset_sha,
                "size": archive_bytes.len()
            }
        }
    })
    .to_string();
    let mut routes = HashMap::new();
    routes.insert("/latest.json".to_string(), manifest.into_bytes());
    routes.insert(asset_path.to_string(), archive_bytes);
    serve_mock_http(listener, routes);

    let out = Command::new(&exe)
        .env("APPDATA", &env.appdata)
        .env("LOCALAPPDATA", &env.localappdata)
        .env("XDG_CONFIG_HOME", &env.appdata)
        .env("XDG_CACHE_HOME", &env.localappdata)
        .env("PAGENT_UPDATE_MANIFEST_URL", format!("{base}/latest.json"))
        .args(["update", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["update_available"], true);
    assert_eq!(report["updated"], true);
    assert_eq!(report["restart_required"], true);
    assert_eq!(report["latest_version"], "99.0.0");
    assert_eq!(report["exe"], exe.display().to_string());
    assert_eq!(fs::read(&exe).unwrap(), payload);

    if cfg!(windows) {
        let leftovers: Vec<_> = fs::read_dir(exe_dir.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with("pagent.exe.old-"))
            .collect();
        assert!(!leftovers.is_empty(), "expected .old-* backup on Windows");
    }
}

fn test_platform_key() -> String {
    let os = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

fn bind_mock_http() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn serve_mock_http(listener: TcpListener, routes: HashMap<String, Vec<u8>>) {
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let mut request_line = String::new();
            {
                let mut reader = BufReader::new(&stream);
                if reader.read_line(&mut request_line).is_err() {
                    continue;
                }
            }
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .split('?')
                .next()
                .unwrap_or("/");
            let response = if let Some(body) = routes.get(path) {
                let mut bytes = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                bytes.extend_from_slice(body);
                bytes
            } else {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            };
            let _ = stream.write_all(&response);
            let _ = stream.flush();
        }
    });
}

const UPDATE_TEST_CA_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIDWDCCAkCgAwIBAgIUE7VFjVEEVyZIiDnsXowFbMrcbZMwDQYJKoZIhvcNAQEL
BQAwQzELMAkGA1UEBhMCVVMxFDASBgNVBAoMC1BBZ2VudCBUZXN0MR4wHAYDVQQD
DBVQQWdlbnQgVXBkYXRlIFRlc3QgQ0EwIBcNMjYxMjI0MDMyMjM0WhgPMjEyNjEx
MzAwMzIyMzRaMEMxCzAJBgNVBAYTAlVTMRQwEgYDVQQKDAtQQWdlbnQgVGVzdDEe
MBwGA1UEAwwVUEFnZW50IFVwZGF0ZSBUZXN0IENBMIIBIjANBgkqhkiG9w0BAQEF
AAOCAQ8AMIIBCgKCAQEAp3IErXp/N9PDxz4qC1gdexY0mOFMWKXQUh3wPDkVuy2p
wQMByUxMqkHN2zQjLslmfweR0Du9NXL1kXC1ur8ht10IzAO8mwDmlmO8oZVWAbNi
vwVOBIehXqeoJlR5UDcrR4zLj9riLqq7/Vy1mZ6FK46nlGBXds9woRmdNfTd03N5
p16sKZj36Wor+W5gmTysfb2DGy5kiIgioEbKYB68t2hajS8Q0ah00fl340g1q9DK
X40hf3JyBvPnwnzMcvc4NflIGCNCk8fMxGb0uY/4yb9kj5BCz+mjM51XoAjIOn4p
w0uh42O1Yc0UbOVYNo1G+olc5Goj2ZkZJFoDFEc04wIDAQABo0IwQDAPBgNVHRMB
Af8EBTADAQH/MA4GA1UdDwEB/wQEAwIBhjAdBgNVHQ4EFgQUdzaQzPm1iPoCjFCk
SZ9e5P2+NxIwDQYJKoZIhvcNAQELBQADggEBAJSWzvxCg8X/oFc7QhSEZo+0SXLk
YzSV4evBmyXz6iTtzL7kpNO2xnI94xfC/qlbrC0vXzPjUgy1bpIzmkHqoQV7Ey+w
6m7H7KzE/4xguybuDwZf4Rqtq9QHYlRw1ty32sujmeI7kwZwfIzJxm9g/UsKvd4Z
vF8JR1wrxbjrlPU9JQcOnOsxjjO2VuqxoF2fO6+uOAHEkeXIgOtDWIxmValUqaBq
X7iwKVtSgXQN1wYNEUhCZLxaGwQhPq0WSpF4cJ7gZr12HxZhYTPuRn6yj9NX/3zD
n8SVoKWuXQvYoQ3/o6Towd2m7OUiiUcLOfQVqun4J6cZ7a5fJdJjDMHDybo=
-----END CERTIFICATE-----";

const UPDATE_TEST_LEAF_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIDcTCCAlmgAwIBAgIUKBzghRQsoxXPTrx7AiJmS1GL4OUwDQYJKoZIhvcNAQEL
BQAwQzELMAkGA1UEBhMCVVMxFDASBgNVBAoMC1BBZ2VudCBUZXN0MR4wHAYDVQQD
DBVQQWdlbnQgVXBkYXRlIFRlc3QgQ0EwIBcNMjYxMjI0MDMyMjM0WhgPMjEyNjEx
MzAwMzIyMzRaMDcxCzAJBgNVBAYTAlVTMRQwEgYDVQQKDAtQQWdlbnQgVGVzdDES
MBAGA1UEAwwJMTI3LjAuMC4xMIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKC
AQEA1FhqLVRRaZk/VjbjSkDJAXlWk7ZxUpu4FWnTnEmpzQ1w4Qt5+/uVSYX+FYGs
V3AHLPoLZJ1t4FMysSaJoA96AEd+sEyjP1jlQKGEcj+FCDq8/uw8vPAFlMIvUFMK
EqBkiD38ytxYkn9I8QluTavA1ZbKJwoZETuS/le/prkI8ZZnfn909/W3/fQkOOHZ
E9TxobIlJIhXcsrqeaDWpeb+43bbuPqR/wxLlFf2tUHrP1OzTeZ8/P76pEzkBImr
U3MCBSNmWc2twm3ZSzlsG5kpNFfVK4+3+MxtmEzUdBZbHu7uIA7goSDxOSypd2F1
xBo5DAdhlEC9DSvrEiGYR1UufQIDAQABo2cwZTAMBgNVHRMBAf8EAjAAMA4GA1Ud
DwEB/wQEAwIFoDATBgNVHSUEDDAKBggrBgEFBQcDATAPBgNVHREECDAGhwR/AAAB
MB8GA1UdIwQYMBaAFHc2kMz5tYj6AoxQpEmfXuT9vjcSMA0GCSqGSIb3DQEBCwUA
A4IBAQCmiRsbY3fKBYdwpn09w0sURIN+4NwmQDp+4cQRTrz5SpwdBlDXOcYqS7IR
DN3LQWGIBtoDouUDjaghoJV45EffmshuFMOrccKPgmEIPMiTobHMMA1+y1jVp9xq
y4ByEvBEWkRYkqrxekzft+5Tkh9KNvOCzRvg1Y64Yji8pha7hlQFGfI/89rxAwg5
I4QKn8kgMW7BlfMbqGAWh0/UIBGIYVnInU/tgV1qb7xjhWt/aGdnegXUX9Irhw/1
gGC2/eW/bh+qafVSY7MHJsnWd7wBRidPiJ733Noa9vh5kCJS2KcXE4x00FlP6EQu
DTsEeslafxrZbw+1n0aPN3FlIrlp
-----END CERTIFICATE-----";

const UPDATE_TEST_LEAF_KEY_PEM: &str = "-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEA1FhqLVRRaZk/VjbjSkDJAXlWk7ZxUpu4FWnTnEmpzQ1w4Qt5
+/uVSYX+FYGsV3AHLPoLZJ1t4FMysSaJoA96AEd+sEyjP1jlQKGEcj+FCDq8/uw8
vPAFlMIvUFMKEqBkiD38ytxYkn9I8QluTavA1ZbKJwoZETuS/le/prkI8ZZnfn90
9/W3/fQkOOHZE9TxobIlJIhXcsrqeaDWpeb+43bbuPqR/wxLlFf2tUHrP1OzTeZ8
/P76pEzkBImrU3MCBSNmWc2twm3ZSzlsG5kpNFfVK4+3+MxtmEzUdBZbHu7uIA7g
oSDxOSypd2F1xBo5DAdhlEC9DSvrEiGYR1UufQIDAQABAoIBABv+jADt3M3PJkp3
cf+YCufm10MiCk6ZuOsZyIwSKhCedQM2QB64TDYlNBohvlbIril/zYC2QIYScdxo
+DvhznO6+TjE4cC4N4ENyihFt4QeOkxhWKCQBCxYbWRpjipmetp7UZhs9EBcB4G/
fItA2WtPNddvvV5IPFjLuLiCLGus6tgz5z5NXWWHXHd1vo8+Uqb6gUde9MRT632h
pde526wHnzbdQ7acbwdolDH+jnuxPgnrNm7oqYtlCK8rWPTq2TlAil4wEYee7n8k
0vhl/kaLHfuJ1cF4WK5zbHkj6EPd1SqMBBO6swXgMBXR2fOdvGqDCJ6ZSQMVYfu9
et7XOAECgYEA+eufPPlXx26UbmWjoVaXoQxWLv3k79x0DuxYkH/G60UYDxl2RuvW
iHCRLJU5bBj8bUjFP5x67SVpA2uAh+XqpWwzHoFa/LeGfZS1MItFqrEm8VOruP4R
PtaOCJbvOC0XgT7M7QDoejZUv6VSAlrj1yS91QoVfDDjVOdGSIowdDUCgYEA2YLL
YDm9WyQXl4T0jtIw7sRgdSWu5Zf6ayZ+NyzFbYSsNtxNdhnXun4ZaKBs/HnJPK6T
AdFfTG1kOwV6rObIarK5Lkh+jUJbUzyUwzsziJIVQnX/7ZPp0LBR6OJbPjXtcGyZ
sjYQcU4gRSOLMODs5mZa/zefpmuAYJBTDmz2iikCgYBAKih2BSZuQ4vEVEAQmiTP
6lTuN61hj94UPsX2Q3gUy2aD6eueBcrMuOns4lsdz8RvYnGSBWDiJeqyQBV9zp/R
3Ne7C0cK/yt+boGedwNp8ZWn++1oz4Ip+ff5aJb+e0U/n5oJd2Q4jF5x3cYSaLd6
cypx2ebuPbcAA2jeEuyhyQKBgBVak+DUilSCTJahhOjolck7GkUl9++uZfVTCB0e
lhtUZRvVsP0hOF6ktpXg+hInWqxMbz5Ecdis/KQWu55x4ccn2KpEj7gKhbC8R9aK
31pPDStDLmcCmHfWd5QndNG8tZzN7KDkUeTtyJlBDg80Zc2Qyuo3acMK1sWkJaNK
60FRAoGBAIKexdKnX0X1ZCdNS7jpM6KMDvtKrJwewZdm/D2uKaF6W3X5yCeY5Nt+
isHsgrJarPMfLZUSHK/USCdlIZ0H1Hbc3FsVsEHRRfAdn0ogd92M1e0tjBBHrqYv
weneJIvaPmcq7SqG8dsctF4TEHSJMhF5VOHaBfBW6yqbHPw/tU6v
-----END RSA PRIVATE KEY-----";

fn serve_mock_https(listener: TcpListener, body: Vec<u8>) {
    std::thread::spawn(move || {
        let certs: Vec<_> = rustls_pemfile::certs(&mut std::io::Cursor::new(UPDATE_TEST_LEAF_PEM))
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();
        let key = rustls_pemfile::private_key(&mut std::io::Cursor::new(UPDATE_TEST_LEAF_KEY_PEM))
            .unwrap()
            .unwrap();
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap();
        let config = std::sync::Arc::new(config);
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                break;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let Ok(conn) = rustls::ServerConnection::new(config.clone()) else {
                continue;
            };
            let mut tls = rustls::StreamOwned::new(conn, stream);
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                match tls.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        request.extend_from_slice(&buf[..n]);
                        if request.windows(4).any(|window| window == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = tls.write_all(header.as_bytes());
            let _ = tls.write_all(&body);
            let _ = tls.flush();
        }
    });
}

#[test]
fn update_check_and_install_use_manifest_and_json_contract() {
    let env = Env::new();
    let platform = test_platform_key();
    let current = env!("CARGO_PKG_VERSION");
    let (listener, port) = bind_mock_http();
    let base = format!("http://127.0.0.1:{port}");
    let asset_url = format!("{base}/asset.zip");
    let fake_asset = b"not the expected bytes".to_vec();
    let fake_asset_len = fake_asset.len();
    let expected_sha = "0".repeat(64);

    let manifest_available = json!({
        "version": "99.0.0",
        "notes_url": "https://github.com/puncha/PAgent/releases/tag/v99.0.0",
        "assets": {
            platform.clone(): {
                "url": asset_url,
                "sha256": expected_sha,
                "size": fake_asset.len()
            }
        }
    })
    .to_string();
    let manifest_current = json!({
        "version": current,
        "notes_url": "https://github.com/puncha/PAgent/releases/tag/v0.3.1",
        "assets": {
            platform.clone(): {
                "url": asset_url,
                "sha256": expected_sha,
                "size": fake_asset.len()
            }
        }
    })
    .to_string();
    let manifest_missing_platform = json!({
        "version": "99.0.0",
        "assets": {}
    })
    .to_string();

    let mut routes = HashMap::new();
    routes.insert(
        "/available.json".to_string(),
        manifest_available.into_bytes(),
    );
    routes.insert("/current.json".to_string(), manifest_current.into_bytes());
    routes.insert(
        "/missing.json".to_string(),
        manifest_missing_platform.into_bytes(),
    );
    routes.insert("/asset.zip".to_string(), fake_asset);
    serve_mock_http(listener, routes);

    let available_url = format!("{base}/available.json");
    let current_url = format!("{base}/current.json");
    let missing_url = format!("{base}/missing.json");

    // --check --json reports the update and current platform asset.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &available_url)
        .args(["update", "--check", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["current_version"], current);
    assert_eq!(report["latest_version"], "99.0.0");
    assert_eq!(report["update_available"], true);
    assert_eq!(
        report["notes_url"],
        "https://github.com/puncha/PAgent/releases/tag/v99.0.0"
    );
    assert_eq!(report["asset"]["platform"], platform);
    assert_eq!(report["asset"]["url"], asset_url);
    assert_eq!(report["asset"]["sha256"], expected_sha);
    assert_eq!(report["asset"]["size"], fake_asset_len);

    // Up-to-date check.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &current_url)
        .args(["update", "--check", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["current_version"], current);
    assert_eq!(report["latest_version"], current);
    assert_eq!(report["update_available"], false);

    // Human check output.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &available_url)
        .args(["update", "--check"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("99.0.0") && text.contains("pagent update"),
        "{text}"
    );

    // --json install without --yes is rejected as validation, without downloading.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &available_url)
        .args(["update", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "validation");
    assert!(err["error"]["message"].as_str().unwrap().contains("--yes"));

    // Non-interactive install without --yes is also rejected.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &available_url)
        .args(["update"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("--yes"));

    // --yes downloads the fake asset but checksum mismatch fails before swapping.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &available_url)
        .args(["update", "--yes", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stdout.is_empty());
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "other");
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("SHA-256"),
        "{err}"
    );

    // Missing platform asset is a validation error.
    let out = env
        .command()
        .env("PAGENT_UPDATE_MANIFEST_URL", &missing_url)
        .args(["update", "--check", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "validation");

    // Manifest 404 is an "other" error.
    let out = env
        .command()
        .env(
            "PAGENT_UPDATE_MANIFEST_URL",
            format!("{base}/does-not-exist.json"),
        )
        .args(["update", "--check", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let err: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(err["error"]["kind"], "other");

    // Help documents both flags.
    let help = env.ok_text(&["update", "--help"]);
    assert!(help.contains("--check") && help.contains("--yes"), "{help}");
}

#[test]
fn update_tls_trusts_native_certificate_store() {
    let env = Env::new();
    let current = env!("CARGO_PKG_VERSION");
    let manifest = json!({
        "version": current,
        "assets": {}
    })
    .to_string();
    let (listener, port) = bind_mock_http();
    serve_mock_https(listener, manifest.into_bytes());
    let ca_path = env._dir.path().join("update-test-ca.pem");
    fs::write(&ca_path, UPDATE_TEST_CA_PEM).unwrap();

    let out = env
        .command()
        // rustls-native-certs reads SSL_CERT_FILE in place of the OS store;
        // this simulates trusting a locally installed root such as Watt Toolkit.
        .env("SSL_CERT_FILE", &ca_path)
        .env_remove("SSL_CERT_DIR")
        .env(
            "PAGENT_UPDATE_MANIFEST_URL",
            format!("https://127.0.0.1:{port}/latest.json"),
        )
        .args(["update", "--check", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["current_version"], current);
    assert_eq!(report["latest_version"], current);
    assert_eq!(report["update_available"], false);
}
