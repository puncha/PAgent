//! End-to-end CLI tests using the compiled `pagent` binary.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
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
        vec!["task", "trash", "vault", "reindex", "serve"],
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
