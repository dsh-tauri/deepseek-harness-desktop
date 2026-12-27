//! shim 落盘：生成标记识别、悬空符号链接处理、用户文件保留、按外部解析方的
//! 代码页编码（cmd 用系统代码页、ps1 用带 BOM 的 UTF-8）与写入编排。

use crate::AppHandle;
use crate::config;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::Runtime;

#[cfg(windows)]
use super::SHIM_PS1_NAME;
#[cfg(not(windows))]
#[allow(unused_imports)] // debug 构建 dsh shim 不写入；测试仍引用
use super::build::{build_node_sh_shim, build_sh_shim};
#[allow(unused_imports)] // 构建函数在 debug 构建/异平台下由 cfg 裁剪，测试仍引用
use super::build::{
    ShimPaths, build_cmd_shim, build_node_cmd_shim, build_npm_cmd_shim,
    build_npx_cmd_shim, build_pnpm_cmd_shim, build_pnpm_ps1_shim, build_pnpm_sh_shim,
    build_ps1_shim,
};
#[cfg(windows)]
use super::build::{build_console_preload, build_npm_ps1_shim, build_npx_ps1_shim};
#[cfg(windows)]
use super::{
    CONSOLE_PRELOAD_NAME, NODE_SHIM_CMD_NAME, NPM_SHIM_CMD_NAME, NPM_SHIM_PS1_NAME,
    NPX_SHIM_CMD_NAME, NPX_SHIM_PS1_NAME, PNPM_SHIM_CMD_NAME, PNPM_SHIM_PS1_NAME, SHIM_CMD_NAME,
};
#[cfg(not(windows))]
use super::{NODE_SHIM_SH_NAME, PNPM_SHIM_SH_NAME, SHIM_SH_NAME};

/// 生成的 shim 自带的可识别标记（首行注释）。用于区分"本应用生成的 shim"
/// 与"用户自行放置的同名文件"。读文件只读该标记行，避免误删用户自有文件。
const GENERATED_MARKER: &str = "DeepSeek Harness Desktop - ";

/// 目标路径已存在且不是本应用生成的 shim（即用户手动放置的 `dsh`/`pnpm`）。
///
/// 此时绝不覆盖，保留用户文件，避免"安装后清空了之前手动安装的工具"。
fn is_foreign_file(path: &Path) -> bool {
    !is_generated_shim(path)
}

/// 路径是否为悬空符号链接（链接本身存在，但指向的目标不存在）。
///
/// 官方 dsh 安装器会在 `~/.local/bin/dsh -> ~/.dsh/source/current/bin/dsh` 留下
/// 符号链接；当 `current` 指向的目录被移动/删除后链接即悬空。此时
/// `Path::exists()` 跟随链接返回 `false`，但直接 `fs::write` 会沿链接打开目标
/// 并在其父目录缺失时报 `No such file or directory (os error 2)`——必须先把
/// 已失效的链接本身移除，才能按"文件不存在"正常写入。
fn is_dangling_symlink(path: &Path) -> bool {
    match path.symlink_metadata() {
        Ok(meta) => meta.file_type().is_symlink() && !path.exists(),
        Err(_) => false,
    }
}

/// 判断路径是否为本应用生成的 shim（生成标记出现在文件头部固定位置）。
///
/// 用于在本地 dsh 探测中区分"本应用 shim"与"用户自行放置的同名文件"：
/// 前者应被排除（它转发到捆绑 dsh，不构成用户本地核心），后者应被识别。
///
/// 标记只在前两行匹配：所有生成的 shim 都在头部第一行（cmd 是 @echo off
/// 后的第二行）写 #/rem DeepSeek Harness Desktop - ...；用户文件即使正文
/// 提到同样的短语（如 README 引用）也不应被误判为本应用 shim。
pub fn is_generated_shim(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes)
            .lines()
            .take(2)
            .any(|line| line.contains(GENERATED_MARKER)),
        Err(_) => false,
    }
}

/// shim 落盘编码。
///
/// cmd.exe 按控制台代码页（中文 Windows 为 936）读取 `.cmd`，PowerShell 5.1 只认
/// 带 BOM 的 UTF-8 `.ps1`。此前一律写 UTF-8：一旦烘焙进内容的绝对路径含非 ASCII
/// （用户名 `小蔡`、含中文的安装目录），`if exist "%PNPM_BIN%"` 判定就落空，shim
/// 走 `:no_pnpm` 以退出码 1 结束，`dsh plugin add` 随之失败并让 Harness 启动停在
/// `INTERNAL_PLUGIN_INSTALL_FAILED: PREINSTALL_FAILED`（重试走同一条 preinstall，
/// 因此永远无法恢复）。纯 ASCII 内容保持原字节，行为完全不变。
fn encode_shim(target: &Path, content: &str) -> Vec<u8> {
    #[cfg(not(windows))]
    let _ = target;
    if content.is_ascii() {
        return content.as_bytes().to_vec();
    }
    #[cfg(windows)]
    match target.extension().and_then(|ext| ext.to_str()) {
        Some("cmd") | Some("bat") => {
            if let Some(bytes) =
                crate::utils::encode_multibyte(content, crate::utils::console_code_page())
            {
                return bytes;
            }
            log::warn!(
                "Shim {target:?} contains characters the console code page cannot represent; \
                 falling back to utf-8, its baked paths will not resolve"
            );
        }
        Some("ps1") => {
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(content.as_bytes());
            return bytes;
        }
        _ => {}
    }
    content.as_bytes().to_vec()
}

/// 写入单个 shim 文件，处理目标已存在时的三种情形：
///
/// 1. 悬空符号链接（用户/官方安装器残留、目标已失效）→ 移除链接后正常写入；
/// 2. 已存在且非本应用生成（用户手动放置的 `dsh`/`pnpm`）→ 跳过，保留用户文件；
/// 3. 其余（不存在，或本应用生成的 shim）→ 直接写入/覆盖。
///
/// 返回是否真的落盘：保留用户文件时为 false，调用方据此决定是否依赖该文件
/// （如隐藏控制台预载）。
fn write_shim_file(target: &Path, content: &str) -> Result<bool, String> {
    if is_dangling_symlink(target) {
        log::warn!(
            "Removing dangling symlink {:?} before writing shim (its target is gone)",
            target
        );
        fs::remove_file(target).map_err(|e| {
            format!(
                "SHIM_REMOVE_LINK_FAILED: remove dangling symlink {} failed: {e}",
                target.display()
            )
        })?;
    }
    if target.exists() && is_foreign_file(target) {
        log::warn!(
            "Skipping shim write to {:?}: an existing user file is preserved",
            target
        );
        return Ok(false);
    }
    let bytes = encode_shim(target, content);
    write_shim_file_atomic(target, &bytes)?;
    Ok(true)
}

static SHIM_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn shim_temp_path(target: &Path) -> PathBuf {
    let sequence = SHIM_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "shim".to_string());
    target.with_file_name(format!(
        ".{name}.{}.{sequence}.{nanos}.tmp",
        std::process::id()
    ))
}

fn write_shim_file_atomic_with(
    target: &Path,
    write_temp: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let temp = shim_temp_path(target);
    let result = write_temp(&temp).and_then(|()| replace_shim_file(&temp, target));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write_shim_file_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    write_shim_file_atomic_with(target, |temp| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })
    .map_err(|e| format!("SHIM_WRITE_FAILED: write {} failed: {e}", target.display()))
}

#[cfg(not(windows))]
fn replace_shim_file(temp: &Path, target: &Path) -> std::io::Result<()> {
    fs::rename(temp, target)
}

#[cfg(windows)]
fn replace_shim_file(temp: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }
    let temp = wide(temp);
    let target = wide(target);
    let moved = unsafe {
        MoveFileExW(
            temp.as_ptr(),
            target.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn remove_owned_shim(bin_dir: &Path, name: &str) -> Result<bool, String> {
    let target = bin_dir.join(name);
    if is_dangling_symlink(&target) {
        let ownership = super::super::ownership::read_ownership(bin_dir);
        if !ownership.shims.contains_key(name) {
            super::super::ownership::record_diff(
                bin_dir,
                format!(
                    "{} is a dangling symlink without a DSH ownership record; left untouched",
                    target.display()
                ),
            );
            return Ok(false);
        }
        fs::remove_file(&target).map_err(|e| {
            format!(
                "SHIM_REMOVE_FAILED: remove dangling symlink {} failed: {e}",
                target.display()
            )
        })?;
        super::super::ownership::clear_shim_record(bin_dir, name)?;
        return Ok(true);
    }
    if !target.is_file() || is_foreign_file(&target) {
        return Ok(false);
    }
    if !is_generated_shim(&target) {
        return Ok(false);
    }
    let ownership = super::super::ownership::read_ownership(bin_dir);
    if let Some(record) = ownership.shims.get(name)
        && let Ok(bytes) = fs::read(&target)
        && super::super::ownership::sha256_hex(&bytes) != record.sha256
    {
        super::super::ownership::record_diff(
            bin_dir,
            format!(
                "{} was modified after DSH created it; left untouched",
                target.display()
            ),
        );
        return Ok(false);
    }
    fs::remove_file(&target)
        .map_err(|e| format!("SHIM_REMOVE_FAILED: remove {} failed: {e}", target.display()))?;
    super::super::ownership::clear_shim_record(bin_dir, name)?;
    Ok(true)
}

/// 写入 shim 并提交 ownership 记录：写入前核对已登记哈希以保留真实用户修改；
/// ownership 提交失败时把文件恢复为写入前的字节，避免残留半提交内容。
fn write_registered_shim(
    bin_dir: &Path,
    target: &Path,
    content: &str,
    name: &str,
    tool: &str,
    recorded_target: Option<&Path>,
) -> Result<bool, String> {
    if is_dangling_symlink(target) {
        let ownership = super::super::ownership::read_ownership(bin_dir);
        if !ownership.shims.contains_key(name) {
            super::super::ownership::record_diff(
                bin_dir,
                format!(
                    "{} is a dangling symlink without a DSH ownership record; left untouched",
                    target.display()
                ),
            );
            return Ok(false);
        }
    }
    if target.exists() && is_foreign_file(target) {
        super::super::ownership::record_diff(
            bin_dir,
            format!(
                "{} is owned by another program; DSH did not overwrite it",
                target.display()
            ),
        );
        return Ok(false);
    }
    if target.exists() {
        let ownership = super::super::ownership::read_ownership(bin_dir);
        if let Some(record) = ownership.shims.get(name)
            && let Ok(bytes) = fs::read(target)
            && super::super::ownership::sha256_hex(&bytes) != record.sha256
        {
            super::super::ownership::record_diff(
                bin_dir,
                format!(
                    "{} was modified after DSH created it; DSH did not overwrite it",
                    target.display()
                ),
            );
            return Ok(false);
        }
    }
    let previous = if target.is_file() && !is_dangling_symlink(target) {
        Some(
            fs::read(target)
                .map_err(|e| format!("SHIM_READ_FAILED: read {} failed: {e}", target.display()))?,
        )
    } else {
        None
    };
    match write_shim_file(target, content) {
        Ok(true) => {}
        Ok(false) => {
            super::super::ownership::record_diff(
                bin_dir,
                format!(
                    "{} is owned by another program; DSH did not overwrite it",
                    target.display()
                ),
            );
            return Ok(false);
        }
        Err(error) => return Err(error),
    }
    let bytes = encode_shim(target, content);
    if let Err(error) =
        super::super::ownership::record_shim(bin_dir, name, tool, recorded_target, &bytes)
    {
        restore_previous_shim(target, &previous);
        return Err(error);
    }
    Ok(true)
}

fn restore_previous_shim(target: &Path, previous: &Option<Vec<u8>>) {
    let restore = match previous {
        Some(previous) => fs::write(target, previous),
        None => match fs::remove_file(target) {
            Ok(()) => Ok(()),
            Err(remove_error) if remove_error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(remove_error) => Err(remove_error),
        },
    };
    if let Err(restore_error) = restore {
        log::error!(
            "failed to restore shim {} after write/ownership failure: {restore_error}",
            target.display()
        );
    }
}

/// 主 `dsh` shim 路径下是否保留了用户自行安装的同名文件（用于状态展示）。
pub fn user_dsh_preserved(bin_dir: &Path) -> bool {
    let path = {
        #[cfg(windows)]
        {
            bin_dir.join(SHIM_CMD_NAME)
        }
        #[cfg(not(windows))]
        {
            bin_dir.join(SHIM_SH_NAME)
        }
    };
    path.is_file() && is_foreign_file(&path)
}

/// shim 生成时烘焙的依赖路径：按依赖映射表解析，可能指向 AppData 之外的任意
/// 位置（如安装目录的 `resources/*` 捆绑副本）。
pub fn shim_paths<R: Runtime>(
    app_handle: &AppHandle<R>,
    bin_dir: &Path,
) -> Result<ShimPaths, String> {
    // 运行时只有一个：随包 Electron（Node 模式）。若取不到就整体失败——
    // 烘焙一个不存在的路径只会让 shim 在用户终端里静默失效。
    let node_bin = config::node_executable(app_handle)?;
    // issue #1530 / #1731：系统信任库开关只下发给认识它的运行时（不认识会让 node
    // 以 bad option 拒绝启动），并且只落在各 shim 自己 node 的 argv 上，不经
    // NODE_OPTIONS 泄漏给 pnpm 派生的 lifecycle 子进程。
    let system_ca = config::proxy::node_path_supports_system_ca(&node_bin);
    // 本机有版本兼容的原生 Node 时优先用它（issue #1739）：Electron 是 GUI 镜像、
    // 没有控制台，工具树不该落在它上面。
    #[cfg(windows)]
    let user_node = super::super::path::find_user_node(bin_dir);
    #[cfg(not(windows))]
    let user_node: Option<PathBuf> = {
        let _ = bin_dir;
        None
    };
    let toolchain = crate::service::toolchain::resolve(app_handle, None);
    let tool_node = toolchain
        .node
        .path
        .as_deref()
        .map(PathBuf::from)
        .filter(|path| path.is_file());
    let npm_cli = toolchain
        .npm
        .path
        .as_deref()
        .map(PathBuf::from)
        .filter(|path| path.is_file());
    let pnpm_cli = toolchain
        .pnpm
        .path
        .as_deref()
        .map(PathBuf::from)
        .filter(|path| path.is_file());
    let pnpm_native = toolchain.pnpm.native && pnpm_cli.is_some();
    let tool_node_electron = toolchain.node.source == crate::service::toolchain::ToolSource::Bundled;
    let preference = config::package_manager_preference(app_handle);
    let preferred_local_core = (preference.is_explicit()
        && crate::service::core::active_source(app_handle) == crate::service::core::CoreSource::Local)
        .then(|| {
            let layout = if preference.prefers_pnpm() {
                crate::service::core::LocalCoreLayout::Pnpm
            } else {
                crate::service::core::LocalCoreLayout::Npm
            };
            crate::service::core::local_core_for_layout(app_handle, layout)
        })
        .flatten();
    let prefer_baked_dsh = preferred_local_core.is_some();
    let dsh_bin = preferred_local_core
        .map(|core| core.bin)
        .unwrap_or_else(|| config::get_dsh_binary_path(app_handle));
    Ok(ShimPaths {
        node_bin,
        tool_node,
        tool_node_electron,
        npm_cli,
        pnpm_cli,
        pnpm_native,
        npm_candidates: toolchain
            .npm
            .candidates_checked
            .iter()
            .map(|candidate| candidate.path.clone())
            .collect(),
        pnpm_candidates: toolchain
            .pnpm
            .candidates_checked
            .iter()
            .map(|candidate| candidate.path.clone())
            .collect(),
        node_takeover: toolchain.node.takeover_enabled,
        npm_takeover: toolchain.npm.takeover_enabled,
        pnpm_takeover: toolchain.pnpm.takeover_enabled,
        dsh_bin,
        pnpm_bin: config::get_pnpm_binary_path(app_handle),
        bundled_git_dir: bundled_git_dir(app_handle),
        system_ca,
        user_node,
        hide_console: false,
        prefer_baked_dsh,
    })
}

/// 捆绑 MinGit 的 `cmd` 目录（系统 Git 缺 HTTPS helper 时由 shim 注入 PATH）。
#[cfg(windows)]
fn bundled_git_dir<R: Runtime>(app_handle: &AppHandle<R>) -> Option<PathBuf> {
    config::get_mingit_binary_path(app_handle)
        .parent()
        .map(Path::to_path_buf)
}

#[cfg(not(windows))]
fn bundled_git_dir<R: Runtime>(_app_handle: &AppHandle<R>) -> Option<PathBuf> {
    None
}

/// 将 shim 文件写入 bin 目录；目标已存在但非本应用生成的同名文件时跳过（保留）。
/// 目标为悬空符号链接时先移除链接再写入（链接目标已失效，保留只会让写入
/// 报 ENOENT）。
///
/// 覆盖式仅针对本应用生成的 shim（自愈时内容与当前安装一致）；用户手动放置的
/// 同名 `dsh`/`pnpm` 一律保留不动，避免覆盖用户自己的安装与配置。
pub fn write_shims<R: Runtime>(
    app_handle: &AppHandle<R>,
    bin_dir: &Path,
) -> Result<Vec<String>, String> {
    let paths = shim_paths(app_handle, bin_dir)?;
    write_shims_at(bin_dir, &paths, &config::get_dsh_data_path(app_handle))
}

/// [`write_shims`] 的可注入版本：路径由调用方给定。
///
/// 生产入口从 `ElectronClient` 解析运行时，而单元测试没有该状态；测试需要验证
/// 「落盘编排是否接线」，因此把路径解析与落盘拆开。
pub fn write_shims_at(
    bin_dir: &Path,
    paths: &ShimPaths,
    dsh_home: &Path,
) -> Result<Vec<String>, String> {
    fs::create_dir_all(bin_dir)
        .map_err(|e| format!("SHIM_MKDIR_FAILED: create bin dir failed: {e}"))?;
    super::super::ownership::clear_diffs(bin_dir);
    let mut written = Vec::new();

    if config::asar_ancestor(&paths.dsh_bin).is_some() {
        crate::service::core::prepare_native_bridge(bin_dir)?;
    }

    // Electron 是 GUI 镜像、进程没有控制台（issue #1739）：给它的进程补一条隐藏
    // 控制台，pnpm 的 shell 调用与 .cmd 垫片逐级继承，不再各建可见窗口。
    #[allow(unused_mut)]
    let mut owned_paths = paths.clone();
    #[cfg(windows)]
    {
        let preload_content = build_console_preload(&owned_paths);
        let preload_path = bin_dir.join(CONSOLE_PRELOAD_NAME);
        if write_registered_shim(
            bin_dir,
            &preload_path,
            &preload_content,
            CONSOLE_PRELOAD_NAME,
            "dsh",
            None,
        )? {
            owned_paths.hide_console = true;
        }
    }
    let paths = &owned_paths;

    #[allow(unused_macros)]
    macro_rules! write_owned {
        ($name:expr, $tool:expr, $target:expr, $content:expr) => {{
            let name = $name;
            let content = $content;
            let target_path = bin_dir.join(name);
            if write_registered_shim(
                bin_dir,
                &target_path,
                &content,
                name,
                $tool,
                Some($target),
            )? {
                written.push(name.to_string());
            }
        }};
    }

    macro_rules! write_tool_shim {
        ($enabled:expr, $name:expr, $tool:expr, $target:expr, $content:expr) => {{
            let name = $name;
            let path = bin_dir.join(name);
            if $enabled {
                let content = $content;
                if write_registered_shim(
                    bin_dir,
                    &path,
                    &content,
                    name,
                    $tool,
                    Some($target),
                )? {
                    written.push(name.to_string());
                }
            } else if remove_owned_shim(bin_dir, name)? {
                log::info!("removed DSH-owned shim {} (takeover inactive)", path.display());
            }
        }};
    }

    #[cfg(not(debug_assertions))]
    {
        #[cfg(windows)]
        {
            write_owned!(
                SHIM_CMD_NAME,
                "dsh",
                paths.dsh_bin.as_path(),
                build_cmd_shim(paths, dsh_home)
            );
            write_owned!(
                SHIM_PS1_NAME,
                "dsh",
                paths.dsh_bin.as_path(),
                build_ps1_shim(paths, dsh_home)
            );
        }
        #[cfg(not(windows))]
        {
            write_owned!(
                SHIM_SH_NAME,
                "dsh",
                paths.dsh_bin.as_path(),
                build_sh_shim(paths, dsh_home)
            );
        }
    }
    #[cfg(debug_assertions)]
    {
        let _ = dsh_home;
        log::debug!("debug build: skip dsh shim write (shared user state kept for release)");
    }

    #[cfg(windows)]
    {
        write_tool_shim!(
            paths.node_takeover,
            NODE_SHIM_CMD_NAME,
            "node",
            paths.tool_node_bin(),
            build_node_cmd_shim(paths)
        );
        write_tool_shim!(
            paths.pnpm_takeover,
            PNPM_SHIM_CMD_NAME,
            "pnpm",
            paths.pnpm_cli.as_deref().unwrap_or(&paths.pnpm_bin),
            build_pnpm_cmd_shim(paths)
        );
        write_tool_shim!(
            paths.pnpm_takeover,
            PNPM_SHIM_PS1_NAME,
            "pnpm",
            paths.pnpm_cli.as_deref().unwrap_or(&paths.pnpm_bin),
            build_pnpm_ps1_shim(paths)
        );
        write_tool_shim!(
            paths.npm_takeover,
            NPX_SHIM_CMD_NAME,
            "npm",
            paths.npm_cli.as_deref().unwrap_or(&paths.node_bin),
            build_npx_cmd_shim(paths)
        );
        write_tool_shim!(
            paths.npm_takeover,
            NPX_SHIM_PS1_NAME,
            "npm",
            paths.npm_cli.as_deref().unwrap_or(&paths.node_bin),
            build_npx_ps1_shim(paths)
        );
        write_tool_shim!(
            paths.npm_takeover,
            NPM_SHIM_CMD_NAME,
            "npm",
            paths.npm_cli.as_deref().unwrap_or(&paths.node_bin),
            build_npm_cmd_shim(paths)
        );
        write_tool_shim!(
            paths.npm_takeover,
            NPM_SHIM_PS1_NAME,
            "npm",
            paths.npm_cli.as_deref().unwrap_or(&paths.node_bin),
            build_npm_ps1_shim(paths)
        );
    }
    #[cfg(not(windows))]
    {
        write_tool_shim!(
            paths.node_takeover,
            NODE_SHIM_SH_NAME,
            "node",
            paths.tool_node_bin(),
            build_node_sh_shim(paths)
        );
        write_tool_shim!(
            paths.pnpm_takeover,
            PNPM_SHIM_SH_NAME,
            "pnpm",
            paths.pnpm_cli.as_deref().unwrap_or(&paths.pnpm_bin),
            build_pnpm_sh_shim(paths)
        );
    }
    Ok(written)
}

/// 内部插件安装专用 pnpm shim 的路径：固定落在应用 bin 目录下的独立子目录，
/// 因此不依赖用户是否开启 pnpm takeover，也不会把 pnpm 抢到用户终端里。
pub fn internal_pnpm_shim_dir<R: Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    super::super::get_bin_dir(app_handle).join(super::INTERNAL_PNPM_SHIM_DIR_NAME)
}

/// 内部插件安装专用 pnpm shim 的路径表：始终直指随包 Electron 与 bundled pnpm，
/// 不经过工具链探测结果，避免用户 pnpm 目录/环境把实际安装带回代理。
fn internal_pnpm_shim_paths<R: Runtime>(app_handle: &AppHandle<R>) -> Result<ShimPaths, String> {
    let node_bin = config::node_executable(app_handle)?;
    let system_ca = config::proxy::node_path_supports_system_ca(&node_bin);
    Ok(ShimPaths {
        node_bin,
        tool_node: None,
        tool_node_electron: false,
        npm_cli: None,
        pnpm_cli: None,
        pnpm_native: false,
        npm_candidates: Vec::new(),
        pnpm_candidates: Vec::new(),
        node_takeover: false,
        npm_takeover: false,
        pnpm_takeover: false,
        dsh_bin: config::get_dsh_binary_path(app_handle),
        pnpm_bin: config::get_pnpm_binary_path(app_handle),
        bundled_git_dir: bundled_git_dir(app_handle),
        system_ca,
        user_node: None,
        hide_console: false,
        prefer_baked_dsh: false,
    })
}

/// 写入内部插件安装专用 pnpm shim；返回实际生成的文件名。
pub fn write_internal_pnpm_shim_at(
    shim_dir: &Path,
    paths: &ShimPaths,
) -> Result<Vec<String>, String> {
    fs::create_dir_all(shim_dir)
        .map_err(|e| format!("INTERNAL_SHIM_MKDIR_FAILED: create shim dir failed: {e}"))?;
    let mut written = Vec::new();

    #[cfg(windows)]
    let owned_paths = {
        let mut owned = paths.clone();
        let preload_path = shim_dir.join(CONSOLE_PRELOAD_NAME);
        if write_shim_file(&preload_path, &build_console_preload(&owned))? {
            owned.hide_console = true;
        }
        owned
    };
    #[cfg(not(windows))]
    let owned_paths = paths.clone();

    #[cfg(windows)]
    {
        for (name, content) in [
            (PNPM_SHIM_CMD_NAME, build_pnpm_cmd_shim(&owned_paths)),
            (PNPM_SHIM_PS1_NAME, build_pnpm_ps1_shim(&owned_paths)),
        ] {
            let target = shim_dir.join(name);
            if !write_shim_file(&target, &content)? {
                return Err(format!(
                    "INTERNAL_SHIM_FOREIGN_FILE: {} exists and is not generated by DSH",
                    target.display()
                ));
            }
            written.push(name.to_string());
        }
    }
    #[cfg(not(windows))]
    {
        let target = shim_dir.join(PNPM_SHIM_SH_NAME);
        if !write_shim_file(&target, &build_pnpm_sh_shim(&owned_paths))? {
            return Err(format!(
                "INTERNAL_SHIM_FOREIGN_FILE: {} exists and is not generated by DSH",
                target.display()
            ));
        }
        written.push(PNPM_SHIM_SH_NAME.to_string());
    }
    Ok(written)
}

/// 确保内部插件安装专用 pnpm shim 存在并与当前 bundled pnpm / Electron 路径一致。
pub fn ensure_internal_pnpm_shims<R: Runtime>(
    app_handle: &AppHandle<R>,
) -> Result<(PathBuf, Vec<String>), String> {
    let shim_dir = internal_pnpm_shim_dir(app_handle);
    let paths = internal_pnpm_shim_paths(app_handle)?;
    let written = write_internal_pnpm_shim_at(&shim_dir, &paths)?;
    Ok((shim_dir, written))
}

/// 公共 bin 目录中由 DSH 生成且可执行的 pnpm shim 所在目录；外来文件不可信。
pub fn trusted_public_pnpm_shim_dir<R: Runtime>(app_handle: &AppHandle<R>) -> Option<PathBuf> {
    let bin_dir = super::super::get_bin_dir(app_handle);
    trusted_pnpm_shim_dir(&bin_dir).then_some(bin_dir)
}

fn trusted_pnpm_shim_dir(bin_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        [PNPM_SHIM_CMD_NAME, PNPM_SHIM_PS1_NAME].iter().all(|name| {
            let path = bin_dir.join(name);
            path.is_file() && is_generated_shim(&path)
        })
    }
    #[cfg(not(windows))]
    {
        let path = bin_dir.join(PNPM_SHIM_SH_NAME);
        path.is_file()
            && is_generated_shim(&path)
            && path
                .metadata()
                .map(|metadata| {
                    use std::os::unix::fs::PermissionsExt;
                    metadata.permissions().mode() & 0o111 != 0
                })
                .unwrap_or(false)
    }
}

/// [`write_shims_at`] 的逆操作：删除本应用写入 bin 目录的全部 shim。
///
/// 关闭命令行集成后必须连 `node` 启动器一起删（issue #1486）：残留的 `node.cmd`
/// 仍会让用户终端与其它应用解析到随包 Electron。文件清单两边共用同一组常量，
/// 写入/删除始终成对。
///
/// 只删除本应用生成的文件：`~/.local/bin/node` 也可能是用户自装的运行时，
/// 写入侧既然会保留它们，删除侧就必须同样跳过。
pub fn remove_shims(bin_dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let names: &[&str] = &[
        SHIM_CMD_NAME,
        SHIM_PS1_NAME,
        CONSOLE_PRELOAD_NAME,
        NODE_SHIM_CMD_NAME,
        PNPM_SHIM_CMD_NAME,
        PNPM_SHIM_PS1_NAME,
        NPX_SHIM_CMD_NAME,
        NPX_SHIM_PS1_NAME,
        NPM_SHIM_CMD_NAME,
        NPM_SHIM_PS1_NAME,
    ];
    #[cfg(not(windows))]
    let names: &[&str] = &[SHIM_SH_NAME, NODE_SHIM_SH_NAME, PNPM_SHIM_SH_NAME];
    let mut failure = None;
    for name in names {
        if let Err(error) = remove_owned_shim(bin_dir, name)
            && failure.is_none()
        {
            failure = Some(error);
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::{sample_dsh_home, sample_shim_paths, shim_paths_for};
    use super::*;

    #[test]
    fn write_shims_at_writes_runtime_shims_for_directory_core_when_bridge_is_unwritable() {
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        let bridge = bin_dir.join("asar-native.cjs");
        std::fs::create_dir_all(&bridge).unwrap();
        let paths = shim_paths_for(&dir.path().join("app"));

        write_shims_at(&bin_dir, &paths, &dir.path().join("home")).unwrap();

        #[cfg(windows)]
        let names = [NODE_SHIM_CMD_NAME, PNPM_SHIM_CMD_NAME, PNPM_SHIM_PS1_NAME];
        #[cfg(not(windows))]
        let names = [NODE_SHIM_SH_NAME, PNPM_SHIM_SH_NAME];
        for name in names {
            let path = bin_dir.join(name);
            assert!(is_generated_shim(&path), "{name} was not written");
            let content = std::fs::read_to_string(path).unwrap();
            // 目录核心不挂 asar 桥；Windows 上只有隐藏控制台预载会带 --require
            // （issue #1739），这里按「没有 asar 桥」判定。
            assert!(!content.contains("asar-native.cjs"), "{name}: {content}");
        }
        assert!(bridge.is_dir());
    }

    #[test]
    fn write_shims_at_fails_for_asar_core_when_bridge_is_unwritable() {
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        std::fs::create_dir_all(bin_dir.join("asar-native.cjs")).unwrap();
        let mut paths = shim_paths_for(&dir.path().join("app"));
        paths.dsh_bin = dir.path().join("core.asar/lib/bin.js");

        let error = write_shims_at(&bin_dir, &paths, &dir.path().join("home")).unwrap_err();

        assert!(
            error.starts_with("CORE_NATIVE_BOOTSTRAP_WRITE_FAILED:"),
            "{error}"
        );
    }

    #[test]
    fn foreign_file_detection() {
        let dir = std::env::temp_dir().join(format!("dsh-shim-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        // 用户手动放置的 dsh 脚本 -> 视为 foreign，不应被覆盖
        let user_dsh = dir.join(if cfg!(windows) { "dsh.cmd" } else { "dsh" });
        std::fs::write(&user_dsh, "#!/bin/sh\necho my real dsh\n").unwrap();
        assert!(
            is_foreign_file(&user_dsh),
            "user file must be treated as foreign"
        );

        // 本应用生成的 shim -> 不是 foreign，可覆盖
        #[cfg(not(windows))]
        let generated = build_sh_shim(&sample_shim_paths(), &sample_dsh_home());
        #[cfg(windows)]
        let generated = build_cmd_shim(&sample_shim_paths(), &sample_dsh_home());
        std::fs::write(&user_dsh, generated).unwrap();
        assert!(
            !is_foreign_file(&user_dsh),
            "generated shim must not be foreign"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------------
    // write_shim_file 目标文件处理（悬空符号链接 / 用户文件保留 / 生成文件覆盖）
    // ------------------------------------------------------------------

    /// 独立的临时目录，避免测试间互相干扰
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dsh-shim-write-{tag}-{}-{}",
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

    /// 悬空符号链接（官方 dsh 安装器残留 `~/.local/bin/dsh -> ~/.dsh/source/current/bin/dsh`
    /// 且目标已消失）时：先移除失效链接，再正常写入生成 shim——修复原报错
    /// `write ... failed: No such file or directory (os error 2)`
    #[test]
    #[cfg(unix)]
    fn write_shim_file_removes_dangling_symlink() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("dangling");
        let target = dir.join("dsh");
        symlink(dir.join("missing/source/current/bin/dsh"), &target).unwrap();
        assert!(is_dangling_symlink(&target));

        write_shim_file(&target, "#!/bin/sh\ngenerated shim\n").unwrap();

        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "#!/bin/sh\ngenerated shim\n"
        );
        assert!(
            !std::fs::symlink_metadata(&target)
                .unwrap()
                .file_type()
                .is_symlink(),
            "dangling symlink must be replaced by a regular file"
        );
        assert!(!is_dangling_symlink(&target));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 指向真实用户 dsh 的符号链接（目标仍存在）→ 视为用户文件，保留不动
    #[test]
    #[cfg(unix)]
    fn write_shim_file_preserves_valid_user_symlink() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("userlink");
        let real = dir.join("real-dsh");
        std::fs::write(&real, "#!/bin/sh\necho my real dsh\n").unwrap();
        let target = dir.join("dsh");
        symlink(&real, &target).unwrap();

        write_shim_file(&target, "#!/bin/sh\ngenerated shim\n").unwrap();

        assert!(
            std::fs::symlink_metadata(&target)
                .unwrap()
                .file_type()
                .is_symlink(),
            "valid user symlink must be preserved"
        );
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "#!/bin/sh\necho my real dsh\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 用户文件只在正文提到生成短语（非头部）→ 仍视为 foreign，不得覆盖
    #[test]
    fn generated_phrase_outside_header_is_not_generated_shim() {
        let dir =
            std::env::temp_dir().join(format!("dsh-shim-header-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join(if cfg!(windows) { "dsh.cmd" } else { "dsh" });
        // 前两行不是标记（用户脚本），正文（第三行）却提到"DeepSeek Harness Desktop - "
        std::fs::write(
            &target,
            "@echo off\necho user shim\necho see DeepSeek Harness Desktop - readme note here\n",
        )
        .unwrap();
        assert!(
            is_foreign_file(&target),
            "phrase outside the header must not mark a user file as generated"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 本应用生成的 shim → 覆盖自愈内容
    #[test]
    fn write_shim_file_overwrites_generated_shim() {
        let dir = temp_dir("overwrite");
        let target = dir.join("dsh");
        std::fs::write(
            &target,
            "#!/bin/sh\n# DeepSeek Harness Desktop - old shim\n",
        )
        .unwrap();

        write_shim_file(
            &target,
            "#!/bin/sh\n# DeepSeek Harness Desktop - new shim\n",
        )
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "#!/bin/sh\n# DeepSeek Harness Desktop - new shim\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #581：旧版本落盘的 LF-only `.cmd` 仍带生成标记（可被覆盖），
    /// 下一次 `ensure_shims` 必须把它升级为 CRLF 版本。
    #[test]
    fn write_shim_file_migrates_legacy_lf_only_cmd_shim() {
        let dir = temp_dir("legacy-lf-cmd");
        let target = dir.join("pnpm.cmd");
        let current = build_pnpm_cmd_shim(&shim_paths_for(&dir.join("app")));
        assert!(current.contains("\r\n"));
        std::fs::write(&target, current.replace("\r\n", "\n")).unwrap();
        assert!(
            !is_foreign_file(&target),
            "legacy generated shim must stay overwritable"
        );

        write_shim_file(&target, &current).unwrap();

        let content = std::fs::read_to_string(&target).unwrap();
        assert_eq!(content, current);
        assert_eq!(
            content.matches('\n').count(),
            content.matches("\r\n").count(),
            "migrated shim must not keep unpaired LF"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 非 ASCII 路径（用户名 `小蔡`）必须按 cmd.exe 的解析代码页落盘，
    /// 否则 `if exist "%PNPM_BIN%"` 判定落空、shim 以退出码 1 结束。
    #[test]
    #[cfg(windows)]
    fn cmd_shim_with_non_ascii_path_uses_console_code_page() {
        let dir = temp_dir("non-ascii-cmd");
        let target = dir.join("pnpm.cmd");
        let content = "@echo off\r\nrem DeepSeek Harness Desktop - pnpm command shim (generated)\r\nset \"PNPM_BIN=C:\\Users\\小蔡\\pnpm.cjs\"\r\n";
        assert!(!content.is_ascii());

        write_shim_file(&target, content).unwrap();

        let bytes = std::fs::read(&target).unwrap();
        let codepage = crate::utils::console_code_page();
        match crate::utils::encode_multibyte(content, codepage) {
            Some(encoded) => {
                assert_ne!(
                    bytes,
                    content.as_bytes(),
                    "non-ascii cmd shim must not be written as raw utf-8"
                );
                assert_eq!(bytes, encoded);
                assert_eq!(
                    crate::utils::decode_multibyte(&bytes, codepage).as_deref(),
                    Some(content),
                    "cmd shim must round-trip through the console code page"
                );
            }
            // 英文系统（CP437）表示不了中文用户名：只能退回原字节，应用侧靠
            // DSH_PNPM_BIN 与 portable_path_cmd 的 ASCII 令牌兜底。
            None => assert_eq!(bytes, content.as_bytes()),
        }
        assert!(
            !is_foreign_file(&target),
            "code-page encoded shim must still be recognised as generated"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PowerShell 5.1 只认带 BOM 的 UTF-8；无 BOM 的非 ASCII `.ps1` 会按 ANSI 读成乱码。
    #[test]
    #[cfg(windows)]
    fn ps1_shim_with_non_ascii_path_gets_utf8_bom() {
        let dir = temp_dir("non-ascii-ps1");
        let target = dir.join("pnpm.ps1");
        let content = "# DeepSeek Harness Desktop - pnpm command shim (generated)\r\n$pnpmBin = 'C:\\Users\\小蔡\\pnpm.cjs'\r\n";

        write_shim_file(&target, content).unwrap();

        let bytes = std::fs::read(&target).unwrap();
        assert_eq!(
            &bytes[..3],
            &[0xEF, 0xBB, 0xBF],
            "ps1 shim needs a utf-8 bom"
        );
        assert_eq!(
            std::fs::read_to_string(&target)
                .unwrap()
                .trim_start_matches('\u{feff}'),
            content
        );
        assert!(!is_foreign_file(&target));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ASCII 内容必须逐字节保持原样：历史落盘文件与既有断言都不受影响。
    #[test]
    fn ascii_shim_bytes_are_unchanged() {
        let dir = temp_dir("ascii-bytes");
        let target = dir.join("pnpm.cmd");
        let content = "@echo off\r\nset \"PNPM_BIN=C:\\tools\\pnpm.cjs\"\r\n";

        write_shim_file(&target, content).unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), content.as_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 代码页编码后仍是本应用生成的文件，下一次 `ensure_shims` 才能覆盖自愈。
    #[test]
    #[cfg(windows)]
    fn code_page_encoded_shim_stays_overwritable() {
        let dir = temp_dir("codepage-overwrite");
        let target = dir.join("pnpm.cmd");
        let header =
            "@echo off\r\nrem DeepSeek Harness Desktop - pnpm command shim (generated)\r\n";
        write_shim_file(&target, &format!("{header}rem C:\\Users\\小蔡\r\n")).unwrap();
        assert!(!is_foreign_file(&target));

        write_shim_file(&target, &format!("{header}rem C:\\Users\\小蔡\\fixed\r\n")).unwrap();

        let codepage = crate::utils::console_code_page();
        let fixed = format!("{header}rem C:\\Users\\小蔡\\fixed\r\n");
        let expected = crate::utils::encode_multibyte(&fixed, codepage)
            .unwrap_or_else(|| fixed.as_bytes().to_vec());
        assert_eq!(std::fs::read(&target).unwrap(), expected);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// 生产入口 `write_shims` 的落盘编排：pnpm/npx/npm 的 cmd 与 ps1 shim 必须一并
    /// 写入 bin 目录——这些 shim 是 dsh plugin 子进程解析 npx 的唯一可靠来源。
    /// 用 mock app 走真实入口，保证「接线断了」这类事故会被测试挡住。
    #[test]
    #[cfg(windows)]
    fn write_shims_writes_npx_and_npm_shims() {
        let dir = temp_dir("write-npx-npm");
        let _ = std::fs::remove_dir_all(&dir);
        let bin_dir = dir.join("bin");
        write_shims_at(&bin_dir, &sample_shim_paths(), &sample_dsh_home()).unwrap();

        for name in [
            "node.cmd", "pnpm.cmd", "pnpm.ps1", "npx.cmd", "npx.ps1", "npm.cmd", "npm.ps1",
        ] {
            let path = bin_dir.join(name);
            assert!(path.is_file(), "{name} was not written");
            assert!(!is_foreign_file(&path), "{name} must be a generated shim");
        }

        let npx = std::fs::read_to_string(bin_dir.join("npx.cmd")).unwrap();
        assert!(
            npx.contains("npx-cli.js"),
            "npx.cmd must bake the npm cli entry: {npx}"
        );
        assert!(
            npx.contains("npx command shim (generated)"),
            "npx.cmd lost its generated marker: {npx}"
        );
        assert!(!bin_dir.join("dsh.cmd").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #1486：关闭命令行集成必须连 `node` 启动器一起删除。
    ///
    /// 残留的 `node.cmd` / `node` 会让用户终端与其它应用继续解析到随包
    /// Electron（macOS 上还会多出 Dock 的 exec 图标），因此删除清单必须与
    /// [`write_shims_at`] 的写入清单一一对应。
    #[test]
    fn remove_shims_deletes_the_node_launcher_alongside_every_other_shim() {
        let dir = temp_dir("remove-shims");
        let bin_dir = dir.join("bin");
        write_shims_at(
            &bin_dir,
            &shim_paths_for(&dir.join("app")),
            &dir.join("home"),
        )
        .unwrap();

        #[cfg(windows)]
        let names = [
            CONSOLE_PRELOAD_NAME,
            NODE_SHIM_CMD_NAME,
            PNPM_SHIM_CMD_NAME,
            PNPM_SHIM_PS1_NAME,
            NPX_SHIM_CMD_NAME,
            NPX_SHIM_PS1_NAME,
            NPM_SHIM_CMD_NAME,
            NPM_SHIM_PS1_NAME,
        ];
        #[cfg(not(windows))]
        let names = [NODE_SHIM_SH_NAME, PNPM_SHIM_SH_NAME];
        for name in names {
            assert!(
                bin_dir.join(name).is_file(),
                "{name} must exist before the removal runs"
            );
        }

        remove_shims(&bin_dir).unwrap();

        for name in names {
            assert!(
                !bin_dir.join(name).exists(),
                "{name} survived disabling the CLI integration"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #1486：删除只看生成标记，用户自己放在 bin 目录下的同名文件必须保留。
    ///
    /// `~/.local/bin/node` 是用户自装运行时的常见位置；写入侧遇到非本应用文件会跳过，
    /// 删除侧若无条件删除就会把它删掉。
    #[test]
    fn remove_shims_preserves_user_files_that_were_never_generated() {
        let dir = temp_dir("remove-shims-foreign");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        #[cfg(windows)]
        let user_node = bin_dir.join(NODE_SHIM_CMD_NAME);
        #[cfg(not(windows))]
        let user_node = bin_dir.join(NODE_SHIM_SH_NAME);
        std::fs::write(&user_node, "#!/bin/sh\nexec /opt/node/bin/node \"$@\"\n").unwrap();

        remove_shims(&bin_dir).unwrap();

        assert!(
            user_node.is_file(),
            "a user-installed node launcher must survive disabling the CLI integration"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_shims_keeps_generated_shim_modified_after_dsh_wrote_it() {
        let dir = temp_dir("remove-modified");
        let bin_dir = dir.join("bin");
        write_shims_at(
            &bin_dir,
            &shim_paths_for(&dir.join("app")),
            &dir.join("home"),
        )
        .unwrap();
        #[cfg(windows)]
        let (modified_name, other_name) = (NPM_SHIM_CMD_NAME, NODE_SHIM_CMD_NAME);
        #[cfg(not(windows))]
        let (modified_name, other_name) = (PNPM_SHIM_SH_NAME, NODE_SHIM_SH_NAME);
        let modified = bin_dir.join(modified_name);
        let original = std::fs::read_to_string(&modified).unwrap();
        std::fs::write(&modified, format!("{original}\r\nrem user edit\r\n")).unwrap();

        remove_shims(&bin_dir).unwrap();

        assert!(modified.is_file(), "modified shim must not be deleted");
        assert!(!bin_dir.join(other_name).exists(), "untouched shim must be removed");
        let ownership = crate::service::cli::ownership::read_ownership(&bin_dir);
        assert!(
            ownership
                .diffs
                .iter()
                .any(|diff| diff.contains(modified_name))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_shims_deletes_legacy_generated_shim_without_manifest() {
        let dir = temp_dir("remove-legacy");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        #[cfg(windows)]
        let name = NODE_SHIM_CMD_NAME;
        #[cfg(not(windows))]
        let name = NODE_SHIM_SH_NAME;
        std::fs::write(
            bin_dir.join(name),
            "@echo off\r\nrem DeepSeek Harness Desktop - node launcher (generated)\r\nexit /b 0\r\n",
        )
        .unwrap();

        remove_shims(&bin_dir).unwrap();

        assert!(!bin_dir.join(name).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_shims_at_removes_only_disabled_tool_shims_when_takeover_turns_off() {
        let dir = temp_dir("takeover-off");
        let bin_dir = dir.join("bin");
        let mut paths = shim_paths_for(&dir.join("app"));
        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();
        paths.npm_takeover = false;
        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();

        #[cfg(windows)]
        {
            assert!(!bin_dir.join(NPM_SHIM_CMD_NAME).exists());
            assert!(!bin_dir.join(NPM_SHIM_PS1_NAME).exists());
            assert!(!bin_dir.join(NPX_SHIM_CMD_NAME).exists());
            assert!(bin_dir.join(NODE_SHIM_CMD_NAME).is_file());
            assert!(bin_dir.join(PNPM_SHIM_CMD_NAME).is_file());
        }
        #[cfg(not(windows))]
        {
            assert!(bin_dir.join(NODE_SHIM_SH_NAME).is_file());
            assert!(bin_dir.join(PNPM_SHIM_SH_NAME).is_file());
        }
        let ownership = crate::service::cli::ownership::read_ownership(&bin_dir);
        assert!(ownership.last_applied_at.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_shims_at_preserves_user_command_replaced_for_takeover_name() {
        let dir = temp_dir("foreign-command");
        let bin_dir = dir.join("bin");
        let paths = shim_paths_for(&dir.join("app"));
        std::fs::create_dir_all(&bin_dir).unwrap();
        #[cfg(windows)]
        let user_cmd = bin_dir.join(NPM_SHIM_CMD_NAME);
        #[cfg(not(windows))]
        let user_cmd = bin_dir.join(PNPM_SHIM_SH_NAME);
        std::fs::write(&user_cmd, "#!/bin/sh\necho user command\n").unwrap();

        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();

        assert_eq!(
            std::fs::read_to_string(&user_cmd).unwrap(),
            "#!/bin/sh\necho user command\n"
        );
        let ownership = crate::service::cli::ownership::read_ownership(&bin_dir);
        assert!(
            ownership
                .diffs
                .iter()
                .any(|diff| diff.contains("owned by another program"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_shims_at_does_not_overwrite_modified_registered_shim() {
        let dir = temp_dir("modified-write");
        let bin_dir = dir.join("bin");
        let paths = shim_paths_for(&dir.join("app"));
        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();
        #[cfg(windows)]
        let name = NPM_SHIM_CMD_NAME;
        #[cfg(not(windows))]
        let name = PNPM_SHIM_SH_NAME;
        let target = bin_dir.join(name);
        let original = std::fs::read_to_string(&target).unwrap();
        let edited = format!("{original}\n# user edit\n");
        std::fs::write(&target, &edited).unwrap();

        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();

        assert_eq!(std::fs::read_to_string(&target).unwrap(), edited);
        let ownership = crate::service::cli::ownership::read_ownership(&bin_dir);
        assert!(
            ownership
                .diffs
                .iter()
                .any(|diff| diff.contains("modified after DSH created it"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn ownership_commit_failure_restores_previous_shim_bytes() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("ownership-commit-rollback");
        let bin_dir = dir.join("bin");
        let paths = shim_paths_for(&dir.join("app"));
        std::fs::create_dir_all(&bin_dir).unwrap();
        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();
        let target = bin_dir.join(PNPM_SHIM_SH_NAME);
        let before = std::fs::read(&target).unwrap();
        std::fs::set_permissions(&bin_dir, std::fs::Permissions::from_mode(0o555)).unwrap();

        let result = write_registered_shim(
            &bin_dir,
            &target,
            "changed shim\n",
            PNPM_SHIM_SH_NAME,
            "pnpm",
            None,
        );

        std::fs::set_permissions(&bin_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn remove_shims_preserves_unowned_dangling_symlink() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("dangling-unowned");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let target = bin_dir.join(NODE_SHIM_SH_NAME);
        symlink(dir.join("missing-target"), &target).unwrap();

        remove_shims(&bin_dir).unwrap();

        assert!(
            std::fs::symlink_metadata(&target)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let ownership = crate::service::cli::ownership::read_ownership(&bin_dir);
        assert!(
            ownership
                .diffs
                .iter()
                .any(|diff| diff.contains("dangling symlink"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_shims_at_reports_only_actually_generated_shims() {
        let dir = temp_dir("write-report");
        let bin_dir = dir.join("bin");
        let mut paths = shim_paths_for(&dir.join("app"));
        paths.node_takeover = false;
        paths.npm_takeover = false;
        paths.pnpm_takeover = false;

        let written = write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();

        assert!(
            !written.iter().any(|name| name.contains("pnpm")),
            "{written:?}"
        );
        if cfg!(debug_assertions) {
            assert!(written.is_empty(), "{written:?}");
        }
        #[cfg(windows)]
        {
            assert!(!bin_dir.join(PNPM_SHIM_CMD_NAME).exists());
            assert!(!bin_dir.join(PNPM_SHIM_PS1_NAME).exists());
        }
        #[cfg(not(windows))]
        assert!(!bin_dir.join(PNPM_SHIM_SH_NAME).exists());

        paths.pnpm_takeover = true;
        let written = write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();
        #[cfg(windows)]
        for expected in ["pnpm.cmd", "pnpm.ps1"] {
            assert!(written.iter().any(|name| name == expected), "{written:?}");
        }
        #[cfg(not(windows))]
        assert!(written.iter().any(|name| name == "pnpm"), "{written:?}");
        assert!(
            !written.iter().any(|name| name.starts_with("node") || name.starts_with("npm") || name.starts_with("npx")),
            "{written:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn internal_pnpm_shim_runs_bundled_when_takeover_is_off_and_proxy_is_broken() {
        let dir = temp_dir("internal-shim-runtime");
        let root = dunce::canonicalize(&dir).unwrap_or(dir);
        let app_dir = root.join("Deepseek Harness Desktop");
        let user_bin = root.join("deepseek-harness").join("bin");
        let mut paths = shim_paths_for(&app_dir);
        paths.node_takeover = false;
        paths.npm_takeover = false;
        paths.pnpm_takeover = false;

        let written = write_shims_at(&user_bin, &paths, &root.join("home")).unwrap();
        assert!(
            !written.iter().any(|name| name.contains("pnpm")),
            "takeover-off user shims must not include pnpm: {written:?}"
        );

        let bundled = app_dir
            .join("dependencies")
            .join("pnpm")
            .join("bin")
            .join("pnpm.cjs");
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, "// bundled pnpm fixture").unwrap();

        #[cfg(windows)]
        let fake_node = app_dir.join("fake node.cmd");
        #[cfg(unix)]
        let fake_node = app_dir.join("fake node");
        let nvm_dir = root.join("Author Software").join("nvm").join(".shim");
        std::fs::create_dir_all(&nvm_dir).unwrap();
        #[cfg(windows)]
        let nvm_proxy = nvm_dir.join("pnpm.cmd");
        #[cfg(unix)]
        let nvm_proxy = nvm_dir.join("pnpm");
        #[cfg(windows)]
        {
            std::fs::write(
                &fake_node,
                "@echo off\r\necho FAKE_NODE %*\r\nexit /b 0\r\n",
            )
            .unwrap();
            std::fs::write(
                &nvm_proxy,
                "@echo off\r\necho NVM_PROXY_RAN %*\r\nexit /b 1\r\n",
            )
            .unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(
                &fake_node,
                "#!/bin/sh\nprintf 'FAKE_NODE'\nfor arg in \"$@\"; do printf ' [%s]' \"$arg\"; done\nprintf '\\n'\n",
            )
            .unwrap();
            std::fs::set_permissions(&fake_node, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::write(
                &nvm_proxy,
                "#!/bin/sh\nprintf 'NVM_PROXY_RAN %s\\n' \"$*\"\nexit 1\n",
            )
            .unwrap();
            std::fs::set_permissions(&nvm_proxy, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        paths.node_bin = fake_node.clone();
        paths.pnpm_bin = bundled.clone();
        paths.pnpm_cli = None;
        paths.pnpm_native = false;
        paths.tool_node = None;
        paths.user_node = None;
        paths.system_ca = false;
        let internal_dir = user_bin.join(super::super::INTERNAL_PNPM_SHIM_DIR_NAME);
        let internal_written = write_internal_pnpm_shim_at(&internal_dir, &paths).unwrap();
        assert!(
            internal_written.iter().any(|name| name.contains("pnpm")),
            "{internal_written:?}"
        );
        #[cfg(windows)]
        assert!(internal_dir.join(PNPM_SHIM_CMD_NAME).is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let internal_shim = internal_dir.join(PNPM_SHIM_SH_NAME);
            assert!(internal_shim.is_file());
            assert_ne!(
                std::fs::metadata(&internal_shim)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o111,
                0,
                "internal pnpm shim must be executable before replacement"
            );
        }

        #[cfg(windows)]
        let system32 = {
            let system_root =
                std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            PathBuf::from(system_root).join("System32")
        };
        #[cfg(windows)]
        let path_env = std::env::join_paths([
            internal_dir.as_path(),
            user_bin.as_path(),
            nvm_dir.as_path(),
            system32.as_path(),
        ])
        .unwrap();
        #[cfg(unix)]
        let path_env = std::env::join_paths([
            internal_dir.as_path(),
            user_bin.as_path(),
            nvm_dir.as_path(),
            Path::new("/usr/bin"),
            Path::new("/bin"),
        ])
        .unwrap();

        #[cfg(windows)]
        let mut command = {
            let mut command = std::process::Command::new(system32.join("cmd.exe"));
            command.args(["/D", "/C", "pnpm", "add", "with space"]);
            command
        };
        #[cfg(unix)]
        let mut command = {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", "pnpm add 'with space'"]);
            command
        };
        command
            .env("PATH", path_env)
            .env("DSH_NODE", &fake_node)
            .env("DSH_PNPM_BIN", &bundled)
            .env("DSH_PREFER_BUNDLED_PNPM", "1")
            .env("ELECTRON_RUN_AS_NODE", "1")
            .env("DSH_TOOLCHAIN_PNPM_CLI", &nvm_proxy)
            .env("DSH_TOOLCHAIN_PNPM_NATIVE", "1")
            .env("DSH_PNPM", &nvm_proxy);
        let output = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined = format!("{stdout}\n{stderr}");

        assert!(output.status.success(), "{combined}");
        assert!(combined.contains("FAKE_NODE"), "{combined}");
        assert!(
            combined.contains(&bundled.to_string_lossy().to_string()),
            "{combined}"
        );
        assert!(combined.contains("with space"), "{combined}");
        assert!(!combined.contains("NVM_PROXY_RAN"), "{combined}");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn has_temp_shim_files(dir: &Path) -> bool {
        fs::read_dir(dir)
            .map(|entries| {
                entries.filter_map(Result::ok).any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .ends_with(".tmp")
                })
            })
            .unwrap_or(false)
    }

    #[test]
    fn failed_atomic_shim_write_preserves_existing_target_and_removes_temp_file() {
        let dir = temp_dir("atomic-preserve");
        let target = dir.join("pnpm.cmd");
        fs::write(&target, b"old shim content").unwrap();

        let error = write_shim_file_atomic_with(&target, |temp| {
            fs::write(temp, b"partial")?;
            Err(std::io::Error::other("injected write failure"))
        })
        .unwrap_err();

        assert_eq!(error.kind(), std::io::ErrorKind::Other);
        assert_eq!(fs::read(&target).unwrap(), b"old shim content");
        assert!(!has_temp_shim_files(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_first_atomic_shim_write_leaves_no_foreign_target_and_retry_succeeds() {
        let dir = temp_dir("atomic-first-failure");
        let target = dir.join("pnpm.cmd");

        write_shim_file_atomic_with(&target, |temp| {
            fs::write(temp, b"partial")?;
            Err(std::io::Error::other("injected write failure"))
        })
        .unwrap_err();

        assert!(!target.exists());
        assert!(!has_temp_shim_files(&dir));

        write_shim_file_atomic(&target, b"fresh shim").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"fresh shim");
        assert!(!has_temp_shim_files(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_atomic_shim_replace_keeps_existing_target_and_removes_temp_file() {
        let dir = temp_dir("atomic-replace-failure");
        let target = dir.join("target-directory");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("keep"), b"existing").unwrap();

        write_shim_file_atomic(&target, b"new shim").unwrap_err();

        assert!(target.is_dir());
        assert_eq!(fs::read(target.join("keep")).unwrap(), b"existing");
        assert!(!has_temp_shim_files(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_shim_write_installs_executable_permissions_before_replace() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("atomic-exec-mode");
        let target = dir.join("pnpm");
        std::fs::write(&target, b"old shim").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();

        write_shim_file_atomic(&target, b"new shim").unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"new shim");
        assert_eq!(
            std::fs::metadata(&target)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert!(!has_temp_shim_files(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn write_shims_at_marks_all_generated_unix_shims_executable() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("unix-exec-shims");
        let bin_dir = dir.join("bin");
        let mut paths = shim_paths_for(&dir.join("app"));
        paths.node_takeover = true;
        paths.pnpm_takeover = true;

        let written = write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();

        assert!(written.iter().any(|name| name == "pnpm"), "{written:?}");
        for name in written {
            let mode = std::fs::metadata(bin_dir.join(&name))
                .unwrap()
                .permissions()
                .mode();
            assert_ne!(mode & 0o111, 0, "{name} must be executable: {mode:o}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trusted_public_pnpm_shim_dir_requires_generated_pnpm_shims() {
        let dir = temp_dir("trusted-public-pnpm");
        let bin_dir = dir.join("bin");
        assert!(!trusted_pnpm_shim_dir(&bin_dir));

        let mut paths = shim_paths_for(&dir.join("app"));
        paths.node_takeover = false;
        paths.npm_takeover = false;
        paths.pnpm_takeover = true;
        write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();
        assert!(trusted_pnpm_shim_dir(&bin_dir));

        #[cfg(windows)]
        let name = PNPM_SHIM_CMD_NAME;
        #[cfg(not(windows))]
        let name = PNPM_SHIM_SH_NAME;
        std::fs::write(bin_dir.join(name), "user supplied pnpm command\n").unwrap();
        assert!(!trusted_pnpm_shim_dir(&bin_dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
