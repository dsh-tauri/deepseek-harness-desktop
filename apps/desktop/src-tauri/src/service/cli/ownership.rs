//! 本机命令集成的资源所有权记录：只删除 DSH 创建且内容仍一致的 shim，
//! 只撤销有所有权记录的 PATH 条目，并报告无法确认的差异。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static OWNERSHIP_LOCK: Mutex<()> = Mutex::new(());

pub(crate) const OWNERSHIP_FILE_NAME: &str = ".dsh-ownership.json";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OwnershipFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub bin_dir: String,
    #[serde(default)]
    pub path_registered: bool,
    #[serde(default)]
    pub path_entry: Option<String>,
    #[serde(default)]
    pub shims: BTreeMap<String, ShimRecord>,
    #[serde(default)]
    pub last_applied_at: Option<String>,
    #[serde(default)]
    pub diffs: Vec<String>,
    #[serde(default)]
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShimRecord {
    pub sha256: String,
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct OwnershipStatus {
    pub modified: bool,
    pub managed_commands: Vec<String>,
    pub last_applied_at: Option<String>,
    pub diffs: Vec<String>,
    pub path_owned: bool,
}

pub fn ownership_path(bin_dir: &Path) -> PathBuf {
    bin_dir.join(OWNERSHIP_FILE_NAME)
}

pub fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn read_ownership(bin_dir: &Path) -> OwnershipFile {
    let path = ownership_path(bin_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return OwnershipFile::default();
    };
    match serde_json::from_str::<OwnershipFile>(&raw) {
        Ok(mut file) => {
            if file.version == 0 {
                file.version = 1;
            }
            file
        }
        Err(error) => {
            log::warn!(
                "CLI_OWNERSHIP_INVALID: {}: {error}; starting a fresh ownership record",
                path.display()
            );
            OwnershipFile::default()
        }
    }
}

pub fn write_ownership(bin_dir: &Path, file: &OwnershipFile) -> Result<(), String> {
    fs::create_dir_all(bin_dir)
        .map_err(|error| format!("CLI_OWNERSHIP_MKDIR_FAILED: {error}"))?;
    let path = ownership_path(bin_dir);
    let body = serde_json::to_string_pretty(file)
        .map_err(|error| format!("CLI_OWNERSHIP_SERIALIZE_FAILED: {error}"))?;
    let stamp = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    let temp = bin_dir.join(format!(".dsh-ownership-{}-{stamp}.tmp", std::process::id()));
    fs::write(&temp, body)
        .map_err(|error| format!("CLI_OWNERSHIP_WRITE_FAILED: {error}"))?;
    if let Err(first_error) = fs::rename(&temp, &path) {
        if !path.exists() {
            let _ = fs::remove_file(&temp);
            return Err(format!("CLI_OWNERSHIP_WRITE_FAILED: {first_error}"));
        }
        let backup = bin_dir.join(format!(
            ".dsh-ownership-{}-{stamp}.bak",
            std::process::id()
        ));
        fs::rename(&path, &backup)
            .map_err(|error| {
                let _ = fs::remove_file(&temp);
                format!("CLI_OWNERSHIP_REPLACE_FAILED: {error}")
            })?;
        if let Err(error) = fs::rename(&temp, &path) {
            let _ = fs::rename(&backup, &path);
            let _ = fs::remove_file(&temp);
            return Err(format!("CLI_OWNERSHIP_WRITE_FAILED: {error}"));
        }
        let _ = fs::remove_file(&backup);
    }
    Ok(())
}

/// 在进程级互斥下完成所有权文件的完整读取、修改和原子写回，
/// 避免并发的状态刷新与设置变更用旧快照覆盖新记录。
pub fn update_ownership<R>(
    bin_dir: &Path,
    update: impl FnOnce(&mut OwnershipFile) -> R,
) -> Result<R, String> {
    let _guard = OWNERSHIP_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut file = read_ownership(bin_dir);
    let result = update(&mut file);
    write_ownership(bin_dir, &file)?;
    Ok(result)
}

pub fn record_shim(
    bin_dir: &Path,
    name: &str,
    tool: &str,
    target: Option<&Path>,
    content: &[u8],
) -> Result<(), String> {
    let now = now_rfc3339();
    update_ownership(bin_dir, |file| {
        file.version = 1;
        file.bin_dir = bin_dir.to_string_lossy().into_owned();
        file.last_applied_at = Some(now.clone());
        file.revoked = false;
        file.shims.insert(
            name.to_string(),
            ShimRecord {
                sha256: sha256_hex(content),
                tool: tool.to_string(),
                target: target.map(|path| path.to_string_lossy().into_owned()),
                updated_at: now,
            },
        );
    })
}

pub fn clear_shim_record(bin_dir: &Path, name: &str) -> Result<(), String> {
    update_ownership(bin_dir, |file| {
        if file.shims.remove(name).is_some() {
            file.last_applied_at = Some(now_rfc3339());
        }
    })
}

pub fn mark_path_registration(
    bin_dir: &Path,
    entry: Option<&str>,
    registered: bool,
) -> Result<(), String> {
    update_ownership(bin_dir, |file| {
        file.version = 1;
        file.bin_dir = bin_dir.to_string_lossy().into_owned();
        file.path_registered = registered;
        file.path_entry = entry.map(str::to_string);
        file.last_applied_at = Some(now_rfc3339());
        if registered {
            file.revoked = false;
        }
    })
}

pub fn record_diff(bin_dir: &Path, diff: String) {
    if let Err(error) = update_ownership(bin_dir, |file| {
        if !file.diffs.contains(&diff) {
            file.diffs.push(diff);
        }
    }) {
        log::warn!("failed to record CLI ownership diff: {error}");
    }
}

pub fn clear_diffs(bin_dir: &Path) {
    if let Err(error) = update_ownership(bin_dir, |file| {
        file.diffs.clear();
    }) {
        log::warn!("failed to clear CLI ownership diffs: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{read_ownership, record_diff};

    #[test]
    fn concurrent_diff_updates_do_not_lose_records() {
        let dir = std::env::temp_dir().join(format!(
            "dsh-ownership-concurrent-{}-{}",
            std::process::id(),
            time::OffsetDateTime::now_utc().unix_timestamp_nanos()
        ));
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let handles: Vec<_> = (0..4)
            .map(|index| {
                let bin_dir = bin_dir.clone();
                std::thread::spawn(move || record_diff(&bin_dir, format!("diff-{index}")))
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let ownership = read_ownership(&bin_dir);
        assert_eq!(ownership.diffs.len(), 4);
        assert!(ownership.diffs.contains(&"diff-0".to_string()));
        assert!(ownership.diffs.contains(&"diff-3".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
