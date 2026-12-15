//! 本机命令集成的资源所有权记录：只删除 DSH 创建且内容仍一致的 shim，
//! 只撤销有所有权记录的 PATH 条目，并报告无法确认的差异。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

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
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, body)
        .map_err(|error| format!("CLI_OWNERSHIP_WRITE_FAILED: {error}"))?;
    if fs::rename(&temp, &path).is_err() {
        let _ = fs::remove_file(&path);
        fs::rename(&temp, &path)
            .map_err(|error| format!("CLI_OWNERSHIP_WRITE_FAILED: {error}"))?;
    }
    Ok(())
}

pub fn record_shim(
    bin_dir: &Path,
    name: &str,
    tool: &str,
    target: Option<&Path>,
    content: &[u8],
) -> Result<(), String> {
    let mut file = read_ownership(bin_dir);
    let now = now_rfc3339();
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
    write_ownership(bin_dir, &file)
}

pub fn clear_shim_record(bin_dir: &Path, name: &str) {
    let mut file = read_ownership(bin_dir);
    if file.shims.remove(name).is_some() {
        file.last_applied_at = Some(now_rfc3339());
        let _ = write_ownership(bin_dir, &file);
    }
}

pub fn mark_path_registration(bin_dir: &Path, entry: Option<&str>, registered: bool) {
    let mut file = read_ownership(bin_dir);
    file.version = 1;
    file.bin_dir = bin_dir.to_string_lossy().into_owned();
    file.path_registered = registered;
    file.path_entry = entry.map(str::to_string);
    file.last_applied_at = Some(now_rfc3339());
    if registered {
        file.revoked = false;
    }
    if let Err(error) = write_ownership(bin_dir, &file) {
        log::warn!("failed to persist CLI path ownership: {error}");
    }
}

pub fn record_diff(bin_dir: &Path, diff: String) {
    let mut file = read_ownership(bin_dir);
    if !file.diffs.contains(&diff) {
        file.diffs.push(diff);
        let _ = write_ownership(bin_dir, &file);
    }
}

pub fn clear_diffs(bin_dir: &Path) {
    let mut file = read_ownership(bin_dir);
    if !file.diffs.is_empty() {
        file.diffs.clear();
        let _ = write_ownership(bin_dir, &file);
    }
}
