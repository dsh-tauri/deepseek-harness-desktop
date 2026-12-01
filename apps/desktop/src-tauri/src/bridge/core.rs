//! Harness Core 多版本与本地核心切换。
//!
//! 管理本地 CLI 核心与 npm 上各发行版本：安装某个版本到槽位、切换活动核心、
//! 卸载已安装的历史版本，以及通过用户包管理器 CLI 更新本地核心。

use crate::AppHandle;
use crate::service::core;

/// 核心列表：本地 CLI 核心 + npm 上各版本（含 active 标记、cli path 与
/// preview 预览版标记）。版本行数据源为 npm registry；拉取失败时降级为磁盘扫描
/// （离线仍可用）。
#[tauri::command]
pub async fn get_cores(app_handle: AppHandle) -> Vec<core::HarnessCore> {
    core::list(&app_handle).await
}

/// 切换活动核心（id: `local` | `app` | `app-bundled` | `app-<version>`；持久化 +
/// 版本目录互换；自动重启由前端负责）
#[tauri::command]
pub async fn set_active_core(
    window: crate::Window,
    app_handle: AppHandle,
    id: String,
) -> Result<core::HarnessCore, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, core::set_active(&app_handle, &id)).await
}

/// 用 pnpm 安装指定版本的核心到历史槽位（不激活；切换由 `set_active_core` 完成）
#[tauri::command]
pub async fn install_core(
    window: crate::Window,
    app_handle: AppHandle,
    version: String,
) -> Result<core::HarnessCore, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, core::install_version(&app_handle, &version))
        .await
}

/// 卸载已安装的历史版本（激活中的版本不可卸载）
#[tauri::command]
pub async fn remove_core(app_handle: AppHandle, id: String) -> Result<(), String> {
    core::remove_version(&app_handle, &id).await
}

#[tauri::command]
pub async fn update_local_core(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<String, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        core::update_local_core(app_handle).await
    })
    .await
}
