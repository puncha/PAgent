//! PAgent command line interface.

mod task;
mod trash;
mod update;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use pagent_core::config::{vault_identity, Config, DEFAULT_TASKS_DIR};
use pagent_core::{init_vault, AppError, Result, VaultStore};
use serde::Serialize;
use serde_json::{json, Value};

use crate::task::TaskCmd;
use crate::trash::TrashCmd;
use crate::update::UpdateArgs;

#[derive(Parser, Debug)]
#[command(
    name = "pagent",
    version,
    about = "PAgent — 本地优先的个人助理（vault 里的 Markdown 数据 + SQLite 索引缓存）",
    disable_help_subcommand = true,
    subcommand_required = true,
    arg_required_else_help = true
)]
struct Cli {
    /// 指定 Obsidian vault 根目录（默认使用配置里的 vault）
    #[arg(long, global = true, value_name = "PATH")]
    vault: Option<PathBuf>,
    /// 以 JSON 输出（错误也以 JSON 写到 stderr）
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// 任务管理（周视图任务看板）
    #[command(subcommand, arg_required_else_help = true)]
    Task(TaskCmd),
    /// 回收站（查看 / 恢复 / 清空）
    #[command(subcommand, arg_required_else_help = true)]
    Trash(TrashCmd),
    /// vault 相关操作
    #[command(subcommand)]
    Vault(VaultCmd),
    /// 丢弃并重建本机索引缓存
    Reindex,
    /// 启动本地 Web 服务
    Serve(ServeArgs),
    /// 检查并安装 PAgent 更新
    Update(UpdateArgs),
}

#[derive(Subcommand, Debug)]
enum VaultCmd {
    /// 初始化 vault 与配置
    Init {
        /// vault 根目录路径（不存在会自动创建）
        path: PathBuf,
        /// 任务文件所在子目录（相对 vault 根目录，默认 Tasks）
        #[arg(long, value_name = "DIR")]
        tasks_dir: Option<String>,
    },
}

#[derive(Args, Debug)]
struct ServeArgs {
    /// 监听地址（默认 127.0.0.1；监听其他地址请置于内网或反向代理之后）
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    /// 监听端口（默认 7700）
    #[arg(long, default_value_t = 7700)]
    port: u16,
    /// 启动后自动打开浏览器
    #[arg(long)]
    open: bool,
}

/// Best-effort detection of the global `--json` flag for clap parse errors.
/// Only standalone `--json` before `--` and outside an option value counts.
fn json_flag_in_raw_args(raw_args: &[String]) -> bool {
    const VALUE_OPTS: &[&str] = &[
        "--vault",
        "--tasks-dir",
        "--port",
        "--host",
        "--date",
        "--time",
        "--priority",
        "--label",
        "--notes",
        "--from",
        "--to",
        "--color",
    ];
    let mut skip_next = false;
    for arg in raw_args.iter().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if arg == "--" {
            return false;
        }
        if arg == "--json" {
            return true;
        }
        if VALUE_OPTS.contains(&arg.as_str()) {
            skip_next = true;
        }
    }
    false
}

fn main() -> ExitCode {
    update::cleanup_old_exe_backups();
    let raw_args: Vec<String> = std::env::args().collect();
    let cli = match Cli::try_parse_from(&raw_args) {
        Ok(cli) => cli,
        Err(err) => {
            use clap::error::ErrorKind as ClapKind;
            match err.kind() {
                ClapKind::DisplayHelp | ClapKind::DisplayVersion => {
                    let _ = err.print();
                    return ExitCode::SUCCESS;
                }
                _ => {
                    if json_flag_in_raw_args(&raw_args) {
                        let app_err = AppError::validation(clean_clap_message(&err));
                        print_json_error(&app_err);
                        return ExitCode::from(app_err.kind.exit_code() as u8);
                    }
                    let _ = err.print();
                    return ExitCode::from(2);
                }
            }
        }
    };
    let json = cli.json;
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json {
                print_json_error(&err);
            } else {
                eprintln!("错误：{}", err.message);
            }
            ExitCode::from(err.kind.exit_code() as u8)
        }
    }
}

fn clean_clap_message(err: &clap::Error) -> String {
    let text = err.to_string();
    let first = text
        .lines()
        .find(|line| {
            !line.trim().is_empty()
                && !line.starts_with("Usage:")
                && !line.starts_with("For more information")
        })
        .unwrap_or("命令行参数无效");
    first.trim_start_matches("error:").trim().to_string()
}

fn print_json_error(err: &AppError) {
    let mut inner = serde_json::Map::new();
    inner.insert("kind".into(), Value::String(err.kind.as_str().to_string()));
    inner.insert("message".into(), Value::String(err.message.clone()));
    if !err.candidates.is_empty() {
        inner.insert("candidates".into(), json!(err.candidates));
    }
    let payload = json!({ "error": Value::Object(inner) });
    eprintln!(
        "{}",
        serde_json::to_string(&payload).unwrap_or_else(|_| {
            "{\"error\":{\"kind\":\"other\",\"message\":\"无法序列化错误\"}}".into()
        })
    );
}

fn run(cli: Cli) -> Result<()> {
    let json = cli.json;
    let vault = cli.vault.as_deref();
    match cli.command {
        Commands::Task(cmd) => task::run(cmd, vault, json),
        Commands::Trash(cmd) => trash::run(cmd, vault, json),
        Commands::Vault(VaultCmd::Init { path, tasks_dir }) => {
            cmd_vault_init(&path, tasks_dir.as_deref(), json)
        }
        Commands::Serve(args) => cmd_serve(vault, args, json),
        Commands::Reindex => cmd_reindex(vault, json),
        Commands::Update(args) => update::run(args, json),
    }
}

fn cmd_vault_init(path: &Path, tasks_dir: Option<&str>, json: bool) -> Result<()> {
    let (_config, info) = init_vault(path, tasks_dir, None, None)?;
    if json {
        emit_json(&info)?;
    } else {
        println!("PAgent vault 已初始化");
        println!("  vault:      {}", info.vault);
        println!("  任务目录:   {}", info.tasks_dir);
        println!("  配置文件:   {}", info.config_path);
        println!("索引缓存位于本机缓存目录（%LOCALAPPDATA%\\pagent\\vaults\\<id>\\）。");
        println!("下一步：pagent task add \"第一件事\" --date today");
        println!("        pagent serve --open");
    }
    Ok(())
}

fn cmd_reindex(vault: Option<&Path>, json: bool) -> Result<()> {
    let config = resolve_config(vault)?;
    let mut store = open_store(&config)?;
    let info = store.reindex()?;
    if json {
        emit_json(&info)?;
    } else {
        println!("索引已重建：{} 个任务，{} 个文件。", info.tasks, info.files);
    }
    Ok(())
}

fn cmd_serve(vault: Option<&Path>, args: ServeArgs, json: bool) -> Result<()> {
    let config = resolve_config(vault)?;
    let options = pagent_server::ServeOptions {
        config,
        index_dir: None,
        host: args.host,
        port: args.port,
        open: args.open,
    };
    let json_mode = json;
    pagent_server::serve(
        options,
        Some(Box::new(move |url: &str| {
            if json_mode {
                println!("{}", json!({ "url": url }));
            } else {
                println!("PAgent 已启动：{url}");
                println!("按 Ctrl+C 停止服务。");
            }
            let _ = std::io::stdout().flush();
        })),
    )
}

pub(crate) fn emit_json<T: Serialize>(value: &T) -> Result<()> {
    let text = serde_json::to_string(value)
        .map_err(|e| AppError::other(format!("无法序列化输出：{e}")))?;
    println!("{text}");
    Ok(())
}

pub(crate) fn open_store(config: &Config) -> Result<VaultStore> {
    VaultStore::open(config)
}

/// Resolve the vault configuration from `--vault` or the saved config file.
///
/// `--vault` always names the Obsidian vault root; task files live in the
/// configured `tasks_dir` subdirectory beneath it (default `Tasks`).
pub(crate) fn resolve_config(vault: Option<&Path>) -> Result<Config> {
    match vault {
        Some(path) => {
            let (canonical, _) = vault_identity(path)?;
            let saved = Config::load_default()?;
            let tasks_dir = match saved {
                Some(cfg) => match vault_identity(&cfg.vault) {
                    Ok((saved_canonical, _)) if paths_equal(&saved_canonical, &canonical) => {
                        cfg.tasks_dir
                    }
                    _ => DEFAULT_TASKS_DIR.to_string(),
                },
                None => DEFAULT_TASKS_DIR.to_string(),
            };
            Ok(Config::new(canonical, tasks_dir))
        }
        None => match Config::load_default()? {
            Some(config) => Ok(config),
            None => Err(AppError::other(
                "尚未配置 vault：请先运行 `pagent vault init <路径>`，或使用 `--vault <路径>` 指定",
            )),
        },
    }
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}
