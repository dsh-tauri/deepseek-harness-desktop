//! dshDesktop.keyboard / dshDesktop.shortcuts 的原生桥接侧。
//!
//! 输入捕获与偏好持久化在 electron-rs 主进程（上游桌面端同款移植）；这里只做四件事：
//! 启动时把设备隔离的键位文件路径与平台交给运行时、把宿主文档的桥调用转发成 RPC、
//! 把运行时输入/配置事件广播给页面、以及原样的关闭窗口受理。
//! 捕获只在 macOS 启用：其它平台的宿主文档没有 `data-platform`，客户端仍在 web
//! 运行时，原生拦截会抢走页面自己的快捷键分发。

use crate::AppHandle;
use serde_json::Value;
use tauri::Manager;

/// 键位文件与 store 持久化同口径三方隔离：E2E 与开发构建不得污染正式键位配置。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn keybindings_file_name() -> &'static str {
    if crate::config::is_e2e_run() {
        "keybindings.test.json"
    } else if cfg!(debug_assertions) {
        "keybindings.dev.json"
    } else {
        "keybindings.json"
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn shortcuts_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

fn electron_client(
    app: &AppHandle,
) -> Result<std::sync::Arc<electron_rs::Electron>, String> {
    Ok(app
        .state::<tauri_runtime_electron::ElectronClient>()
        .inner()
        .clone())
}

/// 启动一次性接线：配置持久化路径并持续转发输入与配置事件。
/// 只在 macOS 启用（见模块注释）；重复调用安全——第二个调用方直接返回。
#[cfg(target_os = "macos")]
pub fn setup(app: &AppHandle) {
    use std::sync::OnceLock;
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let client = match electron_client(&app_handle) {
            Ok(client) => client,
            Err(error) => {
                log::warn!("[shortcuts] electron client unavailable: {error}");
                return;
            }
        };
        let directory = match app_handle.path().app_data_dir() {
            Ok(directory) => directory,
            Err(error) => {
                log::warn!("[shortcuts] app data dir unavailable: {error}");
                return;
            }
        };
        let path = directory.join(keybindings_file_name()).to_string_lossy().to_string();
        if let Err(error) = client
            .call(electron_rs::rpc::shortcuts::Setup {
                path,
                platform: shortcuts_platform().to_string(),
            })
            .await
        {
            log::warn!("[shortcuts] setup failed: {error}");
        }
        forward_events(app_handle, client);
    });
}

#[cfg(not(target_os = "macos"))]
pub fn setup(_app: &AppHandle) {}

/// 把运行时的快捷键事件转成页面事件：输入按焦点过滤、配置按序号去重，双方都在页面侧完成。
#[cfg(target_os = "macos")]
fn forward_events(app: AppHandle, client: std::sync::Arc<electron_rs::Electron>) {
    use tauri::Emitter;
    let receiver = client.subscribe();
    std::thread::spawn(move || {
        while let Ok(event) = receiver.recv() {
            let Some(name) = event.get("event").and_then(Value::as_str) else {
                continue;
            };
            let params = event.get("params").cloned().unwrap_or(Value::Null);
            match name {
                "shortcuts.input" => {
                    let payload = params.get("input").cloned().unwrap_or(Value::Null);
                    if let Err(error) = app.emit("dsh-shortcuts-input", payload) {
                        log::warn!("[shortcuts] input forward failed: {error}");
                    }
                }
                "shortcuts.changed" => {
                    let payload = params.get("snapshot").cloned().unwrap_or(Value::Null);
                    if let Err(error) = app.emit("dsh-shortcuts-changed", payload) {
                        log::warn!("[shortcuts] change forward failed: {error}");
                    }
                }
                _ => {}
            }
        }
        log::warn!("[shortcuts] electron event channel closed");
    });
}

#[tauri::command]
pub async fn shortcuts_get(app: AppHandle, definitions: Value) -> Result<Value, String> {
    electron_client(&app)?
        .call(electron_rs::rpc::shortcuts::Get { definitions })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn shortcuts_edit(app: AppHandle, edit: Value, revision: String) -> Result<Value, String> {
    electron_client(&app)?
        .call(electron_rs::rpc::shortcuts::Edit { edit, revision })
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn shortcuts_recording(app: AppHandle, active: bool) -> Result<(), String> {
    electron_client(&app)?
        .call(electron_rs::rpc::shortcuts::Recording { active })
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn shortcuts_close_window(app: AppHandle, revision: String) -> Result<(), String> {
    electron_client(&app)?
        .call(electron_rs::rpc::shortcuts::CloseWindow { revision })
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}
