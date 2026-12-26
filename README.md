# PAgent

本地优先的个人助理，按模块组织功能；目前包含任务管理（周视图任务看板）。所有数据都是 Obsidian vault 里的 Markdown 文件，Web、CLI、Obsidian 三种入口读写同一份数据。

- **一个二进制**：Rust 编写，Web 前端（Vite 产物）通过 rust-embed 内嵌在二进制里，无需安装数据库或运行时。
- **vault 是唯一事实来源**：`--vault <PATH>` 指向 Obsidian vault 根目录，任务文件写入其下的 `Tasks/` 子目录。SQLite 只是本机索引缓存，可随时删除重建；程序只写任务文件（含 vault 内带 `id` 的任务 Markdown，用于同步 `done_at` 与过期 rollover）和 `.pagent/` 目录，不动普通笔记。
- **确定性**：任务读写与 Web 服务不依赖外部服务、账号或网络；只有显式运行 `pagent update` 时才会访问网络检查并下载更新。

## 界面预览

以下截图来自实际运行的 Web 界面，并用序号批注标出了主要功能；演示任务仅作示意。界面跟随系统明暗模式自动切换。（图片源文件位于仓库的 `docs/screenshots/`，这里使用 `main` 分支的原始地址，保证单独下载的 `README.md` 也能显示。）

### 周计划看板

![PAgent 周计划看板：便签黄 Inbox、ISO 周行网格与带功能批注的界面导览](https://raw.githubusercontent.com/puncha/PAgent/main/docs/screenshots/board.png)

### 任务编辑弹窗

![PAgent 任务编辑弹窗：全部字段、标签芯片与 Markdown 备注预览](https://raw.githubusercontent.com/puncha/PAgent/main/docs/screenshots/task-dialog.png)

### 归档与回收站

![PAgent 归档弹窗：按标题与备注搜索、恢复与删除归档任务](https://raw.githubusercontent.com/puncha/PAgent/main/docs/screenshots/archive-dialog.png)

![PAgent 回收站页签：本地筛选、恢复与两步确认清空回收站](https://raw.githubusercontent.com/puncha/PAgent/main/docs/screenshots/trash-dialog.png)

### 标签管理

![PAgent 标签管理弹窗：颜色、引用任务数、行内重命名合并与两步确认删除](https://raw.githubusercontent.com/puncha/PAgent/main/docs/screenshots/labels-dialog.png)

### 深色模式

![PAgent 深色模式：暖棕黑底与陶土红强调色](https://raw.githubusercontent.com/puncha/PAgent/main/docs/screenshots/dark-mode.png)

## 功能一览

**看板（Web）**

- 便签黄 Inbox 列（标题 + 数量 + 折叠按钮 + 快速输入框，回车直接新建到 Inbox），右侧周行网格：每行开头是 ISO 周号，表头为"一 … 日"。窄窗口（≤1120px）下 Inbox 自动移到看板上方；两种布局下都可以折叠 Inbox：在左侧时收成带竖排标题、数量与展开按钮的窄条，在上方时收成单行标题栏，看板获得剩余空间。折叠状态与密度 / 周末偏好一起保存在 `localStorage`（`pagent.prefs.v1`）。
- 打开时定位到本周，今天的格子高亮，非当前月份的日期淡化；向上或向下滚动到边缘时每次多加载 4 周（纵向无限滚动），年月标题随滚动更新。
- 当目标月份页面底部仍有空白或一次滚动不足以触发边缘加载时，上下边缘哨兵会在进入视口时继续加载 4 周，空白不再终止日期浏览。
- 顶栏年月标题旁提供“上个月 / 下个月”按钮，可直接跳转并定位到目标月份；滚动查看其他月份时，年月标题同步更新。
- 顶栏：品牌名、"今天"、年月标题、标签筛选（AND 组合）、管理标签按钮（无标签时也显示，位于密度切换之前）、密度切换（舒适 / 紧凑，紧凑时每格最多 3 张卡片并显示 `+N`，可展开）、周末显示开关、归档、＋新建。
- 卡片：左侧双轨色条（外轨为优先级色、无优先级为中性色；内轨为标签色，多标签分段）、标题、时间、优先级标记（`!` / `!!` / `!!!`）、完成勾选框；已完成显示删除线并淡化。
- 单击卡片打开编辑弹窗（全部字段、归档、删除；备注以消毒后的 Markdown 渲染，可切换到编辑）；双击空白日格或点击格内 `+` 按钮可快捷新建。
- 拖拽：日期之间、日期与 Inbox 之间、同列内排序；乐观更新，请求失败自动回滚并重新拉取，同时弹出错误 toast。
- 通知反馈：界面已直接显示结果的操作（Inbox 快速添加、勾选完成、拖拽移动）成功时不弹提示；弹窗保存 / 创建 / 归档 / 删除、归档弹窗恢复 / 永久删除、回收站恢复 / 清空、标签管理弹窗新建 / 重命名 / 改色 / 删除、复制任务 ID 等结果不明显或弹窗关闭后看不到结果的操作会弹成功 toast；失败必定提示（看板操作用错误 toast，弹窗内失败显示在弹窗的错误区域或状态栏，后台静默同步连续失败只提示一次）。toast 最多同时保留 5 条，错误停留更久（约 5.2 秒，其他约 3.2 秒），可点击关闭。
- 窗口重新获得焦点和每 30 秒定时重新拉取，并重新计算"今天"（跨午夜后高亮仍然正确）。
- 归档弹窗：顶部有“归档 / 回收站”两个页签。归档页按标题与备注搜索、恢复、两步确认删除（文件移入 `.pagent/trash/`）；回收站页列出 `.pagent/trash/` 下的文件（无效文件会标记并禁用恢复），支持按标题 / 备注 / 文件名本地筛选、恢复，以及两步确认“清空回收站”（4 秒内再次点击确认，否则自动撤销；永久删除全部回收站条目）。恢复任务时若任务 ID 或目标路径已存在会显示冲突错误并保留原条目；归档任务恢复后仍保持归档，普通任务恢复到目标日期列末尾并在过期时再次 rollover。
- 标签管理弹窗：点击顶栏"管理标签"或按 `l` 打开；列出全部标签及其颜色与引用任务数（含已归档任务；未被任务引用的显示"未使用"），支持新建、改色、行内重命名（目标标签已存在时需确认合并，任务改挂目标标签，颜色以目标标签为准）与两步确认删除（首次点击显示受影响任务数警告，4 秒内再次点击确认；会改写所有引用该标签的任务文件（含已归档）并从 `.pagent/labels.yaml` 移除，不可撤销）。操作采用乐观更新，失败回滚并在弹窗内显示错误；新建 / 重命名 / 改色 / 删除成功弹成功 toast，删除失败同时弹错误 toast；请求进行中锁定弹窗操作。重命名或删除标签会同步更新当前标签筛选。
- 快捷键：`n` 新建，`t` 回到今天，`d` 切换密度，`l` 打开标签管理，`/` 打开归档并聚焦搜索框（Esc 关闭弹窗；标签行内重命名时 Esc 先取消编辑或合并确认）。
- 视觉风格"编辑部 / 纸质日程本"：暖米色纸张底色、衬线标题（Fraunces，中文回退宋体）加无衬线正文（Hanken Grotesk，中文回退苹方 / 微软雅黑）、细微纸张噪点、硬阴影按钮、陶土红强调色 `#d9482b`，Inbox 为便签黄；跟随系统明暗模式（深色为暖棕黑底 + 橙色强调，加载占位文字、次要文字、警示底色、圆点 / 双轨描边与标签芯片文字色均有对应深色 / 对比度适配）。
- 应用图标：浏览器标签页（`favicon.ico`、16 / 32 PNG）、Apple 主屏幕（180 `apple-touch-icon`）、Android / 桌面快捷方式（`site.webmanifest`，含 192 / 512 普通与 maskable 图标）以及顶栏品牌标记统一使用 PAgent 的"打开的书 + 机器人 + 钢笔"图标。图标母版为 `resources/app-icon.png`，`resources` 下的可执行文件图标（`pagent.ico` / `pagent.icns`）与 `web/public` 下的图标、manifest 均由 `scripts/generate_icons.py` 生成；Windows 可执行文件构建时自动嵌入 `resources/pagent.ico`。

**CLI**

- 按模块组织：系统命令为 `vault init` / `reindex` / `serve` / `update`；任务管理在 `pagent task ...` 下：
  `pagent task add / ls / show / update / done / reopen / archive / restore / rm / check / labels`；
  回收站在 `pagent trash ...` 下：`pagent trash list / restore / purge`。
- 自更新：`pagent update --check` 检查新版本，`pagent update`（非交互或 `--json` 时需加 `--yes`）从 GitHub Releases 下载当前平台压缩包、校验 SHA-256 后替换当前可执行文件；更新完成后需重启正在运行的 `pagent serve`。
- 全局 `--vault <PATH>` 指定 Obsidian vault 根目录（任务写入其下的 `Tasks/` 子目录）；`--json` 输出结构化 JSON（错误也以 JSON 写到 stderr）。
- ID 支持唯一前缀（至少 4 位，不区分大小写）。

**数据规则**

- ULID 作为任务 ID；frontmatter 使用固定键顺序（`position` 在最后）；未改动的字段、未知键、注释与正文原样保留。
- 过期未完成任务自动 rollover 到今天；归档任务保留日期，恢复时重新追加并再次 rollover。
- 排序键：两任务间用中点插入，插到列首用 `首值 - 1`、列尾用 `末值 + 1`；间隔过小（< 1e-6）或数值失效时自动整列重新编号。
- 标签颜色由标签名 FNV-1a 哈希映射到 16 色调色板，可在 `.pagent/labels.yaml` 中覆盖。
- 严格的 frontmatter 校验：不合法的任务文件被隔离并报告，不影响其他任务；重复 ID 按路径字典序取最小者，其余报告为冲突。
- 外部修改：`sync(false)` 先按 mtime + size 快速判断，变化时用 SHA-256 确认；文件监听另有 60 秒全量哈希对账（监听不可用时退化为独立 60 秒轮询线程）。仅对重复 ID 裁决出的正本写回规范化的 `done` / `done_at`，非正本副本保持不动。
- 回收站：`task rm` / 弹窗删除把任务文件移入 `.pagent/trash/`（重名时加毫秒时间戳前缀），不保留 SQLite 行；回收站文件本身是 Markdown 任务文件，列表直接解析目录内容，因此删除索引或 `reindex` 后仍可查看 / 恢复。恢复按文件名、`.pagent/trash/` 相对路径、任务 ID 或至少 4 位唯一前缀定位；任务 ID 或目标路径已存在时报 `conflict`；保留 `archived`、`done`、标签等原字段并更新 `updated_at`，`position` 重新取目标日期列末尾（`date` 为空时取 Inbox）；未归档且已过期的任务恢复后再次 rollover。清空永久删除 `.pagent/trash/` 下全部条目（含无效文件与子目录）；CLI 必须显式提供 `--yes`，Web 弹窗需两步确认。

## 快速开始

1. 从 Release 下载 `pagent.exe`（Windows x64）或 `pagent`（macOS arm64），放进 `PATH`（需要当前用户对该目录有写权限，`pagent update` 才能替换自身）。
   Release 由 GitHub Actions 在推送 `v<版本号>` tag 后构建并发布；之后可用 `pagent update --check` 检查、`pagent update` 升级。
2. 初始化 vault（`<PATH>` 是 Obsidian vault 根目录，目录不存在会自动创建；也可以指向已有的 Obsidian vault）：

   ```powershell
   pagent vault init "D:\MyVault"
   ```

   这会写入 `Tasks/Tasks.base`（Obsidian Bases 视图：今天 / 本周 / Inbox）、`.pagent/` 目录以及用户配置文件。任务文件全部放在 `<vault>\Tasks\` 子目录里（可用 `--tasks-dir` 指定其他相对子目录）。

3. 启动 Web 服务并打开浏览器：

   ```powershell
   pagent serve --open
   ```

   默认监听 `http://127.0.0.1:7700`，可用 `--port` / `--host` 修改。

4. 也可以用命令行操作：

   ```powershell
   pagent task add "写周报" --date today --time 10:00 --priority 2 --label work
   pagent task add "给妈妈打电话"            # 默认进 Inbox
   pagent task ls --today
   pagent task ls --week --json
   pagent task update 01J... --date 2026-12-23 --title "新标题"
   pagent task done 01J...
   pagent task archive 01J...
   pagent task restore 01J...
   pagent task check
   pagent trash list
   pagent trash restore 01J...              # 也接受回收站文件名或 .pagent/trash/ 路径
   pagent trash purge --yes                 # 永久清空回收站
   pagent update --check                    # 检查是否有新版本
   pagent update                            # 交互确认后安装更新（非交互 / --json 需 --yes）
   ```

### 本机数据位置

| 内容 | Windows | macOS |
|---|---|---|
| Obsidian vault 根目录（`--vault` / 配置 `vault`） | 任意目录 | 同左 |
| 配置 `config.toml` | `%APPDATA%\pagent\config.toml` | `~/Library/Application Support/pagent/config.toml` |
| 索引缓存 `index.db`、`write.lock` | `%LOCALAPPDATA%\pagent\vaults\<id>\` | `~/Library/Caches/pagent/vaults/<id>/` |
| 更新暂存（`updates/`） | `%LOCALAPPDATA%\pagent\updates\` | `~/Library/Caches/pagent/updates/` |
| vault 内程序目录 | `<vault>\.pagent\`（`labels.yaml`、`trash/`） | 同左 |
| 任务文件 | `<vault>\<tasks_dir>\YYYY-MM\<ULID>.md`（默认 `Tasks`） | 同左 |
| Obsidian Bases | `<vault>\<tasks_dir>\Tasks.base` | 同左 |

配置文件内容示例：

```toml
# PAgent 配置文件
vault = "D:\\MyVault"
tasks_dir = "Tasks"
```

索引缓存可随时删除，或运行 `pagent reindex` 重建。写操作在 `write.lock` 上加锁（最多等待 10 秒），再用 SQLite 事务串行化。

## CLI 参考

全局选项：`--vault <PATH>`（Obsidian vault 根目录）、`--json`、`-h/--help`、`-V/--version`。全局选项可以放在模块名之前或之后。

### 系统命令

| 命令 | 说明 |
|---|---|
| `pagent task <子命令>` | 任务管理模块（见下表） |
| `pagent trash <子命令>` | 回收站模块：查看 / 恢复 / 清空 `.pagent/trash/`（见下表） |
| `pagent vault init <PATH> [--tasks-dir <DIR>]` | 初始化 vault 与用户配置（`<PATH>` 为 Obsidian vault 根目录；任务子目录默认为 `Tasks`，相对 vault 根目录且不能包含以 `.` 开头的路径段） |
| `pagent reindex` | 丢弃并重建本机索引缓存（vault 级，不属于任务模块） |
| `pagent serve [--port <PORT>] [--host <HOST>] [--open]` | 启动本地 Web 服务（默认 `127.0.0.1:7700`）；`--json` 就绪后在 stdout 打印一行 `{"url":"..."}` |
| `pagent update [--check] [--yes]` | 检查并安装 PAgent 更新（唯一会访问网络的命令）；`--check` 只检查不下载，安装需交互确认或 `--yes` |

### 更新模块：`pagent update ...`

- `pagent update --check`：读取更新清单并比较版本（语义化版本），报告是否有新版本；不下载、不修改任何文件。无论是否有新版本都返回退出码 `0`。
- `pagent update`：有新版本时下载当前平台压缩包，校验大小与 SHA-256 后再替换当前可执行文件。交互终端会询问 `[y/N]`；`--json` 模式或标准输入不是终端时必须显式提供 `--yes`，否则报 `validation`（退出码 3）且不下载。
- 默认更新清单地址为 `https://github.com/puncha/PAgent/releases/latest/download/latest.json`；可用环境变量 `PAGENT_UPDATE_MANIFEST_URL` 指向镜像或本地测试 HTTP 服务（仅当清单地址是 `http://` 时才允许其中的 `http://` 资产地址，默认要求 HTTPS）。
- TLS 根证书从操作系统信任库加载（而不是只用内置根证书），因此会信任本机安装的根证书，例如 Watt Toolkit / SteamTools 等通过 `hosts` + 本地 `443` 端口加速 GitHub 时使用的本地证书。当前不读取系统代理或 `HTTPS_PROXY`。
- 更新清单格式（由 Release 工作流生成并随 Release 发布）：

  ```json
  {
    "version": "0.4.0",
    "notes_url": "https://github.com/puncha/PAgent/releases/tag/v0.4.0",
    "assets": {
      "windows-x64": {
        "url": "https://github.com/puncha/PAgent/releases/download/v0.4.0/pagent-v0.4.0-windows-x64.zip",
        "sha256": "64 位小写十六进制 SHA-256",
        "size": 1234567
      },
      "macos-arm64": { "url": "...", "sha256": "...", "size": 1234567 }
    }
  }
  ```

  平台键由当前 OS / 架构生成：`windows-x64`、`macos-arm64`；当前平台在清单中缺少条目且确实有新版本时报 `validation`（退出码 3）。
- 下载文件先写入更新暂存目录的临时文件，校验通过后只从压缩包中解出 `pagent.exe`（Windows zip）或 `pagent`（macOS tar.gz，权限 0755），再替换当前正在运行的二进制：
  - Windows：先把当前 exe 重命名为同目录的 `pagent.exe.old-<pid>-<nonce>`，再把新文件放入 `pagent.exe`；任何一步失败都会回滚原文件。旧备份在下次启动 PAgent 时自动清理（运行时旧文件仍被占用，无法立即删除）。
  - macOS：同目录原子重命名替换。
  - 运行中的 `pagent serve` 不会阻止替换，但会继续使用旧版本，需手动重启；替换不会修改 vault 与配置。
- `--json` 输出：`update --check --json` 返回 `current_version`、`latest_version`、`update_available`、`notes_url`、`asset`（`platform` / `url` / `sha256` / `size`，当前平台无条目且无需更新时为 `null`）；安装模式额外返回 `updated`（布尔）、`restart_required`（本次是否已替换，布尔）、`exe`（当前可执行文件路径）。已是最新版本时安装命令也成功返回，`updated` / `restart_required` 为 `false`。
- 失败分类：网络 / HTTP / 清单格式 / 校验 / 解压 / 文件替换失败报 `other`（退出码 1）；缺少 `--yes` 或平台无可用更新包报 `validation`（退出码 3）。

### 任务模块：`pagent task ...`

| 命令 | 说明 |
|---|---|
| `pagent task add <TITLE> [--date <DATE>] [--time <HH:MM>] [--priority <0-3>] [--label <LABEL>]... [--notes <MD>] [--inbox]` | 新建任务；不指定 `--date` 或指定 `--inbox` 则进 Inbox。`--date` 支持 `YYYY-MM-DD`、`today`、`tomorrow`、`yesterday`；`--label` 可重复或逗号分隔 |
| `pagent task ls [--today] [--week] [--from <DATE>] [--to <DATE>] [--inbox] [--label <LABEL>]... [--done] [--undone] [--archived]` | 列出任务；默认是今天 + Inbox（不含归档）。`--json` 输出任务对象数组 |
| `pagent task show <ID>` | 查看任务详情（含备注与文件路径） |
| `pagent task update <ID> [--title <T>] [--date <DATE\|none>] [--time <HH:MM\|none>] [--priority <0-3>] [--label <LABEL>]... [--clear-labels] [--notes <MD>]` | 修改任务；`--date none` 移入 Inbox，`--time none` 清空时间，`--label` 整体替换标签 |
| `pagent task done <ID>` / `pagent task reopen <ID>` | 标记完成 / 重新打开 |
| `pagent task archive <ID>` / `pagent task restore <ID>` | 归档 / 从归档恢复（恢复时重新追加到今天并再次 rollover） |
| `pagent task rm <ID> [--yes]` | 永久删除：文件移入 `.pagent/trash/`。`--json` 模式必须带 `--yes`，否则报 validation 错误 |
| `pagent task check [--json]` | 规则检查：`overloaded_day`（今天未完成 > 8）、`inbox_backlog`（Inbox 未完成 > 20）、`stale`（未归档未完成且未更新 > 14 天）、`invalid_file`、`duplicate_id`、`sync_conflict` |
| `pagent task labels [list]` | 列出标签与颜色 |
| `pagent task labels add <NAME> [--color <#rrggbb>]` | 新建标签颜色条目（不指定颜色时由名称哈希决定） |
| `pagent task labels rename <OLD> <NEW> [--color <#rrggbb>]` | 重命名标签并同步更新所有任务文件 |
| `pagent task labels set-color <NAME> <COLOR>` | 修改标签颜色 |
| `pagent task labels remove <NAME>` | 从所有任务文件和 `labels.yaml` 中删除标签 |

### 回收站模块：`pagent trash ...`

| 命令 | 说明 |
|---|---|
| `pagent trash list` | 列出 `.pagent/trash/` 下的文件（按文件名排序，无效文件也列出并标记）。`--json` 输出 `TrashEntry` 数组 |
| `pagent trash restore <TARGET>` | 恢复回收站任务并输出任务对象（`--json` 同样为任务对象）。`<TARGET>` 可为回收站文件名、`.pagent/trash/` 相对路径（也接受 `.pagent/trash/<name>` 与 `./` 前缀）、任务 ID 或至少 4 位唯一前缀；目标不存在报 `not_found`，不是合法任务报 `validation`，ID 目标路径已存在报 `conflict` |
| `pagent trash purge --yes` | 永久删除 `.pagent/trash/` 下全部条目；任何模式都必须带 `--yes` 显式确认，否则报 validation 错误且不改动回收站。`--json` 输出 `{"purged": N}` |

`trash list --json` 的条目字段：`name`（`.pagent/trash/` 内文件名）、`trash_path`（`.pagent/trash/<name>`）、`id`、`title`、`notes`、`date`、`time`、`done`、`priority`、`labels`、`archived`、`updated_at`、`size`、`valid`；无效文件为 `valid: false` 且带 `error`，无法解析的任务字段为 `null`、`labels` 为 `[]`。

**退出码**：`0` 成功；`2` `not_found`；`3` `validation`；`4` `conflict`；`1` 其他错误。

**JSON 错误**（stderr，配合 `--json`）：

```json
{"error":{"kind":"not_found","message":"找不到任务：01J..."}}
```

`conflict` 错误还可能带 `candidates` 字段（前缀匹配到多个任务时）。在 `--json` 模式下，命令行参数解析错误也会以 `validation` JSON 输出（退出码 3）；人类可读模式保持 clap 的默认行为。

## 任务文件格式

````markdown
---
type: task
id: 01MAC1BZNK72E31PDZFCJZ4MBT
title: 写周报
aliases:
  - 写周报
date: 2026-12-21
time: 10:00
done: false
done_at:
priority: 2
archived: false
tags:
  - work
created: 2026-12-21T18:11:48+08:00
updated: 2026-12-21T18:11:48+08:00
position: 1
---

备注正文（Markdown）。
````

- `date` 为空表示 Inbox；`time` 仅用于显示；`priority` 为 0（无）到 3。
- 标签保存在 `tags`（字符串数组），按名称引用，不暴露整数 ID。
- 程序采用基于行的 frontmatter 编辑器：未改动的键、未知键、注释、键顺序和正文都保持原始文本；写入通过 `.pagent-tmp-*` 临时文件加替换完成。
- vault 内带 `id` 和合法 frontmatter 的 Markdown 都会被识别（扫描跳过以 `.` 开头的文件与目录）；在 Obsidian 里可以浏览和编辑已有任务，但新建的笔记没有 `id`，不会被导入（不支持在 Obsidian 里新建任务）。
- 新建任务的文件路径由创建时的日期决定（`YYYY-MM` 目录），之后修改日期不会移动文件。
- 删除只是把任务文件原样移入 `.pagent/trash/`；回收站文件仍是同一 frontmatter 格式。恢复时写回 `<tasks_dir>/YYYY-MM/<ULID>.md`（按任务 `date` 的月份，`date` 为空时取当月），并在 frontmatter 中更新 `position` 与 `updated`，正文与未知键保持原样。

## HTTP API

服务没有认证，默认只监听 `127.0.0.1`。把 `--host` 改成其他地址时，请置于内网或反向代理之后。

| 方法与路径 | 说明 |
|---|---|
| `GET /api/tasks?from=YYYY-MM-DD&to=YYYY-MM-DD` | 返回 `{tasks, inbox}`：日期区间内（含两端，不含归档）的任务，以及未归档的 Inbox 任务 |
| `POST /api/tasks` | 新建任务，请求体 `{title, notes?, date?, time?, priority?, labels?}`（`labels` 也接受 `tags`），返回 `201` 与任务对象 |
| `PATCH /api/tasks/{id}` | 修改任务，返回 `200` 与任务对象。字段区分三态：省略 = 不改，`null` = 清空（`date: null` 移入 Inbox，`time: null` 清空时间，`labels: null` 清空标签），有值 = 设置；支持 `title`、`notes`、`date`、`time`、`priority`、`labels`（别名 `tags`）、`done`、`archived`、`before_id` / `after_id`（同时给出时要求相邻）。未知字段报 `400` |
| `DELETE /api/tasks/{id}` | 永久删除（文件移入 `.pagent/trash/`），返回 `204` |
| `GET /api/archive?q=关键词` | 返回 `{tasks}`：已归档任务，`q` 同时匹配标题与备注 |
| `GET /api/trash` | 返回 `{entries}`：`.pagent/trash/` 中文件（按 `name` 排序），每项字段同 `trash list --json`（见「回收站模块」）；无效文件 `valid: false` 且带 `error` |
| `POST /api/trash/{name}/restore` | 按回收站文件名恢复任务，返回 `200` 与任务对象；ID 或目标路径已存在返回 `409`，无效文件返回 `400`，不存在返回 `404` |
| `POST /api/trash/restore`（或 `POST /api/trash`） | 请求体 `{name}`（也接受 `file_name`、`id`、`trash_path`）恢复任务，响应与错误同上；未知字段 / 空值返回 `400` |
| `DELETE /api/trash/{name}` | 按回收站文件名（也接受路径或任务 ID 前缀）永久删除单个条目（含目录），返回 `204` |
| `DELETE /api/trash` | 永久清空 `.pagent/trash/` 下全部条目，返回 `204` |
| `POST /api/trash/purge` | 永久清空回收站，返回 `200` 与 `{"purged": N}` |
| `GET /api/check` | 返回 `{issues}` 规则检查结果 |
| `GET /api/labels` | 返回 `{labels}`，每项为 `{name, color, task_count}`；`task_count` 是引用该标签的任务数（含已归档任务，未使用为 0） |
| `POST /api/labels` | 新建标签，请求体 `{name, color?}`，返回 `201` 与 `{name, color, task_count}`（新建时 `task_count` 为 0；重名返回 `409`） |
| `PATCH /api/labels/{name}` | 重命名或改色，请求体 `{name?, color?}`；返回 `200` 与 `{name, color, task_count}`（合并到已有目标标签时计数为合并后的引用数，颜色以目标标签为准）；`name` 支持含 `/` 的标签名（URL 编码），未知字段报 `400` |
| `DELETE /api/labels/{name}` | 删除标签（同步改写所有引用它的任务文件），返回 `204` |

错误响应体为 `{"error":"..."}`：`NotFound → 404`、`Validation → 400`（含查询/路径/请求体解析错误及未知字段）、`Conflict → 409`、请求体超过 8 MiB → `413`、方法不允许 → `405`、其他 `→ 500`。其余路径由内嵌的前端静态资源响应（SPA 回退到 `index.html`）。

任务对象的 JSON 字段：

```json
{
  "id": "01MAC1BZNK72E31PDZFCJZ4MBT",
  "title": "写周报",
  "notes": "",
  "date": "2026-12-21",
  "time": "10:00",
  "priority": 2,
  "labels": ["work"],
  "done": false,
  "done_at": null,
  "archived": false,
  "position": 1.0,
  "created_at": "2026-12-21T18:11:48+08:00",
  "updated_at": "2026-12-21T18:11:48+08:00",
  "path": "Tasks/2026-12/01MAC1BZNK72E31PDZFCJZ4MBT.md"
}
```

## 安全与非目标

- Web 服务没有认证，默认只监听 `127.0.0.1`；请勿直接暴露到公网。
- 更新只在显式运行 `pagent update` 时联网；任务命令、`pagent serve` 与 Web 界面不会后台检查更新或发起网络请求。TLS 根证书取自操作系统信任库，会信任本机安装的根证书（如本地代理 / 加速工具的证书）；更新包完整性还依赖 HTTPS 与更新清单中的 SHA-256。当前二进制未做代码签名，更新清单也未单独签名，安全性依赖 GitHub Release 账号与传输层。
- 不做：重复任务、提醒通知、多用户、多机同时运行、云同步、子任务 checklist、网页端富文本编辑器、Obsidian 内新建任务。

## 仓库内的其他文档

本文件只覆盖使用者视角（功能、命令、格式、API）。开发与源码相关的内容在另外两个文件里：

- [AGENTS.md](AGENTS.md)：面向贡献者和 AI 编码代理的工作指南——构建、测试、必须遵守的约束、文档同步规则、发布流程。
- [CODEMAP.md](CODEMAP.md)：源码导航——目录结构、每个源文件的职责、关键调用链、不变量由谁保证、测试布局。
