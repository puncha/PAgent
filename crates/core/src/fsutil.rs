use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{AppError, Result};
use crate::timeutil::system_time_to_millis;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Write bytes atomically: temp file in the same directory, fsync, rename.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::other(format!("目标路径没有父目录：{}", path.display())))?;
    fs::create_dir_all(parent)?;
    let mut last_err = None;
    let mut tmp_path = None;
    for _ in 0..8 {
        let candidate = parent.join(format!(
            ".pagent-tmp-{}-{:016x}",
            std::process::id(),
            rand::random::<u64>()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                tmp_path = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_err = Some(e);
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
    let Some((tmp, mut file)) = tmp_path else {
        return Err(AppError::other(format!(
            "无法创建临时文件：{}",
            last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "重试次数耗尽".into())
        )));
    };
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = result {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(AppError::other(format!(
            "无法替换目标文件 {}：{err}",
            path.display()
        )));
    }
    Ok(())
}

/// Relative vault path using `/` separators.
pub fn rel_from_abs(vault: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(vault).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => parts.push(part.to_string_lossy().to_string()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

pub fn abs_from_rel(vault: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(vault.to_path_buf(), |acc, part| acc.join(part))
}

pub fn file_mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified().map(system_time_to_millis).unwrap_or(0)
}
