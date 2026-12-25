//! Self-update command (`pagent update [--check] [--yes]`).
//!
//! Only this explicit CLI command accesses the network. Task operations and
//! `pagent serve` never check for updates or touch the network.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::Args;
use pagent_core::config::Config;
use pagent_core::{AppError, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::emit_json;

pub(crate) const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/puncha/PAgent/releases/latest/download/latest.json";
const MANIFEST_URL_ENV: &str = "PAGENT_UPDATE_MANIFEST_URL";
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;
const MAX_BINARY_BYTES: u64 = 256 * 1024 * 1024;
const CONNECT_TIMEOUT_SECS: u64 = 15;
const IO_TIMEOUT_SECS: u64 = 30;

#[derive(Args, Debug)]
pub(crate) struct UpdateArgs {
    /// 只检查是否有新版本，不下载或替换
    #[arg(long)]
    pub(crate) check: bool,
    /// 跳过交互确认，直接安装更新（--json 或非交互模式必须提供）
    #[arg(long, short = 'y')]
    pub(crate) yes: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes_url: Option<String>,
    #[serde(default)]
    assets: BTreeMap<String, ManifestAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct ManifestAsset {
    url: String,
    sha256: String,
    size: u64,
}

#[derive(Debug, Clone)]
struct ResolvedAsset {
    platform: String,
    url: String,
    sha256: String,
    size: u64,
}

#[derive(Debug, Clone, Serialize)]
struct AssetReport {
    platform: String,
    url: String,
    sha256: String,
    size: u64,
}

impl ResolvedAsset {
    fn report(&self) -> AssetReport {
        AssetReport {
            platform: self.platform.clone(),
            url: self.url.clone(),
            sha256: self.sha256.clone(),
            size: self.size,
        }
    }
}

#[derive(Debug, Serialize)]
struct CheckReport {
    current_version: String,
    latest_version: String,
    update_available: bool,
    notes_url: Option<String>,
    asset: Option<AssetReport>,
}

#[derive(Debug, Serialize)]
struct UpdateReport {
    current_version: String,
    latest_version: String,
    update_available: bool,
    updated: bool,
    restart_required: bool,
    exe: String,
    notes_url: Option<String>,
    asset: Option<AssetReport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    Zip,
    TarGz,
}

pub(crate) fn run(args: UpdateArgs, json: bool) -> Result<()> {
    let manifest_url = resolve_manifest_url()?;
    let manifest = fetch_manifest(&manifest_url)?;
    let current = parse_version(env!("CARGO_PKG_VERSION"), "当前版本号")?;
    let latest = parse_version(&manifest.version, "更新清单的 version")?;
    let update_available = latest > current;
    let platform = platform_key();

    let asset = match manifest.assets.get(&platform) {
        Some(entry) => Some(validate_asset(entry, &platform, &manifest_url)?),
        None => None,
    };
    if update_available && asset.is_none() {
        return Err(AppError::validation(format!(
            "当前平台（{platform}）没有可用的更新包"
        )));
    }

    let current_text = current.to_string();
    let latest_text = latest.to_string();

    if args.check {
        if json {
            emit_json(&CheckReport {
                current_version: current_text,
                latest_version: latest_text,
                update_available,
                notes_url: manifest.notes_url.clone(),
                asset: asset.as_ref().map(ResolvedAsset::report),
            })?;
        } else if update_available {
            println!("发现新版本 {latest_text}（当前 {current_text}）。");
            if let Some(url) = &manifest.notes_url {
                println!("更新说明：{url}");
            }
            println!("可运行 `pagent update` 安装更新。");
        } else if latest < current {
            println!("当前版本 {current_text} 已高于最新发布 {latest_text}。");
        } else {
            println!("当前已是最新版本 {current_text}。");
        }
        return Ok(());
    }

    let exe = std::env::current_exe()
        .map_err(|e| AppError::other(format!("无法确定当前可执行文件路径：{e}")))?;
    let exe_text = exe.display().to_string();

    if !update_available {
        if json {
            emit_json(&UpdateReport {
                current_version: current_text,
                latest_version: latest_text,
                update_available: false,
                updated: false,
                restart_required: false,
                exe: exe_text.clone(),
                notes_url: manifest.notes_url.clone(),
                asset: asset.as_ref().map(ResolvedAsset::report),
            })?;
        } else if latest < current {
            println!("当前版本 {current_text} 已高于最新发布 {latest_text}，无需更新。");
        } else {
            println!("当前已是最新版本 {current_text}。");
        }
        return Ok(());
    }

    if !args.yes {
        if json {
            return Err(AppError::validation(
                "--json 模式下安装更新需要显式提供 --yes",
            ));
        }
        if !io::stdin().is_terminal() {
            return Err(AppError::validation(
                "非交互模式下安装更新需要显式提供 --yes",
            ));
        }
        if !confirm_update(&current_text, &latest_text)? {
            println!("已取消更新。");
            return Ok(());
        }
    }

    let Some(asset) = asset.as_ref() else {
        return Err(AppError::validation(format!(
            "当前平台（{platform}）没有可用的更新包"
        )));
    };
    install_update(asset, &platform, &exe)?;

    if json {
        emit_json(&UpdateReport {
            current_version: current_text,
            latest_version: latest_text,
            update_available: true,
            updated: true,
            restart_required: true,
            exe: exe_text,
            notes_url: manifest.notes_url.clone(),
            asset: Some(asset.report()),
        })?;
    } else {
        println!("已更新 PAgent：{current_text} -> {latest_text}");
        println!("  可执行文件：{}", exe.display());
        if let Some(url) = &manifest.notes_url {
            println!("  更新说明：{url}");
        }
        println!("请重启正在运行的 `pagent serve` 以使用新版本。");
    }
    Ok(())
}

fn resolve_manifest_url() -> Result<String> {
    let url = std::env::var(MANIFEST_URL_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_MANIFEST_URL.to_string());
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(AppError::other(format!(
            "更新清单地址必须使用 http(s)：{url}"
        )));
    }
    Ok(url)
}

fn fetch_manifest(url: &str) -> Result<Manifest> {
    let response = http_agent()
        .get(url)
        .call()
        .map_err(|err| AppError::other(format!("检查更新失败：{err}")))?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|err| AppError::other(format!("读取更新清单失败：{err}")))?;
    if body.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(AppError::other("更新清单过大"));
    }
    serde_json::from_slice::<Manifest>(&body)
        .map_err(|err| AppError::other(format!("更新清单格式无效：{err}")))
}

fn http_agent() -> ureq::Agent {
    // `ureq` is built with the `native-certs` feature: TLS trusts the operating
    // system certificate store, including roots installed for local proxies or
    // accelerators (e.g. Watt Toolkit / SteamTools), instead of only bundled roots.
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout_read(Duration::from_secs(IO_TIMEOUT_SECS))
        .timeout_write(Duration::from_secs(IO_TIMEOUT_SECS))
        .user_agent(concat!("pagent/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn parse_version(raw: &str, what: &str) -> Result<Version> {
    let trimmed = raw.trim();
    let without_prefix = trimmed.strip_prefix('v').unwrap_or(trimmed);
    Version::parse(without_prefix)
        .map_err(|err| AppError::other(format!("{what}不是有效的语义化版本号 {raw:?}：{err}")))
}

fn platform_key() -> String {
    let os = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

fn validate_asset(
    entry: &ManifestAsset,
    platform: &str,
    manifest_url: &str,
) -> Result<ResolvedAsset> {
    let url = entry.url.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return Err(AppError::other("更新包地址无效"));
    }
    let https = url.starts_with("https://");
    let http = url.starts_with("http://");
    let allow_http = manifest_url.starts_with("http://");
    if !(https || (allow_http && http)) {
        return Err(AppError::other(format!("更新包地址必须使用 HTTPS：{url}")));
    }

    let sha = entry.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::other("更新清单的资产 sha256 格式无效"));
    }
    if entry.size == 0 || entry.size > MAX_ASSET_BYTES {
        return Err(AppError::other(format!(
            "更新包大小超出允许范围：{} 字节",
            entry.size
        )));
    }

    Ok(ResolvedAsset {
        platform: platform.to_string(),
        url: url.to_string(),
        sha256: sha,
        size: entry.size,
    })
}

fn archive_kind(url: &str) -> Result<ArchiveKind> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if path.ends_with(".zip") {
        Ok(ArchiveKind::Zip)
    } else if path.ends_with(".tar.gz") || path.ends_with(".tgz") {
        Ok(ArchiveKind::TarGz)
    } else {
        Err(AppError::other(format!(
            "不支持的更新包格式（仅支持 .zip / .tar.gz）：{url}"
        )))
    }
}

fn binary_entry_name(platform: &str) -> &'static str {
    if platform.starts_with("windows-") {
        "pagent.exe"
    } else {
        "pagent"
    }
}

fn confirm_update(current: &str, latest: &str) -> Result<bool> {
    print!("将把 PAgent 从 {current} 更新到 {latest}，继续？[y/N] ");
    io::stdout()
        .flush()
        .map_err(|err| AppError::other(format!("无法输出确认提示：{err}")))?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|err| AppError::other(format!("无法读取确认输入：{err}")))?;
    let answer = line.trim().to_ascii_lowercase();
    Ok(answer == "y" || answer == "yes")
}

fn install_update(asset: &ResolvedAsset, platform: &str, exe: &Path) -> Result<()> {
    let kind = archive_kind(&asset.url)?;
    let entry_name = binary_entry_name(platform);

    let updates_dir = Config::cache_dir()?.join("updates");
    fs::create_dir_all(&updates_dir).map_err(|err| {
        AppError::other(format!(
            "无法创建更新暂存目录 {}：{err}",
            updates_dir.display()
        ))
    })?;
    let archive_path = unique_path(&updates_dir, "pagent-download", ".tmp");

    let result = (|| -> Result<()> {
        download_asset(asset, &archive_path)?;
        stage_and_swap(&archive_path, kind, entry_name, exe)
    })();
    let _ = fs::remove_file(&archive_path);
    result
}

fn download_asset(asset: &ResolvedAsset, dest: &Path) -> Result<()> {
    let response = http_agent()
        .get(&asset.url)
        .call()
        .map_err(|err| AppError::other(format!("下载更新包失败：{err}")))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|err| {
            AppError::other(format!("无法创建更新下载文件 {}：{err}", dest.display()))
        })?;

    let mut reader = response.into_reader().take(asset.size + 1);
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buf)
            .map_err(|err| AppError::other(format!("读取更新包失败：{err}")))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > asset.size {
            return Err(AppError::other(format!(
                "更新包大小不匹配：期望 {} 字节，实际超过该大小",
                asset.size
            )));
        }
        hasher.update(&buf[..read]);
        file.write_all(&buf[..read])
            .map_err(|err| AppError::other(format!("写入更新包失败：{err}")))?;
    }
    file.flush()
        .map_err(|err| AppError::other(format!("写入更新包失败：{err}")))?;
    file.sync_all()
        .map_err(|err| AppError::other(format!("写入更新包失败：{err}")))?;
    drop(file);

    if total != asset.size {
        return Err(AppError::other(format!(
            "更新包大小不匹配：期望 {} 字节，实际 {total} 字节",
            asset.size
        )));
    }
    let digest = hex_lower(&hasher.finalize());
    if digest != asset.sha256 {
        return Err(AppError::other(format!(
            "更新包 SHA-256 校验失败：期望 {}，实际 {digest}",
            asset.sha256
        )));
    }
    Ok(())
}

fn stage_and_swap(archive: &Path, kind: ArchiveKind, entry_name: &str, exe: &Path) -> Result<()> {
    let parent = exe
        .parent()
        .ok_or_else(|| AppError::other(format!("当前可执行文件没有父目录：{}", exe.display())))?;
    let file_name = exe
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::other(format!("无法识别可执行文件名：{}", exe.display())))?;
    let staged = unique_path(parent, &format!("{file_name}.new"), ".tmp");

    let result = (|| -> Result<()> {
        extract_binary(archive, kind, entry_name, &staged)?;
        swap_exe(exe, &staged)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staged);
    }
    result
}

fn extract_binary(
    archive_path: &Path,
    kind: ArchiveKind,
    entry_name: &str,
    dest: &Path,
) -> Result<()> {
    match kind {
        ArchiveKind::Zip => extract_from_zip(archive_path, entry_name, dest),
        ArchiveKind::TarGz => extract_from_tar_gz(archive_path, entry_name, dest),
    }
}

fn extract_from_zip(archive_path: &Path, entry_name: &str, dest: &Path) -> Result<()> {
    let file = File::open(archive_path)
        .map_err(|err| AppError::other(format!("无法打开更新包：{err}")))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| AppError::other(format!("无法解析 zip 更新包：{err}")))?;
    let mut entry = archive
        .by_name(entry_name)
        .map_err(|err| AppError::other(format!("zip 更新包中缺少 {entry_name}：{err}")))?;
    if entry.is_dir() {
        return Err(AppError::other(format!(
            "zip 更新包中的 {entry_name} 不是文件"
        )));
    }
    if entry.size() > MAX_BINARY_BYTES {
        return Err(AppError::other("更新包中的可执行文件过大"));
    }
    let mut out = create_new_file(dest)?;
    let copied = copy_limited(&mut entry, &mut out, MAX_BINARY_BYTES)?;
    if copied == 0 {
        let _ = fs::remove_file(dest);
        return Err(AppError::other("更新包中的可执行文件为空"));
    }
    finish_binary_file(out, dest)?;
    Ok(())
}

fn extract_from_tar_gz(archive_path: &Path, entry_name: &str, dest: &Path) -> Result<()> {
    let file = File::open(archive_path)
        .map_err(|err| AppError::other(format!("无法打开更新包：{err}")))?;
    let decoder = flate2::read::GzDecoder::new(BufReader::new(file));
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|err| AppError::other(format!("无法解析 tar.gz 更新包：{err}")))?;
    for entry in entries {
        let mut entry =
            entry.map_err(|err| AppError::other(format!("无法解析 tar.gz 更新包：{err}")))?;
        let path = entry
            .path()
            .map_err(|err| AppError::other(format!("tar.gz 更新包中的路径无效：{err}")))?
            .into_owned();
        let mut parts = path.components().filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part),
            std::path::Component::CurDir => None,
            _ => Some(std::ffi::OsStr::new("")),
        });
        let only_component = match (parts.next(), parts.next()) {
            (Some(first), None) => first,
            _ => continue,
        };
        if only_component != std::ffi::OsStr::new(entry_name) {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            return Err(AppError::other(format!(
                "tar.gz 更新包中的 {entry_name} 不是普通文件"
            )));
        }
        if entry.size() > MAX_BINARY_BYTES {
            return Err(AppError::other("更新包中的可执行文件过大"));
        }
        let mut out = create_new_file(dest)?;
        let copied = copy_limited(&mut entry, &mut out, MAX_BINARY_BYTES)?;
        if copied == 0 {
            let _ = fs::remove_file(dest);
            return Err(AppError::other("更新包中的可执行文件为空"));
        }
        finish_binary_file(out, dest)?;
        return Ok(());
    }
    Err(AppError::other(format!("tar.gz 更新包中缺少 {entry_name}")))
}

fn create_new_file(path: &Path) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| AppError::other(format!("无法创建文件 {}：{err}", path.display())))
}

fn copy_limited<R: Read>(reader: &mut R, out: &mut File, limit: u64) -> Result<u64> {
    let mut limited = reader.take(limit + 1);
    let copied = io::copy(&mut limited, out)
        .map_err(|err| AppError::other(format!("解压更新包失败：{err}")))?;
    if copied > limit {
        return Err(AppError::other("更新包中的可执行文件过大"));
    }
    Ok(copied)
}

fn finish_binary_file(mut file: File, dest: &Path) -> Result<()> {
    file.flush()
        .map_err(|err| AppError::other(format!("写入新版本可执行文件失败：{err}")))?;
    file.sync_all()
        .map_err(|err| AppError::other(format!("写入新版本可执行文件失败：{err}")))?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = fs::Permissions::from_mode(0o755);
        fs::set_permissions(dest, permissions)
            .map_err(|err| AppError::other(format!("设置可执行权限失败：{err}")))?;
    }
    #[cfg(not(unix))]
    let _ = dest;
    Ok(())
}

fn swap_exe(exe: &Path, staged: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        let parent = exe.parent().ok_or_else(|| {
            AppError::other(format!("当前可执行文件没有父目录：{}", exe.display()))
        })?;
        let file_name = exe
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| AppError::other(format!("无法识别可执行文件名：{}", exe.display())))?;
        let backup = unique_path(parent, &format!("{file_name}.old"), "");
        fs::rename(exe, &backup).map_err(|err| {
            AppError::other(format!(
                "无法重命名当前可执行文件 {}（请确认当前用户对该目录有写权限）：{err}",
                exe.display()
            ))
        })?;
        if let Err(err) = fs::rename(staged, exe) {
            let rollback = fs::rename(&backup, exe);
            return Err(match rollback {
                Ok(()) => AppError::other(format!(
                    "无法替换可执行文件 {}：{err}（已恢复原文件）",
                    exe.display()
                )),
                Err(rollback_err) => AppError::other(format!(
                    "无法替换可执行文件 {}：{err}；回滚也失败：{rollback_err}；原文件备份在 {}",
                    exe.display(),
                    backup.display()
                )),
            });
        }
        // The current process still holds the old file open on Windows, so
        // deletion usually fails here and is retried on the next startup.
        let _ = fs::remove_file(&backup);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(staged, exe)
            .map_err(|err| AppError::other(format!("无法替换可执行文件 {}：{err}", exe.display())))
    }
}

/// Best-effort cleanup of Windows `.old-*` backups left by a previous update.
pub(crate) fn cleanup_old_exe_backups() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        cleanup_backups_for(&exe);
    }
}

#[cfg(any(windows, test))]
fn cleanup_backups_for(exe: &Path) {
    let Some(parent) = exe.parent() else {
        return;
    };
    let Some(file_name) = exe.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let prefix = format!("{file_name}.old-");
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with(&prefix) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn unique_path(dir: &Path, stem: &str, suffix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    for attempt in 0..16u32 {
        let candidate = dir.join(format!("{stem}-{pid}-{nanos:x}-{attempt}{suffix}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{pid}-{nanos:x}-overflow{suffix}"))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sha2::Digest;
    use std::io::Cursor;

    fn sha256_of(bytes: &[u8]) -> String {
        hex_lower(&Sha256::digest(bytes))
    }

    fn sample_manifest(version: &str) -> String {
        json!({
            "version": version,
            "notes_url": "https://example.com/releases/v9.9.9",
            "assets": {
                "windows-x64": {
                    "url": "https://example.com/pagent.zip",
                    "sha256": "a".repeat(64),
                    "size": 10
                },
                "macos-arm64": {
                    "url": "https://example.com/pagent.tar.gz",
                    "sha256": "b".repeat(64),
                    "size": 20
                }
            }
        })
        .to_string()
    }

    #[test]
    fn parses_version_with_optional_v_prefix() {
        assert_eq!(parse_version("0.4.0", "v").unwrap().to_string(), "0.4.0");
        assert_eq!(parse_version("v1.2.3", "v").unwrap().to_string(), "1.2.3");
        assert!(parse_version("not-a-version", "v").is_err());
    }

    #[test]
    fn platform_key_has_os_and_arch() {
        let key = platform_key();
        assert!(key.contains('-'), "{key}");
        assert!(
            key.starts_with("windows-") || key.starts_with("macos-") || key.starts_with("linux-"),
            "{key}"
        );
    }

    #[test]
    fn manifest_parses_and_requires_assets_fields() {
        let manifest: Manifest = serde_json::from_str(&sample_manifest("0.4.0")).unwrap();
        assert_eq!(manifest.version, "0.4.0");
        assert_eq!(manifest.assets.len(), 2);
        assert_eq!(manifest.assets["windows-x64"].size, 10);
        assert!(serde_json::from_str::<Manifest>(r#"{"version":"1.0.0"}"#).is_ok());
        let missing_size = r#"{
            "version":"1.0.0",
            "assets":{"windows-x64":{"url":"https://example.com/a.zip","sha256":"aa"}}
        }"#;
        assert!(serde_json::from_str::<Manifest>(missing_size).is_err());
    }

    #[test]
    fn validates_asset_urls_checksums_and_sizes() {
        let valid = ManifestAsset {
            url: "https://example.com/pagent.zip".into(),
            sha256: "A".repeat(64),
            size: 100,
        };
        let resolved =
            validate_asset(&valid, "windows-x64", "https://example.com/latest.json").unwrap();
        assert_eq!(resolved.sha256, "a".repeat(64));
        assert_eq!(resolved.size, 100);

        let http_asset = ManifestAsset {
            url: "http://example.com/pagent.zip".into(),
            ..valid.clone()
        };
        assert!(validate_asset(
            &http_asset,
            "windows-x64",
            "https://example.com/latest.json"
        )
        .is_err());
        // Local HTTP manifest (test / mirror override) may point to HTTP assets.
        assert!(validate_asset(&http_asset, "windows-x64", "http://127.0.0.1/latest.json").is_ok());

        let bad_sha = ManifestAsset {
            sha256: "xyz".into(),
            ..valid.clone()
        };
        assert!(
            validate_asset(&bad_sha, "windows-x64", "https://example.com/latest.json").is_err()
        );

        let zero_size = ManifestAsset {
            size: 0,
            ..valid.clone()
        };
        assert!(
            validate_asset(&zero_size, "windows-x64", "https://example.com/latest.json").is_err()
        );
        let huge = ManifestAsset {
            size: MAX_ASSET_BYTES + 1,
            ..valid
        };
        assert!(validate_asset(&huge, "windows-x64", "https://example.com/latest.json").is_err());
    }

    #[test]
    fn archive_kind_detection() {
        assert_eq!(archive_kind("https://x/a.zip").unwrap(), ArchiveKind::Zip);
        assert_eq!(
            archive_kind("https://x/a.tar.gz?token=1").unwrap(),
            ArchiveKind::TarGz
        );
        assert_eq!(archive_kind("https://x/a.tgz").unwrap(), ArchiveKind::TarGz);
        assert!(archive_kind("https://x/a.exe").is_err());
    }

    #[test]
    fn extracts_binary_from_zip() {
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("a.zip");
        let payload = b"new binary contents";
        {
            let file = File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("README.md", options).unwrap();
            writer.write_all(b"readme").unwrap();
            writer.start_file("pagent.exe", options).unwrap();
            writer.write_all(payload).unwrap();
            writer.finish().unwrap();
        }
        let dest = dir.path().join("out.exe");
        extract_binary(&archive_path, ArchiveKind::Zip, "pagent.exe", &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload);
    }

    #[test]
    fn rejects_zip_without_binary() {
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("a.zip");
        {
            let file = File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("README.md", options).unwrap();
            writer.write_all(b"readme").unwrap();
            writer.finish().unwrap();
        }
        let dest = dir.path().join("out.exe");
        let err = extract_binary(&archive_path, ArchiveKind::Zip, "pagent.exe", &dest).unwrap_err();
        assert!(err.message.contains("缺少 pagent.exe"));
        assert!(!dest.exists());
    }

    #[test]
    fn extracts_binary_from_tar_gz() {
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("a.tar.gz");
        let payload = b"new unix binary contents";
        {
            let file = File::create(&archive_path).unwrap();
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "pagent", Cursor::new(payload))
                .unwrap();
            let mut readme_header = tar::Header::new_gnu();
            readme_header.set_size(6);
            readme_header.set_mode(0o644);
            readme_header.set_cksum();
            builder
                .append_data(&mut readme_header, "README.md", Cursor::new(b"readme"))
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let dest = dir.path().join("out");
        extract_binary(&archive_path, ArchiveKind::TarGz, "pagent", &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
    }

    #[test]
    fn swaps_exe_in_temp_dir_and_cleans_staged_file() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pagent.exe");
        let staged = dir.path().join("pagent.exe.new");
        fs::write(&exe, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        swap_exe(&exe, &staged).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert!(!staged.exists());
    }

    #[test]
    fn swap_failure_keeps_original_when_staged_missing() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pagent.exe");
        let staged = dir.path().join("missing");
        fs::write(&exe, b"old").unwrap();
        assert!(swap_exe(&exe, &staged).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"old");
    }

    #[test]
    fn cleanup_removes_old_backups_only() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("pagent.exe");
        fs::write(&exe, b"current").unwrap();
        let backup = dir.path().join("pagent.exe.old-123-abc-0");
        let other = dir.path().join("pagent.exe.new-000");
        fs::write(&backup, b"old").unwrap();
        fs::write(&other, b"staged").unwrap();
        cleanup_backups_for(&exe);
        assert!(!backup.exists());
        assert!(other.exists());
        assert!(exe.exists());
    }

    #[test]
    fn sha256_hex_is_lowercase_64_chars() {
        assert_eq!(sha256_of(b"abc").len(), 64);
        assert!(sha256_of(b"abc").chars().all(|c| c.is_ascii_hexdigit()));
    }
}
