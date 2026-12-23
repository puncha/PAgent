//! Local configuration and platform paths for PAgent.
//!
//! - Config: `%APPDATA%\pagent\config.toml` (Windows)
//! - Index cache: `%LOCALAPPDATA%\pagent\vaults\<id>\index.db` (Windows)

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{AppError, Result};
use crate::fsutil::atomic_write;

pub const DEFAULT_TASKS_DIR: &str = "Tasks";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub vault: PathBuf,
    pub tasks_dir: String,
}

impl Config {
    pub fn new(vault: impl Into<PathBuf>, tasks_dir: impl Into<String>) -> Self {
        Self {
            vault: vault.into(),
            tasks_dir: tasks_dir.into(),
        }
    }

    /// Resolve the per-user configuration directory (including the `pagent` leaf).
    pub fn config_dir() -> Result<PathBuf> {
        #[cfg(windows)]
        {
            if let Some(base) = std::env::var_os("APPDATA") {
                if !base.is_empty() {
                    return Ok(PathBuf::from(base).join("pagent"));
                }
            }
            if let Some(profile) = std::env::var_os("USERPROFILE") {
                return Ok(PathBuf::from(profile)
                    .join("AppData")
                    .join("Roaming")
                    .join("pagent"));
            }
            Err(AppError::other("无法确定配置目录：APPDATA 未设置"))
        }
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME")
                .ok_or_else(|| AppError::other("无法确定配置目录：HOME 未设置"))?;
            Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("pagent"))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if let Some(base) = std::env::var_os("XDG_CONFIG_HOME") {
                if !base.is_empty() {
                    return Ok(PathBuf::from(base).join("pagent"));
                }
            }
            let home = std::env::var_os("HOME")
                .ok_or_else(|| AppError::other("无法确定配置目录：HOME 未设置"))?;
            Ok(PathBuf::from(home).join(".config").join("pagent"))
        }
    }

    /// Resolve the per-user application cache directory (including the `pagent` leaf).
    pub fn cache_dir() -> Result<PathBuf> {
        #[cfg(windows)]
        {
            if let Some(base) = std::env::var_os("LOCALAPPDATA") {
                if !base.is_empty() {
                    return Ok(PathBuf::from(base).join("pagent"));
                }
            }
            if let Some(profile) = std::env::var_os("USERPROFILE") {
                return Ok(PathBuf::from(profile)
                    .join("AppData")
                    .join("Local")
                    .join("pagent"));
            }
            Err(AppError::other("无法确定缓存目录：LOCALAPPDATA 未设置"))
        }
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME")
                .ok_or_else(|| AppError::other("无法确定缓存目录：HOME 未设置"))?;
            Ok(PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("pagent"))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if let Some(base) = std::env::var_os("XDG_CACHE_HOME") {
                if !base.is_empty() {
                    return Ok(PathBuf::from(base).join("pagent"));
                }
            }
            let home = std::env::var_os("HOME")
                .ok_or_else(|| AppError::other("无法确定缓存目录：HOME 未设置"))?;
            Ok(PathBuf::from(home).join(".cache").join("pagent"))
        }
    }

    pub fn default_config_path() -> Result<PathBuf> {
        Ok(Self::config_dir()?.join("config.toml"))
    }

    pub fn load_default() -> Result<Option<Config>> {
        let path = Self::default_config_path()?;
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Result<Option<Config>> {
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(path)
            .map_err(|e| AppError::other(format!("无法读取配置文件 {}：{e}", path.display())))?;
        let mut config: Config = toml::from_str(&text)
            .map_err(|e| AppError::other(format!("配置文件无法解析 {}：{e}", path.display())))?;
        config.tasks_dir = sanitize_tasks_dir(&config.tasks_dir)?;
        Ok(Some(config))
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut clean = self.clone();
        clean.tasks_dir = sanitize_tasks_dir(&clean.tasks_dir)?;
        let text = toml::to_string_pretty(&clean)
            .map_err(|e| AppError::other(format!("无法序列化配置：{e}")))?;
        let header = "# PAgent 配置文件\n";
        atomic_write(path, format!("{header}{text}").as_bytes())
            .map_err(|e| AppError::other(format!("无法写入配置文件 {}：{e}", path.display())))?;
        Ok(())
    }

    /// Index directory for this vault under the default cache root.
    pub fn index_dir(&self) -> Result<PathBuf> {
        let (_, id) = vault_identity(&self.vault)?;
        Ok(Self::cache_dir()?.join("vaults").join(id))
    }
}

/// Validate and normalize `tasks_dir` to forward-slash-separated relative components.
pub fn sanitize_tasks_dir(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("tasks_dir 不能为空"));
    }
    let unified = trimmed.replace('\\', "/");
    let path = Path::new(&unified);
    let bytes = unified.as_bytes();
    let has_windows_drive_prefix =
        bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if path.is_absolute() || has_windows_drive_prefix {
        return Err(AppError::validation("tasks_dir 必须是 vault 内的相对路径"));
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let part = part
                    .to_str()
                    .ok_or_else(|| AppError::validation("tasks_dir 包含非法字符"))?;
                if part.is_empty() {
                    return Err(AppError::validation("tasks_dir 不能包含空路径段"));
                }
                // The scanner skips dot-prefixed files and directories; allow them
                // here would silently orphan every task written under tasks_dir.
                if part.starts_with('.') {
                    return Err(AppError::validation("tasks_dir 不能包含以 . 开头的路径段"));
                }
                parts.push(part.to_string());
            }
            Component::CurDir => {}
            _ => return Err(AppError::validation("tasks_dir 不能包含 ..、根目录或盘符")),
        }
    }
    if parts.is_empty() {
        return Err(AppError::validation("tasks_dir 不能为空"));
    }
    Ok(parts.join("/"))
}

/// Normalize a canonical path before hashing it into a vault identity.
/// Only case-insensitive platforms fold case; folding case on a case-sensitive
/// filesystem would collapse distinct vaults into one index and write lock.
#[cfg(any(windows, target_os = "macos"))]
fn normalize_identity_path(path: &str) -> String {
    path.to_lowercase()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn normalize_identity_path(path: &str) -> String {
    path.to_string()
}

/// Canonicalize a vault path and compute its stable 16-hex-character identity.
///
/// Identity = first 16 hex chars of SHA-256 over the canonical path with any
/// leading `\\?\` stripped (and lowercased on case-insensitive platforms).
pub fn vault_identity(vault: &Path) -> Result<(PathBuf, String)> {
    let canonical = fs::canonicalize(vault).map_err(|e| {
        AppError::not_found(format!(
            "vault 目录不存在或无法访问：{}（{e}）",
            vault.display()
        ))
    })?;
    if !canonical.is_dir() {
        return Err(AppError::validation(format!(
            "vault 不是目录：{}",
            vault.display()
        )));
    }
    let raw = canonical.to_string_lossy().to_string();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let normalized = normalize_identity_path(stripped);
    let digest = Sha256::digest(normalized.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Ok((canonical, hex[..16].to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn tasks_dir_sanitizing() {
        assert_eq!(sanitize_tasks_dir("Tasks").unwrap(), "Tasks");
        assert_eq!(sanitize_tasks_dir(" Tasks\\Sub ").unwrap(), "Tasks/Sub");
        assert_eq!(sanitize_tasks_dir("./Tasks").unwrap(), "Tasks");
        assert!(sanitize_tasks_dir("").is_err());
        assert!(sanitize_tasks_dir("../outside").is_err());
        assert!(sanitize_tasks_dir("C:\\abs").is_err());
        assert!(sanitize_tasks_dir("C:relative").is_err());
        assert!(sanitize_tasks_dir("/abs").is_err());
        assert!(sanitize_tasks_dir(".pagent/tasks").is_err());
        assert!(sanitize_tasks_dir("Tasks/.hidden").is_err());
        assert!(sanitize_tasks_dir(".").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn vault_identity_is_stable_and_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Vault");
        fs::create_dir_all(&sub).unwrap();
        let (_, a) = vault_identity(&sub).unwrap();
        let (_, b) = vault_identity(&dir.path().join("VAULT")).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        let (_, c) = vault_identity(&dir.path().join(".").join("Vault")).unwrap();
        assert_eq!(a, c);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn vault_identity_distinguishes_case_on_case_sensitive_fs() {
        let dir = tempfile::tempdir().unwrap();
        let upper = dir.path().join("Vault");
        let lower = dir.path().join("vault");
        fs::create_dir_all(&upper).unwrap();
        fs::create_dir_all(&lower).unwrap();
        let (_, a) = vault_identity(&upper).unwrap();
        let (_, b) = vault_identity(&lower).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn config_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let cfg = Config::new(dir.path().join("vault"), "Tasks");
        cfg.save_to(&path).unwrap();
        let loaded = Config::load_from(&path).unwrap().unwrap();
        assert_eq!(loaded.vault, cfg.vault);
        assert_eq!(loaded.tasks_dir, "Tasks");
        assert!(Config::load_from(&dir.path().join("missing.toml"))
            .unwrap()
            .is_none());
        fs::write(&path, "vault = [broken").unwrap();
        assert!(Config::load_from(&path).is_err());
    }
}
