//! HTTP API tests using `tower::ServiceExt::oneshot`.

use std::fs;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use pagent_core::timeutil::today;
use pagent_core::{init_vault, Config};
use pagent_server::{router, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;

struct TestApp {
    _dir: tempfile::TempDir,
    app: Router,
    vault: PathBuf,
}

impl TestApp {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        let cfg = dir.path().join("config.toml");
        let idx = dir.path().join("idx");
        let (config, _): (Config, _) = init_vault(&vault, None, Some(&cfg), Some(&idx)).unwrap();
        let state = AppState::new(config).with_index_dir(idx);
        let app = router(state);
        Self {
            _dir: dir,
            app,
            vault,
        }
    }

    async fn raw(&self, req: Request<Body>) -> (StatusCode, Value) {
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).to_string()))
        };
        (status, value)
    }

    async fn get(&self, uri: &str) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        self.raw(req).await
    }

    async fn post(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.raw(req).await
    }

    async fn patch(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::PATCH)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.raw(req).await
    }

    async fn delete(&self, uri: &str) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::DELETE)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        self.raw(req).await
    }
}

fn today_str() -> String {
    today().format("%Y-%m-%d").to_string()
}

fn day_str(offset: i64) -> String {
    (today() + chrono::Duration::days(offset))
        .format("%Y-%m-%d")
        .to_string()
}

#[tokio::test]
async fn tasks_crud_and_board() {
    let t = TestApp::new();
    let (status, body) = t
        .post(
            "/api/tasks",
            json!({"title": "写周报", "notes": "细节", "date": today_str(), "time": "09:30", "priority": 2, "labels": ["work"]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["title"], "写周报");
    assert_eq!(body["notes"], "细节");
    assert_eq!(body["date"], today_str());
    assert_eq!(body["time"], "09:30");
    assert_eq!(body["priority"], 2);
    assert_eq!(body["labels"], json!(["work"]));
    assert_eq!(body["done"], false);
    assert_eq!(body["archived"], false);
    assert!(body["position"].is_number());
    assert!(body["path"].as_str().unwrap().starts_with("Tasks/"));
    let id = body["id"].as_str().unwrap().to_string();

    // Inbox task without date.
    let (status, inbox_task) = t.post("/api/tasks", json!({"title": "随手记"})).await;
    assert_eq!(status, StatusCode::CREATED, "{inbox_task}");
    assert!(inbox_task["date"].is_null());
    let inbox_id = inbox_task["id"].as_str().unwrap().to_string();

    // Board: tasks (with date) and inbox separated.
    let (status, board) = t.get("/api/tasks").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(board["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(board["inbox"].as_array().unwrap().len(), 1);
    assert_eq!(board["tasks"][0]["id"], id);
    assert_eq!(board["inbox"][0]["id"], inbox_id);

    // Range filter excludes today.
    let (_, board) = t
        .get(&format!("/api/tasks?from={}&to={}", day_str(5), day_str(9)))
        .await;
    assert!(board["tasks"].as_array().unwrap().is_empty());
    assert_eq!(
        board["inbox"].as_array().unwrap().len(),
        1,
        "inbox ignores range"
    );
    let (_, board) = t
        .get(&format!("/api/tasks?from={0}&to={0}", today_str()))
        .await;
    assert_eq!(board["tasks"].as_array().unwrap().len(), 1);
    // Invalid range → 400.
    let (status, err) = t
        .get(&format!("/api/tasks?from={}&to={}", day_str(3), day_str(1)))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].is_string());
    let (status, _) = t.get("/api/tasks?from=notadate").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // PATCH: omitted fields stay, explicit values change.
    let (status, patched) = t
        .patch(
            &format!("/api/tasks/{id}"),
            json!({"title": "写月报", "priority": 3}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["title"], "写月报");
    assert_eq!(patched["priority"], 3);
    assert_eq!(patched["notes"], "细节");
    assert_eq!(patched["date"], today_str());
    assert_eq!(patched["labels"], json!(["work"]));

    // Tri-state: date: null clears to Inbox; time: null clears; labels: ["bug"] replaces.
    let (status, moved) = t
        .patch(
            &format!("/api/tasks/{id}"),
            json!({"date": null, "time": null, "labels": ["bug", "#bug", "urgent"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert!(moved["date"].is_null());
    assert!(moved["time"].is_null());
    assert_eq!(moved["labels"], json!(["bug", "urgent"]));

    // Time set then cleared while date set again.
    let (_, b) = t
        .patch(
            &format!("/api/tasks/{id}"),
            json!({"time": "14:00", "date": day_str(1)}),
        )
        .await;
    assert_eq!(b["time"], "14:00");
    assert_eq!(b["date"], day_str(1));
    let (_, b) = t
        .patch(&format!("/api/tasks/{id}"), json!({"time": null}))
        .await;
    assert!(b["time"].is_null());
    assert_eq!(b["date"], day_str(1), "date omitted → unchanged");

    // Done toggle fills/clears done_at.
    let (_, b) = t
        .patch(&format!("/api/tasks/{id}"), json!({"done": true}))
        .await;
    assert_eq!(b["done"], true);
    assert!(b["done_at"].is_string());
    let (_, b) = t
        .patch(&format!("/api/tasks/{id}"), json!({"done": false}))
        .await;
    assert_eq!(b["done"], false);
    assert!(b["done_at"].is_null());

    // Notes update and clear.
    let (_, b) = t
        .patch(&format!("/api/tasks/{id}"), json!({"notes": "新的备注"}))
        .await;
    assert_eq!(b["notes"], "新的备注");
    let (_, b) = t
        .patch(&format!("/api/tasks/{id}"), json!({"notes": null}))
        .await;
    assert_eq!(b["notes"], "");
    let (_, b) = t
        .patch(&format!("/api/tasks/{id}"), json!({"notes": "恢复备注"}))
        .await;
    assert_eq!(b["notes"], "恢复备注");

    // PATCH validation errors.
    let (status, err) = t
        .patch(&format!("/api/tasks/{id}"), json!({"title": "   "}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("title"));
    let (status, _) = t
        .patch(&format!("/api/tasks/{id}"), json!({"priority": 4}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t
        .patch(&format!("/api/tasks/{id}"), json!({"date": "2026-13-40"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t
        .patch(&format!("/api/tasks/{id}"), json!({"time": "25:61"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t
        .patch(
            &format!("/api/tasks/{id}"),
            json!({"labels": ["bad label"]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t
        .patch(&format!("/api/tasks/{id}"), json!({"done": "yes"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // POST validation errors.
    let (status, err) = t.post("/api/tasks", json!({"title": "  "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].is_string());
    let (status, _) = t
        .post("/api/tasks", json!({"title": "x", "priority": 5}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t
        .post("/api/tasks", json!({"title": "x", "date": "bad"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t.post("/api/tasks", json!({"notes": "no title"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Malformed JSON → 400 with JSON error body (not 422 plain text).
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/tasks")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let (status, err) = t.raw(req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].is_string());

    // Not found.
    let (status, err) = t
        .patch(
            "/api/tasks/01ZZZZZZZZZZZZZZZZZZZZZZZZ",
            json!({"title": "x"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(err["error"].is_string());
    let (status, _) = t.patch("/api/tasks/ab", json!({"title": "x"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // DELETE → 204 with empty body, then 404.
    let (status, body) = t.delete(&format!("/api/tasks/{id}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_null());
    assert!(t.vault.join(".pagent/trash").is_dir());
    let (status, _) = t.delete(&format!("/api/tasks/{id}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t.get("/api/tasks").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn reorder_move_and_archive_endpoints() {
    let t = TestApp::new();
    let d = today_str();
    let (_, a) = t.post("/api/tasks", json!({"title": "a", "date": d})).await;
    let (_, b) = t.post("/api/tasks", json!({"title": "b", "date": d})).await;
    let (_, c) = t.post("/api/tasks", json!({"title": "c"})).await;
    let a_id = a["id"].as_str().unwrap();
    let b_id = b["id"].as_str().unwrap();
    let c_id = c["id"].as_str().unwrap();

    // Move inbox task c between a and b on today.
    let (status, moved) = t
        .patch(
            &format!("/api/tasks/{c_id}"),
            json!({"date": d, "after_id": a_id, "before_id": b_id}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert_eq!(moved["date"], d);
    let ap = a["position"].as_f64().unwrap();
    let bp = b["position"].as_f64().unwrap();
    let cp = moved["position"].as_f64().unwrap();
    assert!(ap < cp && cp < bp, "{ap} < {cp} < {bp}");

    // Move to front of the column using before_id only.
    let (_, front) = t
        .patch(&format!("/api/tasks/{c_id}"), json!({"before_id": a_id}))
        .await;
    assert!(front["position"].as_f64().unwrap() < ap);
    // Move to end using after_id only.
    let (_, end) = t
        .patch(&format!("/api/tasks/{c_id}"), json!({"after_id": b_id}))
        .await;
    assert!(end["position"].as_f64().unwrap() > bp);
    // Non-adjacent after/before → 400.
    let (status, _) = t
        .patch(
            &format!("/api/tasks/{c_id}"),
            json!({"after_id": a_id, "before_id": c_id}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Unknown before_id → 400.
    let (status, err) = t
        .patch(
            &format!("/api/tasks/{c_id}"),
            json!({"before_id": "01ZZZZZZZZZZZZZZZZZZZZZZZZ"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(err["error"].is_string());

    // Board order reflects positions.
    let (_, board) = t.get("/api/tasks").await;
    let titles: Vec<&str> = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, vec!["a", "b", "c"]);

    // Archive: hidden from board, visible in archive, searchable by title and notes.
    let (_, notes_task) = t
        .post(
            "/api/tasks",
            json!({"title": "旧项目报告", "notes": "关键词蓝鲸", "date": d}),
        )
        .await;
    let notes_id = notes_task["id"].as_str().unwrap();
    let (status, arch) = t
        .patch(&format!("/api/tasks/{notes_id}"), json!({"archived": true}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(arch["archived"], true);
    assert_eq!(arch["title"], "旧项目报告");
    let (_, board) = t.get("/api/tasks").await;
    assert!(board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["id"] != notes_id));
    let (status, archive) = t.get("/api/archive").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(archive["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(archive["tasks"][0]["id"], notes_id);
    let (_, archive) = t.get("/api/archive?q=%E8%93%9D%E9%B2%B8").await;
    assert_eq!(archive["tasks"].as_array().unwrap().len(), 1);
    let (_, archive) = t.get("/api/archive?q=nomatch").await;
    assert!(archive["tasks"].as_array().unwrap().is_empty());

    // Restore appends to the end of the column.
    let (status, restored) = t
        .patch(
            &format!("/api/tasks/{notes_id}"),
            json!({"archived": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored["archived"], false);
    let (_, board) = t.get("/api/tasks").await;
    let restored_pos = restored["position"].as_f64().unwrap();
    assert!(board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["position"].as_f64().unwrap() <= restored_pos));
}

#[tokio::test]
async fn labels_endpoints() {
    let t = TestApp::new();
    let (_, task) = t
        .post("/api/tasks", json!({"title": "x", "labels": ["work"]}))
        .await;
    let id = task["id"].as_str().unwrap().to_string();
    let (status, labels) = t.get("/api/labels").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(labels["labels"].as_array().unwrap().len(), 1);
    assert_eq!(labels["labels"][0]["name"], "work");
    assert_eq!(labels["labels"][0]["task_count"], 1);
    assert!(labels["labels"][0]["color"]
        .as_str()
        .unwrap()
        .starts_with('#'));

    // Create.
    let (status, created) = t
        .post("/api/labels", json!({"name": "spare", "color": "#445566"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["name"], "spare");
    assert_eq!(created["color"], "#445566");
    assert_eq!(created["task_count"], 0);
    // Duplicate → 409; invalid → 400; auto color when omitted.
    let (status, err) = t.post("/api/labels", json!({"name": "spare"})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(err["error"].is_string());
    let (status, _) = t.post("/api/labels", json!({"name": "bad name"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = t
        .post("/api/labels", json!({"name": "okname", "color": "red"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, auto) = t.post("/api/labels", json!({"name": "#auto"})).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(auto["name"], "auto");
    assert_eq!(auto["task_count"], 0);
    assert!(auto["color"].as_str().unwrap().starts_with('#'));
    // Label with a slash (nested Obsidian tag) works, including rename/delete.
    let (status, nested) = t
        .post(
            "/api/labels",
            json!({"name": "项目/子项目", "color": "#123456"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{nested}");
    assert_eq!(nested["task_count"], 0);
    let (_, task2) = t
        .post(
            "/api/tasks",
            json!({"title": "嵌套", "labels": ["项目/子项目"]}),
        )
        .await;
    let task2_id = task2["id"].as_str().unwrap().to_string();

    // PATCH rename + recolor: task labels follow.
    let (status, updated) = t
        .patch(
            "/api/labels/work",
            json!({"name": "job", "color": "#AABBCC"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "job");
    assert_eq!(updated["color"], "#aabbcc");
    assert_eq!(updated["task_count"], 1);
    let (_, board) = t.get("/api/tasks").await;
    let all_tasks: Vec<&Value> = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .chain(board["inbox"].as_array().unwrap().iter())
        .collect();
    let t1 = all_tasks.iter().find(|x| x["id"] == id.as_str()).unwrap();
    assert_eq!(t1["labels"], json!(["job"]));
    // Color-only PATCH.
    let (status, recolored) = t
        .patch("/api/labels/job", json!({"color": "#010203"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(recolored["color"], "#010203");
    assert_eq!(recolored["name"], "job");
    assert_eq!(recolored["task_count"], 1);
    // PATCH missing label → 404; invalid color → 400; rename to existing merges.
    let (status, _) = t
        .patch("/api/labels/missing", json!({"color": "#010203"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = t.patch("/api/labels/job", json!({"color": "blue"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, merged) = t.patch("/api/labels/job", json!({"name": "auto"})).await;
    assert_eq!(status, StatusCode::OK, "{merged}");
    assert_eq!(merged["name"], "auto");
    assert_eq!(merged["task_count"], 1);
    let (_, board) = t.get("/api/tasks").await;
    let all_tasks: Vec<&Value> = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .chain(board["inbox"].as_array().unwrap().iter())
        .collect();
    let t1 = all_tasks.iter().find(|x| x["id"] == id.as_str()).unwrap();
    assert_eq!(t1["labels"], json!(["auto"]));

    // Archived tasks still count towards their labels.
    let (status, _) = t
        .patch(&format!("/api/tasks/{id}"), json!({"archived": true}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, labels) = t.get("/api/labels").await;
    let auto = labels["labels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "auto")
        .unwrap();
    assert_eq!(auto["task_count"], 1);

    // Percent-encoded slash label rename + delete.
    let encoded = percent_encode("项目/子项目");
    let (status, renamed) = t
        .patch(
            &format!("/api/labels/{encoded}"),
            json!({"name": "proj/sub"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["name"], "proj/sub");
    let (_, board) = t.get("/api/tasks").await;
    let all_tasks: Vec<&Value> = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .chain(board["inbox"].as_array().unwrap().iter())
        .collect();
    let t2 = all_tasks
        .iter()
        .find(|x| x["id"] == task2_id.as_str())
        .unwrap();
    assert_eq!(t2["labels"], json!(["proj/sub"]));
    let (status, _) = t.delete("/api/labels/proj%2Fsub").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, board) = t.get("/api/tasks").await;
    let all_tasks: Vec<&Value> = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .chain(board["inbox"].as_array().unwrap().iter())
        .collect();
    let t2 = all_tasks
        .iter()
        .find(|x| x["id"] == task2_id.as_str())
        .unwrap();
    assert_eq!(t2["labels"], json!([]));
    let (status, _) = t.delete("/api/labels/proj%2Fsub").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

fn percent_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[tokio::test]
async fn check_endpoint_and_static_assets() {
    let t = TestApp::new();
    let (status, report) = t.get("/api/check").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["issues"], json!([]));
    // Create 9 tasks today → overloaded_day.
    for i in 0..9 {
        let (s, _) = t
            .post(
                "/api/tasks",
                json!({"title": format!("t{i}"), "date": today_str()}),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let (_, report) = t.get("/api/check").await;
    let kinds: Vec<&str> = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"overloaded_day"), "{kinds:?}");

    // Unknown API route → 404 JSON.
    let (status, body) = t.get("/api/does-not-exist").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].is_string());
    // Wrong method on a known API route → JSON error (not HTML).
    let req = Request::builder()
        .method(Method::PUT)
        .uri("/api/tasks")
        .body(Body::empty())
        .unwrap();
    let resp = t.app.clone().oneshot(req).await.unwrap();
    assert!(resp.status().is_client_error());
    // Index HTML is served for `/` and unknown non-API paths (SPA fallback).
    for uri in ["/", "/some/spa/route"] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let resp = t.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{uri}");
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.to_lowercase().contains("<html"), "{uri}: {text}");
        if uri == "/" {
            assert!(text.contains("/favicon.ico"));
            assert!(text.contains("/icons/apple-touch-icon.png"));
            assert!(text.contains("/site.webmanifest"));
            assert!(!text.contains("data:image/svg+xml"));
        }
    }
    // App icons and the web app manifest are embedded and served with image/manifest MIME types.
    for (uri, content_type, magic) in [
        ("/favicon.ico", "image/x-icon", &b"\x00\x00\x01\x00"[..]),
        (
            "/icons/favicon-16x16.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        (
            "/icons/favicon-32x32.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        (
            "/icons/apple-touch-icon.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        (
            "/icons/icon-192.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        (
            "/icons/icon-512.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        (
            "/icons/icon-maskable-192.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        (
            "/icons/icon-maskable-512.png",
            "image/png",
            &b"\x89PNG\r\n\x1a\n"[..],
        ),
        ("/site.webmanifest", "application/manifest+json", &b"{"[..]),
    ] {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let resp = t.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "{uri}");
        assert_eq!(
            resp.headers().get(header::CONTENT_TYPE).unwrap(),
            content_type,
            "{uri}"
        );
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        assert!(bytes.starts_with(magic), "{uri} has unexpected magic bytes");
    }
    let (status, manifest) = t.get("/site.webmanifest").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(manifest["short_name"], "PAgent");
    assert_eq!(manifest["start_url"], "/");
    let icons = manifest["icons"].as_array().unwrap();
    assert_eq!(icons.len(), 4);
    assert!(icons
        .iter()
        .any(|icon| icon["src"] == "/icons/icon-512.png" && icon["purpose"] == "any"));
    assert!(
        icons
            .iter()
            .any(|icon| icon["src"] == "/icons/icon-maskable-512.png"
                && icon["purpose"] == "maskable")
    );
    // Missing static file with extension → 404.
    let req = Request::builder()
        .method(Method::GET)
        .uri("/assets/nope.js")
        .body(Body::empty())
        .unwrap();
    let resp = t.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn trash_endpoints_list_restore_conflict_and_purge() {
    let t = TestApp::new();
    let d = today_str();
    let (status, task) = t
        .post(
            "/api/tasks",
            json!({
                "title": "回收站任务",
                "notes": "备注",
                "date": d,
                "time": "09:30",
                "priority": 2,
                "labels": ["work"]
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{task}");
    let id = task["id"].as_str().unwrap().to_string();
    let path = task["path"].as_str().unwrap().to_string();

    let (status, body) = t.delete(&format!("/api/tasks/{id}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, list) = t.get("/api/trash").await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let entries = list["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{list}");
    assert_eq!(entries[0]["id"], id);
    assert_eq!(entries[0]["title"], "回收站任务");
    assert_eq!(entries[0]["notes"], "备注");
    assert_eq!(entries[0]["priority"], 2);
    assert_eq!(entries[0]["labels"], json!(["work"]));
    assert_eq!(entries[0]["valid"], true);
    assert_eq!(
        entries[0]["trash_path"],
        format!(".pagent/trash/{}", entries[0]["name"].as_str().unwrap())
    );
    let name = entries[0]["name"].as_str().unwrap().to_string();

    // Restoring when the task ID already exists in the vault is a conflict.
    fs::write(
        t.vault.join(&path),
        fs::read(t.vault.join(".pagent/trash").join(&name)).unwrap(),
    )
    .unwrap();
    let (status, err) = t
        .post(&format!("/api/trash/{name}/restore"), json!({}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert!(err["error"].is_string());
    fs::remove_file(t.vault.join(&path)).unwrap();

    // Restore by trash file name: task returns to the board with its fields and
    // a fresh position at the end of its date column.
    let (status, restored) = t
        .post(&format!("/api/trash/{name}/restore"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["id"], id);
    assert_eq!(restored["title"], "回收站任务");
    assert_eq!(restored["notes"], "备注");
    assert_eq!(restored["priority"], 2);
    assert_eq!(restored["time"], "09:30");
    assert_eq!(restored["labels"], json!(["work"]));
    assert!(restored["position"].is_number());
    let (_, list) = t.get("/api/trash").await;
    assert!(list["entries"].as_array().unwrap().is_empty());
    let (_, board) = t.get(&format!("/api/tasks?from={d}&to={d}")).await;
    assert!(board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["id"] == id.as_str()));

    // Archived state is preserved when restoring from trash; body endpoint
    // accepts `{name}` / `{id}`.
    let (_, archived_task) = t
        .post("/api/tasks", json!({"title": "归档后删除", "date": d}))
        .await;
    let archived_id = archived_task["id"].as_str().unwrap().to_string();
    let (status, _) = t
        .patch(
            &format!("/api/tasks/{archived_id}"),
            json!({"archived": true}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = t.delete(&format!("/api/tasks/{archived_id}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = t.get("/api/trash").await;
    let archived_entry = &list["entries"][0];
    assert_eq!(archived_entry["id"], archived_id);
    assert_eq!(archived_entry["archived"], true);
    let (status, restored_archived) = t
        .post("/api/trash/restore", json!({"id": archived_id}))
        .await;
    assert_eq!(status, StatusCode::OK, "{restored_archived}");
    assert_eq!(restored_archived["id"], archived_id);
    assert_eq!(restored_archived["archived"], true);

    // Invalid trash files are listed as invalid and rejected on restore (400).
    fs::write(t.vault.join(".pagent/trash/plain.md"), "普通笔记\n").unwrap();
    let (_, list) = t.get("/api/trash").await;
    let plain = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "plain.md")
        .unwrap();
    assert_eq!(plain["valid"], false);
    assert!(plain["error"].is_string());
    let (status, err) = t.post("/api/trash/plain.md/restore", json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert!(err["error"].is_string());
    let (status, err) = t
        .post("/api/trash/restore", json!({"name": "missing.md"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{err}");
    let (status, _) = t.post("/api/trash/restore", json!({"bogus": "x"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Purge-empty through POST returns the count; DELETE on one entry removes it.
    let (status, purged) = t.post("/api/trash/purge", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{purged}");
    assert_eq!(purged["purged"], 1);
    let (_, list) = t.get("/api/trash").await;
    assert!(list["entries"].as_array().unwrap().is_empty());

    for title in ["垃圾一", "垃圾二"] {
        let (_, garbage) = t
            .post("/api/tasks", json!({"title": title, "date": d}))
            .await;
        let garbage_id = garbage["id"].as_str().unwrap();
        let (status, _) = t.delete(&format!("/api/tasks/{garbage_id}")).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (_, list) = t.get("/api/trash").await;
    let first = list["entries"][0]["name"].as_str().unwrap().to_string();
    let (status, _) = t.delete(&format!("/api/trash/{first}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = t.get("/api/trash").await;
    assert_eq!(list["entries"].as_array().unwrap().len(), 1);
    let (status, body) = t.delete("/api/trash").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, list) = t.get("/api/trash").await;
    assert!(list["entries"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn watcher_syncs_external_edits_without_api_calls() {
    // The sync() call stands in for what the watcher does after a file event.
    let t = TestApp::new();
    let (_, task) = t
        .post("/api/tasks", json!({"title": "原始", "date": today_str()}))
        .await;
    let id = task["id"].as_str().unwrap().to_string();
    let abs = t.vault.join(task["path"].as_str().unwrap());
    let text = std::fs::read_to_string(&abs).unwrap();
    std::fs::write(&abs, text.replace("title: 原始", "title: 外部修改")).unwrap();
    // Without a store sync the index still has the old title until the next request
    // opens a store; API requests always rescan, so the change is visible.
    let (_, board) = t.get("/api/tasks").await;
    let found = board["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == id.as_str())
        .unwrap();
    assert_eq!(found["title"], "外部修改");
}

#[tokio::test]
async fn error_contract_is_json_with_correct_status_codes() {
    let t = TestApp::new();

    // Duplicate query parameter → 400 JSON (not axum plain text).
    let (status, body) = t.get("/api/tasks?from=2026-12-01&from=2026-12-02").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].is_string(), "{body:?}");

    // Unknown PATCH field → 400 JSON.
    let (_, created) = t.post("/api/tasks", json!({"title": "契约"})).await;
    let id = created["id"].as_str().unwrap();
    let (status, body) = t
        .patch(&format!("/api/tasks/{id}"), json!({"unknown": 1}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"].as_str().unwrap().contains("未知字段"),
        "{body:?}"
    );

    // Wrong method on known API route → 405 JSON.
    let (status, body) = t
        .raw(
            Request::builder()
                .method(Method::PUT)
                .uri("/api/tasks")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(body["error"].is_string(), "{body:?}");

    // Wrong method on a non-API path → 405 JSON (not 500).
    let (status, body) = t
        .raw(
            Request::builder()
                .method(Method::POST)
                .uri("/some/spa/route")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(body["error"].is_string(), "{body:?}");

    // Percent-encoded API path and dotted asset path are checked after decoding.
    let (status, body) = t.get("/api%2Ftasks").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"].is_string(), "{body:?}");
    let (status, _) = t.get("/missing%2Ejs").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Body over the 8 MiB limit → 413 JSON.
    let (status, body) = t
        .raw(
            Request::builder()
                .method(Method::POST)
                .uri("/api/tasks")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(format!(
                    "{{\"title\":\"{}\"}}",
                    "a".repeat(9 * 1024 * 1024)
                )))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(body["error"].is_string(), "{body:?}");
}

#[tokio::test]
async fn labels_with_leading_slash_are_targeted_exactly() {
    let t = TestApp::new();
    let (status, _) = t.post("/api/labels", json!({"name": "work"})).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = t.post("/api/labels", json!({"name": "/work"})).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, updated) = t
        .patch("/api/labels/%2Fwork", json!({"color": "#010203"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{updated:?}");
    assert_eq!(updated["name"], "/work");
    assert_eq!(updated["color"], "#010203");
    let (_, labels) = t.get("/api/labels").await;
    let work = labels["labels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == "work")
        .unwrap();
    assert_ne!(work["color"], "#010203");

    let (status, _) = t
        .raw(
            Request::builder()
                .method(Method::DELETE)
                .uri("/api/labels/%2Fwork")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, labels) = t.get("/api/labels").await;
    assert_eq!(labels["labels"].as_array().unwrap().len(), 1);
    assert_eq!(labels["labels"][0]["name"], "work");
}
