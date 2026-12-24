//! Integration tests for the vault store using temporary directories.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, FixedOffset, NaiveDate};
use pagent_core::config::Config;
use pagent_core::frontmatter::{render_new_task_markdown, TaskMeta};
use pagent_core::model::{ListScope, NewTask, TaskChanges};
use pagent_core::timeutil::{format_rfc3339, now_secs, parse_rfc3339, today};
use pagent_core::{init_vault, AppError, ErrorKind, VaultStore, LOCK_TIMEOUT};

struct Fixture {
    _dir: tempfile::TempDir,
    vault: PathBuf,
    config: Config,
    index_dir: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        let config_path = dir.path().join("cfg").join("config.toml");
        let index_dir = dir.path().join("idx");
        let (config, _) = init_vault(&vault, None, Some(&config_path), Some(&index_dir)).unwrap();
        Self {
            _dir: dir,
            vault,
            config,
            index_dir,
        }
    }

    fn store(&self) -> VaultStore {
        VaultStore::open_with(&self.config, Some(&self.index_dir), LOCK_TIMEOUT).unwrap()
    }
}

fn dt(s: &str) -> DateTime<FixedOffset> {
    parse_rfc3339(s).unwrap()
}

fn new_task(title: &str, date: Option<NaiveDate>) -> NewTask {
    NewTask {
        title: title.to_string(),
        date,
        ..Default::default()
    }
}

fn id_from_ts(ms: u128, tail: u128) -> String {
    // Build a valid 26-char ULID: 10 chars timestamp + 16 chars randomness.
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut out = Vec::with_capacity(26);
    for i in (0..10).rev() {
        let shift = i * 5;
        if shift >= 128 {
            out.push(ALPHABET[((ms >> (shift - 128)) & 31) as usize]);
        } else {
            out.push(ALPHABET[((ms >> shift) & 31) as usize]);
        }
    }
    for i in (0..16).rev() {
        let shift = i * 5;
        if shift >= 128 {
            out.push(ALPHABET[((tail >> (shift - 128)) & 31) as usize]);
        } else {
            out.push(ALPHABET[((tail >> shift) & 31) as usize]);
        }
    }
    String::from_utf8(out).unwrap()
}

fn write_task(vault: &Path, rel: &str, meta: &TaskMeta, notes: &str) -> PathBuf {
    let abs = vault.join(rel);
    fs::create_dir_all(abs.parent().unwrap()).unwrap();
    let text = render_new_task_markdown(meta, notes);
    fs::write(&abs, text).unwrap();
    abs
}

fn meta(id: &str, title: &str) -> TaskMeta {
    let now = now_secs();
    TaskMeta {
        id: id.to_string(),
        title: title.to_string(),
        aliases: Some(vec![title.to_string()]),
        date: None,
        time: None,
        done: false,
        done_at: None,
        priority: 0,
        archived: false,
        labels: vec![],
        created_at: now,
        updated_at: now,
        position: 1.0,
    }
}

#[test]
fn add_show_update_archive_restore_delete() {
    let fx = Fixture::new();
    let mut store = fx.store();
    // Future dates keep this test independent of the wall-clock date: past-dated
    // undone tasks are rolled over to today by the next store operation.
    let day1 = today() + Duration::days(1);
    let day2 = today() + Duration::days(2);
    let added = store
        .add(NewTask {
            title: "  写周报  ".into(),
            notes: "第一行\n\n第二行".into(),
            date: Some(day1),
            time: Some("09:30".into()),
            priority: 2,
            labels: vec!["#work".into(), "work".into(), "urgent".into()],
        })
        .unwrap();
    assert_eq!(added.title, "写周报");
    assert_eq!(added.id.len(), 26);
    assert_eq!(added.labels, vec!["work".to_string(), "urgent".to_string()]);
    assert_eq!(
        added.path,
        format!("Tasks/{}/{}.md", day1.format("%Y-%m"), added.id)
    );
    assert!(!added.done);
    assert!(!added.archived);
    assert_eq!(added.date, Some(day1));
    assert_eq!(added.time.as_deref(), Some("09:30"));
    assert_eq!(added.priority, 2);
    assert!(fx.vault.join(&added.path).is_file());

    // File frontmatter order and raw layout.
    let text = fs::read_to_string(fx.vault.join(&added.path)).unwrap();
    assert!(text.starts_with("---\ntype: task\nid: "), "{text}");
    assert!(text.contains("\ntitle: 写周报\n"));
    assert!(text.contains("\ntime: 09:30\n"));
    assert!(text.contains(&format!("\ndate: {}\n", day1.format("%Y-%m-%d"))));
    assert!(text.contains("\ndone: false\n"));
    assert!(text.contains("\ndone_at:\n"));
    assert!(text.ends_with("\n---\n\n第一行\n\n第二行\n"), "{text}");
    let position_idx = text.find("\nposition:").unwrap();
    let created_idx = text.find("\ncreated:").unwrap();
    let updated_idx = text.find("\nupdated:").unwrap();
    let archived_idx = text.find("\narchived:").unwrap();
    assert!(text.find("\ntags:").unwrap() < created_idx);
    assert!(text.find("\narchived:").unwrap() < text.find("\ntags:").unwrap());
    assert!(created_idx < updated_idx && updated_idx < position_idx);
    assert!(archived_idx < position_idx);
    assert!(text.ends_with("\n---\n\n第一行\n\n第二行\n"), "{text}");

    // Duplicate id / tags read back.
    let got = store.show(&added.id[..8]).unwrap();
    assert_eq!(got.notes, "第一行\n\n第二行");
    assert_eq!(got.labels, vec!["work", "urgent"]);

    // Update multiple fields, including tri-state clearing.
    let updated = store
        .update(
            &added.id[..6],
            TaskChanges {
                title: Some("写月报".into()),
                date: Some(Some(day2)),
                time: Some(None),
                priority: Some(3),
                labels: Some(vec!["bug".into()]),
                notes: Some("新备注".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "写月报");
    assert_eq!(updated.date, Some(day2));
    assert_eq!(updated.time, None);
    assert_eq!(updated.priority, 3);
    assert_eq!(updated.labels, vec!["bug"]);
    assert_eq!(updated.notes, "新备注");
    assert_eq!(updated.path, added.path, "file path stays stable");
    assert!(updated.updated_at >= added.updated_at);
    let text = fs::read_to_string(fx.vault.join(&added.path)).unwrap();
    assert!(text.contains("title: 写月报"), "{text}");
    assert!(text.contains("  - 写月报"), "alias replaced: {text}");
    assert!(
        !text.contains("旧") && !text.contains("  - 写周报"),
        "{text}"
    );
    assert!(text.contains("time:\n"), "{text}");
    assert!(
        text.contains(&format!("date: {}", day2.format("%Y-%m-%d"))),
        "{text}"
    );
    assert!(text.contains("  - bug"), "{text}");
    assert!(text.ends_with("\n---\n\n新备注\n"), "{text}");

    // Labels table.
    let labels = store.labels().unwrap();
    assert!(labels.iter().any(|l| l.name == "bug"));
    assert!(
        labels.iter().all(|l| l.name != "work"),
        "unused label removed: {labels:?}"
    );

    // Complete then reopen.
    let done = store.set_done(&added.id, true).unwrap();
    assert!(done.done && done.done_at.is_some());
    let reopened = store.set_done(&added.id, false).unwrap();
    assert!(!reopened.done && reopened.done_at.is_none());

    // Archive keeps date/position; restore appends to column end.
    let other = store.add(new_task("另一个", Some(day2))).unwrap();
    let arch = store.archive(&other.id).unwrap();
    assert!(arch.archived);
    assert_eq!(arch.position, other.position);
    assert_eq!(arch.date, other.date);
    assert!(store
        .board(None, None)
        .unwrap()
        .tasks
        .iter()
        .all(|t| t.id != other.id));
    assert_eq!(store.archived(None).unwrap().len(), 1);
    let restored = store.restore(&other.id).unwrap();
    assert!(!restored.archived);
    assert!(restored.position > updated.position);

    // Delete moves to trash.
    let del = store.delete(&other.id).unwrap();
    assert_eq!(del.id, other.id);
    assert!(del.trash_path.starts_with(".pagent/trash/"));
    assert!(fx.vault.join(&del.trash_path).is_file());
    assert!(!fx.vault.join(&other.path).exists());
    let err = store.show(&other.id).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn validation_errors() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let err = store.add(new_task("   ", None)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store
        .add(NewTask {
            title: "x".into(),
            time: Some("25:00".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store
        .add(NewTask {
            title: "x".into(),
            priority: 4,
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store
        .add(NewTask {
            title: "x".into(),
            labels: vec!["bad label".into()],
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store.show("abc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store.show("ZZZZZZ").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    let task = store.add(new_task("ok", None)).unwrap();
    let err = store
        .update(
            &task.id,
            TaskChanges {
                title: Some(" ".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store
        .update(
            &task.id,
            TaskChanges {
                priority: Some(9),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store
        .update(
            &task.id,
            TaskChanges {
                time: Some(Some("9:00".into())),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store
        .update(
            &task.id,
            TaskChanges {
                before_id: Some(task.id.clone()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
}

#[test]
fn rollover_moves_overdue_undone_tasks_to_end_of_today() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let today_task = store.add(new_task("今天的事", Some(today()))).unwrap();
    let yesterday = today() - Duration::days(1);
    let old = store.add(new_task("昨天的事", Some(yesterday))).unwrap();
    // Done and archived tasks are written directly as files so that no store
    // operation (and thus no rollover) runs before they are marked.
    let old_done_id = id_from_ts(1_800_000_000_010, 1);
    let mut md = meta(&old_done_id, "昨天完成");
    md.date = Some(yesterday);
    md.done = true;
    md.done_at = Some(now_secs() - Duration::days(1));
    write_task(&fx.vault, &format!("Tasks/old/{old_done_id}.md"), &md, "");
    let archived_id = id_from_ts(1_800_000_000_011, 2);
    let mut ma = meta(&archived_id, "昨天归档");
    ma.date = Some(yesterday);
    ma.archived = true;
    write_task(&fx.vault, &format!("Tasks/old/{archived_id}.md"), &ma, "");
    let inbox = store.add(new_task("收件箱", None)).unwrap();
    let old_path = old.path.clone();
    let updated_before = old.updated_at;

    // Next command triggers rollover.
    let today_list = store
        .list(&ListScope {
            today: true,
            ..Default::default()
        })
        .unwrap();
    let ids: Vec<&str> = today_list.iter().map(|t| t.id.as_str()).collect();
    assert!(ids.contains(&today_task.id.as_str()));
    assert!(ids.contains(&old.id.as_str()), "{ids:?}");
    assert!(!ids.contains(&old_done_id.as_str()));
    let moved = store.show(&old.id).unwrap();
    assert_eq!(moved.date, Some(today()));
    assert!(moved.position > today_task.position);
    assert_eq!(
        moved.updated_at, updated_before,
        "automatic rollover keeps updated_at"
    );
    // Done and archived tasks stay where they were.
    let done = store.show(&old_done_id).unwrap();
    assert_eq!(done.date, Some(yesterday));
    assert!(done.done);
    assert_eq!(store.show(&archived_id).unwrap().date, Some(yesterday));
    // Inbox untouched.
    assert_eq!(store.show(&inbox.id).unwrap().date, None);
    // File moved in place (same path) and has today's date.
    let text = fs::read_to_string(fx.vault.join(&old_path)).unwrap();
    assert!(
        text.contains(&format!("date: {}", today().format("%Y-%m-%d"))),
        "{text}"
    );

    // Nothing eligible → files unchanged (mtime/content stable).
    let before = fs::read(fx.vault.join(&today_task.path)).unwrap();
    store.list(&ListScope::default()).unwrap();
    let after = fs::read(fx.vault.join(&today_task.path)).unwrap();
    assert_eq!(before, after);

    // Reopen does not roll over immediately; the next operation does.
    let reopened = store.set_done(&old_done_id, false).unwrap();
    assert_eq!(reopened.date, Some(yesterday));
    assert_eq!(reopened.path, format!("Tasks/old/{old_done_id}.md"));
    let later = store.show(&old_done_id).unwrap();
    assert_eq!(later.date, Some(today()));
}

#[test]
fn ordering_midpoint_first_last_and_renumber() {
    let fx = Fixture::new();
    let mut store = fx.store();
    // A future date keeps the column from ever rolling over, regardless of the
    // wall-clock date the tests happen to run on.
    let day = today() + Duration::days(2);
    let a = store.add(new_task("a", Some(day))).unwrap();
    let b = store.add(new_task("b", Some(day))).unwrap();
    assert_eq!(a.position, 1.0);
    assert_eq!(b.position, 2.0);

    // Insert between a and b → midpoint.
    let c = store.add(new_task("c", Some(day))).unwrap();
    let c = store
        .update(
            &c.id,
            TaskChanges {
                before_id: Some(b.id.clone()),
                after_id: Some(a.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(c.position, 1.5);
    let order: Vec<String> = store
        .board(None, None)
        .unwrap()
        .tasks
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(order, vec!["a", "c", "b"]);

    // Move c to the front → first - 1.
    let c2 = store
        .update(
            &c.id,
            TaskChanges {
                before_id: Some(a.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(c2.position, 0.0);
    // Move c to the end → last + 1.
    let c3 = store
        .update(
            &c.id,
            TaskChanges {
                after_id: Some(b.id.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(c3.position, 3.0);
    let order: Vec<String> = store
        .board(None, None)
        .unwrap()
        .tasks
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(order, vec!["a", "b", "c"]);
    let d_task = store.add(new_task("d", Some(day))).unwrap();
    assert_eq!(d_task.position, 4.0);

    // before_id/after_id cannot reference the task itself.
    let err = store
        .update(
            &c.id,
            TaskChanges {
                before_id: Some(c.id.clone()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    // after_id must be directly before before_id (a … c has b in between).
    let err = store
        .update(
            &c.id,
            TaskChanges {
                after_id: Some(a.id.clone()),
                before_id: Some(c.id.clone()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        ErrorKind::Validation,
        "after_id must be directly before before_id"
    );
    let err = store
        .update(
            &c.id,
            TaskChanges {
                before_id: Some("01ZZZZZZZZZZZZZZZZZZZZZZZZ".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);

    // Repeated halving collapses spacing → renumbers the column.
    let mut expected = vec![
        "a".to_string(),
        "b".to_string(),
        "c".to_string(),
        "d".to_string(),
    ];
    // Current positions: a=1, b=2, c=3. Insert new cards between a and b repeatedly.
    let mut previous_after_a = b.id.clone();
    for i in 0..40 {
        let title = format!("n{i}");
        let t = store.add(new_task(&title, Some(day))).unwrap();
        let moved = store
            .update(
                &t.id,
                TaskChanges {
                    after_id: Some(a.id.clone()),
                    before_id: Some(previous_after_a.clone()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(moved.position > 1.0 && moved.position < 10.0);
        expected.insert(1, title);
        previous_after_a = t.id.clone();
    }
    let tasks = store.board(None, None).unwrap().tasks;
    let order: Vec<String> = tasks.iter().map(|t| t.title.clone()).collect();
    assert_eq!(order, expected);
    assert_eq!(tasks.len(), 44);
    // The 21st insertion collapsed the spacing and renumbered the whole column
    // to 1..=n: `n20` was placed at 2, `n0` shifted to 22 and `d` to 25.
    let pos_of = |title: &str| tasks.iter().find(|t| t.title == title).unwrap().position;
    assert_eq!(pos_of("n20"), 2.0);
    assert_eq!(pos_of("n0"), 22.0);
    assert_eq!(pos_of("b"), 23.0);
    assert_eq!(pos_of("c"), 24.0);
    assert_eq!(pos_of("d"), 25.0);
    // Subsequent insertions halved the [1, 2] interval again without violating
    // the minimum spacing rule (>= 1e-6).
    let mut sorted: Vec<f64> = tasks.iter().map(|t| t.position).collect();
    sorted.sort_by(|x, y| x.partial_cmp(y).unwrap());
    for pair in sorted.windows(2) {
        assert!(
            pair[1] - pair[0] >= 1e-6,
            "spacing collapsed: {} .. {}",
            pair[0],
            pair[1]
        );
    }
    // Renumbered positions were persisted to the task files.
    let shifted = tasks.iter().find(|t| t.title == "n0").unwrap();
    let text = fs::read_to_string(fx.vault.join(&shifted.path)).unwrap();
    assert!(text.contains("position: 22\n"), "{text}");

    // Empty column gets position 1.
    let other_day = today() + Duration::days(9);
    let first = store.add(new_task("first", Some(other_day))).unwrap();
    assert_eq!(first.position, 1.0);
}

#[test]
fn id_prefix_resolution_and_ambiguity() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let base_ms: u128 = 1_800_000_000_000;
    // The tails differ from the first random character on, so the ULIDs share
    // exactly the 10-character timestamp prefix.
    let id_a = id_from_ts(base_ms, 1_u128 << 70);
    let id_b = id_from_ts(base_ms, 2_u128 << 70);
    let shared = id_a
        .chars()
        .zip(id_b.chars())
        .take_while(|(x, y)| x == y)
        .count();
    assert!((10..26).contains(&shared), "shared prefix {shared}");
    let mut ma = meta(&id_a, "alpha");
    ma.date = Some(today());
    let mut mb = meta(&id_b, "beta");
    mb.date = Some(today());
    write_task(&fx.vault, &format!("Tasks/alpha/{id_a}.md"), &ma, "");
    write_task(&fx.vault, &format!("Tasks/beta/{id_b}.md"), &mb, "");

    // A minimal unique prefix (11 chars), in lowercase, resolves.
    let lower = id_a[..shared + 1].to_lowercase();
    let got = store.show(&lower).unwrap();
    assert_eq!(got.id, id_a);
    assert_eq!(got.title, "alpha");
    // The 10-character timestamp prefix is ambiguous.
    let amb = id_a[..shared].to_lowercase();
    assert!(amb.len() >= 4);
    let err = store.show(&amb).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert_eq!(err.candidates.len(), 2);
    // Missing.
    let err = store.show("01ZZZZ").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    // Short prefix rejected.
    let err = store.show(&id_a[..3]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    // Bad chars rejected.
    let err = store.show(&format!("{}!", &id_a[..4])).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
}

#[test]
fn duplicate_ids_canonical_is_smallest_path_and_never_overwritten() {
    let fx = Fixture::new();
    let id = id_from_ts(1_800_000_000_000, 7);
    let mut m = meta(&id, "正本");
    m.date = Some(today());
    let path_a = format!("Tasks/2026-12/{id}.md");
    let path_b = format!("Tasks/zz-copy/{id}.md");
    // path_a sorts before path_b.
    let a_abs = write_task(&fx.vault, &path_a, &m, "canonical body");
    let mut mb = m.clone();
    mb.title = "副本".into();
    let b_abs = write_task(&fx.vault, &path_b, &mb, "copy body");
    let b_before = fs::read(&b_abs).unwrap();

    let mut store = fx.store();
    let task = store.show(&id[..8]).unwrap();
    assert_eq!(task.title, "正本");
    assert_eq!(task.path, path_a);
    let report = store.check().unwrap();
    let dup: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.kind == "duplicate_id")
        .collect();
    assert_eq!(dup.len(), 1, "{report:?}");
    assert_eq!(dup[0].path.as_deref(), Some(path_b.as_str()));
    assert!(dup[0].message.contains(&path_a));
    // Canonical file not overwritten; duplicate file left untouched.
    assert_eq!(fs::read(&b_abs).unwrap(), b_before);
    assert!(fs::read_to_string(&a_abs).unwrap().contains("正本"));

    // Removing the canonical file promotes the duplicate on the next scan.
    fs::remove_file(&a_abs).unwrap();
    let task = store.show(&id[..8]).unwrap();
    assert_eq!(task.path, path_b);
    assert_eq!(task.title, "副本");
    assert!(store
        .check()
        .unwrap()
        .issues
        .iter()
        .all(|i| i.kind != "duplicate_id"));
}

#[test]
fn duplicate_copy_with_inconsistent_done_is_never_rewritten() {
    let fx = Fixture::new();
    let id = id_from_ts(1_800_000_000_000, 9);
    let mut m = meta(&id, "正本");
    m.date = Some(today());
    let path_a = format!("Tasks/2026-12/{id}.md");
    let path_b = format!("Tasks/zz-copy/{id}.md");
    let a_abs = write_task(&fx.vault, &path_a, &m, "canonical");
    let mut mb = m.clone();
    mb.title = "副本".into();
    mb.done = true;
    mb.done_at = None;
    let b_abs = write_task(&fx.vault, &path_b, &mb, "copy");

    let mut store = fx.store();
    assert_eq!(
        store
            .check()
            .unwrap()
            .issues
            .iter()
            .filter(|i| i.kind == "duplicate_id")
            .count(),
        1
    );
    // External edit forces a scan of the duplicate; the done/done_at mismatch
    // must not rewrite the non-canonical file.
    let original = fs::read_to_string(&b_abs).unwrap();
    fs::write(&b_abs, format!("{original}\n外部编辑\n")).unwrap();
    let changed = fs::read_to_string(&b_abs).unwrap();
    store.check().unwrap();
    assert_eq!(fs::read_to_string(&b_abs).unwrap(), changed);
    assert!(fs::read_to_string(&a_abs).unwrap().contains("正本"));
}

#[test]
fn invalid_files_and_conflict_copies_are_isolated() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let ok = store.add(new_task("正常任务", Some(today()))).unwrap();

    // Invalid: type task, bad id.
    let bad_id = "---\ntype: task\nid: not-a-ulid\ntitle: 坏文件\n---\nbody\n";
    fs::create_dir_all(fx.vault.join("Tasks/bad")).unwrap();
    fs::write(fx.vault.join("Tasks/bad/bad-id.md"), bad_id).unwrap();
    // Invalid: empty title.
    let empty_title = format!(
        "---\ntype: task\nid: {}\ntitle: \"  \"\n---\n",
        id_from_ts(1_800_000_000_001, 1)
    );
    fs::write(fx.vault.join("Tasks/bad/empty-title.md"), &empty_title).unwrap();
    // Invalid: unparsable frontmatter.
    fs::write(
        fx.vault.join("Tasks/bad/broken.md"),
        "---\ntype: task\nid: [unclosed\n---\n",
    )
    .unwrap();
    // Not a task: ordinary note (type missing).
    fs::create_dir_all(fx.vault.join("Notes")).unwrap();
    fs::write(fx.vault.join("Notes/hello.md"), "# 普通笔记\n").unwrap();
    // Sync conflict copy containing "-Conflict" is ignored.
    let conflict_id = id_from_ts(1_800_000_000_002, 2);
    let mut mc = meta(&conflict_id, "冲突副本");
    mc.date = Some(today());
    let conflict_rel = "Tasks/2026-12/同步冲突-Conflict.md".to_string();
    write_task(&fx.vault, &conflict_rel, &mc, "");
    // Dot-directory files are ignored, including a task-like one.
    fs::create_dir_all(fx.vault.join(".obsidian")).unwrap();
    fs::write(fx.vault.join(".obsidian/x.md"), "---\ntype: task\n---\n").unwrap();
    fs::write(fx.vault.join(".hidden.md"), "---\ntype: task\n---\n").unwrap();

    // Running a store operation triggers the incremental scan.
    let inbox = store
        .list(&ListScope {
            inbox: true,
            ..Default::default()
        })
        .unwrap();
    assert!(inbox.is_empty());
    let _ = store.show(&ok.id).unwrap();

    let err = store.show(&conflict_id).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    let report = store.check().unwrap();
    let invalid: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.kind == "invalid_file")
        .collect();
    assert_eq!(invalid.len(), 3, "{report:?}");
    let conflicts: Vec<_> = report
        .issues
        .iter()
        .filter(|i| i.kind == "sync_conflict")
        .collect();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].path.as_deref(), Some(conflict_rel.as_str()));
    // Invalid files are never overwritten by normal operations.
    assert_eq!(
        fs::read_to_string(fx.vault.join("Tasks/bad/bad-id.md")).unwrap(),
        bad_id
    );
    assert_eq!(
        fs::read_to_string(fx.vault.join("Tasks/bad/empty-title.md")).unwrap(),
        empty_title
    );

    // Once the invalid file is fixed externally it becomes a normal task.
    let fixed_id = id_from_ts(1_800_000_000_003, 3);
    let mut mf = meta(&fixed_id, "修好了");
    mf.date = Some(today());
    write_task(&fx.vault, "Tasks/bad/bad-id.md", &mf, "");
    let fixed = store.show(&fixed_id[..8]).unwrap();
    assert_eq!(fixed.title, "修好了");
    assert!(
        store
            .check()
            .unwrap()
            .issues
            .iter()
            .filter(|i| i.kind == "invalid_file")
            .count()
            == 2
    );
}

#[test]
fn external_edits_are_synced_and_done_at_normalized() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let t = store
        .add(NewTask {
            title: "外部编辑".into(),
            notes: "原文".into(),
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    let abs = fx.vault.join(&t.path);
    let original = fs::read_to_string(&abs).unwrap();
    assert!(original.contains("done: false\ndone_at:\n"));

    // Change done: false → true but leave done_at empty. Add a custom key and comment.
    let edited = original.replace(
        "done: false\ndone_at:\n",
        "done: true\ndone_at:\n# 用户注释\ncustom_key: 保留\n",
    );
    assert_ne!(edited, original);
    fs::write(&abs, &edited).unwrap();

    let after = store.show(&t.id).unwrap();
    assert!(after.done);
    assert!(after.done_at.is_some(), "done_at filled on import");
    let fixed = fs::read_to_string(&abs).unwrap();
    assert!(fixed.contains("done: true\n"), "{fixed}");
    assert!(
        fixed.contains(&format!(
            "done_at: {}",
            format_rfc3339(after.done_at.as_ref().unwrap())
        )),
        "{fixed}"
    );
    assert!(fixed.contains("# 用户注释\ncustom_key: 保留\n"), "{fixed}");
    // Body wasn't touched.
    assert!(fixed.ends_with("\n---\n\n原文\n"));

    // Setting done: false while done_at still has a value clears done_at.
    let with_done_at = fixed.clone();
    let cleared = with_done_at.replace("done: true\n", "done: false\n");
    fs::write(&abs, &cleared).unwrap();
    let after = store.show(&t.id).unwrap();
    assert!(!after.done);
    assert!(after.done_at.is_none());
    let fixed2 = fs::read_to_string(&abs).unwrap();
    assert!(fixed2.contains("done: false\ndone_at:\n"), "{fixed2}");

    // External edit of notes/title/tags is reflected.
    let edited3 = fixed2
        .replace("title: 外部编辑", "title: 外部改标题")
        .replace("  - 外部编辑", "  - 外部改标题");
    fs::write(&abs, edited3).unwrap();
    let after = store.show(&t.id).unwrap();
    assert_eq!(after.title, "外部改标题");
    let _ = with_done_at;
}

#[test]
fn check_rules_thresholds_and_stale() {
    let fx = Fixture::new();
    let mut store = fx.store();
    // 8 tasks today is fine; 9 triggers overloaded_day.
    let mut today_tasks = Vec::new();
    for i in 0..8 {
        today_tasks.push(
            store
                .add(new_task(&format!("今日{i}"), Some(today())))
                .unwrap(),
        );
    }
    assert!(store
        .check()
        .unwrap()
        .issues
        .iter()
        .all(|i| i.kind != "overloaded_day"));
    let ninth = store.add(new_task("今日8", Some(today()))).unwrap();
    let report = store.check().unwrap();
    assert!(report.issues.iter().any(|i| i.kind == "overloaded_day"));

    // Add 21 undone inbox tasks → inbox_backlog; completing or archiving reduces the count.
    let mut inbox_tasks = Vec::new();
    for i in 0..21 {
        inbox_tasks.push(store.add(new_task(&format!("收件{i}"), None)).unwrap());
    }
    let report = store.check().unwrap();
    assert!(report.issues.iter().any(|i| i.kind == "inbox_backlog"));
    // Completing one brings it down to 20 undone → not over the threshold.
    store.set_done(&inbox_tasks[0].id, true).unwrap();
    assert!(store
        .check()
        .unwrap()
        .issues
        .iter()
        .all(|i| i.kind != "inbox_backlog"));
    // One more inbox task → 21 undone again → backlog.
    let extra_inbox = store.add(new_task("收件x", None)).unwrap();
    assert!(store
        .check()
        .unwrap()
        .issues
        .iter()
        .any(|i| i.kind == "inbox_backlog"));
    // Archiving reduces the inbox backlog back to 20.
    store.archive(&inbox_tasks[1].id).unwrap();
    let report = store.check().unwrap();
    assert!(
        report.issues.iter().all(|i| i.kind != "inbox_backlog"),
        "{report:?}"
    );
    let _ = extra_inbox;

    // Stale: undone, unarchived task whose updated is older than 14 days.
    let stale_id = id_from_ts(1_700_000_000_000, 9);
    let old_time = dt("2020-01-01T10:00:00+08:00");
    let mut ms = meta(&stale_id, "陈旧任务");
    ms.date = Some(today());
    ms.position = 99.0;
    ms.created_at = old_time;
    ms.updated_at = old_time;
    write_task(&fx.vault, &format!("Tasks/2020-01/{stale_id}.md"), &ms, "");
    // 13 days old is not stale.
    let recent_id = id_from_ts(1_700_000_000_100, 10);
    let recent_time = now_secs() - Duration::days(13);
    let mut mr = meta(&recent_id, "最近任务");
    mr.date = Some(today());
    mr.position = 100.0;
    mr.created_at = recent_time;
    mr.updated_at = recent_time;
    write_task(&fx.vault, &format!("Tasks/2020-01/{recent_id}.md"), &mr, "");
    // Done or archived old tasks are not stale.
    let mut mdone = meta(&id_from_ts(1_700_000_000_200, 11), "已完成旧任务");
    mdone.date = Some(today());
    mdone.done = true;
    mdone.done_at = Some(old_time);
    mdone.created_at = old_time;
    mdone.updated_at = old_time;
    mdone.position = 101.0;
    write_task(&fx.vault, "Tasks/2020-01/done-old.md", &mdone, "");

    let report = store.check().unwrap();
    let stale: Vec<_> = report.issues.iter().filter(|i| i.kind == "stale").collect();
    assert_eq!(stale.len(), 1, "{report:?}");
    assert_eq!(stale[0].task_id.as_deref(), Some(stale_id.as_str()));

    // Completing the stale task clears the issue.
    store.set_done(&stale_id, true).unwrap();
    let report = store.check().unwrap();
    assert!(
        report.issues.iter().all(|i| i.kind != "stale"),
        "{report:?}"
    );
    let _ = (ninth, today_tasks);
}

#[test]
fn labels_crud_rename_merge_delete_and_invalid_yaml() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let t1 = store
        .add(NewTask {
            title: "t1".into(),
            labels: vec!["work".into(), "bug".into()],
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    let t2 = store
        .add(NewTask {
            title: "t2".into(),
            labels: vec!["urgent".into()],
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    let labels = store.labels().unwrap();
    let names: Vec<&str> = labels.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["bug", "urgent", "work"]);
    // Derived colors deterministic and in palette.
    let work = labels.iter().find(|l| l.name == "work").unwrap();
    assert_eq!(work.color, pagent_core::labels::derived_color("work"));
    // labels.yaml doesn't include derived labels until they are written explicitly.
    let yaml = fs::read_to_string(fx.vault.join(".pagent/labels.yaml")).unwrap();
    assert!(!yaml.contains("work"), "{yaml}");

    // Create a label (with and without color; duplicate → conflict; invalid → validation).
    let spare = store.create_label("spare", Some("#445566")).unwrap();
    assert_eq!(spare.color, "#445566");
    let auto = store.create_label("auto", None).unwrap();
    assert_eq!(auto.color, pagent_core::labels::derived_color("auto"));
    let err = store.create_label("spare", None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    let err = store.create_label("bad name", None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let err = store.create_label("okname", Some("red")).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
    let yaml = fs::read_to_string(fx.vault.join(".pagent/labels.yaml")).unwrap();
    assert!(yaml.contains("spare: \"#445566\""), "{yaml}");
    assert!(store
        .labels()
        .unwrap()
        .iter()
        .any(|l| l.name == "auto" && l.color == auto.color));

    // Label infos report counts; unused labels count 0.
    let infos = store.label_infos().unwrap();
    let count_of = |name: &str| infos.iter().find(|l| l.name == name).map(|l| l.task_count);
    assert_eq!(count_of("work"), Some(1));
    assert_eq!(count_of("bug"), Some(1));
    assert_eq!(count_of("urgent"), Some(1));
    assert_eq!(count_of("spare"), Some(0));
    assert_eq!(count_of("auto"), Some(0));

    // Rename work → job: updates task files first, then labels.yaml.
    let renamed = store
        .update_label("work", Some("job"), Some("#112233"))
        .unwrap();
    assert_eq!(renamed.name, "job");
    assert_eq!(renamed.color, "#112233");
    let t1_new = store.show(&t1.id).unwrap();
    assert_eq!(t1_new.labels, vec!["job", "bug"]);
    let file = fs::read_to_string(fx.vault.join(&t1_new.path)).unwrap();
    assert!(
        file.contains("  - job\n") && file.contains("  - bug\n") && !file.contains("work"),
        "{file}"
    );
    let yaml = fs::read_to_string(fx.vault.join(".pagent/labels.yaml")).unwrap();
    assert!(
        yaml.contains("job") && yaml.contains("#112233") && !yaml.contains("work"),
        "{yaml}"
    );
    let err = store.update_label("missing", Some("x"), None).unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);

    // Rename bug → urgent where urgent already exists: merge; duplicate removed from tags.
    let merged = store.update_label("bug", Some("urgent"), None).unwrap();
    assert_eq!(merged.name, "urgent");
    let t1_new = store.show(&t1.id).unwrap();
    assert_eq!(t1_new.labels, vec!["job", "urgent"]);
    let t2_new = store.show(&t2.id).unwrap();
    assert_eq!(t2_new.labels, vec!["urgent"]);
    let infos = store.label_infos().unwrap();
    assert!(infos.iter().all(|l| l.name != "bug"));
    assert_eq!(
        infos
            .iter()
            .find(|l| l.name == "urgent")
            .unwrap()
            .task_count,
        2
    );
    // Archived tasks keep contributing to their label counts.
    store.archive(&t1.id).unwrap();
    let archived_infos = store.label_infos().unwrap();
    assert_eq!(
        archived_infos
            .iter()
            .find(|l| l.name == "urgent")
            .unwrap()
            .task_count,
        2
    );

    // Change color only.
    let recolored = store.update_label("urgent", None, Some("#ABCDEF")).unwrap();
    assert_eq!(recolored.color, "#abcdef");
    assert_eq!(store.show(&t2.id).unwrap().labels, vec!["urgent"]);

    // Delete label: removes from tasks and yaml, no-op on missing.
    store.delete_label("urgent").unwrap();
    assert_eq!(store.show(&t2.id).unwrap().labels, Vec::<String>::new());
    assert_eq!(store.show(&t1.id).unwrap().labels, vec!["job"]);
    let err = store.delete_label("urgent").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    // Labels only present in labels.yaml (never used) can be deleted too.
    store.delete_label("spare").unwrap();
    let yaml = fs::read_to_string(fx.vault.join(".pagent/labels.yaml")).unwrap();
    assert!(!yaml.contains("spare"), "{yaml}");

    // Invalid labels.yaml keeps the colors currently known to the index.
    let before = store.labels().unwrap();
    fs::write(fx.vault.join(".pagent/labels.yaml"), "job: [broken\n").unwrap();
    let after = store.labels().unwrap();
    assert_eq!(before, after);
    // Recover by writing valid YAML externally.
    fs::write(fx.vault.join(".pagent/labels.yaml"), "job: \"#000001\"\n").unwrap();
    let recovered = store.labels().unwrap();
    let job = recovered.iter().find(|l| l.name == "job").unwrap();
    assert_eq!(job.color, "#000001");
}

#[test]
fn list_filters_and_board_queries() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let today_task = store
        .add(NewTask {
            title: "今天".into(),
            date: Some(today()),
            labels: vec!["a".into(), "b".into()],
            ..Default::default()
        })
        .unwrap();
    let _done_today = store
        .add(NewTask {
            title: "今天已完成".into(),
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    store.set_done(&_done_today.id, true).unwrap();
    let week_start = pagent_core::timeutil::week_start(today());
    // Another day of the current week (never today). It is written directly as an
    // already-done task so that rollover never moves it, no matter which weekday
    // the tests happen to run on.
    let offset = if today() == week_start { 1 } else { 0 };
    let other_week_day = week_start + Duration::days(offset);
    assert_ne!(other_week_day, today());
    let week_id = id_from_ts(1_800_000_000_100, 9);
    let mut mw = meta(&week_id, "本周");
    mw.date = Some(other_week_day);
    mw.labels = vec!["a".into()];
    mw.done = true;
    mw.done_at = Some(now_secs());
    write_task(&fx.vault, &format!("Tasks/week/{week_id}.md"), &mw, "");
    let future = today() + Duration::days(30);
    let future_task = store
        .add(NewTask {
            title: "未来".into(),
            date: Some(future),
            ..Default::default()
        })
        .unwrap();
    let inbox_task = store.add(new_task("收件箱", None)).unwrap();
    let archived_task = store
        .add(NewTask {
            title: "归档".into(),
            date: Some(today()),
            labels: vec!["a".into()],
            ..Default::default()
        })
        .unwrap();
    store.archive(&archived_task.id).unwrap();

    // Default: today + inbox, not archived.
    let list = store.list(&ListScope::default()).unwrap();
    let titles: Vec<&str> = list.iter().map(|t| t.title.as_str()).collect();
    assert!(
        titles.contains(&"今天") && titles.contains(&"今天已完成") && titles.contains(&"收件箱")
    );
    assert!(!titles.contains(&"未来") && !titles.contains(&"归档"));
    assert!(
        !titles.contains(&"本周"),
        "a task dated on another day of the week is not part of today + inbox"
    );

    let today_only = store
        .list(&ListScope {
            today: true,
            ..Default::default()
        })
        .unwrap();
    assert!(today_only
        .iter()
        .all(|t| t.date == Some(today()) && !t.archived));
    assert!(today_only.iter().any(|t| t.id == today_task.id));
    assert!(today_only.iter().all(|t| t.id != week_id));

    let week = store
        .list(&ListScope {
            week: true,
            ..Default::default()
        })
        .unwrap();
    assert!(week.iter().any(|t| t.id == week_id));
    assert!(week.iter().all(|t| t
        .date
        .map(|d| d >= week_start && d <= week_start + Duration::days(6))
        .unwrap_or(false)));

    let done = store
        .list(&ListScope {
            today: true,
            done: Some(true),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].title, "今天已完成");
    let undone = store
        .list(&ListScope {
            today: true,
            done: Some(false),
            ..Default::default()
        })
        .unwrap();
    assert!(undone.iter().all(|t| !t.done));

    let inbox = store
        .list(&ListScope {
            inbox: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].id, inbox_task.id);

    let archived = store
        .list(&ListScope {
            archived: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].id, archived_task.id);

    let by_label = store
        .list(&ListScope {
            labels: vec!["a".into()],
            week: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_label.len(), 2);
    // Default scope is today + inbox, so the label filter only sees today's task.
    let by_label_default = store
        .list(&ListScope {
            labels: vec!["a".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_label_default.len(), 1);
    let by_both = store
        .list(&ListScope {
            labels: vec!["a".into(), "b".into()],
            week: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(by_both.len(), 1);
    assert_eq!(by_both[0].id, today_task.id);
    // --label with archive scope.
    let archived_label = store
        .list(&ListScope {
            archived: true,
            labels: vec!["a".into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(archived_label.len(), 1);

    let range = store
        .list(&ListScope {
            from: Some(other_week_day),
            to: Some(future),
            ..Default::default()
        })
        .unwrap();
    let range_titles: Vec<&str> = range.iter().map(|t| t.title.as_str()).collect();
    assert!(range_titles.contains(&"本周") && range_titles.contains(&"未来"));
    assert!(!range_titles.contains(&"收件箱"));
    let err = store
        .list(&ListScope {
            from: Some(future),
            to: Some(today()),
            ..Default::default()
        })
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);

    // Board API filters by date range and returns inbox separately; excludes archived.
    let board = store.board(None, None).unwrap();
    assert_eq!(board.inbox.len(), 1);
    assert!(board.tasks.iter().all(|t| !t.archived && t.date.is_some()));
    assert!(board
        .tasks
        .iter()
        .all(|t| t.id != future_task.id || t.date == Some(future)));
    let board_range = store.board(Some(today()), Some(today())).unwrap();
    assert!(board_range.tasks.iter().all(|t| t.date == Some(today())));

    // Archive search by title and notes.
    let arch_notes = store
        .add(NewTask {
            title: "旧报告".into(),
            notes: "包含关键词 蓝鲸".into(),
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    store.archive(&arch_notes.id).unwrap();
    let found = store.archived(Some("蓝鲸")).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, arch_notes.id);
    let found_title = store.archived(Some("旧报告")).unwrap();
    assert_eq!(found_title.len(), 1);
    assert!(store.archived(Some("不存在")).unwrap().is_empty());
}

#[test]
fn restore_appends_to_end_and_rolls_over_overdue() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let day = today() - Duration::days(3);
    let archived = store.add(new_task("归档的旧任务", Some(day))).unwrap();
    store.archive(&archived.id).unwrap();
    let t = store.add(new_task("今天的末尾", Some(today()))).unwrap();
    let restored = store.restore(&archived.id).unwrap();
    assert!(!restored.archived);
    assert_eq!(
        restored.date,
        Some(today()),
        "restored overdue task rolls over to today"
    );
    assert!(
        restored.position > t.position,
        "appended to the end of today's column"
    );
    // Restored tasks get a fresh updated_at (same-second operations can be equal).
    assert!(restored.updated_at >= archived.updated_at);
    // A restored task dated today stays on its date and goes to the column end.
    let t2 = store.add(new_task("归档今天", Some(today()))).unwrap();
    store.archive(&t2.id).unwrap();
    let restored2 = store.restore(&t2.id).unwrap();
    assert_eq!(restored2.date, Some(today()));
    assert!(restored2.position > restored.position);
    // Restoring a completed archived task does not roll over.
    store.set_done(&t.id, true).unwrap();
    store.archive(&t.id).unwrap();
    let restored3 = store.restore(&t.id).unwrap();
    assert!(restored3.done);
    assert_eq!(restored3.date, Some(today()));
}

#[test]
fn reindex_rebuilds_index_and_schema_reset_is_in_place() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let t = store
        .add(NewTask {
            title: "重建".into(),
            labels: vec!["work".into()],
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    let info = store.reindex().unwrap();
    assert_eq!(info.tasks, 1);
    assert!(info.files >= 2, "task + labels.yaml: {info:?}");
    let got = store.show(&t.id).unwrap();
    assert_eq!(got.labels, vec!["work"]);

    // Tamper with the database schema version → opening re-creates in place.
    {
        let conn = rusqlite::Connection::open(fx.index_dir.join("index.db")).unwrap();
        conn.execute_batch("PRAGMA user_version = 99; DROP TABLE task_labels;")
            .unwrap();
    }
    let mut store2 = fx.store();
    let got = store2.show(&t.id).unwrap();
    assert_eq!(got.title, "重建");
    assert_eq!(got.labels, vec!["work"]);

    // Deleting the index file is also recoverable.
    drop(store2);
    drop(store);
    for suffix in ["index.db", "index.db-wal", "index.db-shm"] {
        let _ = fs::remove_file(fx.index_dir.join(suffix));
    }
    let mut store3 = fx.store();
    assert_eq!(store3.show(&t.id).unwrap().title, "重建");
}

#[test]
fn notes_roundtrip_and_crlf_preservation() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let t = store
        .add(NewTask {
            title: "备注测试".into(),
            notes: "标题\n\n- [ ] 列表\n- [[链接]]".into(),
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        store.show(&t.id).unwrap().notes,
        "标题\n\n- [ ] 列表\n- [[链接]]"
    );

    // Convert the file to CRLF externally; updating position (not notes) preserves CRLF and body bytes.
    let abs = fx.vault.join(&t.path);
    let lf = fs::read_to_string(&abs).unwrap();
    let crlf = lf.replace('\n', "\r\n");
    fs::write(&abs, &crlf).unwrap();
    let mut store2 = store;
    let moved = store2
        .update(
            &t.id,
            TaskChanges {
                after_id: Some("01ZZZZZZZZZZZZZZZZZZZZZZZZ".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(moved.kind, ErrorKind::Validation);
    let updated = store2
        .update(
            &t.id,
            TaskChanges {
                priority: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.notes, "标题\n\n- [ ] 列表\n- [[链接]]");
    let bytes = fs::read(&abs).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(
        text.contains("\r\n"),
        "CRLF line endings preserved: {text:?}"
    );
    assert!(
        !text.replace("\r\n", "").contains('\n'),
        "no bare LF introduced: {text:?}"
    );
    assert!(
        text.ends_with("---\r\n\r\n标题\r\n\r\n- [ ] 列表\r\n- [[链接]]\r\n"),
        "{text:?}"
    );

    // Updating notes on a CRLF file writes CRLF and normalizes leading blank lines/trailing newline.
    let with_notes = store2
        .update(
            &t.id,
            TaskChanges {
                notes: Some("\n\n新正文\n\n".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(with_notes.notes, "新正文");
    let text = fs::read_to_string(&abs).unwrap();
    assert!(text.ends_with("---\r\n\r\n新正文\r\n"), "{text:?}");
    // Clearing notes leaves a single newline after the frontmatter.
    let cleared = store2
        .update(
            &t.id,
            TaskChanges {
                notes: Some(String::new()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.notes, "");
    let text = fs::read_to_string(&abs).unwrap();
    assert!(text.ends_with("---\r\n\r\n"), "{text:?}");
}

#[test]
fn empty_title_or_bad_priority_fail_before_writing() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let before: Vec<_> = fs::read_dir(fx.vault.join("Tasks")).unwrap().collect();
    let _ = store.add(new_task("", None)).unwrap_err();
    let after: Vec<_> = fs::read_dir(fx.vault.join("Tasks")).unwrap().collect();
    assert_eq!(before.len(), after.len());
    // Error exit codes mapping.
    assert_eq!(ErrorKind::NotFound.exit_code(), 2);
    assert_eq!(ErrorKind::Validation.exit_code(), 3);
    assert_eq!(ErrorKind::Conflict.exit_code(), 4);
    assert_eq!(ErrorKind::Other.exit_code(), 1);
    let e: AppError = AppError::validation("x");
    assert_eq!(e.kind.as_str(), "validation");
}

#[test]
fn yaml_prefixed_numeric_titles_and_labels_survive_reindex() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let task = store
        .add(NewTask {
            title: "0x10".into(),
            labels: vec!["0b101".into()],
            date: Some(today()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(store.show(&task.id).unwrap().title, "0x10");

    let label = store.create_label("0b101", Some("#112233")).unwrap();
    assert_eq!(label.color, "#112233");

    // Reindex forces a fresh parse of every Markdown file from disk.
    let info = store.reindex().unwrap();
    assert_eq!(info.tasks, 1);
    let loaded = store.show(&task.id).unwrap();
    assert_eq!(loaded.title, "0x10");
    assert_eq!(loaded.labels, vec!["0b101"]);
    assert!(store.check().unwrap().issues.is_empty());
}

#[test]
fn dot_prefixed_tasks_dir_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    let err = init_vault(
        &vault,
        Some(".pagent/tasks"),
        Some(&dir.path().join("config.toml")),
        Some(&dir.path().join("idx")),
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);
}

#[test]
fn trash_list_restore_conflict_archive_and_purge() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let day = today() + Duration::days(2);
    let a = store
        .add(NewTask {
            title: "回收站任务".into(),
            notes: "第一行\n\n第二行".into(),
            date: Some(day),
            time: Some("09:30".into()),
            priority: 2,
            labels: vec!["work".into()],
        })
        .unwrap();
    let b = store.add(new_task("同列任务", Some(day))).unwrap();

    let deleted = store.delete(&a.id).unwrap();
    assert!(fx.vault.join(&deleted.trash_path).is_file());
    let entries = store.trash().unwrap();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.trash_path, deleted.trash_path);
    assert_eq!(
        entry.name,
        Path::new(&deleted.trash_path)
            .file_name()
            .unwrap()
            .to_string_lossy()
    );
    assert!(entry.valid);
    assert_eq!(entry.id.as_deref(), Some(a.id.as_str()));
    assert_eq!(entry.title.as_deref(), Some("回收站任务"));
    assert_eq!(entry.notes.as_deref(), Some("第一行\n\n第二行"));
    assert_eq!(entry.date, Some(day));
    assert_eq!(entry.time.as_deref(), Some("09:30"));
    assert_eq!(entry.priority, Some(2));
    assert_eq!(entry.labels, vec!["work"]);
    assert_eq!(entry.archived, Some(false));

    // Restoring appends to the end of the date column and accepts a lowercase
    // ID prefix.
    let c = store.add(new_task("后加任务", Some(day))).unwrap();
    let restored = store
        .restore_trash(&a.id[..8].to_ascii_lowercase())
        .unwrap();
    assert_eq!(restored.id, a.id);
    assert_eq!(restored.title, "回收站任务");
    assert_eq!(restored.notes, "第一行\n\n第二行");
    assert_eq!(restored.priority, 2);
    assert_eq!(restored.labels, vec!["work"]);
    assert_eq!(restored.date, Some(day));
    assert!(!restored.archived);
    assert!(
        restored.position > c.position && c.position > b.position,
        "{} > {} > {}",
        restored.position,
        c.position,
        b.position
    );
    assert!(!fx.vault.join(&deleted.trash_path).exists());
    assert!(store.trash().unwrap().is_empty());
    assert_eq!(
        store
            .board(None, None)
            .unwrap()
            .tasks
            .iter()
            .filter(|t| t.id == a.id)
            .count(),
        1
    );

    // Restoring an archived task preserves archived state, keeps its date and
    // appends its position without applying rollover.
    let archived = store
        .update(
            &b.id,
            TaskChanges {
                archived: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    let deleted_b = store.delete(&b.id).unwrap();
    let entries = store.trash().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].archived, Some(true));
    let restored_b = store.restore_trash(&deleted_b.trash_path).unwrap();
    assert!(restored_b.archived);
    assert_eq!(restored_b.date, archived.date);
    assert!(
        restored_b.position > restored.position,
        "{} > {}",
        restored_b.position,
        restored.position
    );
    assert!(store
        .board(None, None)
        .unwrap()
        .tasks
        .iter()
        .all(|t| t.id != b.id));
    assert_eq!(store.archived(None).unwrap().len(), 1);

    // A live task with the same ID blocks restore with a conflict and leaves
    // the trash file intact.
    let deleted_a = store.delete(&a.id).unwrap();
    let content = fs::read_to_string(fx.vault.join(&deleted_a.trash_path)).unwrap();
    let abs = fx.vault.join(&a.path);
    fs::create_dir_all(abs.parent().unwrap()).unwrap();
    fs::write(&abs, content).unwrap();
    let err = store.restore_trash(&deleted_a.trash_path).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict, "{err:?}");
    assert!(fx.vault.join(&deleted_a.trash_path).is_file());

    // Invalid trash files are listed and reported instead of blocking the list,
    // and restoring them is a validation error.
    fs::write(fx.vault.join(".pagent/trash/plain.md"), "普通笔记\n").unwrap();
    let entries = store.trash().unwrap();
    let invalid = entries.iter().find(|e| e.name == "plain.md").unwrap();
    assert!(!invalid.valid);
    assert!(invalid.error.is_some());
    let err = store.restore_trash("plain.md").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Validation);

    // Purging empties every remaining entry, including invalid files.
    assert_eq!(store.purge_trash().unwrap(), 2);
    assert!(store.trash().unwrap().is_empty());
    let err = store.restore_trash("plain.md").unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
}

#[test]
fn restoring_overdue_trash_task_rolls_over_to_today() {
    let fx = Fixture::new();
    let mut store = fx.store();
    let today_task = store.add(new_task("今天的任务", Some(today()))).unwrap();

    let id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let mut old = meta(id, "过期任务");
    old.date = Some(today() - Duration::days(1));
    let abs = fx.vault.join(".pagent/trash/old-task.md");
    fs::create_dir_all(abs.parent().unwrap()).unwrap();
    fs::write(&abs, render_new_task_markdown(&old, "过期备注")).unwrap();

    let restored = store.restore_trash("old-task.md").unwrap();
    assert_eq!(restored.id, id);
    assert_eq!(restored.date, Some(today()));
    assert!(restored.position > today_task.position);
    assert_eq!(restored.notes, "过期备注");
    let text = fs::read_to_string(fx.vault.join(&restored.path)).unwrap();
    assert!(
        text.contains(&format!("date: {}", today().format("%Y-%m-%d"))),
        "{text}"
    );
}
