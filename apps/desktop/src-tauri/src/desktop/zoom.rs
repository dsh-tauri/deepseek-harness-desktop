use tauri::webview::PageLoadEvent;
use tauri::{Manager, Runtime, Webview, WebviewWindow};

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
/// Chromium 的缩放按 host 记账（`cef_browser_host_t::set_zoom_level` 只作用于当前
/// 文档的 origin）：导航到 DSH 文档、或切回先前缩放过的 host 时都会丢掉当前值，
/// 只有加载完成时重新设置才稳定；默认缩放同样要写回，用来清掉该 host 之前记住的
/// 缩放。CEF 没有创建后的加载钩子（Electron 的 `on_webview_load_state` 无对应），
/// 由 webview 构建时的 `on_page_load` 调用本函数。
pub fn apply_zoom_on_load<R: Runtime>(
    webview: &Webview<R>,
    event: PageLoadEvent,
) -> Result<(), String> {
    if event != PageLoadEvent::Finished {
        return Ok(());
    }
    let zoom_factor = crate::config::get_store_dat_setting(webview.app_handle()).zoom_factor;
    webview
        .set_zoom(zoom_factor)
        .map_err(|error| format!("ZOOM_APPLY_FAILED: {error}"))
}
