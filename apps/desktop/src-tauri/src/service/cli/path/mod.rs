//! 用户 PATH 注册与路径计算：bin 目录定位、Windows 注册表读写与
//! `WM_SETTINGCHANGE` 广播、Unix shell rc 幂等块更新（备份 + 失败回滚），以及
//! 用户 pnpm 探测。
//!
//! 模块划分：
//! - [`node`]：本机 Node 运行时探测（版本兼容且非 Electron，排除本应用 shim）
//! - [`pnpm`]：用户 pnpm 探测（PATH + mise/Windows 标准目录，排除本应用 shim）
//! - [`registry`]：Windows 注册表辅助（仅 Windows）
//! - [`rc`]：Unix shell rc 幂等块注入/移除（仅 Unix）

use crate::{AppHandle};
#[cfg(not(windows))]
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{ Manager};

#[cfg(windows)]
use super::shim::SHIM_CMD_NAME;
#[cfg(unix)]
use super::shim::SHIM_SH_NAME;
#[cfg(windows)]
use crate::config::CLI_ROOT_DEV_DIR_NAME;

#[cfg(not(windows))]
use rc::{has_complete_rc_block, inject_shell_rc, strip_shell_rc, RC_FILES, RC_MARK_END, RC_MARK_START};
#[cfg(windows)]
use registry::{path_contains_token, read_user_path, remove_path_token, write_user_path};

#[cfg(windows)]
mod node;
mod pnpm;
mod rc;
#[cfg(windows)]
mod registry;

#[cfg(windows)]
pub(crate) use node::find_user_node;
#[cfg(windows)]
pub(crate) use pnpm::find_user_pnpm_executable;
#[cfg(windows)]
pub(crate) use registry::{
    delete_user_env, expand_env, notify_environment_change, read_user_env, write_user_env,
};
// 数据目录（issue #871）在 Unix 上复用 rc 的「标记块 + 备份写回」原语，
// 免得再抄一份 rc 文件读写实现。rc 模块本身是私有的，跨模块用要在这里再导出。
pub use pnpm::{find_user_pnpm, pnpm_env_value};
#[cfg(unix)]
pub(crate) use rc::{strip_rc_block, upsert_rc_block, write_rc_with_backup};

/// Windows 下 shim 根目录名（`%LOCALAPPDATA%\<此目录>\bin`）
#[cfg_attr(not(windows), allow(dead_code))] // 仅 Windows 的 bin 目录计算使用
const CLI_ROOT_DIR_NAME: &str = "deepseek-harness";

/// Unix 下 shim 所在目录（XDG 约定）
#[cfg(unix)]
const UNIX_BIN_DIR: &str = ".local/bin";

// ---------------------------------------------------------------------------
// 路径计算
// ---------------------------------------------------------------------------

/// bin 目录：
/// - Windows：`%LOCALAPPDATA%\deepseek-harness\bin`（用户级、不随应用数据目录变动）
/// - Unix：`~/.local/bin`（XDG 约定，通常已在 PATH 中）
pub fn get_bin_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    #[cfg(windows)]
    {
        let local_data_dir = std::env::var_os("LOCALAPPDATA")
            .is_none()
            .then(|| app_handle.path().local_data_dir().ok())
            .flatten();
        get_bin_dir_from(local_data_dir.as_deref(), None)
    }
    #[cfg(not(windows))]
    {
        get_bin_dir_from(None, app_handle.path().home_dir().ok().as_deref())
    }
}

pub(crate) fn get_bin_dir_from(
    _local_data_dir: Option<&Path>,
    _home_dir: Option<&Path>,
) -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                _local_data_dir
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .unwrap_or_else(std::env::temp_dir)
            .join(if cfg!(debug_assertions) {
                CLI_ROOT_DEV_DIR_NAME
            } else {
                CLI_ROOT_DIR_NAME
            })
            .join("bin")
    }
    #[cfg(not(windows))]
    {
        let home = _home_dir.unwrap_or_else(|| Path::new("."));
        if cfg!(debug_assertions) {
            home.join(".local/bin/dev")
        } else {
            home.join(UNIX_BIN_DIR)
        }
    }
}

/// 主 shim 文件路径（状态展示用）
pub fn get_shim_path<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    let bin_dir = get_bin_dir(app_handle);
    #[cfg(windows)]
    {
        bin_dir.join(SHIM_CMD_NAME)
    }
    #[cfg(not(windows))]
    {
        bin_dir.join(SHIM_SH_NAME)
    }
}

/// 当前用户 PATH 中是否已包含 bin 目录（Windows 以注册表为准，
/// 因为进程内 PATH 在广播 WM_SETTINGCHANGE 后不会自动更新）
pub fn path_registered<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> bool {
    #[cfg(windows)]
    {
        let bin_dir = get_bin_dir(app_handle);
        let Some(bin_str) = bin_dir.to_str() else {
            return false;
        };
        read_user_path()
            .map(|value| path_contains_token(&value, bin_str))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let bin_dir = get_bin_dir(app_handle);
        // 1. 当前进程 PATH 已包含（新终端直接可用）
        if std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .any(|p| p == bin_dir)
        {
            return true;
        }
        // 2. rc 文件中已注入标记块（重启 shell 后可用）
        let home = app_handle
            .path()
            .home_dir()
            .unwrap_or_else(|_| PathBuf::from("."));
        RC_FILES.iter().any(|name| {
            fs::read_to_string(home.join(name))
                .map(|content| content.contains(RC_MARK_START))
                .unwrap_or(false)
        })
    }
}

// ---------------------------------------------------------------------------
// PATH 注册 / 注销（Windows：注册表 + WM_SETTINGCHANGE；Unix：shell rc）
// ---------------------------------------------------------------------------

/// 注册 bin 目录到用户 PATH（幂等）
pub fn register_path(app_handle: &AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        let bin_dir = get_bin_dir(app_handle);
        if path_registered(app_handle) {
            return Ok(());
        }
        let bin_str = bin_dir
            .to_str()
            .ok_or_else(|| "PATH_BIN_DIR_NOT_UTF8: bin dir is not valid UTF-8".to_string())?;
        // 注册表读取失败（None）时中止，绝不把失败当成空 PATH 写回（那会清空
        // 用户 PATH 其它条目）；`Path` 值缺失（ERROR_FILE_NOT_FOUND）返回的
        // Some("") 才按空串处理。
        let current = read_user_path()
            .ok_or_else(|| "PATH_REG_READ_FAILED: failed to read user PATH".to_string())?;
        let ownership = super::ownership::read_ownership(&bin_dir);
        let mut current = current;
        if let Some(previous) = ownership.path_entry.as_deref()
            && previous != bin_str
            && path_contains_token(&current, previous)
        {
            current = remove_path_token(&current, previous);
        }
        let new_value = if current.trim().is_empty() {
            bin_str.to_string()
        } else {
            format!("{};{}", current.trim_end_matches(';'), bin_str)
        };
        write_user_path(&new_value)?;
        notify_environment_change();
        super::ownership::mark_path_registration(&bin_dir, Some(bin_str), true)?;
        log::info!("Registered dsh bin dir in user PATH: {bin_str}");
    }
    #[cfg(not(windows))]
    {
        let bin_dir = get_bin_dir(app_handle);
        let ownership = super::ownership::read_ownership(&bin_dir);
        if !ownership.path_registered && rc_complete_markers_present(app_handle) {
            log::warn!(
                "shell profile already contains a DSH PATH block without an ownership record; leaving it unclaimed"
            );
            super::ownership::record_diff(
                &bin_dir,
                "shell profile already contains a DSH PATH block without a DSH ownership record; not claimed automatically".to_string(),
            );
            return Ok(());
        }
        if inject_shell_rc(app_handle)? {
            super::ownership::mark_path_registration(&bin_dir, None, true)?;
        } else {
            log::warn!("no shell rc file was updated; keeping PATH ownership unclaimed");
        }
    }
    Ok(())
}

/// 从用户 PATH 中移除 bin 目录（幂等）
pub fn unregister_path(app_handle: &AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        let bin_dir = get_bin_dir(app_handle);
        let Some(bin_str) = bin_dir.to_str() else {
            return Ok(());
        };
        let ownership = super::ownership::read_ownership(&bin_dir);
        if !ownership.path_registered {
            if path_registered(app_handle) {
                log::warn!(
                    "user PATH contains DSH bin dir without an ownership record; leaving it untouched"
                );
            }
            return Ok(());
        }
        if let Some(current) = read_user_path() {
            let mut new_value = current.clone();
            let mut changed = false;
            if path_contains_token(&new_value, bin_str) {
                new_value = remove_path_token(&new_value, bin_str);
                changed = true;
            }
            if let Some(previous) = ownership.path_entry.as_deref()
                && previous != bin_str
                && path_contains_token(&new_value, previous)
            {
                new_value = remove_path_token(&new_value, previous);
                changed = true;
            }
            if !changed {
                let _ = super::ownership::mark_path_registration(&bin_dir, None, false);
                return Ok(());
            }
            write_user_path(&new_value)?;
            notify_environment_change();
            super::ownership::mark_path_registration(&bin_dir, None, false)?;
            log::info!("Removed dsh bin dir from user PATH");
        }
    }
    #[cfg(not(windows))]
    {
        let bin_dir = get_bin_dir(app_handle);
        let ownership = super::ownership::read_ownership(&bin_dir);
        if ownership.path_registered {
            let incomplete_files = strip_shell_rc(app_handle)?;
            if incomplete_files.is_empty() {
                super::ownership::mark_path_registration(&bin_dir, None, false)?;
            } else {
                log::warn!(
                    "partial shell rc cleanup left incomplete marker blocks; preserving PATH ownership state"
                );
            }
        } else if rc_markers_present(app_handle) {
            log::warn!(
                "shell profile contains a DSH PATH block without an ownership record; leaving it untouched"
            );
            super::ownership::record_diff(
                &bin_dir,
                "shell profile contains a DSH PATH block without a DSH ownership record; not removed automatically".to_string(),
            );
        }
    }
    Ok(())
}

/// Unix shell rc 里是否存在 DSH 写入的 PATH 导出标记块。
#[cfg(not(windows))]
fn rc_markers_present<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> bool {
    let home = app_handle
        .path()
        .home_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    RC_FILES.iter().any(|name| {
        fs::read_to_string(home.join(name))
            .map(|content| content.contains(RC_MARK_START))
            .unwrap_or(false)
    })
}

#[cfg(not(windows))]
fn rc_complete_markers_present<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> bool {
    let home = app_handle
        .path()
        .home_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    RC_FILES.iter().any(|name| {
        fs::read_to_string(home.join(name))
            .map(|content| has_complete_rc_block(&content, RC_MARK_START, RC_MARK_END))
            .unwrap_or(false)
    })
}

/// 当前用户 PATH 中是否存在没有所有权记录的 DSH bin 目录条目（迁移差异）。
pub fn unowned_path_diff<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> Option<String> {
    if crate::config::is_e2e_run() {
        return None;
    }
    let bin_dir = get_bin_dir(app_handle);
    let ownership = super::ownership::read_ownership(&bin_dir);
    if ownership.path_registered {
        return None;
    }
    #[cfg(windows)]
    {
        let bin_str = bin_dir.to_str()?;
        let present = read_user_path()
            .map(|value| path_contains_token(&value, bin_str))
            .unwrap_or(false);
        present.then(|| {
            format!(
                "PATH contains {} without a DSH ownership record; not removed automatically",
                bin_dir.display()
            )
        })
    }
    #[cfg(not(windows))]
    {
        let marker_present = rc_markers_present(app_handle);
        marker_present.then(|| {
            format!(
                "shell profile contains a DSH PATH block for {} without an ownership record; not removed automatically",
                bin_dir.display()
            )
        })
    }
}

/// 扫描用户持久 PATH 中无法确认归属的 DSH 条目（含路径变化的旧目录），只报告不删除。
pub fn unowned_path_diffs<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> Vec<String> {
    if crate::config::is_e2e_run() {
        return Vec::new();
    }
    let mut diffs = Vec::new();
    if let Some(diff) = unowned_path_diff(app_handle) {
        diffs.push(diff);
    }
    #[cfg(windows)]
    {
        let bin_dir = get_bin_dir(app_handle);
        let Some(current) = bin_dir.to_str() else {
            return diffs;
        };
        let current_norm = current.trim_end_matches('\\').to_lowercase();
        let mut known_dirs = vec![current_norm.clone()];
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            for name in [CLI_ROOT_DIR_NAME, crate::config::CLI_ROOT_DEV_DIR_NAME] {
                known_dirs.push(
                    local
                        .join(name)
                        .join("bin")
                        .to_string_lossy()
                        .trim_end_matches('\\')
                        .to_lowercase(),
                );
            }
        }
        if let Some(value) = read_user_path() {
            for token in expand_env(&value).split(';') {
                let normalized = token.trim_end_matches('\\').to_lowercase();
                if normalized.is_empty()
                    || normalized == current_norm
                    || known_dirs.contains(&normalized)
                {
                    continue;
                }
                if normalized.ends_with("\\deepseek-harness\\bin")
                    || normalized.ends_with("\\dev-dsh\\bin")
                {
                    let diff = format!(
                        "PATH contains a different DSH bin directory ({}); not removed automatically",
                        token.trim()
                    );
                    if !diffs.contains(&diff) {
                        diffs.push(diff);
                    }
                }
            }
        }
    }
    diffs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bin_directory_preserves_platform_inputs_and_build_split() {
        #[cfg(windows)]
        {
            let local_data = Path::new("local").join("application");
            let root = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("local"));
            let name = if cfg!(debug_assertions) {
                CLI_ROOT_DEV_DIR_NAME
            } else {
                CLI_ROOT_DIR_NAME
            };
            assert_eq!(
                get_bin_dir_from(Some(&local_data), Some(Path::new("unused"))),
                root.join(name).join("bin")
            );
            let fallback = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            assert_eq!(
                get_bin_dir_from(None, None),
                fallback.join(name).join("bin")
            );
        }
        #[cfg(not(windows))]
        {
            let suffix = if cfg!(debug_assertions) {
                ".local/bin/dev"
            } else {
                ".local/bin"
            };
            assert_eq!(
                get_bin_dir_from(Some(Path::new("unused")), Some(Path::new("home"))),
                Path::new("home").join(suffix)
            );
            assert_eq!(get_bin_dir_from(None, None), Path::new(".").join(suffix));
        }
    }
}

#[cfg(test)]
mod test_util {
    use std::path::Path;

    pub(super) fn make_executable(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = std::fs::metadata(path).unwrap().permissions();
            permissions.set_mode(0o700);
            std::fs::set_permissions(path, permissions).unwrap();
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    pub(super) fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dsh-rc-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
