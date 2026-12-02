use tauri::utils::config::WindowEffectsConfig;

#[tauri::command]
pub fn set_window_effects(
    window: crate::WebviewWindow,
    effects: WindowEffectsConfig,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        tauri_runtime_cef::apply_window_effects(&window, &effects)
            .map_err(|error| format!("WINDOW_EFFECTS_FAILED: {error}"))
    }
    #[cfg(target_os = "macos")]
    {
        window
            .set_effects(Some(effects))
            .map_err(|error| format!("WINDOW_EFFECTS_FAILED: {error}"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (window, effects);
        Err("WINDOW_EFFECTS_UNSUPPORTED: native window effects are implemented on Windows and macOS only".into())
    }
}

#[tauri::command]
pub fn clear_window_effects(window: crate::WebviewWindow) -> Result<(), String> {
    #[cfg(windows)]
    {
        tauri_runtime_cef::clear_window_effects(&window)
            .map_err(|error| format!("WINDOW_EFFECTS_FAILED: {error}"))
    }
    #[cfg(target_os = "macos")]
    {
        window
            .set_effects(None::<WindowEffectsConfig>)
            .map_err(|error| format!("WINDOW_EFFECTS_FAILED: {error}"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = window;
        Err("WINDOW_EFFECTS_UNSUPPORTED: native window effects are implemented on Windows and macOS only".into())
    }
}
