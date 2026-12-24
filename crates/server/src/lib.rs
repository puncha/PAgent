//! PAgent HTTP server: axum JSON API + embedded web frontend + file watcher.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::NaiveDate;
use pagent_core::labels::{normalize_color, normalize_label};
use pagent_core::model::{
    BoardTasks, CheckReport, LabelInfo, NewTask, ReindexInfo, Task, TaskChanges, TrashEntry,
    TrashPurgeInfo,
};
use pagent_core::timeutil::parse_date;
use pagent_core::{AppError, Config, ErrorKind, Result, VaultStore, LOCK_TIMEOUT};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
struct Assets;

const FALLBACK_HTML: &str = "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>PAgent</title></head><body><h1>PAgent</h1><p>前端资源尚未构建。请运行 <code>npm --prefix web run build</code> 后重新编译。</p></body></html>";

/// Shared state for the router. Each request opens its own [`VaultStore`].
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub index_dir: Option<Arc<PathBuf>>,
    pub lock_timeout: Duration,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        Self {
            config: Arc::new(config),
            index_dir: None,
            lock_timeout: LOCK_TIMEOUT,
        }
    }

    pub fn with_index_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.index_dir = Some(Arc::new(dir.into()));
        self
    }

    pub fn with_lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = timeout;
        self
    }

    pub fn open_store(&self) -> Result<VaultStore> {
        VaultStore::open_with(
            &self.config,
            self.index_dir.as_deref().map(|p| p.as_path()),
            self.lock_timeout,
        )
    }

    fn store(&self) -> std::result::Result<VaultStore, ApiError> {
        self.open_store().map_err(ApiError::from)
    }
}

struct ApiError(AppError, Option<StatusCode>);

impl ApiError {
    fn with_status(inner: AppError, status: StatusCode) -> Self {
        ApiError(inner, Some(status))
    }
}

impl From<AppError> for ApiError {
    fn from(inner: AppError) -> Self {
        ApiError(inner, None)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.1.unwrap_or(match self.0.kind {
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Validation => StatusCode::BAD_REQUEST,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Other => StatusCode::INTERNAL_SERVER_ERROR,
        });
        let mut body = serde_json::Map::new();
        body.insert("error".into(), Value::String(self.0.message));
        if !self.0.candidates.is_empty() {
            body.insert("candidates".into(), json!(self.0.candidates));
        }
        (status, Json(Value::Object(body))).into_response()
    }
}

fn bad_request(message: impl Into<String>) -> ApiError {
    AppError::validation(message).into()
}

fn json_rejection_error(e: axum::extract::rejection::JsonRejection) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return ApiError::with_status(
            AppError::validation("请求体超过 8 MiB 上限"),
            StatusCode::PAYLOAD_TOO_LARGE,
        );
    }
    bad_request(format!("请求体无效：{}", e.body_text()))
}

fn query_rejection_error(e: axum::extract::rejection::QueryRejection) -> ApiError {
    bad_request(format!("查询参数无效：{}", e.body_text()))
}

fn path_rejection_error(e: axum::extract::rejection::PathRejection) -> ApiError {
    bad_request(format!("路径参数无效：{}", e.body_text()))
}

fn method_not_allowed() -> ApiError {
    ApiError::with_status(
        AppError::validation("不支持的请求方法"),
        StatusCode::METHOD_NOT_ALLOWED,
    )
}

type ApiResult<T> = std::result::Result<T, ApiError>;

/// Build the axum router for the given state.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/tasks", get(get_tasks).post(create_task))
        .route("/api/tasks/{id}", patch(patch_task).delete(delete_task))
        .route("/api/archive", get(get_archive))
        .route("/api/check", get(get_check))
        .route(
            "/api/trash",
            get(get_trash).delete(purge_trash).post(restore_trash_body),
        )
        .route("/api/trash/restore", post(restore_trash_body))
        .route("/api/trash/purge", post(purge_trash_post))
        .route(
            "/api/trash/{name}",
            axum::routing::delete(purge_trash_entry),
        )
        .route("/api/trash/{name}/restore", post(restore_trash_path))
        .route("/api/labels", get(get_labels).post(create_label))
        .route(
            "/api/labels/{*name}",
            patch(patch_label).delete(delete_label),
        )
        .fallback(static_handler)
        .method_not_allowed_fallback(|| async { method_not_allowed().into_response() })
        .layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(state)
}

// ---------------------------------------------------------------------
// Request payloads
// ---------------------------------------------------------------------

#[derive(Debug, Deserialize, Default)]
struct TasksQuery {
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreateTaskBody {
    title: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    time: Option<String>,
    #[serde(default)]
    priority: Option<u8>,
    #[serde(default, alias = "tags")]
    labels: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Default)]
struct ArchiveQuery {
    #[serde(default)]
    q: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreateLabelBody {
    name: String,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Debug, Serialize)]
struct TasksList<T> {
    tasks: Vec<T>,
}

#[derive(Debug, Serialize)]
struct LabelsList {
    labels: Vec<LabelInfo>,
}

#[derive(Debug, Serialize)]
struct TrashList {
    entries: Vec<TrashEntry>,
}

fn parse_query_date(raw: Option<&str>, field: &str) -> ApiResult<Option<NaiveDate>> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(s) => parse_date(s)
            .map(Some)
            .ok_or_else(|| bad_request(format!("{field} 必须是 YYYY-MM-DD：{s}"))),
    }
}

// ---------------------------------------------------------------------
// Task handlers
// ---------------------------------------------------------------------

async fn get_tasks(
    State(state): State<AppState>,
    q: std::result::Result<Query<TasksQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Json<BoardTasks>> {
    let Query(q) = q.map_err(query_rejection_error)?;
    let from = parse_query_date(q.from.as_deref(), "from")?;
    let to = parse_query_date(q.to.as_deref(), "to")?;
    let mut store = state.store()?;
    let board = store.board(from, to)?;
    Ok(Json(board))
}

async fn create_task(
    State(state): State<AppState>,
    body: std::result::Result<Json<CreateTaskBody>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<(StatusCode, Json<Task>)> {
    let Json(body) = body.map_err(json_rejection_error)?;
    let date = match body
        .date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => None,
        Some(s) => {
            Some(parse_date(s).ok_or_else(|| bad_request(format!("date 必须是 YYYY-MM-DD：{s}")))?)
        }
    };
    let new_task = NewTask {
        title: body.title,
        notes: body.notes.unwrap_or_default(),
        date,
        time: body.time,
        priority: body.priority.unwrap_or(0),
        labels: body.labels.unwrap_or_default(),
    };
    let mut store = state.store()?;
    let task = store.add(new_task)?;
    Ok((StatusCode::CREATED, Json(task)))
}

fn parse_patch_body(value: Value) -> ApiResult<TaskChanges> {
    let Value::Object(map) = value else {
        return Err(bad_request("PATCH 请求体必须是 JSON 对象"));
    };
    let mut changes = TaskChanges::default();
    for (key, value) in map {
        match key.as_str() {
            "title" => match value {
                Value::String(s) => changes.title = Some(s),
                _ => return Err(bad_request("title 必须是字符串")),
            },
            "notes" => match value {
                Value::String(s) => changes.notes = Some(s),
                Value::Null => changes.notes = Some(String::new()),
                _ => return Err(bad_request("notes 必须是字符串")),
            },
            "date" => match value {
                Value::Null => changes.date = Some(None),
                Value::String(s) if s.trim().is_empty() => changes.date = Some(None),
                Value::String(s) => {
                    let d = parse_date(&s)
                        .ok_or_else(|| bad_request(format!("date 必须是 YYYY-MM-DD：{s}")))?;
                    changes.date = Some(Some(d));
                }
                _ => return Err(bad_request("date 必须是 YYYY-MM-DD 或 null")),
            },
            "time" => match value {
                Value::Null => changes.time = Some(None),
                Value::String(s) if s.trim().is_empty() => changes.time = Some(None),
                Value::String(s) => changes.time = Some(Some(s)),
                _ => return Err(bad_request("time 必须是 HH:MM 或 null")),
            },
            "priority" => match value {
                Value::Number(n) => {
                    let p = n
                        .as_u64()
                        .ok_or_else(|| bad_request("priority 必须是 0–3 的整数"))?;
                    if p > 3 {
                        return Err(bad_request("priority 必须是 0–3 的整数"));
                    }
                    changes.priority = Some(p as u8);
                }
                _ => return Err(bad_request("priority 必须是 0–3 的整数")),
            },
            "labels" | "tags" => match value {
                Value::Null => changes.labels = Some(Vec::new()),
                Value::Array(items) => {
                    let mut labels = Vec::new();
                    for item in items {
                        match item {
                            Value::String(s) => labels.push(s),
                            _ => return Err(bad_request("labels 必须是字符串数组")),
                        }
                    }
                    changes.labels = Some(labels);
                }
                _ => return Err(bad_request("labels 必须是字符串数组")),
            },
            "done" => match value {
                Value::Bool(b) => changes.done = Some(b),
                _ => return Err(bad_request("done 必须是布尔值")),
            },
            "archived" => match value {
                Value::Bool(b) => changes.archived = Some(b),
                _ => return Err(bad_request("archived 必须是布尔值")),
            },
            "before_id" => match value {
                Value::Null => changes.before_id = None,
                Value::String(s) if !s.trim().is_empty() => changes.before_id = Some(s),
                Value::String(_) => changes.before_id = None,
                _ => return Err(bad_request("before_id 必须是字符串或 null")),
            },
            "after_id" => match value {
                Value::Null => changes.after_id = None,
                Value::String(s) if !s.trim().is_empty() => changes.after_id = Some(s),
                Value::String(_) => changes.after_id = None,
                _ => return Err(bad_request("after_id 必须是字符串或 null")),
            },
            other => return Err(bad_request(format!("未知字段：{other}"))),
        }
    }
    Ok(changes)
}

async fn patch_task(
    State(state): State<AppState>,
    id: std::result::Result<AxumPath<String>, axum::extract::rejection::PathRejection>,
    body: std::result::Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<Json<Task>> {
    let AxumPath(id) = id.map_err(path_rejection_error)?;
    let Json(value) = body.map_err(json_rejection_error)?;
    let changes = parse_patch_body(value)?;
    let mut store = state.store()?;
    let task = store.update(&id, changes)?;
    Ok(Json(task))
}

async fn delete_task(
    State(state): State<AppState>,
    id: std::result::Result<AxumPath<String>, axum::extract::rejection::PathRejection>,
) -> ApiResult<StatusCode> {
    let AxumPath(id) = id.map_err(path_rejection_error)?;
    let mut store = state.store()?;
    store.delete(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_archive(
    State(state): State<AppState>,
    q: std::result::Result<Query<ArchiveQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Json<TasksList<Task>>> {
    let Query(q) = q.map_err(query_rejection_error)?;
    let mut store = state.store()?;
    let tasks = store.archived(q.q.as_deref())?;
    Ok(Json(TasksList { tasks }))
}

async fn get_check(State(state): State<AppState>) -> ApiResult<Json<CheckReport>> {
    let mut store = state.store()?;
    Ok(Json(store.check()?))
}

// ---------------------------------------------------------------------
// Trash handlers
// ---------------------------------------------------------------------

async fn get_trash(State(state): State<AppState>) -> ApiResult<Json<TrashList>> {
    let mut store = state.store()?;
    Ok(Json(TrashList {
        entries: store.trash()?,
    }))
}

fn parse_trash_restore_body(value: Value) -> ApiResult<String> {
    let Value::Object(map) = value else {
        return Err(bad_request("恢复请求体必须是 JSON 对象"));
    };
    let mut target: Option<String> = None;
    for (key, value) in map {
        match key.as_str() {
            "name" | "file_name" | "id" | "trash_path" => match value {
                Value::String(s) if !s.trim().is_empty() => {
                    if target.is_none() {
                        target = Some(s);
                    }
                }
                _ => return Err(bad_request(format!("{key} 必须是非空字符串"))),
            },
            other => return Err(bad_request(format!("未知字段：{other}"))),
        }
    }
    target.ok_or_else(|| bad_request("需要提供回收站文件名或任务 ID（name）"))
}

async fn restore_trash_path(
    State(state): State<AppState>,
    name: std::result::Result<AxumPath<String>, axum::extract::rejection::PathRejection>,
) -> ApiResult<Json<Task>> {
    let AxumPath(name) = name.map_err(path_rejection_error)?;
    let mut store = state.store()?;
    Ok(Json(store.restore_trash(&name)?))
}

async fn restore_trash_body(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<Json<Task>> {
    let Json(value) = body.map_err(json_rejection_error)?;
    let target = parse_trash_restore_body(value)?;
    let mut store = state.store()?;
    Ok(Json(store.restore_trash(&target)?))
}

async fn purge_trash(State(state): State<AppState>) -> ApiResult<StatusCode> {
    let mut store = state.store()?;
    store.purge_trash()?;
    Ok(StatusCode::NO_CONTENT)
}

async fn purge_trash_post(State(state): State<AppState>) -> ApiResult<Json<TrashPurgeInfo>> {
    let mut store = state.store()?;
    Ok(Json(TrashPurgeInfo {
        purged: store.purge_trash()?,
    }))
}

async fn purge_trash_entry(
    State(state): State<AppState>,
    name: std::result::Result<AxumPath<String>, axum::extract::rejection::PathRejection>,
) -> ApiResult<StatusCode> {
    let AxumPath(name) = name.map_err(path_rejection_error)?;
    let mut store = state.store()?;
    store.purge_trash_entry(&name)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------
// Label handlers
// ---------------------------------------------------------------------

async fn get_labels(State(state): State<AppState>) -> ApiResult<Json<LabelsList>> {
    let mut store = state.store()?;
    Ok(Json(LabelsList {
        labels: store.label_infos()?,
    }))
}

async fn create_label(
    State(state): State<AppState>,
    body: std::result::Result<Json<CreateLabelBody>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<(StatusCode, Json<LabelInfo>)> {
    let Json(body) = body.map_err(json_rejection_error)?;
    let name = normalize_label(&body.name).map_err(bad_request)?;
    let color = match body.color.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(normalize_color(raw).map_err(ApiError::from)?),
        _ => None,
    };
    let mut store = state.store()?;
    let label = store.create_label_info(&name, color.as_deref())?;
    Ok((StatusCode::CREATED, Json(label)))
}

async fn patch_label(
    State(state): State<AppState>,
    name: std::result::Result<AxumPath<String>, axum::extract::rejection::PathRejection>,
    body: std::result::Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<Json<LabelInfo>> {
    let AxumPath(name) = name.map_err(path_rejection_error)?;
    let Json(value) = body.map_err(json_rejection_error)?;
    let Value::Object(mut map) = value else {
        return Err(bad_request("PATCH 请求体必须是 JSON 对象"));
    };
    let new_name = match map.remove("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(bad_request("name 必须是字符串")),
    };
    let color = match map.remove("color") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(normalize_color(&s).map_err(ApiError::from)?),
        Some(_) => return Err(bad_request("color 必须是 #rrggbb")),
    };
    if let Some(other) = map.keys().next() {
        return Err(bad_request(format!("未知字段：{other}")));
    }
    let mut store = state.store()?;
    let label = store.update_label_info(&name, new_name.as_deref(), color.as_deref())?;
    Ok(Json(label))
}

async fn delete_label(
    State(state): State<AppState>,
    name: std::result::Result<AxumPath<String>, axum::extract::rejection::PathRejection>,
) -> ApiResult<StatusCode> {
    let AxumPath(name) = name.map_err(path_rejection_error)?;
    let mut store = state.store()?;
    store.delete_label(&name)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------
// Static frontend
// ---------------------------------------------------------------------

fn serve_asset(path: &str) -> Option<Response> {
    let asset = Assets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut response = Response::new(axum::body::Body::from(asset.data.into_owned()));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime.as_ref())
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Some(response)
}

fn index_response() -> Response {
    match Assets::get("index.html") {
        Some(asset) => {
            let mut response = Response::new(axum::body::Body::from(asset.data.into_owned()));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
            response
        }
        None => {
            let mut response = Response::new(axum::body::Body::from(FALLBACK_HTML));
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            response
        }
    }
}

async fn static_handler(method: Method, uri: Uri) -> Response {
    let raw_path = uri.path();
    let decoded = percent_decode(raw_path.trim_start_matches('/'));
    let decoded_path = format!("/{}", decoded);
    if decoded_path == "/api" || decoded_path.starts_with("/api/") {
        return ApiError::from(AppError::not_found(format!(
            "接口不存在：{} {}",
            method, raw_path
        )))
        .into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return method_not_allowed().into_response();
    }
    if !decoded.is_empty() && !decoded.ends_with('/') {
        if let Some(resp) = serve_asset(&decoded) {
            return resp;
        }
    }
    // Unknown paths without a file extension fall back to the SPA entry page.
    let last_segment = decoded.rsplit('/').next().unwrap_or("");
    if decoded.is_empty() || !last_segment.contains('.') {
        return index_response();
    }
    ApiError::from(AppError::not_found(format!("资源不存在：{raw_path}"))).into_response()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------
// Watcher and serve
// ---------------------------------------------------------------------

/// Watch the vault and reconcile the index when files change externally.
pub fn spawn_watcher(config: Config, index_dir: Option<PathBuf>) -> Result<()> {
    use notify::{RecursiveMode, Watcher};
    let vault = config.vault.clone();
    let (tx, rx) = mpsc::channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if res.is_ok() {
            let _ = tx.send(());
        }
    })
    .map_err(|e| AppError::other(format!("无法创建文件监听器：{e}")))?;
    watcher
        .watch(&vault, RecursiveMode::Recursive)
        .map_err(|e| AppError::other(format!("无法监听 vault 目录 {}：{e}", vault.display())))?;

    let config_for_thread = config;
    let index_for_thread = index_dir;
    std::thread::Builder::new()
        .name("pagent-watch".into())
        .spawn(move || {
            // Keep the watcher alive for as long as this thread runs.
            let _watcher = watcher;
            loop {
                match rx.recv_timeout(Duration::from_secs(60)) {
                    Ok(()) => {
                        // Debounce: wait until the burst of events settles (500 ms).
                        loop {
                            match rx.recv_timeout(Duration::from_millis(500)) {
                                Ok(()) => continue,
                                Err(mpsc::RecvTimeoutError::Timeout) => break,
                                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        let mut store = match VaultStore::open_with(
                            &config_for_thread,
                            index_for_thread.as_deref(),
                            LOCK_TIMEOUT,
                        ) {
                            Ok(s) => s,
                            Err(e) => {
                                eprintln!("警告：文件监听同步无法打开索引：{e}");
                                continue;
                            }
                        };
                        if let Err(e) = store.sync(false) {
                            eprintln!("警告：文件监听同步失败：{e}");
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        // Periodic 60-second reconciliation with full hash verification.
                        let mut store = match VaultStore::open_with(
                            &config_for_thread,
                            index_for_thread.as_deref(),
                            LOCK_TIMEOUT,
                        ) {
                            Ok(s) => s,
                            Err(e) => {
                                eprintln!("警告：60 秒对账无法打开索引：{e}");
                                continue;
                            }
                        };
                        if let Err(e) = store.sync(true) {
                            eprintln!("警告：60 秒对账失败：{e}");
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        })
        .map_err(|e| AppError::other(format!("无法启动文件监听线程：{e}")))?;
    Ok(())
}

/// Fallback periodic full-hash reconciliation when the watcher could not start.
/// Without this thread, external edits would only be synced on API requests.
pub fn spawn_reconciler(config: Config, index_dir: Option<PathBuf>) -> Result<()> {
    std::thread::Builder::new()
        .name("pagent-reconcile".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(60));
            match VaultStore::open_with(&config, index_dir.as_deref(), LOCK_TIMEOUT) {
                Ok(mut store) => {
                    if let Err(e) = store.sync(true) {
                        eprintln!("警告：60 秒轮询对账失败：{e}");
                    }
                }
                Err(e) => eprintln!("警告：60 秒轮询对账无法打开索引：{e}"),
            }
        })
        .map_err(|e| AppError::other(format!("无法启动轮询对账线程：{e}")))?;
    Ok(())
}

/// Options for [`serve`].
pub struct ServeOptions {
    pub config: Config,
    pub index_dir: Option<PathBuf>,
    pub host: String,
    pub port: u16,
    pub open: bool,
}

fn display_host(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) if v4.is_unspecified() => "127.0.0.1".to_string(),
        IpAddr::V6(v6) if v6.is_unspecified() => "[::1]".to_string(),
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

/// Start the HTTP server and block until shutdown. `on_ready` receives the
/// browsable base URL once the listener is bound.
type ReadyCallback = Box<dyn FnOnce(&str) + Send>;

/// Start the HTTP server and block until shutdown. `on_ready` receives the
/// browsable base URL once the listener is bound.
pub fn serve(options: ServeOptions, on_ready: Option<ReadyCallback>) -> Result<()> {
    // Validate the vault and run the startup full scan before binding.
    let mut store =
        VaultStore::open_with(&options.config, options.index_dir.as_deref(), LOCK_TIMEOUT)?;
    store.sync(true)?;
    drop(store);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| AppError::other(format!("无法创建 Tokio 运行时：{e}")))?;

    runtime.block_on(async move {
        let addr_str = format!("{}:{}", options.host, options.port);
        let addr: SocketAddr = addr_str
            .parse()
            .map_err(|e| AppError::validation(format!("无法解析监听地址 {addr_str}：{e}")))?;
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| AppError::other(format!("无法监听 {addr_str}：{e}")))?;
        let local = listener
            .local_addr()
            .map_err(|e| AppError::other(format!("无法获取监听地址：{e}")))?;
        let url = format!("http://{}:{}", display_host(local.ip()), local.port());

        let state = AppState::new(options.config.clone());
        let state = match &options.index_dir {
            Some(dir) => state.with_index_dir(dir.clone()),
            None => state,
        };
        if let Err(e) = spawn_watcher(options.config.clone(), options.index_dir.clone()) {
            eprintln!("警告：文件监听未启动（{e}），已退化为 60 秒轮询对账。");
            if let Err(e2) = spawn_reconciler(options.config.clone(), options.index_dir.clone()) {
                eprintln!("警告：轮询对账也未启动（{e2}），外部修改仅在 API 请求时同步。");
            }
        }
        if let Some(cb) = on_ready {
            cb(&url);
        }
        if options.open {
            let _ = open::that(&url);
        }
        let app = router(state);
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown_signal())
            .await
            .map_err(|e| AppError::other(format!("HTTP 服务异常退出：{e}")))
    })
}

/// Helper for tests: build a router for a temporary vault.
pub fn test_state(config: Config, index_dir: &Path) -> AppState {
    AppState::new(config).with_index_dir(index_dir)
}

/// Unused import guard used by tests and tools that need `ReindexInfo` in JSON shape.
pub fn reindex_info_json(info: &ReindexInfo) -> Value {
    json!({ "tasks": info.tasks, "files": info.files })
}
