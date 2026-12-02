//! Node 运行时入口：dsh 与 pnpm 的唯一可执行文件来源。
//!
//! CEF 运行时不提供 Node 模式，随包运行时是独立的 Node.js 发行版；路径解析的唯一
//! 实现在 [`crate::config::node_executable`]（离线包 `$Resources/node`、普通安装的
//! 依赖托管根，debug 构建回落 PATH）。这里只做转发，保证所有拉起 JS 入口的调用点与
//! 诊断展示用的是同一个二进制。

use crate::AppHandle;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::heap::RuntimeHeapCap;

/// 运行时上限探测结果：进程内只探测一次，失败也缓存。
///
/// 失败多半是环境性的（NODE_OPTIONS 预加载、运行时缺失、探测超时），重复探测只会让
/// 每次启动/设置查询再等一轮，甚至承担 30 秒超时；下次启动应用时再试。
static HEAP_CAP: OnceLock<Option<RuntimeHeapCap>> = OnceLock::new();
static HEAP_CAP_PROBE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 以 Node 模式运行的 `Command`。
///
/// 调用方只补参数、工作目录与环境。所有拉起 JS 入口的地方都必须走这里。
pub(crate) fn node_command<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Result<std::process::Command, String> {
    Ok(std::process::Command::new(electron_executable(app_handle)?))
}

/// 随包 Node 可执行文件的路径（CLI shim 烘焙与诊断展示用）。
///
/// 名字沿用 Electron 时代的调用面：改名会牵动 12 处调用点，可以后续统一成
/// `node_executable`。
pub(crate) fn electron_executable<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Result<PathBuf, String> {
    crate::config::node_executable(app_handle)
}

/// 随包运行时真实能兑现的堆上限（MB）。
///
/// Electron 的 `heap_size_limit` 探测随 tauri-runtime-electron 一起移除；CEF 也不
/// 提供等价的指针压缩信息。TODO(T-081/M3): 改用随包 node 执行
/// `require('v8').getHeapStatistics().heap_size_limit` 探测；在此之前返回 None，
/// 调用方回退到原有范围而不是凭空猜测。
pub(crate) async fn runtime_heap_cap(binary: &Path) -> Option<RuntimeHeapCap> {
    if let Some(cap) = HEAP_CAP.get() {
        return *cap;
    }
    let _probe = HEAP_CAP_PROBE.lock().await;
    if let Some(cap) = HEAP_CAP.get() {
        return *cap;
    }
    let cap = probe_runtime_heap_cap(binary).await;
    let _ = HEAP_CAP.set(cap);
    cap
}

async fn probe_runtime_heap_cap(_binary: &Path) -> Option<RuntimeHeapCap> {
    log::debug!("Runtime heap probe skipped: Node heap probe is not implemented yet (T-081/M3)");
    None
}

/// 测试用：能跑脚本的 Node 可执行文件。
///
/// 单元测试拿不到 `AppHandle`，但版本探测、脚本注入等用例需要一个真能跑的运行时。
/// TODO(T-081/M3): 随包 Node 落地后优先返回它；在此之前回退到 PATH 上的 node，
/// 让脚本类测试仍可在开发机/CI 上运行。
#[cfg(test)]
pub(crate) fn test_runtime_executable() -> Option<PathBuf> {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}
