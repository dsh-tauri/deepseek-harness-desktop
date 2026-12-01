//! Node 模式运行时入口：dsh 与 pnpm 的唯一可执行文件来源。
//!
//! 独立 Node 运行时已废弃。这里的两个函数都从当前 `ElectronClient` 取值——与
//! 显示窗口的是同一个二进制，`ElectronClient::node()` 已带上
//! `ELECTRON_RUN_AS_NODE=1`、独立 stdio 与 kill-on-drop，因此不需要（也不应该）
//! 在别处另立路径解析。

use crate::AppHandle;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tauri::Manager;
use tauri_runtime_electron::Electron;

use super::heap::{self, RuntimeHeapCap};

/// 运行时上限探测结果：进程内只探测一次，失败也缓存。
///
/// 失败多半是环境性的（NODE_OPTIONS 预加载、运行时缺失、探测超时），重复探测只会让
/// 每次启动/设置查询再等一轮，甚至承担 30 秒超时；下次启动应用时再试。
static HEAP_CAP: OnceLock<Option<RuntimeHeapCap>> = OnceLock::new();
static HEAP_CAP_PROBE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn client<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Result<tauri_runtime_electron::ElectronClient, String> {
    app_handle
        .try_state::<tauri_runtime_electron::ElectronClient>()
        .map(|state| state.inner().clone())
        .ok_or_else(|| "ELECTRON_CLIENT_UNAVAILABLE: runtime client is not registered".to_string())
}

/// 以 Node 模式运行随包 Electron 的 `Command`。
///
/// 调用方只补参数、工作目录与环境。所有拉起 JS 入口的地方都必须走这里。
pub(crate) fn node_command<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Result<std::process::Command, String> {
    Ok(client(app_handle)?.node().into_std())
}

/// 随包 Electron 可执行文件的路径（CLI shim 烘焙与诊断展示用）。
///
/// 从同一个 `node()` 命令对象上取程序名，保证与 [`node_command`] 拉起的是同一个
/// 二进制。
pub(crate) fn electron_executable<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Result<PathBuf, String> {
    let path = PathBuf::from(node_command(app_handle)?.get_program());
    path.is_file()
        .then_some(path.clone())
        .ok_or_else(|| format!("ELECTRON_EXECUTABLE_MISSING: {}", path.display()))
}

/// 随包运行时真实能兑现的堆上限（MB）。
///
/// 用 `Electron::heap_size_limit` 以设置允许的最大请求探测一次：Electron 的 V8 带
/// pointer compression cage，超过 4 GB 的请求会被静默钳住，只有运行时自己知道
/// 真实上限。探测失败时返回 None，调用方回退到原有范围而不是凭空猜测。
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

async fn probe_runtime_heap_cap(binary: &Path) -> Option<RuntimeHeapCap> {
    // percentage 压过命令行 size，探测值不再代表这个运行时的能力，交给原有逻辑。
    if heap::node_options_has_percentage_flags_env() {
        log::warn!(
            "Runtime heap probe skipped: NODE_OPTIONS carries a heap percentage flag"
        );
        return None;
    }
    // 预加载模块可能让 Node 事件循环常驻或往 stdout 写东西；API 无法只隔离探测子进程
    // 的环境，跳过比让每次启动/设置查询都等 30 秒超时更可控。
    if heap::node_options_has_preload_flags_env() {
        log::warn!(
            "Runtime heap probe skipped: NODE_OPTIONS preloads a module that could outlive the probe"
        );
        return None;
    }
    match Electron::from_env()
        .binary(binary)
        .heap_size_limit(heap::RUNTIME_HEAP_PROBE_MB)
        .await
    {
        Ok(probe) => {
            if probe.limit_mib() < u64::from(crate::config::HARNESS_HEAP_MIN_MB) {
                log::warn!(
                    "Runtime heap probe answered below the minimum setting: {probe}"
                );
                return None;
            }
            let cap = RuntimeHeapCap::from_probe(probe.limit_mib(), probe.is_clamped());
            log::info!(
                "Runtime heap probe: {probe} (max request {} MB)",
                cap.max_request_mb
            );
            Some(cap)
        }
        Err(error) => {
            log::warn!("Runtime heap probe failed: {error}");
            None
        }
    }
}

/// 测试用：本机随包 Electron 可执行文件（Node 模式）。
///
/// 单元测试拿不到 `AppHandle`，但版本探测等用例需要一个真能跑的运行时。测试
/// 可执行文件在 `target/debug/deps/`，而分发的 Electron 在 `target/electron/
/// <platform>-<arch>/`（构建产物）或 `target/debug/runtime/`（捆绑布局），因此
/// 两条路径都试；都没有时用例自行跳过。
#[cfg(test)]
pub(crate) fn test_runtime_executable() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let deps = executable.parent()?;
    let target_root = deps.parent()?;
    let mut roots = vec![
        target_root.join("runtime"),
        target_root.join("electron"),
        target_root.join("debug").join("runtime"),
    ];
    if let Ok(profile) = std::env::var("PROFILE") {
        roots.push(target_root.join(profile).join("runtime"));
    }
    roots.into_iter().find_map(|root| {
        electron_rs::electron_binary(&root)
            .ok()
            .filter(|path| path.is_file())
    })
}
