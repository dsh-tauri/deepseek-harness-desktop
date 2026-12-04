//! Harness Core 多版本与本地核心切换。
//!
//! 管理本地 CLI 核心与预打包的各个发布版本，支持切换活动核心、下载历史版本
//! 到槽位、卸载已下载的历史版本，以及通过用户包管理器 CLI 更新本地核心。

use crate::AppHandle;
use crate::service::core;

/// 核心列表：本地 CLI 核心 + 预打包各版本（含 active 标记、cli path 与
/// preview 预览版标记）。`core_asar` 是面板当前的发行格式草稿（默认读 store）：
/// 关闭时版本行来自 npm registry，开启时来自 deepseek-harness-pkg 的 GitHub releases；
/// 拉取失败时降级为磁盘扫描（离线/限流仍可用）。
#[tauri::command]
pub async fn get_cores(
    app_handle: AppHandle,
    core_asar: Option<bool>,
) -> Vec<core::HarnessCore> {
    core::list(&app_handle, core_asar).await
}

/// 切换活动核心（id: `local` | `app` | `app-<tag>`；持久化 + 预打包版本目录
/// 互换；自动重启由前端负责）
#[tauri::command]
pub async fn set_active_core(
    window: crate::Window,
    app_handle: AppHandle,
    id: String,
) -> Result<core::HarnessCore, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, core::set_active(&app_handle, &id)).await
}

/// 下载指定 tag 的预打包核心到历史槽位（不激活；切换由 `set_active_core` 完成）
#[tauri::command]
pub async fn download_core(
    window: crate::Window,
    app_handle: AppHandle,
    tag: String,
) -> Result<core::HarnessCore, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, core::download_version(&app_handle, &tag))
        .await
}

/// 用 pnpm 安装指定版本的核心到历史槽位（ASAR 关闭；不激活，切换由 `set_active_core` 完成）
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

/// 卸载已下载的历史版本（激活中的版本不可卸载）
#[tauri::command]
pub async fn remove_core(app_handle: AppHandle, id: String) -> Result<(), String> {
    core::remove_version(&app_handle, &id).await
}

/// 核心引擎当前是否以 asar 归档分发（设置 → 核心 → 高级选项）
#[tauri::command]
pub async fn get_core_asar(app_handle: AppHandle) -> bool {
    crate::config::get_store_dat_setting(&app_handle).core_asar
}

/// 切换核心发行格式偏好：只改设置，不立即下载/切换核心。
///
/// 面板据此把版本列表切到 npm（关闭）或 pkg releases（开启）；实际换用另一形态的
/// 核心要由用户在行上点「切换」完成，下载与重启都发生在那里。
#[tauri::command]
pub async fn set_core_asar(app_handle: AppHandle, enabled: bool) -> Result<(), String> {
    crate::config::update_store_dat_setting(&app_handle, |setting| {
        setting.core_asar = enabled;
    });
    Ok(())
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
