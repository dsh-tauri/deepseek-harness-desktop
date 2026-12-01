//! Linux：Electron 以 Node 模式运行核心时，sharp 的预编译 Linux 二进制会撞上
//! Electron 导出的系统 GLib，断言刷屏后 SIGTRAP 杀掉整个 Harness（issue #1641）。
//! 这里只注入一个最小 preload，按 specifier 拒绝预编译包，让 sharp 回落 wasm。

use std::path::{Path, PathBuf};

const PRELOAD_NAME: &str = "electron-linux-guard.cjs";

pub(crate) fn prepare_linux_guard(bin_dir: &Path) -> Result<Option<PathBuf>, String> {
    if !cfg!(target_os = "linux") {
        return Ok(None);
    }
    std::fs::create_dir_all(bin_dir)
        .map_err(|error| format!("CORE_LINUX_GUARD_FAILED: {error}"))?;
    let path = bin_dir.join(PRELOAD_NAME);
    std::fs::write(&path, include_str!("electron-linux-guard.cjs"))
        .map_err(|error| format!("CORE_LINUX_GUARD_FAILED: {error}"))?;
    Ok(Some(path))
}
