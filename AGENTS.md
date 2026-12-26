# AGENTS.md：开发指南与 AI 编码代理协作约定

给在本仓库中改代码的人，以及 AI 编码代理。动手前请先读 [`README.md`](README.md)（用户契约：功能、CLI、API、文件格式）和 [`CODEMAP.md`](CODEMAP.md)（代码导航：文件职责与调用链）。

## 一、强制规则：改代码必须同步更新三份文档

三份文档各自回答一个问题，缺一不可：

| 文件 | 读者 | 回答的问题 |
|---|---|---|
| `README.md` | 使用者（含只下载了二进制的人） | 这是什么、怎么用、命令 / API / 文件格式是什么 |
| `AGENTS.md` | 贡献者、AI 编码代理 | 怎么构建测试、必须遵守什么约束、改完要检查什么 |
| `CODEMAP.md` | 要定位或排查问题的人 | 功能在哪个文件、经过哪些层、不变量由谁保证 |

**规则：任何代码改动（新功能、行为变更、重构、修 bug、升级依赖、调整构建 / 发布流程）在完成前，必须逐份检查并同步更新上面三个文件。不允许"先改代码，文档以后再补"。** 纯代码改动如果确认不影响某个文件的任何描述，可以不改那个文件，但必须真的核对过，不能默认跳过。

### 变更类型 → 至少要更新的位置

| 变更内容 | `README.md` | `CODEMAP.md` | `AGENTS.md` |
|---|---|---|---|
| 新增 / 修改 / 删除用户可见功能或行为 | 「功能一览」「数据规则」 | 涉及的源文件职责、调用链 | — |
| CLI 命令、参数、输出、退出码、JSON 错误 | 「CLI 参考」「快速开始」 | `crates/cli` 表格 | — |
| HTTP 端点、请求 / 响应字段、状态码 | 「HTTP API」 | `crates/server` 表格 | — |
| 任务文件格式、frontmatter 字段、命名 / 路径规则 | 「任务文件格式」 | `frontmatter.rs`、`scan.rs`、`store.rs` 描述 | 如有新不变量，写入「硬性约束与不变量」 |
| 数据位置、配置项、默认值、vault 目录结构 | 「本机数据位置」「快速开始」 | `config.rs`、`store.rs` 描述 | — |
| 新增 / 重命名 / 删除源文件、模块、crate 或测试文件 | — | 「目录结构」、对应模块表格、「测试布局」 | 测试布局有变化时同步 |
| 新增 / 修改依赖、构建顺序、工具链要求、测试 / 检查命令 | 快速开始或开发说明受影响时 | 相关模块描述 | 「环境与常用命令」「改动检查清单」 |
| 发布流程、脚本、产物内容 | 安装步骤受影响时 | — | 「发布」 |
| 新增硬性约束、非目标、安全边界 | 「安全与非目标」 | 不变量定位表 | 「硬性约束与不变量」 |
| 纯内部重构（不改变任何对外契约） | 通常不改 | 文件 / 符号 / 数据流变了就要改 | 通常不改 |

### 提交前自检（每次都做）

1. 打开 `README.md`，逐条核对本次改动涉及的章节：命令示例还能跑吗？字段名、默认值、退出码、阈值、路径还准确吗？`功能一览` 里有没有已经过时的描述？
2. 打开 `CODEMAP.md`，核对本次新增或改名的文件、函数、类型、数据流是否已反映；引用的路径和符号必须真实存在。
3. 打开 `AGENTS.md`，核对约束、构建 / 测试命令、测试布局、发布步骤是否仍然成立；本次是否引入了新的约束需要写下来？
4. 用 `git diff --stat`（或对比文件列表）确认三份文档都被看过，改动内容与代码一致。

### 事实来源与写法约定

- **`README.md` 是用户契约的唯一事实来源**：CLI 命令表、HTTP API 表、任务文件格式、数据位置、退出码只写在 `README.md`。`AGENTS.md` 和 `CODEMAP.md` 引用它，不整段复制，避免改一处漏两处。
- **`README.md` 必须自包含**：发布压缩包里只有二进制和 `README.md`，不要让它依赖另外两个文件才能读懂。
- 文档用中文，代码标识符（命令、字段名、函数名、路径）保持原文。
- 文档中的命令示例要能直接复制运行；默认值、阈值、退出码、JSON 字段名必须与代码一致。
- 发现文档与代码不一致时，即使不是本次改动引入的，也一并修正，或在交付说明里明确指出。

## 二、项目速览

- Rust workspace：`crates/core`（pagent-core：模型、frontmatter 编辑、VaultStore、SQLite 索引、rollover、排序、check、回收站）、`crates/server`（pagent-server：axum API + 内嵌前端 + 文件监听）、`crates/cli`（二进制 `pagent`）。
- 前端：`web/`，Vite + 原生 JavaScript（ES modules），无框架；构建产物 `web/dist` 由 `crates/server` 通过 rust-embed 嵌入二进制。
- 数据：Obsidian vault 里的 Markdown 任务文件是唯一事实来源；SQLite（`index.db`）只是可删除重建的本机索引缓存。
- 用户视角的完整说明（功能、CLI、API、格式）见 `README.md`；源码导航见 `CODEMAP.md`。
- `README.md`「界面预览」的带批注截图位于 `docs/screenshots/`，以 `main` 分支 raw 地址引用，保证发布包里只有 `README.md` 时也能显示；改动 Web 界面或交互后应同步更新这些截图。

## 三、硬性约束与不变量

改代码时不得破坏以下约定：

1. **vault 是唯一事实来源**：程序只写带 `id` 的任务 Markdown（包括 vault 内扫描到的任务文件，用于 `done_at` 规范化与过期 rollover）和 `<vault>/.pagent/` 目录（`labels.yaml`、`trash/`），不得修改普通笔记。SQLite 索引可随时删除或用 `pagent reindex` 重建，不能把状态只存在索引里。
2. **确定性与离线**：任务读写与 Web 服务不依赖外部服务、账号或网络；同一份 vault 和输入应得到相同结果（标签颜色用 FNV-1a 哈希、排序用中点插入、时间取本机时区）。唯一允许联网的是用户显式运行的 `pagent update`（见第 14 条）；不得在任务命令、`serve` 或 Web 请求中后台检查 / 下载更新。
3. **frontmatter 保真**：使用 `frontmatter.rs` 的基于行编辑器；未改动的字段、未知键、注释、键顺序和正文保持原始文本；固定键顺序且 `position` 在最后。
4. **原子写入与串行化**：文件写入（含 `init_vault` 的模板与 `config.toml`）经 `fsutil::atomic_write`（同目录 `.pagent-tmp-*` + fsync + 重命名）；写操作与 schema 创建/重置均持有 `write.lock`（最多等待 10 秒），业务写入放在 SQLite `IMMEDIATE` 事务中。
5. **所有读写走 `VaultStore`**：业务逻辑放在 `run_tx` 闭包内，保证先增量扫描同步、再 rollover、最后执行业务操作；不要在 store 之外直接读写任务文件或索引。
6. **错误分类稳定**：`ErrorKind`（`not_found` / `validation` / `conflict` / `other`）到退出码（2 / 3 / 4 / 1）和 HTTP 状态码（404 / 400 / 409 / 500）的映射是契约；HTTP 的解析失败、方法不允许与请求体超限另以统一 JSON 错误体返回 400 / 405 / 413，改之前先核对 README。
7. **ID 与状态规则**：任务 ID 为 ULID；ID 前缀至少 4 位、不区分大小写、不唯一时报 `conflict` 并带 `candidates`；过期未完成任务自动 rollover（rollover 不更新 `updated_at`）；恢复归档任务时重新追加并再次 rollover。
8. **容错**：不合法任务文件只隔离并报告，不影响其他任务；重复 ID 按路径字典序取最小者，且 `done`/`done_at` 规范化写回只作用于正本，非正本副本绝不改写；`*-conflict*` 文件作为同步冲突副本跳过；外部修改先按 mtime + size 快路径判断、再用哈希确认，并有 60 秒全量哈希对账；`tasks_dir` 禁止以 `.` 开头的路径段（扫描器会跳过点开头路径）。
9. **前端约束**：保持 Vite + 原生 ES modules，不引入 UI 框架；备注 Markdown 渲染必须经过 DOMPurify 消毒；前端只通过 `web/src/api.js` 调用 HTTP API，直接改状态前先走乐观更新 + 失败回滚的既有模式；主题相关颜色（背景、文字、警示底色、描边等）统一用 `style.css` 的 CSS 变量并在 `:root` 与 `@media (prefers-color-scheme: dark)` 中同时提供明暗值，组件内不要写死；标签 chip 前景文字色统一用 `web/src/labels.js::contrastInk` 按标签底色计算，选中态明暗主题都要保持可读；加载占位页（`web/index.html`）的文字颜色也需随 `prefers-color-scheme` 切换。
10. **依赖**：新增依赖前先确认确有必要；Rust 依赖统一声明在根 `Cargo.toml` 的 `[workspace.dependencies]`，crate 内用 `workspace = true` 引用。应用图标以 `resources/app-icon.png` 为母版，由 `scripts/generate_icons.py`（仅生成资源时使用 Python 3 + Pillow，运行时无依赖）生成 `resources/pagent.ico`、`resources/pagent.icns` 与 `web/public` 下的 PNG / ICO 和 `site.webmanifest`；Windows 可执行文件图标由 `crates/cli/build.rs` 在构建时嵌入 `resources/pagent.ico`。改母版或脚本后重新生成并构建前端，产物随源码提交。
11. **安全与非目标**：见 `README.md`「安全与非目标」，不得擅自实现其中列出的非目标功能；Web 服务默认只监听 `127.0.0.1`，不要默认放开认证或对外监听。
12. **通知反馈规范（Web toast）**：
    - 界面已直接展示结果的操作（Inbox 快速添加、勾选完成、拖拽移动等）成功时不弹成功 toast，避免对高频操作重复打扰；这类操作保持乐观更新，失败必须回滚界面并弹出错误 toast。
    - 仅在结果不明显或弹窗关闭后看不到结果时弹成功 toast（弹窗保存 / 创建 / 归档 / 删除、归档弹窗恢复 / 永久删除、回收站恢复 / 清空、复制任务 ID 等）。
    - 所有失败必须明确提示：看板级失败用错误 toast；表单校验与弹窗内操作失败显示在弹窗自身的错误区域或状态栏。后台静默同步连续失败只在首次失败时弹 toast，恢复后再失败可再次提示。
    - 用户可见的反馈行为以 `README.md`「功能一览」为准，改前端提示逻辑时同步核对。
13. **回收站规则**：`.pagent/trash/` 是回收站唯一存放位置，列表 / 恢复 / 清空直接读写该目录而不依赖 SQLite（删索引或 `reindex` 后仍可用）；不得把回收站文件扫描进任务索引。无效回收站文件保留在列表中并标记 `valid: false`，恢复报 `validation`；恢复时任务 ID 或目标路径已存在必须报 `conflict`，保留 `archived`/`done` 等原状态、重算 `position`、更新 `updated_at`，未归档的过期任务再 rollover；清空必须显式确认（CLI `trash purge` 必须带 `--yes`，Web 回收站页签两步确认），清空只删除 `.pagent/trash/` 下的内容。
14. **自更新规则**：只有 `pagent update` 命令可以访问网络（`crates/cli/src/update.rs`）；默认更新清单为 GitHub Releases 的 `latest.json`，可用 `PAGENT_UPDATE_MANIFEST_URL` 覆盖（仅测试 / 镜像用途）。更新必须是 HTTPS（覆盖为 `http://` 的测试清单时才允许 http 资产地址）；TLS 必须通过 `ureq` 的 `native-certs` feature 从操作系统信任库加载根证书，不得改回只信任内置根证书，以兼容用户本机安装的根证书（如 Watt Toolkit / SteamTools 本地加速）；当前不读取系统代理或 `HTTPS_PROXY`，如需代理支持应显式设计并写入文档。先校验清单中的 `size` 与 `sha256` 再改动任何文件、只从压缩包解出当前平台的可执行文件（Windows 期望 `pagent.exe`，其余期望 `pagent`，macOS 设 0755）；替换前不得破坏原可执行文件：Windows 先将当前 exe 重命名为同目录 `.old-*` 再放入新文件，失败必须回滚，旧备份由下次启动清理；macOS 用同目录原子重命名。安装更新在交互终端需确认，`--json` 或非交互模式必须显式 `--yes`，否则报 `validation`；`--check` 不得下载或修改文件。发布工作流 `.github/workflows/release.yml` 必须生成并上传与 `README.md` 所述格式一致的 `latest.json`（键为 `windows-x64` / `macos-arm64`，含 `url` / `sha256` / `size`），改发布流程或新增平台时同步更新清单与 `platform_key()`。

## 四、环境与常用命令

依赖：Rust 1.89+（`rustup`）、Node.js 26+ / npm。

```powershell
# 前端依赖与构建（必须先构建前端，再构建 Rust；否则二进制里只有提示页）
npm --prefix web install
npm --prefix web run build

# 重新生成应用图标与 Web 图标 / site.webmanifest（可选；需要 Python 3 + Pillow）
python scripts/generate_icons.py

# 调试构建（内嵌 web/dist）
cargo build

# 运行
cargo run -p pagent -- --vault "C:\Temp\vault" serve --open

# 测试与检查
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
npm --prefix web test
```

- 调试构建下 rust-embed 直接从磁盘读取 `web/dist`：改完前端重新 `npm --prefix web run build` 后刷新页面即可；发布构建会把前端打进二进制。
- 版本号取自根 `Cargo.toml` 的 `[workspace.package] version`，`pagent --version` 与之一致。
- `.github/workflows/ci.yml` 在 `main` 的 push / pull request 上运行格式检查、Clippy、Rust 测试及 Web 测试和构建；也可手动触发。`.github/workflows/release.yml` 在推送与 `Cargo.toml` 版本一致的 `v<ver>` tag 时运行测试，构建 macOS arm64 与 Windows x64 产物、生成 SHA256 校验文件与 `latest.json` 并创建 GitHub Release。

## 五、改动检查清单

- [ ] 实现符合第三部分的硬性约束；新增行为有对应测试（core 单元 / store 集成 / server / cli / web 按层放置，见下）。
- [ ] `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 通过。
- [ ] 改动了前端：`npm --prefix web test` 通过，并重新执行 `npm --prefix web run build`；若界面或交互有变化，同步更新 `docs/screenshots/` 下的带批注截图。
- [ ] 改了图标母版或 `scripts/generate_icons.py`：重新运行 `python scripts/generate_icons.py`，重新构建前端并确认 `web/dist` 包含 `favicon.ico`、`site.webmanifest` 与 `icons/`，以及 `resources/pagent.ico` / `resources/pagent.icns` 已更新。
- [ ] 改了 frontmatter 解析 / 渲染：通过 Markdown 往返保真、未知键与注释保留相关测试。
- [ ] 改了 HTTP API：同步 `crates/server/tests/api.rs`、`web/src/api.js` 和 `README.md`「HTTP API」。
- [ ] 改了 CLI：同步 `crates/cli/tests/cli.rs` 和 `README.md`「CLI 参考」，并保持 `--json` 输出结构与退出码一致。
- [ ] 按第一部分对照表同步更新了 `README.md`、`CODEMAP.md`、`AGENTS.md`，并完成提交前自检。
- [ ] 没有在 `cargo test` 之外留下临时文件、调试输出或未使用的依赖。

## 六、测试布局

| 测试位置 | 测什么 |
|---|---|
| `crates/core/src/**` 内 `#[cfg(test)]` | 各模块单元测试：`frontmatter.rs`（往返保真、标题改别名、未知键与注释、备注换行、校验与 `done` 规范化）、`labels.rs`（哈希颜色、标签名校验、`labels.yaml` 往返）、`yamlutil.rs`（引号规则）、`config.rs`（`tasks_dir` 清洗、vault 标识、配置读写）、`ulid.rs`、`timeutil.rs` |
| `crates/core/tests/store.rs` | 用临时目录作 vault 的 `VaultStore` 集成测试：增删改查、校验错误、rollover、排序与重编号、ID 前缀解析与歧义、重复 ID、非法文件与冲突副本、外部修改与 `done_at` 规范化、`check` 阈值与 `stale`、标签增删改合并、列表筛选与看板查询、恢复归档、回收站列表 / 恢复（冲突、归档保持、position、过期 rollover）/ 清空、reindex、备注往返与 CRLF |
| `crates/server/tests/api.rs` | 用 `tower::ServiceExt::oneshot` 测各端点（含 400 / 404 / 409）、排序 / 移动 / 归档、回收站列表 / 恢复 / 冲突 / 清空、标签、check 与静态资源（含 favicon / 图标 / `site.webmanifest`）、文件监听同步外部修改 |
| `crates/cli/tests/cli.rs` | 用 `assert_cmd` 的端到端测试：`vault init`、任务命令的 `--json` 输出结构与退出码、`rm --json` 与 `trash purge` 必须带 `--yes`、回收站命令、标签命令、`check` / `reindex` / 人类可读输出、CLI rollover、`update --check`/更新清单与校验失败路径（本地 mock HTTP）、TLS 使用系统证书库（本地 mock HTTPS + `SSL_CERT_FILE`）、`serve --json` 与旧顶层命令被拒绝 |
| `web/test/*.test.js` | vitest 覆盖 `dates.js`（日号、ISO 周、格式化）、`dnd.js`（拖拽规划与乐观移动）、`markdown.js`（渲染与消毒）、`labels.test.js`（标签校验与 core 规则一致、`contrastInk` chip 前景色、标签排序与乐观改名/改色/删除变换）、`label-dialog.test.js`（标签管理弹窗新建、重命名合并确认、改色、两步删除、失败回滚与错误提示）、`archive-dialog.test.js`（归档 / 回收站页签、回收站筛选、恢复冲突、无效条目、两步清空确认）、`card.test.js`（卡片双轨色条、优先级与标签渲染）、`prefs.test.js`（偏好解析容错与 `inboxCollapsed` 序列化）、`inbox-pane.test.js`（Inbox 折叠 class 与无障碍标签同步）、`task-dialog.test.js`（任务弹窗标签 chip 同时设置 `--chip-color` / `--chip-ink`，选中态前景可读） |

## 七、发布

Release 由 `.github/workflows/release.yml` 发布：推送与工作区版本一致的 `v<ver>` tag 后，GitHub Actions 自动测试、构建 macOS arm64 与 Windows x64 包、生成 `SHA256SUMS.txt` 与 `latest.json` 并创建 GitHub Release（`latest.json` 供 `pagent update` 使用，包含版本、说明链接和各平台压缩包的 URL / SHA-256 / 大小）。两个本地脚本仅用于构建与打包，不直接发布；均先构建前端并检查 `web/dist/index.html`，产物放入 `dist/`，压缩包内容为二进制 + `README.md`；本地脚本不生成 `latest.json`，该文件只由发布工作流生成。

**Windows**（`scripts\release.ps1`，只构建 `pagent-v<ver>-windows-x64.zip`）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\release.ps1            # 构建、测试、打包
powershell -ExecutionPolicy Bypass -File scripts\release.ps1 -SkipTests # 跳过测试
```

**macOS**（`scripts/release.sh`，在 Apple Silicon Mac 上运行；构建 `pagent-v<ver>-macos-arm64.tar.gz` 并用 `cargo xwin` 交叉编译 `pagent-v<ver>-windows-x64.zip`）：

```bash
chmod +x scripts/release.sh
./scripts/release.sh                  # 构建两个平台 + 校验和
./scripts/release.sh --only mac       # 只构建 macOS 包
./scripts/release.sh --only windows   # 只用 cargo xwin 构建 Windows 包
```

- 依赖：`cargo-xwin`（`cargo install cargo-xwin`）、`zip`（或 `python3`）。
- GitHub Actions 发布时 tag 为 `v<ver>`，且必须与根 `Cargo.toml` 的版本号一致。
- 改发布流程或产物内容时，记得同步更新本节和 `README.md` 的安装说明。
- 交叉编译出的 `.exe` 无法在 Mac 上运行，发布前请在 Windows 上冒烟测试。
- Windows 上未签名的 `pagent.exe` 可能触发 SmartScreen 警告；对外发布建议签名。
- 发布包只包含 `README.md`，它是面向使用者的完整说明，发布前确认其内容仍与当前版本一致。
