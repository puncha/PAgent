# CODEMAP.md：源码导航

回答"这个功能在哪个文件、经过哪些层"。用户视角（功能、CLI、API、文件格式）见 [`README.md`](README.md)；开发约定、构建测试与文档同步规则见 [`AGENTS.md`](AGENTS.md)。

> 新增、重命名或删除源文件 / 模块，或者显著改变数据流时，请同步更新本文件（规则见 `AGENTS.md` 第一部分）。

## 架构总览

```
Obsidian vault（唯一事实来源）
  <vault>/<tasks_dir>/YYYY-MM/<ULID>.md      任务文件（frontmatter + Markdown 备注）
  <vault>/<tasks_dir>/Tasks.base             Obsidian Bases 视图（vault init 写入，已存在则不覆盖）
  <vault>/.pagent/labels.yaml                标签颜色覆盖（标签名 -> #rrggbb）
  <vault>/.pagent/trash/                     rm 移入的回收站文件
        │
        │ scan_inner（文件哈希增量扫描；serve 时由 notify 监听 + 60 秒对账触发）
        ▼
本机缓存（可删除重建）
  <cache>/pagent/vaults/<vault_id>/index.db  SQLite 索引（files / tasks / labels / task_labels）
  <cache>/pagent/vaults/<vault_id>/write.lock  每个 vault 一把写锁
        │
        ▼
pagent-core：VaultStore（所有读写入口）
  run_tx = 获取写锁 + IMMEDIATE 事务 + scan_inner + rollover_inner + 业务操作
        ├── pagent-cli（clap）      pagent task ... / pagent trash ... / vault init / reindex / serve
        └── pagent-server（axum）   /api/* JSON + 内嵌前端静态资源（rust-embed）
                                          ▲ fetch
                                          │
                                     web/（Vite + 原生 ES modules）
                                     构建产物 web/dist 由 server 嵌入二进制
```

## 目录结构

```
crates/
  core/       pagent-core：模型、frontmatter 编辑、VaultStore、SQLite 索引、rollover、ordering、check
    src/      lib.rs config.rs model.rs error.rs frontmatter.rs yamlutil.rs fsutil.rs ulid.rs
              timeutil.rs labels.rs index.rs db.rs scan.rs store.rs
    tests/    store.rs（VaultStore 集成测试）
  server/     pagent-server：axum API + 内嵌静态资源 + 文件监听
    src/      lib.rs
    tests/    api.rs（HTTP 端点集成测试）
  cli/        二进制 pagent（clap）
    build.rs  构建时解析 resources/pagent.ico 并写出 Win32 .res，经 rustc-link-arg 嵌入 Windows 可执行文件
    src/      main.rs（全局选项与系统命令）、task.rs（任务模块）、trash.rs（回收站模块）、update.rs（自更新：清单 / 下载 / 校验 / 替换）
    tests/    cli.rs（端到端测试）
resources/    应用图标资源
  app-icon.png  1536×1536 无水印图标母版
  pagent.ico    Windows 可执行文件图标（16–256 px；由 scripts/generate_icons.py 生成）
  pagent.icns   macOS 图标（16–1024 px；由 scripts/generate_icons.py 生成）
web/          Vite + 原生 JavaScript（ES modules），无框架
  public/     favicon.ico、site.webmanifest、icons/（16 / 32 favicon、180 apple-touch-icon、192 / 512 普通与 maskable 图标；由 scripts/generate_icons.py 生成）
  src/        main.js api.js task-dialog.js archive-dialog.js label-dialog.js labels.js dates.js dnd.js markdown.js toast.js dom.js card.js prefs.js inbox-pane.js style.css
  test/       dates.test.js dnd.test.js markdown.test.js labels.test.js label-dialog.test.js archive-dialog.test.js card.test.js prefs.test.js inbox-pane.test.js task-dialog.test.js
  index.html vite.config.js package.json
.github/
  workflows/  ci.yml（main push / pull request 的 Rust 与 Web CI，使用 Node.js 26）、release.yml（使用 Node.js 26；版本 tag 触发的双平台构建、生成 SHA256SUMS.txt 与 latest.json 并发布 GitHub Release）
scripts/      release.ps1 / release.sh（本地构建与打包，不直接发布 Release）、generate_icons.py（从 resources/app-icon.png 生成可执行文件图标与 web/public 下的 Web 图标 / manifest，需要 Python 3 + Pillow）
docs/
  screenshots/  README「界面预览」使用的带批注界面截图：board.png、task-dialog.png、archive-dialog.png、trash-dialog.png、labels-dialog.png、dark-mode.png（README 通过 main 分支 raw 地址引用，保证单独下载的 README 也能显示）
```

## crates/core（pagent-core）

导出入口 `src/lib.rs` 重新导出 `Config`、`vault_identity`、`AppError`、`ErrorKind`、`Result`、`model::*`、`init_vault`、`VaultPaths`、`VaultStore`、`LABELS_REL`、`LOCK_TIMEOUT`。

| 文件 | 职责与关键项 |
|---|---|
| `src/model.rs` | 对外数据模型（字段名即 CLI / HTTP JSON 契约）：`Task`（文件字段 `tags`/`created`/`updated` 映射为 `labels`/`created_at`/`updated_at`）、`Label`、`LabelInfo`（`name`/`color`/`task_count`，标签 HTTP 端点返回值）、`NewTask`、`TaskChanges`（三态字段：`None` 不改 / `Some(None)` 清空 / `Some(Some(v))` 设置，另含 `before_id`/`after_id`）、`ListScope`、`BoardTasks`、`DeletedTask`、`TrashEntry`（回收站条目：文件名、路径、解析出的任务字段、`size`、`valid`、`error`）、`TrashPurgeInfo`（`purged`）、`CheckIssue`/`CheckReport`、`ReindexInfo`、`InitInfo` |
| `src/error.rs` | `ErrorKind`（`NotFound`/`Validation`/`Conflict`/`Other`）及 `as_str()`、`exit_code()`（2/3/4/1）；`AppError`（`message`、`candidates`）；`Result` |
| `src/config.rs` | `Config { vault, tasks_dir }`；`config_dir()` / `cache_dir()` / `default_config_path()` / `load_from()` / `save_to()`（原子写）；`sanitize_tasks_dir()`（只允许 vault 内相对路径且禁止以 `.` 开头的段）；`vault_identity()`（仅在大小写不敏感平台折叠大小写后取 SHA-256 前 16 位十六进制作为缓存目录名） |
| `src/frontmatter.rs` | 基于行的 frontmatter 解析与编辑：`CANONICAL_KEYS`、`TaskMeta`、`ParsedTaskFile`、`Inspection`（`Note`/`Invalid(msg)`/`Task`）；`inspect_markdown()`、`parse_meta_from_text()`、`update_task_markdown()`（保留未知键、首行及续行注释、结束分隔符换行、顺序与正文，只重写变化字段）、`render_new_task_markdown()`、备注 `normalize_notes()`/`decode_notes()`/`encode_notes()` |
| `src/yamlutil.rs` | YAML 标量渲染的引号规则：`yaml_string()`、`yaml_datetime()`、`yaml_key()`、`yaml_quote()`、`is_prefixed_yaml_int()`（引号化 `0x`/`0o`/`0b` 数值前缀） |
| `src/fsutil.rs` | `atomic_write()`（同目录 `.pagent-tmp-*` + fsync + 重命名）、`sha256_hex()`、`rel_from_abs()`/`abs_from_rel()`（统一 `/` 分隔）、`file_mtime_ms()` |
| `src/ulid.rs` | `new_ulid()`（同毫秒内随机部分递增，保证进程内严格递增）、`is_valid_ulid()`、`normalize_prefix()`（至少 4 位、转大写、只允许 Crockford Base32）、`timestamp_millis()` |
| `src/timeutil.rs` | `now_secs()`、`today()`、`parse_date()`/`parse_time()`/`parse_rfc3339()`、`format_rfc3339()`、`week_start()`/`week_end()`/`iso_week_number()`、`format_date_cn()` |
| `src/labels.rs` | 16 色调色板 `PALETTE`、`fnv1a_32()`、`derived_color()`；`normalize_label()` / `normalize_label_list()` / `normalize_color()`；`parse_labels_yaml()` / `render_labels_yaml()`（`.pagent/labels.yaml`） |
| `src/index.rs` | SQLite 结构：`SCHEMA_VERSION`、`SCHEMA_SQL`（`files`、`tasks`、`labels`、`task_labels`）；`open_db()`（WAL、`busy_timeout`、外键）、`ensure_schema()`（在 `IMMEDIATE` 事务中创建/重置）、`reset_schema(&Transaction)`（按外键顺序删表并重建） |
| `src/db.rs` | 索引层 SQL 辅助（`pub(crate)`）：`TASK_COLUMNS`/`TASK_ORDER`、`FileRow` 与 `files` 表读写、`upsert_task()`、`delete_task_by_path()`、`load_tasks()`/`load_task_by_id()`/`load_task_by_path()`/`load_all_tasks_sorted()`、`column_tasks()`、`labels_for_task()`、`list_labels()`、`list_label_infos()`/`load_label_info()`（`labels LEFT JOIN task_labels` 统计引用数，含已归档任务，未使用为 0）、`cleanup_orphan_labels()`、`end_position()` |
| `src/scan.rs` | `scan_inner()`：遍历 vault（跳过以 `.` 开头的文件 / 目录，只看 `.md`），按 `files` 表的 mtime+size 判断变化，必要时用 SHA-256 比对内容；文件分类为 `note` / `task` / `invalid` / `duplicate` / `conflict`（文件名含 `-conflict`）；`process_text()` 只解析并记录 `done_fix`，在重复 ID 裁决出正本后才由 `write_done_normalization()` 写回规范化结果（非正本绝不写）；重复 ID 按路径字典序取最小者为规范文件，其余记为 `duplicate`；重建标签与颜色（`labels.yaml` 非法时保留索引中已知颜色） |
| `src/store.rs` | `VaultStore` 与全部业务操作、`VaultPaths`、`init_vault()`、`TASKS_BASE_TEMPLATE`（`Tasks.base` 模板）、`LABELS_REL`、`LOCK_TIMEOUT` |

### `store.rs` 内部关键函数

| 函数 / 类型 | 作用 |
|---|---|
| `VaultPaths::from_config()` | 计算 vault 内路径（`tasks_dir`、`.pagent`、`labels.yaml`、`trash/`、`Tasks.base`）与缓存路径（`index.db`、`write.lock`） |
| `acquire_lock()` / `WriteLock` | 以独占创建 `write.lock` 获取写锁，超时 `LOCK_TIMEOUT`（10 秒），`Drop` 时释放 |
| `VaultStore::open_with()` | 建目录、持 `write.lock` 打开索引并 `ensure_schema()`，记录是否需要全量扫描 |
| `VaultStore::run_tx()` | 所有公开操作的公共骨架：拿锁 → `BEGIN IMMEDIATE` → `scan_inner()` → `rollover_inner()` → 业务闭包 → 提交；`full_hash` 强制全量哈希 |
| `add_task_locked()` | 校验并新建任务：生成 ULID、路径 `YYYY-MM/<ULID>.md`（按创建时日期）、追加到列尾、`atomic_write()`、写索引 |
| `resolve_task()` | 按 ID 或至少 4 位前缀（不区分大小写）找任务；不唯一时返回带 `candidates` 的 `conflict` |
| `apply_changes_locked()` | 应用 `TaskChanges`：字段校验与变更检测、`done_at` 与 `done` 联动、恢复归档时追加到列尾并再次 rollover、`updated_at` 更新、写回文件与索引 |
| `plan_reorder()` | 计算排序位置：列内中点插入、首尾 `±1`，间隔 `< 1e-6` 或浮点失效时整列重编号为 `1..=n` 并重写受影响任务文件 |
| `rollover_inner()` | 未归档、未完成且 `date < today` 的任务移到今天列尾；保持 `updated_at` 不变（使 `stale` 仍能反映用户是否动过） |
| `filter_tasks()` | 实现 `task ls` 的日期 / Inbox / 归档 / 标签 / 完成状态筛选 |
| `check_locked()` | `task check` 规则：`overloaded_day`（> 8）、`inbox_backlog`（> 20）、`stale`（> 14 天）、`invalid_file`、`duplicate_id`、`sync_conflict` |
| `VaultStore::labels()` / `label_infos()`、`create_label()` / `create_label_info()`、`update_label()` / `update_label_info()`、`delete_label()` | 维护 `.pagent/labels.yaml` 与标签；`*_info` 变体返回带引用数的 `LabelInfo` 供 HTTP 标签端点使用，原 `Label` 变体保持 CLI / 内部契约；`create_label` 仅对 `labels.yaml` 中已存在的条目报冲突（已由任务推导出的标签可设色覆盖）；重命名 / 删除会同步改写所有相关任务文件，删除后清理孤立标签 |
| `VaultStore::reindex()` | 持锁 → `reset_schema()` → `scan_inner(true)` → `rollover_inner()`，返回任务数与文件数 |
| `VaultStore::delete()` | 把任务文件移入 `.pagent/trash/`（重名时加时间戳前缀），并删除索引记录与孤立标签 |
| `VaultStore::trash()` / `list_trash_locked()` / `trash_dir_entries()` / `trash_entry_for_file()` | 直接读取并解析 `.pagent/trash/` 目录（不依赖索引）：按文件名排序，`inspect_markdown()` 提取任务字段；普通笔记、非法 frontmatter、非 UTF-8 条目标记 `valid: false` 与 `error`，子目录不进入列表 |
| `VaultStore::restore_trash()` / `resolve_trash_entry()` / `restore_trash_locked()` | 按文件名、`.pagent/trash/` 路径、任务 ID 或至少 4 位唯一前缀解析条目（歧义带 `candidates` 报 `conflict`）；校验有效任务与已有 ID / 目标路径冲突；保留 `archived`/`done` 等字段，按目标日期列末尾用 `db::end_position()` 重算 `position`、更新 `updated_at`，`update_task_markdown()` 保真写回并 `atomic_write()`；移除回收站文件并更新索引；未归档任务再执行 `rollover_inner()` |
| `VaultStore::purge_trash()` / `purge_trash_entry()` / `purge_trash_locked()` / `remove_trash_path()` | 永久清空回收站全部文件与子目录（返回条目数），或按目标删除单个文件 / 目录；路径只位于 `.pagent/trash/` |
| `init_vault()` | 创建 vault / 任务目录 / `.pagent` / `trash`，写入默认 `labels.yaml` 与 `Tasks.base`（均不覆盖已有文件），保存 `config.toml`，然后全量扫描 |

## crates/server（pagent-server）

| 位置 | 职责 |
|---|---|
| `Assets`（`#[derive(RustEmbed)]`） | 嵌入 `web/dist`；未构建时返回 `FALLBACK_HTML` 提示 |
| `AppState` | 共享 `Config`、可选 `index_dir`、`lock_timeout`；`open_store()` 让每个请求打开自己的 `VaultStore` |
| `ApiError` | `From<AppError>` 并映射为 HTTP 状态码（`NotFound` 404、`Validation` 400、`Conflict` 409、其他 500），可以用 `with_status` 覆盖为 405 / 413；响应体统一为 `{"error": "..."}`，冲突时附带 `candidates`；`json_rejection_error` / `query_rejection_error` / `path_rejection_error` 把提取器拒绝转为 JSON |
| `router()` | 路由表：`/api/tasks`、`/api/tasks/{id}`、`/api/archive`、`/api/check`、`/api/trash`、`/api/trash/restore`、`/api/trash/purge`、`/api/trash/{name}`、`/api/trash/{name}/restore`、`/api/labels`、`/api/labels/{*name}`，fallback 为 `static_handler`，`method_not_allowed_fallback` 返回 JSON 405，请求体上限 8 MiB（超限 JSON 413） |
| `get_tasks` / `create_task` / `patch_task` / `delete_task` | 任务端点；`parse_patch_body()` 实现字段三态（省略 / `null` / 有值）、解析 `labels`（也接受 `tags`）并拒绝未知字段 |
| `get_archive` / `get_check` / `get_labels` / `create_label` / `patch_label` / `delete_label` | 归档、规则检查与标签端点；标签响应返回带 `task_count` 的 `LabelInfo`（GET 列表、POST `201`、PATCH `200`），DELETE 返回 `204` |
| `get_trash` / `parse_trash_restore_body()` / `restore_trash_path()` / `restore_trash_body()` / `purge_trash_entry()` / `purge_trash()` / `purge_trash_post()` | 回收站端点：`GET /api/trash` 返回 `{entries}`；`restore_trash_path` 按路径文件名恢复，`restore_trash_body` 解析单个 `{name|file_name|id|trash_path}` 字段（`/api/trash/restore` 与 `POST /api/trash`）后恢复并返回任务对象；`purge_trash_entry`（`DELETE /api/trash/{name}`）与 `purge_trash`（`DELETE /api/trash`）返回 `204`，`purge_trash_post`（`POST /api/trash/purge`）返回 `TrashPurgeInfo`；错误映射沿用 `ApiError` |
| `static_handler()` / `serve_asset()` / `index_response()` | 提供内嵌静态资源；对解码后的路径判断 `/api/` 与文件扩展名，找不到的无扩展名路径回退到 `index.html`（SPA） |
| `spawn_watcher()` / `spawn_reconciler()` | 用 `notify` 递归监听 vault：事件防抖 500 ms 后 `store.sync(false)`；60 秒无事件时 `store.sync(true)` 全量哈希对账并打印同步失败告警。watcher 启动失败时由独立的 `spawn_reconciler()` 线程每 60 秒执行全量哈希对账 |
| `serve()` / `ServeOptions` | 启动时先 `sync(true)` 校验 vault 并全量扫描 → 绑定监听 → 启动 watcher（失败则启动 `spawn_reconciler` 并告警）→ 就绪回调 / `--open` → `axum::serve`，Ctrl-C 优雅退出 |
| `test_state()` | 供 `tests/api.rs` 构造指向临时索引目录的 `AppState` |

## crates/cli（二进制 pagent）

| 位置 | 职责 |
|---|---|
| `main.rs` `Cli` / `Commands` | clap 全局选项（`--vault`、`--json`）与模块命令分发：`vault init`、`task ...`、`trash ...`、`reindex`、`serve`、`update` |
| `main.rs` `main()` / `print_json_error()` | 启动时调用 `update::cleanup_old_exe_backups()` 清理 Windows 旧 exe 备份；把 `AppError` 映射为退出码（`ErrorKind::exit_code()`）与 `--json` 模式的 stderr JSON；`--json` 下参数解析错误也转成 `validation` JSON（退出码 3），解析失败时用 `json_flag_in_raw_args()` 仅识别真正的 `--json` 标志（忽略选项值与 `--` 之后的内容） |
| `main.rs` `resolve_config()` | `--vault` 优先（沿用同 vault 配置中的 `tasks_dir`，否则取 `"Tasks"`；损坏的 `config.toml` 直接报错而不静默回退），否则读取用户 `config.toml`；`open_store()` 打开 `VaultStore` |
| `main.rs` `emit_json()` | 所有 `--json` 输出经此写到 stdout |
| `task.rs` `TaskCmd` 及各 `*Args` | 任务子命令定义：`add` / `ls` / `show` / `update` / `done` / `reopen` / `archive` / `restore` / `rm` / `check` / `labels` |
| `task.rs` `run()` | 子命令分派：组装 `NewTask` / `TaskChanges` / `ListScope` 调用 `VaultStore`，负责 `--date today|tomorrow|yesterday`、`--label` 拆分、`rm --json` 必须带 `--yes` 等 CLI 层规则 |
| `task.rs` `short_prefix()` 及 `print_*` / `*_line()` | 人类可读输出：短 ID 前缀（唯一时缩短展示）、优先级标记、中文日期、`check` 报告格式化 |
| `trash.rs` `TrashCmd` / `RestoreArgs` / `PurgeArgs` / `run()` | 回收站子命令：`list` 输出 `TrashEntry` 数组或人类可读清单（空回收站、无效条目提示），`restore` 输出恢复后的任务对象或摘要（含归档 / 完成状态），`purge` 输出 `{"purged": N}` 或清空结果；`purge` 在任何模式下都必须带 `--yes`，否则在 CLI 层报 validation 错误且不触碰回收站 |
| `update.rs` `UpdateArgs` / `run()` | 唯一联网命令 `pagent update [--check] [--yes]`：`resolve_manifest_url()` 默认使用 GitHub Releases `latest.json` 或 `PAGENT_UPDATE_MANIFEST_URL`；`fetch_manifest()`（ureq + rustls，启用 `native-certs` 从操作系统证书库加载根证书）与 `parse_version()`（semver）比较当前版本；`platform_key()` 生成 `windows-x64` / `macos-arm64` 等清单键；`validate_asset()` 校验 HTTPS / sha256 格式 / size 上限；输出 `CheckReport` / `UpdateReport` JSON 或人类可读文本；安装前检查交互确认（`--json` 或非交互必须 `--yes`，否则 validation） |
| `update.rs` `install_update()` / `download_asset()` / `stage_and_swap()` / `extract_binary()` / `swap_exe()` | 更新执行链：下载到 `Config::cache_dir()/updates/` 的临时文件并同步写入、核对 `size` 与 SHA-256 → 仅从 zip（`pagent.exe`）或 tar.gz（`pagent`，macOS 设 0755）中解出可执行文件到 exe 同目录临时文件 → `swap_exe()`：Windows 当前 exe 重命名为同目录 `pagent.exe.old-*` 后放入新文件并失败回滚（旧备份由下次启动 `cleanup_old_exe_backups()` 清理），Unix 直接原子 rename；任何失败都删除暂存文件且不破坏原 exe；`archive_kind()` 按 URL 后缀识别压缩格式 |
| `build.rs` | 仅 Windows MSVC 目标生效：读取 `resources/pagent.ico`，自行拼出含 `RT_ICON` / `RT_GROUP_ICON` 的 `.res` 文件，不依赖 `rc.exe` / `windres`；通过 `cargo:rustc-link-arg-bin=pagent=...` 交给链接器，非 MSVC Windows 目标给出警告并跳过 |

## web（前端）

| 文件 | 职责 |
|---|---|
| `src/dom.js` | `h()`：轻量 DOM 构造帮助函数（属性、`dataset`、`style` 自定义属性、事件与子节点装配） |
| `src/card.js` | 任务卡渲染：`stripeFor()` 计算标签色轨（无标签回退 `--stripe-empty`、单标签纯色、最多前 4 个标签按 180deg 竖直等分渐变）；`cardFor()` 输出 `.card`（`prio-*` / `done`、可访问名称含优先级与标签），左侧双轨 `.card-rails` 依次放置优先级轨 `.card-prio-rail` 与标签轨 `.card-stripe`，以及时间、优先级 `!` 标记、标签 chip 与完成按钮 |
| `src/main.js` | 看板主体：`state` 与渲染管线；顶栏品牌标记 `.brand-mark` 渲染为 `/icons/icon-192.png` 应用图标；固定 Inbox 列 + ISO 周网格（初始前后各加载若干周，滚动到边缘每次追加 4 周）；上下边缘哨兵（`IntersectionObserver`）可在哨兵进入视口时继续追加 4 周，避免目标月后为空白而停止加载；顶栏提供上 / 下月直接跳转，跳转后重建或复用周范围并定位目标周；`boardQueue` 串行化拉取 / 扩周 / 周范围切换，`mutationGen` 丢弃过期响应；标签 AND 筛选、密度切换（紧凑模式每格最多 3 张 + `+N` 展开）、周末开关、Inbox 折叠切换（`renderInboxCollapsed` / `setInboxCollapsed`，折叠状态随偏好持久化）、偏好存 `localStorage`（`pagent.prefs.v1`，读写经 `prefs.js`）；顶栏 `.label-tools`（动态筛选 chips + 常驻「管理标签」按钮）与 `openLabels()` 标签弹窗接线：对创建 / 改名（含合并）/ 改色 / 删除做快照、乐观更新 `labels`/`labelColors`/`filterLabels`/`tasks`、失败回滚、响应校正与静默全量刷新；拖拽接线与乐观更新、失败回滚 + toast；`quickAdd` / `toggleDone` / `performMove` 成功不弹 toast（界面已直接反馈），失败回滚并弹错误 toast；弹窗保存 / 归档 / 删除、归档恢复 / 永久删除、回收站恢复 / 清空走成功 toast；`openArchive()` 接线 `onTrashRestored`（成功 toast、静默刷新、有日期的活动任务跳转到对应日期）与 `onTrashPurged`；30 秒轮询与窗口 `focus` 重新拉取并重算"今天"；键盘快捷键（`n` / `t` / `d` / `l` / `/` / Esc）；新建 / 编辑 / 归档 / 标签管理弹窗接线 |
| `src/api.js` | HTTP 封装：`ApiError` 与 `api.board/createTask/patchTask/deleteTask/archive/check/trash/restoreTrash/purgeTrash/purgeTrashEntry/labels/createLabel/patchLabel/deleteLabel`，统一解析 `{"error": "..."}`，每次请求带 30 秒 `AbortController` 超时；标签端点响应含 `task_count` |
| `src/labels.js` | 纯标签规则与状态变换：`normalizeLabelToken()`（与 core 规则一致，供任务弹窗和标签弹窗复用）、`NEUTRAL_LABEL_COLOR`、按标签色底计算可读前景色的 `contrastInk()`（工具栏与任务弹窗 chip 共用，亮色底用深墨、暗色底用浅墨）、按码点排序 `compareLabelNames()`/`sortLabelInfos()`、列表增删改与乐观改名合并 `replaceLabelInfo()`/`renameLabelInfoList()`/`recolorLabelInfo()`/`removeLabelFromList()`、任务标签列表重映射去重 `remapTaskLabels()`/`renameLabelOnTasks()`/`removeLabelFromTasks()`、筛选集合改名 `renameLabelInFilter()` |
| `src/task-dialog.js` | 新建 / 编辑任务弹窗：全部字段（标题、日期、时间、优先级、标签、备注）、归档、删除；备注在消毒后的 Markdown 预览与编辑之间切换；从 `labels.js` 复用标签名校验、`contrastInk()` 与 `NEUTRAL_LABEL_COLOR` 渲染标签 chip（同时设置 `--chip-color` 与 `--chip-ink`，选中态明暗主题均保持可读）；Tab 焦点循环与关闭后焦点恢复；自有 API 调用，通过回调通知看板刷新 |
| `src/label-dialog.js` | 标签管理弹窗：本地列表状态；新建标签表单、行内重命名（目标已存在时显示合并确认与警告）、颜色选择即时改色、两步确认删除（4 秒未确认自动撤销、显示受影响任务数警告）；请求期间锁定弹窗与关闭，错误显示在弹窗错误区（删除失败另弹错误 toast），404 删除失败触发列表重载；Tab 焦点循环与关闭后焦点恢复；通过 `actions` 回调交给 `main.js` 执行请求与乐观更新 |
| `src/archive-dialog.js` | 归档弹窗：顶部“归档 / 回收站”页签（`role="tablist"` + 方向键切换）；归档页按标题 + 备注搜索、恢复、两步确认永久删除；回收站页加载 `.pagent/trash/` 条目、按标题 / 备注 / 文件名本地筛选、无效条目禁用恢复并显示原因、恢复成功调用 `onTrashRestored(task)`、两步确认清空回收站（4 秒未确认自动撤销，切换页签 / 关闭弹窗取消）并调用 `onTrashPurged(count)`；失败在弹窗状态区提示并弹错误 toast；请求成功即使弹窗已关闭仍通知看板刷新；Tab 焦点循环 |
| `src/prefs.js` | 界面偏好持久化：`PREFS_KEY`（`pagent.prefs.v1`）、`DEFAULT_PREFS`、`parsePrefs()`（容错解析 density / weekends / inboxCollapsed，损坏 JSON 回退默认值）、`serializePrefs()` |
| `src/inbox-pane.js` | Inbox 折叠状态辅助：`applyInboxCollapsed()` 切换 `.inbox-pane.is-collapsed` 并同步按钮 `aria-expanded` / `aria-label` / `title`（侧栏与顶部两种布局的实际形态由 CSS 媒体查询决定） |
| `src/dates.js` | 纯日历工具（"日号" = 自 1970-01-01 起的整数天）：`dayFromParts`/`partsFromDay`/`todayDay`、ISO 周计算与周号、日期格式化与解析；用 UTC 算术避免 DST 和时区偏移 |
| `src/dnd.js` | 纯拖拽规划（不碰 DOM）：`columnKeyOf()`、`planOptimisticMove()` 等，输入目标列 ID 顺序得到 `before_id` / `after_id`、`date` 变化与乐观布局 |
| `src/markdown.js` | `renderMarkdown()`：`marked`（GFM、`breaks`）+ DOMPurify 消毒，链接新标签页打开，禁止表单控件与内嵌内容 |
| `src/toast.js` | 轻量堆叠 toast 提示：最多同时 5 条，错误默认 5200 ms、其他 3200 ms，可点击关闭。通知规范：界面已直接反馈的操作成功不弹 toast；结果不明显或弹窗关闭后看不到结果的操作才弹成功 toast；失败必须提示（表单 / 弹窗内失败用弹窗错误区域，看板级失败用错误 toast） |
| `src/style.css` | 全部样式：纸质日程本视觉、明暗主题变量（深色专用 `--ink-3` 对比度、`--danger-soft` / `--danger-shadow` 警示底色与阴影、`--dot-ring` 圆点描边、`--rail-line` / `--rail-shade` 双轨分隔）、响应式布局；顶栏 `.brand-mark` 应用图标标记（圆角、描边、硬阴影、轻微旋转）；Inbox 折叠样式（`.inbox-pane.is-collapsed` 在宽屏左侧收成竖排标题窄条、在 ≤1120px 顶部布局收成单行标题栏，`.inbox-toggle` 图标随布局切换方向）；卡片左侧双轨条（`.card-rails` 内 `.card-prio-rail` 优先级色 + `.card-stripe` 标签分段色，窄屏收窄轨宽）；顶栏 `.label-tools` / `.btn-label-manage` 与标签管理弹窗（`.label-dialog`、`.label-row`、颜色选择、合并确认与删除警告）；归档弹窗与回收站页签（`.archive-tabs`、`.archive-trash-bar`、`.archive-item.is-invalid`、`.btn-danger.confirming` 及窄屏适配） |
| `index.html` / `vite.config.js` / `package.json` | 页面入口（声明 favicon、apple-touch-icon、`site.webmanifest`、明暗 `theme-color` 与跟随 `prefers-color-scheme` 的加载占位文字 `.boot-hint`）、Vite 配置、前端依赖与脚本（`build` / `test`）；`package.json` 要求 Node.js 26+；`public/` 下的图标与 manifest 由 Vite 原样复制进 `dist/` 并被 `rust-embed` 嵌入 |

## 关键数据流

**1. 一次写操作（CLI 或 HTTP）**

```
CLI task.rs::run / server handler
  → VaultStore::add / update / delete / ...        (src/store.rs)
      → run_tx:
          acquire_lock(write.lock)                 (最多等 10 秒)
          BEGIN IMMEDIATE
          scan_inner()                             (src/scan.rs，同步外部修改)
          rollover_inner()                         (src/store.rs)
          业务函数（add_task_locked / apply_changes_locked / ...）
              frontmatter 编辑 + fsutil::atomic_write()   (src/frontmatter.rs / src/fsutil.rs)
              db::upsert_task() 等更新索引
          COMMIT                                   (失败则整个事务回滚)
      释放锁
```

**2. `pagent serve` 启动**

```
cli main.rs::cmd_serve → server::serve()
  → VaultStore::open_with() + sync(true)    校验 vault，全量哈希对账
  → 绑定 host:port，生成 URL
  → spawn_watcher()                          notify 监听 vault
  → on_ready（--json 打印 {"url":"..."}）/ --open 打开浏览器
  → axum::serve(router(state))              每个请求独立 open_store()
```

**3. 外部修改（Obsidian 保存等）**

```
notify 事件 → 500 ms 防抖 → VaultStore::sync(false)   按 mtime/size 判断，必要时哈希比对
60 秒无事件（超时）     → VaultStore::sync(true)     全量哈希对账
前端另有 30 秒轮询 + 窗口 focus 重新拉取 /api/tasks
```

**4. 前端拖拽一次**

```
dnd.js::planOptimisticMove()  计算 before_id / after_id 或 date 变化 + 乐观布局（同时递增 mutationGen、pendingOps）
  → api.patchTask(id, patch)  → server parse_patch_body → apply_changes_locked → plan_reorder
  → 成功：用响应替换任务；失败：回滚乐观更新、toast 报错、重新拉取；过期拉取因 mutationGen 变化被丢弃
```

**5. 初始化与索引重建**

```
vault init : init_vault() 建 Tasks/、.pagent/、trash/，写 labels.yaml 与 Tasks.base（不覆盖已有）→ 保存 config.toml → 全量扫描
reindex    : VaultStore::reindex() 持锁 → reset_schema() → scan_inner(true) → rollover_inner()
```

**6. 标签重命名 / 删除**

```
update_label / update_label_info / delete_label → 查索引中引用该标签的任务 → 改写每个任务文件（frontmatter 中的 tags）
  → 重写 .pagent/labels.yaml → resync_labels()（删除 labels.yaml 的文件行后重新 scan）→ 清理孤立标签
```

**7. 标签管理弹窗（Web）**

```
顶栏「管理标签」/ l → main.js::openLabels() → label-dialog.js（本地标签列表与校验）
  → actions.create / rename / recolor / remove（main.js）
      → 快照 labels / labelColors / filterLabels / tasks
      → pendingOps++、mutationGen++ → 乐观改写并重绘标签筛选与看板
      → api.createLabel / patchLabel / deleteLabel → server handler → store.create_label_info / update_label_info / delete_label
      → 成功：按返回的 LabelInfo 校正，pendingRefresh = true；失败：恢复快照并抛回弹窗
      → 弹窗显示行内错误（删除失败另弹错误 toast）；finally pendingOps-- → kickRefresh() 静默拉取对账
```

**8. 回收站恢复 / 清空**

```
CLI trash.rs::run / server trash handler / archive-dialog.js
  → VaultStore::trash / restore_trash / purge_trash / purge_trash_entry
      → run_tx:
          acquire_lock → BEGIN IMMEDIATE → scan_inner → rollover_inner
          读取或删除 <vault>/.pagent/trash/（不依赖索引）
          恢复：解析目标（文件名 / 路径 / ID / >=4 位唯一前缀）→ 校验有效任务与 ID/路径冲突
              → 保留 archived/done 等字段，db::end_position() 重算 position，updated_at = now
              → update_task_markdown() + atomic_write() 写回 <tasks_dir>/YYYY-MM/<ULID>.md
              → 删除回收站文件、写索引 → 未归档任务 rollover_inner()
  → 响应（CLI JSON / HTTP JSON / 弹窗回调 + toast）
```

**9. 自更新（`pagent update`）**

```
cli update.rs::run()
  → resolve_manifest_url()（PAGENT_UPDATE_MANIFEST_URL 覆盖或默认 GitHub latest.json）
  → fetch_manifest()（ureq + native-certs，超时与清单大小上限）→ semver 比较 → platform_key() 选取资产
  → --check：只输出 CheckReport / 文本，不下载不写文件
  → 未更新：输出 UpdateReport / 文本，返回成功
  → 安装：交互确认或 --yes（--json / 非交互缺少 --yes 报 validation）
      → install_update()：
          download_asset() 到 Config::cache_dir()/updates/ 临时文件，校验 size + SHA-256
          → stage_and_swap()：extract_binary() 仅解出 pagent.exe（zip）/ pagent（tar.gz，0755）到 exe 同目录临时文件
          → swap_exe()：Windows rename exe → .old-*，rename 新文件 → exe（失败回滚）；macOS rename 覆盖
          → 删除下载临时文件；成功提示重启正在运行的 pagent serve
```

## 关键不变量由谁保证

| 不变量 / 契约 | 实现位置 | 测试位置 |
|---|---|---|
| 只写任务文件与 `.pagent/`，不碰普通笔记（含回收站 restore / purge） | `store.rs::VaultPaths`、`fsutil.rs::atomic_write`、`store.rs::init_vault`、`store.rs::trash 系列函数` | `crates/core/tests/store.rs`、`crates/server/tests/api.rs`、`crates/cli/tests/cli.rs` |
| SQLite 只是可重建缓存 | `index.rs::ensure_schema/reset_schema`、`store.rs::reindex` | `crates/core/tests/store.rs::reindex_rebuilds_index_and_schema_reset_is_in_place` |
| YAML 数值前缀字符串往返不丢字段 | `yamlutil.rs::is_prefixed_yaml_int/looks_non_string` | `yamlutil.rs::yaml_prefixed_numbers_are_quoted_and_roundtrip_as_strings`、`store.rs::yaml_prefixed_numeric_titles_and_labels_survive_reindex` |
| `tasks_dir` 不含点开头段，避免任务被扫描器跳过 | `config.rs::sanitize_tasks_dir`、`scan.rs::collect_disk_entries` | `config.rs::tasks_dir_sanitizing`、`store.rs::dot_prefixed_tasks_dir_is_rejected` |
| frontmatter 往返保真、固定键顺序 | `frontmatter.rs::update_task_markdown/render_new_task_markdown` | `frontmatter.rs` 单元测试、`store.rs::notes_roundtrip_and_crlf_preservation` |
| 原子写入 | `fsutil.rs::atomic_write`（含 `init_vault`、`Config::save_to`） | 经由 store 集成测试覆盖 |
| 写锁 + 事务串行化（含 schema DDL） | `store.rs::acquire_lock/run_tx/open_with`、`index.rs::ensure_schema` | `crates/core/tests/store.rs`、`crates/server/tests/api.rs` |
| 过期任务 rollover 且不改 `updated_at` | `store.rs::rollover_inner` | `store.rs::rollover_moves_overdue_undone_tasks_to_end_of_today`、`crates/cli/tests/cli.rs::rollover_via_cli_moves_overdue_tasks` |
| 中点排序与 1e-6 重编号 | `store.rs::plan_reorder` | `store.rs::ordering_midpoint_first_last_and_renumber` |
| ID 前缀解析与歧义冲突 | `store.rs::resolve_task`、`ulid.rs::normalize_prefix` | `store.rs::id_prefix_resolution_and_ambiguity`、`api.rs` / `cli.rs` 错误测试 |
| 重复 ID、非法文件、冲突副本容错（正本才写回 `done_at`） | `scan.rs::scan_inner/write_done_normalization`、`frontmatter.rs::inspect_markdown` | `store.rs::duplicate_ids_canonical_is_smallest_path_and_never_overwritten`、`duplicate_copy_with_inconsistent_done_is_never_rewritten`、`invalid_files_and_conflict_copies_are_isolated` |
| `done` 与 `done_at` 一致 | `scan.rs::process_text/write_done_normalization`、`store.rs::apply_changes_locked` | `store.rs::external_edits_are_synced_and_done_at_normalized` |
| 大小写敏感文件系统上不同大小写 vault 互不串库 | `config.rs::normalize_identity_path/vault_identity` | `config.rs::vault_identity_distinguishes_case_on_case_sensitive_fs` |
| 标签颜色确定性（FNV-1a → 16 色）与已有标签可覆盖颜色 | `labels.rs::derived_color`、`PALETTE`、`store.rs::create_label` | `labels.rs` 单元测试、`store.rs::yaml_prefixed_numeric_titles_and_labels_survive_reindex` |
| 错误分类 → 退出码 / HTTP 状态码（含 405 / 413 JSON） | `error.rs::ErrorKind`、`cli/main.rs`、`server/lib.rs::ApiError` | `cli.rs::error_exit_codes_and_json_error_shape`、`api.rs::error_contract_is_json_with_correct_status_codes` |
| 前端 Markdown 消毒 | `web/src/markdown.js`（marked + DOMPurify） | `web/test/markdown.test.js` |
| 前端日期 / 时区正确性 | `web/src/dates.js` | `web/test/dates.test.js` |
| 前端标签校验与 core 一致 | `web/src/labels.js::normalizeLabelToken`、`labels.rs::normalize_label` | `web/test/labels.test.js` |
| 标签引用数含已归档、未使用为 0；标签弹窗乐观更新失败回滚 | `db.rs::list_label_infos/load_label_info`、`server/lib.rs` 标签端点、`web/src/labels.js`、`main.js` 标签 actions、`label-dialog.js` | `store.rs` / `api.rs` 标签测试、`web/test/labels.test.js`、`web/test/label-dialog.test.js` |
| 前端卡片双轨色条（优先级轨 + 标签轨） | `web/src/card.js::cardFor/stripeFor`、`web/src/style.css`（`.card-rails`） | `web/test/card.test.js` |
| 明暗主题配色变量与标签 chip 可读前景色 | `web/src/style.css`（`:root` / `@media (prefers-color-scheme: dark)` 变量）、`web/src/labels.js::contrastInk`、`web/index.html` 加载占位 `.boot-hint`、`web/src/task-dialog.js` / `main.js` chip 渲染 | `web/test/labels.test.js`、`web/test/task-dialog.test.js` |
| 回收站列表 / 恢复 / 清空：直接读 `.pagent/trash/`、无效条目隔离、ID/路径冲突、保留归档状态、重算 position、过期再 rollover；清空必须显式确认（CLI `--yes`、Web 两步确认） | `store.rs::trash/restore_trash/purge_trash/resolve_trash_entry`、`cli/trash.rs`、`server/lib.rs` 回收站端点、`web/src/archive-dialog.js` | `store.rs::trash_list_restore_conflict_archive_and_purge`、`restoring_overdue_trash_task_rolls_over_to_today`、`api.rs::trash_endpoints_list_restore_conflict_and_purge`、`cli.rs::trash_list_restore_and_purge_json_human`、`web/test/archive-dialog.test.js` |
| 自更新只在显式 `pagent update` 联网；TLS 通过 `ureq` 的 `native-certs` 信任操作系统证书库（含本机安装的根证书，用于 Watt Toolkit 等本地加速，不读取系统代理 / `HTTPS_PROXY`）；先校验 size / SHA-256、只解出当前平台可执行文件、失败不破坏原 exe；Windows 通过改名替换并回滚、macOS 原子替换；清单/资产地址 HTTPS（测试覆盖 http 仅限 http 清单）；`latest.json` 由 release 工作流生成 | `cli/update.rs::run/fetch_manifest/http_agent/validate_asset/download_asset/stage_and_swap/extract_from_zip/extract_from_tar_gz/swap_exe/cleanup_old_exe_backups`、`Cargo.toml`（`ureq` `native-certs`）、`.github/workflows/release.yml` | `cli/update.rs` 单元测试（清单解析、URL / sha256 / size 校验、zip / tar.gz 解出、swap 与回滚、旧备份清理）、`crates/cli/tests/cli.rs::update_check_and_install_use_manifest_and_json_contract`、`update_installs_archive_over_copied_binary`（本地 mock HTTP，复制二进制到临时目录后走完整替换）、`update_tls_trusts_native_certificate_store`（本地 mock HTTPS + `SSL_CERT_FILE`） |

## 测试文件与源码对应

| 测试 | 主要对应的源码 |
|---|---|
| `crates/core/src/*.rs` 内 `#[cfg(test)]` | 同文件的单元逻辑（`frontmatter.rs`、`labels.rs`、`yamlutil.rs`、`config.rs`、`ulid.rs`、`timeutil.rs`） |
| `crates/core/tests/store.rs` | `store.rs`、`scan.rs`、`frontmatter.rs`、`db.rs`、`labels.rs`、`index.rs` |
| `crates/server/tests/api.rs` | `crates/server/src/lib.rs`（端点、静态资源、watcher）、`web/dist` 中构建出的图标与 manifest，依赖 `web/dist` |
| `crates/cli/tests/cli.rs` | `crates/cli/src/main.rs`、`task.rs`、`trash.rs`、`update.rs` 及 `pagent-server` 的 `serve` |
| `web/test/dates.test.js` | `web/src/dates.js` |
| `web/test/dnd.test.js` | `web/src/dnd.js` |
| `web/test/markdown.test.js` | `web/src/markdown.js` |
| `web/test/labels.test.js` | `web/src/labels.js`（标签校验、`contrastInk` 标签 chip 前景色、排序与乐观改名/改色/合并/删除变换） |
| `web/test/label-dialog.test.js` | `web/src/label-dialog.js`（新建、重命名合并确认、改色、两步删除、失败回滚与错误提示） |
| `web/test/archive-dialog.test.js` | `web/src/archive-dialog.js`（归档 / 回收站页签、回收站筛选、恢复、无效条目、两步清空确认与错误提示） |
| `web/test/card.test.js` | `web/src/card.js`（`cardFor`、`stripeFor`） |
| `web/test/prefs.test.js` | `web/src/prefs.js`（默认值、偏好解析容错、`inboxCollapsed` 序列化往返） |
| `web/test/inbox-pane.test.js` | `web/src/inbox-pane.js`（折叠 / 展开 class 与 `aria-expanded` / 标签同步） |
| `web/test/task-dialog.test.js` | `web/src/task-dialog.js`（标签 chip 同时写入 `--chip-color` 与 `--chip-ink`，选中态亮 / 暗底色前景可读） |
