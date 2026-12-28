use crate::{AppHandle, Webview, WebviewWindow};
use tauri::Runtime;
use tauri_runtime_electron::WebviewLoadState;

pub fn apply_native_zoom<R: Runtime>(
    window: &WebviewWindow<R>,
    zoom_factor: f64,
) -> Result<(), String> {
    window
        .set_zoom(zoom_factor)
        .map_err(|error| format!("ZOOM_APPLY_FAILED: {error}"))
}

/// 每次文档加载完成后重新写回缩放。
///
/// Electron 的缩放按 host 记账：导航到 DSH 文档、或切回先前缩放过的 host 时都
/// 会丢掉当前值，只有加载完成时重新设置才稳定；默认缩放同样要写回，用来清掉该
/// host 之前记住的缩放。运行时每个 webview 只保留一个加载状态回调，这里由恢复
/// 钩子统一分发，不能再单独注册覆盖 ProcessGone。
pub fn apply_zoom_after_load(app: &AppHandle, webview: &Webview, state: WebviewLoadState) {
    if state != WebviewLoadState::Finished {
        return;
    }
    let zoom_factor = crate::config::get_store_dat_setting(app).zoom_factor;
    if let Err(error) = webview.set_zoom(zoom_factor) {
        log::warn!("[zoom] document zoom was not applied: {error}");
    }
}
