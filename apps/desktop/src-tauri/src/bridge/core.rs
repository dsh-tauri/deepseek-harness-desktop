//! Harness Core 多版本与本地核心切换。
//!
//! 管理本地 CLI 核心与预打包的各个发布版本，支持切换活动核心、下载历史版本
//! 到槽位、卸载已下载的历史版本，以及通过用户包管理器 CLI 更新本地核心。

use crate::AppHandle;
use crate::service::core;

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

#[tauri::command]
pub async fn set_core_asar(
    window: crate::Window,
    app_handle: AppHandle,
    enabled: bool,
    tag: Option<String>,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(
        profile,
        core::switch_format_to(&app_handle, enabled, tag.as_deref()),
    )
    .await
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

/// 改用本地 pnpm 核心：把活动核心与包管理器偏好切到本地 pnpm 安装并同步 CLI shim。
#[tauri::command]
pub async fn switch_to_local_pnpm_core(
    window: crate::Window,
    app_handle: AppHandle,
    expected_version: Option<String>,
    expected_dir: Option<String>,
) -> Result<core::HarnessCore, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(
        profile,
        core::switch_to_local_pnpm_core(
            &app_handle,
            expected_version.as_deref(),
            expected_dir.as_deref(),
        ),
    )
    .await
}
