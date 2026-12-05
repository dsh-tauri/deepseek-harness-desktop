#[cfg(target_os = "macos")]
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(windows, target_os = "macos"))]
use std::sync::OnceLock;
use tauri::{Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder, ipc::Invoke};
use tauri_plugin_window_state::WindowExt;
use tauri_runtime_electron::ElectronRuntime;

#[cfg(windows)]
use windows_sys::Win32::UI::{
    Shell::ExtractIconExW,
    WindowsAndMessaging::{HICON, ICON_BIG, ICON_SMALL, SendMessageW, WM_GETICON, WM_SETICON},
};

use tauri::menu::{Menu, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

#[cfg(target_os = "macos")]
use tauri::menu::{PredefinedMenuItem, Submenu};

#[cfg(target_os = "macos")]
static MACOS_FULLSCREEN_MENU_ITEM: OnceLock<Mutex<Option<MenuItem<ElectronRuntime>>>> =
    OnceLock::new();

#[cfg(target_os = "macos")]
const MACOS_VIEW_COMMANDS: [(&str, &str); 4] = [
    ("desktop-toggle-sidebar", "menu.toggle_sidebar"),
    ("desktop-toggle-right-panel", "menu.toggle_right_panel"),
    ("desktop-open-terminal", "menu.open_terminal"),
    ("desktop-search-chats", "menu.search_chats"),
];

use crate::utils::show_main_window;

#[cfg(any(target_os = "macos", test))]
const TRAFFIC_LIGHT_INSET_X: f64 = 16.0;

#[cfg(any(target_os = "macos", test))]
const TRAFFIC_LIGHT_INSET_Y: f64 = 18.0;

#[cfg(target_os = "macos")]
const SHELL_PLATFORM: &str = "darwin";

#[cfg(not(target_os = "macos"))]
const SHELL_PLATFORM: &str = "";

pub const MAIN_WINDOW_LABEL: &str = "main";

/// 由插件持久化的窗口状态位：只留尺寸、位置与最大化。
///
/// 可见性与装饰由本项目自己的壳层控制（自绘窗框、Windows 上先隐藏建窗再 show），交给插件
/// 恢复会在启动时把窗口抢先显示出来并改写装饰样式，因此刻意不纳入。
pub const WINDOW_STATE_FLAGS: tauri_plugin_window_state::StateFlags =
    tauri_plugin_window_state::StateFlags::SIZE
        .union(tauri_plugin_window_state::StateFlags::POSITION)
        .union(tauri_plugin_window_state::StateFlags::MAXIMIZED);

static EXTRA_WINDOW_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn setup(app_handle: crate::AppHandle) {
    if let Err(e) = crate::service::plugin::remove_legacy_bundled_plugins(&app_handle) {
        log::warn!("legacy bundled plugins cleanup skipped: {e}");
    }

    crate::service::workflow::sweep_orphan_harness(&app_handle);

    // 独立 Node 运行时已废弃：清掉历史安装留下的 `$AppData/runtime`，避免它以
    // 陈旧文件继续被诊断信息或用户误认为有效运行时。
    if let Err(e) = crate::service::migrate::remove_legacy_node_runtime(&app_handle) {
        log::warn!("legacy node runtime cleanup skipped: {e}");
    }

    let dsh_home = crate::config::get_dsh_data_path(&app_handle);
    if let Err(e) = crate::service::migrate::heal_stale_pnpm_metadata(&dsh_home) {
        log::warn!("pnpm modules metadata self-heal skipped: {e}");
    }
    if let Err(e) = crate::service::migrate::remove_plugin_snapshots(&dsh_home) {
        log::warn!("plugin snapshot cleanup skipped: {e}");
    }

    if let Err(e) = crate::service::core::retire_directory_core(&app_handle) {
        log::warn!("legacy directory core retirement skipped: {e}");
    }
    // 必须在启动 Harness 之前同步迁移：入口路径可能在 setup 返回后立刻被解析，
    // 一边启动一边改名会让刚解析出的旧路径失效。
    if let Err(e) = crate::service::migrate::rename_legacy_core_archives(&app_handle) {
        log::warn!("core archive migration skipped: {e}");
    }

    crate::service::profile::ensure_desktop_profile(&app_handle);

    crate::service::workflow::instances::bind_window(
        MAIN_WINDOW_LABEL,
        &crate::service::profile::active_profile(&app_handle),
    );
    crate::service::scheduler::start(&app_handle);

    #[cfg(not(debug_assertions))]
    crate::desktop::deep_link::init(&app_handle);

    let app_for_start = app_handle.clone();
    tauri::async_runtime::spawn(async move {
        let setting = crate::config::get_store_dat_setting(&app_for_start);
        if !setting.auto_start {
            log::debug!("auto_start disabled, skipping startup");
            return;
        }
        let profile =
            crate::service::workflow::instances::window_profile(&app_for_start, MAIN_WINDOW_LABEL);
        if let Err(e) = crate::service::workflow::instances::scope(
            profile,
            crate::service::workflow::start(app_for_start),
        )
        .await
        {
            log::error!("start failed: {}", e);
        }
    });

    tauri::async_runtime::spawn(async move {
        let setting = crate::config::get_store_dat_setting(&app_handle);
        if !setting.installed || !setting.cli_link_enabled {
            return;
        }
        if let Err(e) = crate::service::cli::ensure(&app_handle) {
            log::warn!("cli link self-heal failed: {e}");
        }
    });
}

pub fn tray<R: Runtime>(app: &crate::AppHandle<R>) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    if let Err(error) = build_tray(app) {
        log::warn!("[tray] LINUX_TRAY_FAILED: {error}");
        retry_tray_on_watcher(app.clone());
    }
    #[cfg(not(target_os = "linux"))]
    build_tray(app)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn retry_tray_on_watcher<R: Runtime>(app: crate::AppHandle<R>) {
    let spawned = std::thread::Builder::new()
        .name("linux-tray-watcher".into())
        .spawn(move || {
            use zbus::MatchRule;
            use zbus::blocking::{Connection, MessageIterator};
            use zbus::message::Type;

            let connection = match Connection::session() {
                Ok(connection) => connection,
                Err(error) => {
                    log::warn!("[tray] LINUX_TRAY_WATCH_FAILED: {error}");
                    return;
                }
            };
            let Ok(watcher) = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher")
            else {
                return;
            };
            let Ok(rule) = (|| {
                Ok::<_, zbus::Error>(
                    MatchRule::builder()
                        .msg_type(Type::Signal)
                        .sender("org.freedesktop.DBus")?
                        .interface("org.freedesktop.DBus")?
                        .member("NameOwnerChanged")?
                        .add_arg("org.kde.StatusNotifierWatcher")?
                        .build(),
                )
            })() else {
                return;
            };
            let Ok(mut signals) = MessageIterator::for_match_rule(rule, &connection, Some(4))
            else {
                return;
            };
            let dbus = match zbus::blocking::fdo::DBusProxy::new(&connection) {
                Ok(dbus) => dbus,
                Err(error) => {
                    log::warn!("[tray] LINUX_TRAY_WATCH_FAILED: {error}");
                    return;
                }
            };
            match dbus.name_has_owner(watcher) {
                Ok(true) => {
                    if build_tray(&app).is_ok() {
                        return;
                    }
                }
                Ok(false) => {}
                Err(error) => log::warn!("[tray] LINUX_TRAY_WATCH_FAILED: {error}"),
            }
            for signal in &mut signals {
                let Ok(signal) = signal else {
                    break;
                };
                let Ok((_, _, new_owner)) = signal.body().deserialize::<(String, String, String)>()
                else {
                    continue;
                };
                if !new_owner.is_empty() && build_tray(&app).is_ok() {
                    return;
                }
            }
            log::warn!("[tray] LINUX_TRAY_WATCH_FAILED: watcher signal stream closed");
        });
    if let Err(error) = spawned {
        log::warn!("[tray] LINUX_TRAY_WATCH_FAILED: {error}");
    }
}

fn build_tray<R: Runtime>(app: &crate::AppHandle<R>) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    let icon = tauri::image::Image::from_bytes(include_bytes!("../../icons/macos-tray.png"))?;
    #[cfg(not(target_os = "macos"))]
    let icon = app.default_window_icon().unwrap().clone();

    let open_label = crate::config::i18n::t("menu.open_panel");
    let quit_label = crate::config::i18n::t("menu.quit");
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", open_label, true, None::<&str>)?,
            &MenuItem::with_id(app, "quit", quit_label, true, None::<&str>)?,
        ],
    )?;

    fn handle_menu_event<R: Runtime>(app: &crate::AppHandle<R>, event: &MenuEvent) {
        match event.id().as_ref() {
            "open" => show_main_window(app),
            "quit" => {
                app.exit(0);
            }
            _ => {}
        }
    }

    fn handle_tray_icon_event<R: Runtime>(tray: &tauri::tray::TrayIcon<R>, event: &TrayIconEvent) {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            show_main_window(tray.app_handle());
        }
    }

    // macOS 上不给托盘项设 tooltip：NSStatusItem 处于不可见状态（菜单栏图标被系统挤进
    // 不可见区、或被收起）时，对应 tooltip 收不到 mouseExited，会滞留成一块悬浮在产品名
    // 上的小药丸（NSToolTip 窗口，窗口层级 103），无视 app 前后台盖在其它窗口上面。
    // 托盘菜单里已有「打开面板 / 退出」，这个 tooltip 不提供额外信息。
    #[cfg(target_os = "macos")]
    let _ = TrayIconBuilder::new()
        .icon(icon)
        .icon_as_template(true)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| handle_menu_event(app, &event))
        .on_tray_icon_event(move |tray, event| handle_tray_icon_event(tray, &event))
        .build(app)?;

    #[cfg(not(target_os = "macos"))]
    let _ = TrayIconBuilder::new()
        .icon(icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip(crate::desktop::product_name(app))
        .on_menu_event(move |app, event| handle_menu_event(app, &event))
        .on_tray_icon_event(move |tray, event| handle_tray_icon_event(tray, &event))
        .build(app)?;

    Ok(())
}

#[cfg(target_os = "macos")]
pub fn install_macos_menu(app: &crate::AppHandle<ElectronRuntime>) -> tauri::Result<()> {
    let setting = crate::config::get_store_dat_setting(app);
    crate::config::i18n::set_language(crate::config::i18n::lang_from_setting(&setting.language));

    let config = MenuItem::with_id(
        app,
        "desktop-config",
        crate::config::i18n::t("menu.settings"),
        true,
        Some("CmdOrCtrl+,"),
    )?;
    let profiles = MenuItem::with_id(
        app,
        "desktop-profiles",
        crate::config::i18n::t("menu.profiles"),
        true,
        None::<&str>,
    )?;
    let plugins = MenuItem::with_id(
        app,
        "desktop-plugins",
        crate::config::i18n::t("menu.plugins"),
        true,
        None::<&str>,
    )?;
    let harness = MenuItem::with_id(
        app,
        "desktop-harness",
        crate::config::i18n::t("menu.harness"),
        true,
        None::<&str>,
    )?;
    let restart = MenuItem::with_id(
        app,
        "desktop-restart",
        crate::config::i18n::t("menu.restart"),
        true,
        None::<&str>,
    )?;
    let remote_machines = MenuItem::with_id(
        app,
        "desktop-remote-machines",
        crate::config::i18n::t("menu.remote_machines"),
        true,
        None::<&str>,
    )?;
    let remote_sync = MenuItem::with_id(
        app,
        "desktop-remote-sync",
        crate::config::i18n::t("menu.remote_sync"),
        true,
        None::<&str>,
    )?;
    let remote_menu = Submenu::with_id_and_items(
        app,
        "desktop-remote-menu",
        crate::config::i18n::t("menu.remote"),
        true,
        &[&remote_machines, &remote_sync],
    )?;
    let run_separator = PredefinedMenuItem::separator(app)?;
    let is_fullscreen = app
        .get_window("main")
        .and_then(|window| window.is_fullscreen().ok())
        .unwrap_or(false);
    let fullscreen_label = crate::config::i18n::t(fullscreen_menu_label_key(is_fullscreen));
    let fullscreen = MenuItem::with_id(
        app,
        "desktop-fullscreen",
        &fullscreen_label,
        true,
        Some("Ctrl+Super+F"),
    )?;
    let run_menu = Submenu::with_id_and_items(
        app,
        "desktop-run-menu",
        crate::config::i18n::t("menu.run"),
        true,
        &[&profiles, &plugins, &harness, &remote_menu, &run_separator, &restart],
    )?;
    let view_commands = MACOS_VIEW_COMMANDS
        .iter()
        .map(|(id, key)| {
            MenuItem::with_id(app, *id, crate::config::i18n::t(key), false, None::<&str>)
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let view_separator = PredefinedMenuItem::separator(app)?;
    let zoom_in = MenuItem::with_id(
        app,
        "desktop-zoom-in",
        crate::config::i18n::t("menu.zoom_in"),
        true,
        Some("CmdOrCtrl+Equal"),
    )?;
    let zoom_out = MenuItem::with_id(
        app,
        "desktop-zoom-out",
        crate::config::i18n::t("menu.zoom_out"),
        true,
        Some("CmdOrCtrl+-"),
    )?;
    let zoom_reset = MenuItem::with_id(
        app,
        "desktop-zoom-reset",
        crate::config::i18n::t("menu.actual_size"),
        true,
        Some("CmdOrCtrl+0"),
    )?;
    let reload_separator = PredefinedMenuItem::separator(app)?;
    let reload_page = MenuItem::with_id(
        app,
        "desktop-reload-page",
        crate::config::i18n::t("menu.reload_page"),
        true,
        Some("F5"),
    )?;
    let fullscreen_separator = PredefinedMenuItem::separator(app)?;
    let view_menu = Submenu::with_id_and_items(
        app,
        "desktop-view-menu",
        crate::config::i18n::t("menu.view"),
        true,
        &[
            &view_commands[0],
            &view_commands[1],
            &view_commands[2],
            &view_commands[3],
            &view_separator,
            &zoom_in,
            &zoom_out,
            &zoom_reset,
            &reload_separator,
            &reload_page,
            &fullscreen_separator,
            &fullscreen,
        ],
    )?;

    let about = MenuItem::with_id(
        app,
        "desktop-about",
        crate::config::i18n::t("menu.about"),
        true,
        None::<&str>,
    )?;
    let about_separator = PredefinedMenuItem::separator(app)?;
    let check_update = MenuItem::with_id(
        app,
        "desktop-check-update",
        crate::config::i18n::t("menu.check_update"),
        true,
        None::<&str>,
    )?;
    let settings_separator = PredefinedMenuItem::separator(app)?;
    let services =
        PredefinedMenuItem::services(app, Some(&crate::config::i18n::t("menu.services")))?;
    let services_separator = PredefinedMenuItem::separator(app)?;
    let app_name = crate::desktop::product_name(app);
    let hide_label = format!("{} {}", crate::config::i18n::t("menu.hide"), app_name);
    let hide = PredefinedMenuItem::hide(app, Some(&hide_label))?;
    let hide_others =
        PredefinedMenuItem::hide_others(app, Some(&crate::config::i18n::t("menu.hide_others")))?;
    let show_all =
        PredefinedMenuItem::show_all(app, Some(&crate::config::i18n::t("menu.show_all")))?;
    let quit_separator = PredefinedMenuItem::separator(app)?;
    let quit_label = format!("{} {}", crate::config::i18n::t("menu.quit"), app_name);
    let quit = PredefinedMenuItem::quit(app, Some(&quit_label))?;
    let system_application_menu = Submenu::with_id_and_items(
        app,
        "desktop-system-application-menu",
        app_name,
        true,
        &[
            &about,
            &about_separator,
            &config,
            &check_update,
            &settings_separator,
            &services,
            &services_separator,
            &hide,
            &hide_others,
            &show_all,
            &quit_separator,
            &quit,
        ],
    )?;

    let run_logs = MenuItem::with_id(
        app,
        "desktop-copy-run-logs",
        crate::config::i18n::t("menu.run_logs"),
        true,
        None::<&str>,
    )?;
    let toggle_devtools = MenuItem::with_id(
        app,
        "desktop-toggle-devtools",
        crate::config::i18n::t("menu.toggle_devtools"),
        true,
        None::<&str>,
    )?;
    let task_manager = MenuItem::with_id(
        app,
        "desktop-task-manager",
        crate::config::i18n::t("menu.task_manager"),
        true,
        None::<&str>,
    )?;
    let help_separator = PredefinedMenuItem::separator(app)?;
    let documentation = MenuItem::with_id(
        app,
        "desktop-documentation",
        crate::config::i18n::t("menu.documentation"),
        true,
        None::<&str>,
    )?;
    let keyboard_shortcuts = MenuItem::with_id(
        app,
        "desktop-keyboard-shortcuts",
        crate::config::i18n::t("menu.keyboard_shortcuts"),
        true,
        None::<&str>,
    )?;
    let desktop_feedback = MenuItem::with_id(
        app,
        "desktop-feedback",
        crate::config::i18n::t("menu.desktop_feedback"),
        true,
        None::<&str>,
    )?;
    let harness_feedback = MenuItem::with_id(
        app,
        "desktop-harness-feedback",
        crate::config::i18n::t("menu.harness_feedback"),
        true,
        None::<&str>,
    )?;
    let feedback_separator = PredefinedMenuItem::separator(app)?;
    let help_menu = Submenu::with_id_and_items(
        app,
        "desktop-help-menu",
        crate::config::i18n::t("menu.help"),
        true,
        &[
            &documentation,
            &keyboard_shortcuts,
            &help_separator,
            &desktop_feedback,
            &harness_feedback,
            &feedback_separator,
            &run_logs,
            &toggle_devtools,
            &task_manager,
        ],
    )?;

    let new_window = MenuItem::with_id(
        app,
        "desktop-new-window",
        crate::config::i18n::t("menu.new_window"),
        true,
        Some("CmdOrCtrl+N"),
    )?;
    let new_chat = MenuItem::with_id(
        app,
        "desktop-new-chat",
        crate::config::i18n::t("menu.new_chat"),
        true,
        Some("CmdOrCtrl+Shift+N"),
    )?;
    let open_folder = MenuItem::with_id(
        app,
        "desktop-open-folder",
        crate::config::i18n::t("menu.open_folder"),
        true,
        Some("CmdOrCtrl+O"),
    )?;
    let file_separator_close = PredefinedMenuItem::separator(app)?;
    let close = PredefinedMenuItem::close_window(app, Some(&crate::config::i18n::t("menu.close")))?;
    let file_menu = Submenu::with_id_and_items(
        app,
        "desktop-file-menu",
        crate::config::i18n::t("menu.file"),
        true,
        &[
            &new_window,
            &new_chat,
            &open_folder,
            &file_separator_close,
            &close,
        ],
    )?;

    let undo = PredefinedMenuItem::undo(app, Some(&crate::config::i18n::t("menu.undo")))?;
    let redo = PredefinedMenuItem::redo(app, Some(&crate::config::i18n::t("menu.redo")))?;
    let edit_separator = PredefinedMenuItem::separator(app)?;
    let cut = PredefinedMenuItem::cut(app, Some(&crate::config::i18n::t("menu.cut")))?;
    let copy = PredefinedMenuItem::copy(app, Some(&crate::config::i18n::t("menu.copy")))?;
    let paste = PredefinedMenuItem::paste(app, Some(&crate::config::i18n::t("menu.paste")))?;
    let select_all =
        PredefinedMenuItem::select_all(app, Some(&crate::config::i18n::t("menu.select_all")))?;
    let edit_menu = Submenu::with_id_and_items(
        app,
        "desktop-edit-menu",
        crate::config::i18n::t("menu.edit"),
        true,
        &[
            &undo,
            &redo,
            &edit_separator,
            &cut,
            &copy,
            &paste,
            &select_all,
        ],
    )?;

    let minimize =
        PredefinedMenuItem::minimize(app, Some(&crate::config::i18n::t("menu.minimize")))?;
    let zoom = PredefinedMenuItem::maximize(app, Some(&crate::config::i18n::t("menu.zoom")))?;
    let window_separator = PredefinedMenuItem::separator(app)?;
    let bring_all_to_front = PredefinedMenuItem::bring_all_to_front(
        app,
        Some(&crate::config::i18n::t("menu.bring_all_to_front")),
    )?;
    let window_menu = Submenu::with_id_and_items(
        app,
        "desktop-window-menu",
        crate::config::i18n::t("menu.window"),
        true,
        &[&minimize, &zoom, &window_separator, &bring_all_to_front],
    )?;

    let menu = Menu::with_items(
        app,
        &[
            &system_application_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &run_menu,
            &window_menu,
            &help_menu,
        ],
    )?;
    let _ = app.set_menu(menu)?;
    window_menu.set_as_windows_menu_for_nsapp()?;
    help_menu.set_as_help_menu_for_nsapp()?;
    *MACOS_FULLSCREEN_MENU_ITEM
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(fullscreen);
    app.emit("macos-menu-rebuilt", ())?;
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
fn fullscreen_menu_label_key(is_fullscreen: bool) -> &'static str {
    if is_fullscreen {
        "menu.exit_fullscreen"
    } else {
        "menu.enter_fullscreen"
    }
}

fn help_menu_window_label<'a>(
    windows: impl IntoIterator<Item = (&'a str, bool)>,
) -> Option<&'a str> {
    let mut main_window = None;
    for (label, focused) in windows {
        if focused {
            return Some(label);
        }
        if label == MAIN_WINDOW_LABEL {
            main_window = Some(label);
        }
    }
    main_window
}

#[cfg(test)]
mod help_menu_tests {
    use super::help_menu_window_label;

    #[test]
    fn help_links_prefer_the_focused_shell_window() {
        for windows in [
            [("main", false), ("window-1", true)],
            [("window-1", true), ("main", false)],
        ] {
            assert_eq!(help_menu_window_label(windows), Some("window-1"));
        }
        assert_eq!(
            help_menu_window_label([("window-1", false), ("main", true)]),
            Some("main")
        );
    }

    #[test]
    fn help_links_fall_back_to_main_when_all_windows_are_unfocused() {
        for windows in [
            [("main", false), ("window-1", false)],
            [("window-1", false), ("main", false)],
        ] {
            assert_eq!(help_menu_window_label(windows), Some("main"));
        }
    }

    #[test]
    fn help_links_never_fall_back_to_an_arbitrary_extra_window() {
        assert_eq!(help_menu_window_label([("window-1", false)]), None);
        assert_eq!(help_menu_window_label([]), None);
    }
}

#[derive(serde::Deserialize)]
pub struct ViewMenuEntry {
    id: String,
    enabled: bool,
    shortcut: Option<String>,
}

#[tauri::command]
pub fn sync_view_menu(
    window: crate::Window<ElectronRuntime>,
    entries: Vec<ViewMenuEntry>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if !window.is_focused().unwrap_or(false) {
            return Ok(());
        }
        let Some(menu) = window.app_handle().menu() else {
            return Ok(());
        };
        let Some(view) = menu.get("desktop-view-menu") else {
            return Ok(());
        };
        let Some(view) = view.as_submenu() else {
            return Ok(());
        };
        for (id, key) in MACOS_VIEW_COMMANDS {
            let Some(item) = view.get(id) else {
                continue;
            };
            let Some(item) = item.as_menuitem() else {
                continue;
            };
            let entry = entries.iter().find(|entry| entry.id == id);
            let enabled = entry.is_some_and(|entry| entry.enabled);
            let mut label = crate::config::i18n::t(key);
            if enabled {
                if let Some(shortcut) = entry
                    .and_then(|entry| entry.shortcut.as_deref())
                    .filter(|shortcut| shortcut.len() <= 80)
                {
                    label.push_str("    ");
                    label.push_str(shortcut);
                }
            }
            item.set_text(label)
                .and_then(|_| item.set_enabled(enabled))
                .map_err(|error| format!("VIEW_MENU_SYNC_FAILED: {error}"))?;
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        for entry in entries {
            let _ = (entry.id, entry.enabled, entry.shortcut);
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn sync_macos_fullscreen_menu(window: &crate::Window<ElectronRuntime>) {
    if !window.is_focused().unwrap_or(false) {
        return;
    }
    let Ok(is_fullscreen) = window.is_fullscreen() else {
        return;
    };
    let label = crate::config::i18n::t(fullscreen_menu_label_key(is_fullscreen));
    let item = MACOS_FULLSCREEN_MENU_ITEM
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let Some(item) = item else {
        return;
    };
    if item.text().ok().as_deref() == Some(label.as_str()) {
        return;
    }
    if let Err(error) = item.set_text(label) {
        log::warn!("[menu] failed to update macOS fullscreen label: {error}");
    }
}

#[cfg(windows)]
fn load_exe_icons(exe: &std::path::Path) -> Option<(HICON, HICON)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let wide: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let (mut large, mut small): (HICON, HICON) = (std::ptr::null_mut(), std::ptr::null_mut());
    let extracted = unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut large, &mut small, 1) };
    if extracted > 0 && !large.is_null() && !small.is_null() {
        return Some((large, small));
    }
    unsafe {
        if !large.is_null() {
            DestroyIcon(large);
        }
        if !small.is_null() {
            DestroyIcon(small);
        }
    }
    None
}

#[cfg(windows)]
fn shared_exe_icons() -> Option<(HICON, HICON)> {
    struct Icons(HICON, HICON);
    unsafe impl Send for Icons {}
    unsafe impl Sync for Icons {}

    static ICONS: OnceLock<Option<Icons>> = OnceLock::new();
    ICONS
        .get_or_init(|| {
            std::env::current_exe()
                .ok()
                .as_deref()
                .and_then(load_exe_icons)
                .map(|(large, small)| Icons(large, small))
        })
        .as_ref()
        .map(|icons| (icons.0, icons.1))
}

#[cfg(windows)]
fn apply_windows_window_icon(window: &crate::WebviewWindow<ElectronRuntime>) {
    let Some((large, small)) = shared_exe_icons() else {
        log::warn!("[icon] exe icon resource unavailable, taskbar keeps the degraded small icon");
        return;
    };
    let hwnd = match window.hwnd() {
        Ok(hwnd) => hwnd.0,
        Err(error) => {
            log::warn!("[icon] window handle unavailable: {error}");
            return;
        }
    };
    unsafe {
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, large as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
        if SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) == 0 {
            log::warn!("[icon] ICON_BIG still unset after registration");
        }
    }
}

fn shell_window_transparent(appearance: &crate::config::Appearance) -> bool {
    #[cfg(target_os = "linux")]
    {
        let _ = appearance;
        !crate::shell_window_opaque()
    }
    #[cfg(target_os = "macos")]
    {
        let _ = appearance;
        true
    }
    #[cfg(all(not(target_os = "linux"), not(target_os = "macos")))]
    {
        appearance.transparency
    }
}

pub(super) fn shell_platform_script() -> String {
    platform_script(SHELL_PLATFORM)
}

fn platform_script(platform: &str) -> String {
    if platform.is_empty() {
        return String::new();
    }
    format!(
        r#"(() => {{
  const platform = {};
  const mark = () => {{
    if (document.documentElement) document.documentElement.dataset.platform = platform;
  }};
  if (document.documentElement) mark();
  else document.addEventListener('DOMContentLoaded', mark, {{ once: true }});
}})();"#,
        serde_json::json!(platform)
    )
}

fn shell_frame_for(transparent: bool) -> bool {
    transparent && (cfg!(target_os = "linux") || cfg!(windows))
}

struct NativeNotificationsAvailable(bool);

pub(super) fn native_notifications_script(app: &crate::AppHandle<ElectronRuntime>) -> String {
    format!(
        "window.__DSH_NOTIFICATIONS_AVAILABLE__ = {};",
        app.state::<NativeNotificationsAvailable>().inner().0
    )
}

/// 页面语言初始化脚本：壳层语言与内嵌 dsh 页面语言是两条独立链路。
///
/// 壳层读桌面端 `.store.dat`，页面里的 dsh 客户端读核心的 `locale.preference`
/// ——后者默认只按 `navigator` 探测，于是「菜单中文、页面英文」。这里把壳层已经
/// 知道的结论一次性交给页面：系统语言顺序（AppImage / 桌面快捷方式拿不到 `LANG`，
/// 只有 Rust 侧能问 `gsettings` 与 `/etc/default/locale`）与用户显式选择。
///
/// `__DSH_LOCALE__` 是 dsh 客户端 `@deepseek-ai/dsh-client-locale` 约定的原生壳桥：
/// `read()` 返回初始化数据，`onChange()` 接收页面切换后的语言，两条链路由此保持同步。
pub(super) fn page_locale_script(setting: &crate::config::Setting) -> String {
    let explicit = setting.language_explicit.then_some(setting.language.as_str());
    let locale = crate::config::i18n::page_locale(explicit);
    let payload = serde_json::json!({
        "language": locale.language,
        "languages": locale.languages,
        "preference": locale.core_preference,
    });
    format!(
        "(() => {{
  const locale = {payload};
  globalThis.__DSH_DESKTOP_LOCALE__ = {{ language: locale.language, languages: locale.languages }};
  globalThis.__DSH_LOCALE__ = {{
    read: async () => ({{ languages: locale.languages.length > 0 ? locale.languages : navigator.languages, preference: locale.preference }}),
    onChange: () => {{}},
  }};
}})();"
    )
}

fn with_shell_chrome<'a>(
    app: &'a crate::AppHandle<ElectronRuntime>,
    builder: WebviewWindowBuilder<'a, ElectronRuntime, crate::AppHandle<ElectronRuntime>>,
) -> tauri::Result<WebviewWindowBuilder<'a, ElectronRuntime, crate::AppHandle<ElectronRuntime>>> {
    let appearance = crate::config::get_store_dat_setting(app).appearance;
    let transparent = shell_window_transparent(&appearance);
    let frame = shell_frame_for(transparent);
    // Linux 与 macOS 的窗口恒为透明窗，透明度只是前端渲染参数，改设置无需重开；
    // Windows 的透明窗在创建时定型，改动必须重启才生效。
    let live_transparency = cfg!(any(target_os = "linux", target_os = "macos"));
    let builder = builder
        .transparent(transparent)
        .initialization_script(native_notifications_script(app))
        .initialization_script(shell_platform_script())
        .initialization_script(format!(
            "window.__DSH_TRANSPARENT__ = {transparent}; window.__DSH_FRAME__ = {frame}; \
             window.__DSH_LIVE_TRANSPARENCY__ = {live_transparency}; window.__DSH_STORE_FILE__ = {};",
            serde_json::json!(crate::config::store_dat_file_name())
        ))
        .inner_size(1280.0, 840.0)
        .min_inner_size(860.0, 620.0)
        .resizable(true);

    #[cfg(any(windows, target_os = "macos"))]
    let builder = if appearance.native_blur_enabled() {
        builder.effects(
            tauri::window::EffectsBuilder::new()
                .effects([
                    tauri::window::Effect::Acrylic,
                    tauri::window::Effect::Mica,
                    tauri::window::Effect::UnderWindowBackground,
                ])
                .state(tauri::window::EffectState::FollowsWindowActiveState)
                .build(),
        )
    } else {
        builder
    };

    #[cfg(windows)]
    let builder = builder.icon(app.default_window_icon().unwrap().clone())?;

    #[cfg(target_os = "linux")]
    let builder = match app.default_window_icon() {
        Some(icon) => builder.icon(icon.clone())?,
        None => builder,
    };

    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(
            TRAFFIC_LIGHT_INSET_X,
            TRAFFIC_LIGHT_INSET_Y,
        ))
        .theme(match crate::config::get_dsh_theme(app) {
            crate::config::DshTheme::System => None,
            crate::config::DshTheme::Light => Some(tauri::Theme::Light),
            crate::config::DshTheme::Dark => Some(tauri::Theme::Dark),
        });

    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);

    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = app;

    Ok(builder)
}

/// 主窗口壳层注入的初始主题：显式偏好直接取；跟随系统时按窗口拿到的系统外观折算。
fn main_shell_theme(
    app: &crate::AppHandle<ElectronRuntime>,
    system: Option<tauri::Theme>,
) -> crate::desktop::shell::Theme {
    use crate::desktop::shell::Theme;
    match crate::config::get_dsh_theme(app) {
        crate::config::DshTheme::Light => Theme::Light,
        crate::config::DshTheme::Dark => Theme::Dark,
        crate::config::DshTheme::System if system == Some(tauri::Theme::Dark) => Theme::Dark,
        crate::config::DshTheme::System => Theme::Light,
    }
}

/// 壳层注入是窗口 UI 的唯一来源，debug 下 `dist.shell/shell.mjs` 缺失时必须在建窗前
/// 明确失败；否则窗口建出来没有任何界面，也不会在文件补上后自愈。
fn shell_injection(
    app: &crate::AppHandle<ElectronRuntime>,
) -> tauri::Result<crate::desktop::shell::ShellInjection> {
    crate::desktop::shell::ShellInjection::new(main_shell_theme(app, None)).ok_or_else(|| {
        tauri::Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "SHELL_MODULE_MISSING: dist.shell/shell.mjs is missing; run `pnpm --filter dsh-desktop build:shell` before starting the desktop app",
        ))
    })
}

pub fn build_main_window(
    app: &crate::AppHandle<ElectronRuntime>,
) -> tauri::Result<crate::WebviewWindow<ElectronRuntime>> {
    let app_handle = app.clone();

    let _geometry_restore = tauri_plugin_window_state::GeometryRestoreGuard::begin();

    let _host_paths =
        tauri_runtime_electron::WebviewSetup::new(MAIN_WINDOW_LABEL)
            .authenticated_web_host_session_key(
                crate::desktop::session_key::window_authenticated_session_key(app, MAIN_WINDOW_LABEL),
            )
            .browser_host()
            .preload_script(include_str!("preload.js.inc"));

    let setting = crate::config::get_store_dat_setting(app);
    let mut webview_builder =
        WebviewWindowBuilder::new(app, MAIN_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
            .title(crate::desktop::product_name(app))
            .initialization_script(include_str!("browser.js.inc"))
            .initialization_script(page_locale_script(&setting));
    let injection = shell_injection(app)?;
    webview_builder = webview_builder.initialization_script(injection.source().to_owned());

    #[cfg(windows)]
    let webview_builder = webview_builder.visible(false);

    let webview_builder = with_shell_chrome(app, webview_builder)?;

    let webview_window = webview_builder
        .on_download(crate::desktop::window::on_download)
        .on_permission_request(|_, kind| match kind {
            tauri::webview::PermissionKind::Microphone => tauri::webview::PermissionResponse::Allow,
            _ => tauri::webview::PermissionResponse::Default,
        })
        .build()?;
    crate::desktop::window::connect_browser_events(webview_window.as_ref())?;
    tauri_runtime_electron::on_new_window(webview_window.as_ref(), move |url, features| {
        crate::desktop::window::on_new_window(app_handle.clone(), url, features)
    })?;
    #[cfg(windows)]
    apply_windows_window_icon(&webview_window);
    apply_window_background(app, &webview_window);
    if let Err(error) = crate::desktop::zoom::apply_zoom_on_load(app, &webview_window) {
        log::warn!("[zoom] document zoom hook was not registered: {error}");
    }

    if let Err(error) = webview_window.restore_state(WINDOW_STATE_FLAGS) {
        log::warn!("[window-state] geometry restore failed: {error}");
    }
    #[cfg(windows)]
    webview_window.show()?;

    Ok(webview_window)
}

fn apply_window_background(
    app: &crate::AppHandle<ElectronRuntime>,
    window: &crate::WebviewWindow<ElectronRuntime>,
) {
    let appearance = crate::config::get_store_dat_setting(app).appearance;
    let background = if shell_window_transparent(&appearance) {
        Some(tauri::webview::Color(0, 0, 0, 0))
    } else {
        crate::config::window_background(crate::config::get_dsh_theme(app), window.theme().ok())
    };
    let Some(color) = background else {
        return;
    };
    if let Err(error) = window.as_ref().set_background_color(Some(color)) {
        log::debug!("[theme] window background color not applied: {error}");
    }
}

pub fn build_shell_window(
    app: &crate::AppHandle<ElectronRuntime>,
    label: String,
    title: &str,
    path: std::path::PathBuf,
    navigation_script: Option<&str>,
) -> tauri::Result<crate::WebviewWindow<ElectronRuntime>> {
    let app_handle = app.clone();

    let _setup = tauri_runtime_electron::WebviewSetup::new(&label)
        .authenticated_web_host_session_key(
            crate::desktop::session_key::window_authenticated_session_key(app, &label),
        )
        .browser_host()
        .preload_script(include_str!("preload.js.inc"));
    let setting = crate::config::get_store_dat_setting(app);
    let mut webview_builder = with_shell_chrome(
        app,
        WebviewWindowBuilder::new(app, label, WebviewUrl::App(path))
            .title(title)
            .initialization_script(include_str!("browser.js.inc"))
            .initialization_script(page_locale_script(&setting)),
    )?;
    let injection = shell_injection(app)?;
    webview_builder = webview_builder.initialization_script(injection.source().to_owned());

    let webview_builder = match navigation_script {
        Some(script) => webview_builder.initialization_script_for_all_frames(script),
        None => webview_builder,
    };

    let window = webview_builder
        .on_download(crate::desktop::window::on_download)
        .on_permission_request(|_, kind| match kind {
            tauri::webview::PermissionKind::Microphone => tauri::webview::PermissionResponse::Allow,
            _ => tauri::webview::PermissionResponse::Default,
        })
        .build()?;
    crate::desktop::window::connect_browser_events(window.as_ref())?;
    tauri_runtime_electron::on_new_window(window.as_ref(), move |url, features| {
        crate::desktop::window::on_new_window(app_handle.clone(), url, features)
    })?;
    #[cfg(windows)]
    apply_windows_window_icon(&window);
    apply_window_background(app, &window);

    if let Err(error) = crate::desktop::zoom::apply_zoom_on_load(app, &window) {
        log::warn!("[zoom] document zoom hook was not registered: {error}");
    }
    let _ = window.set_focus();

    Ok(window)
}

pub fn build_extra_window(
    app: &crate::AppHandle<ElectronRuntime>,
    path: std::path::PathBuf,
    profile: &str,
    navigation_script: Option<&str>,
) -> tauri::Result<crate::WebviewWindow<ElectronRuntime>> {
    let sequence = EXTRA_WINDOW_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let label = format!("window-{sequence}");
    crate::service::workflow::instances::bind_window(&label, profile);
    let title = crate::desktop::product_name(app).to_owned();
    #[cfg(target_os = "macos")]
    let title = format!(
        "{} · {}",
        title,
        crate::config::i18n::t("menu.child_window")
    );
    let result = build_shell_window(
        app,
        label.clone(),
        &title,
        path,
        navigation_script,
    );
    if result.is_err() {
        crate::service::workflow::instances::release_window(&label);
    }
    result
}

#[cfg(all(test, windows))]
mod tests {
    use super::load_exe_icons;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    #[test]
    fn exe_icon_group_yields_large_and_small_handles() {
        let root = std::env::var("SystemRoot").expect("SystemRoot must be set on Windows");
        let shell32 = std::path::Path::new(&root)
            .join("System32")
            .join("shell32.dll");
        let (large, small) =
            load_exe_icons(&shell32).unwrap_or_else(|| panic!("no icon group in shell32.dll"));
        assert!(!large.is_null() && !small.is_null());
        assert_ne!(large, small, "大/小图标不应是同一个句柄");
        unsafe {
            DestroyIcon(large);
            DestroyIcon(small);
        }

        assert!(load_exe_icons(std::path::Path::new("C:/dsh-missing-icon.exe")).is_none());
    }
}

#[cfg(test)]
mod page_locale_tests {
    use super::page_locale_script;

    fn setting(language: &str, explicit: bool) -> crate::config::Setting {
        crate::config::Setting {
            language: language.to_string(),
            language_explicit: explicit,
            ..Default::default()
        }
    }

    /// 注入的 `__DSH_DESKTOP_LOCALE__` 必须与客户端读取的字段同名。
    #[test]
    fn script_publishes_the_shared_bootstrap_fields() {
        let script = page_locale_script(&setting("zh-CN", true));
        for needle in [
            "__DSH_DESKTOP_LOCALE__",
            "__DSH_LOCALE__",
            "read:",
            "onChange:",
            "languages",
            "preference",
        ] {
            assert!(script.contains(needle), "missing {needle}: {script}");
        }
    }

    /// 用户没手动选过语言时，脚本不得把默认值当成显式选择下发。
    #[test]
    fn script_omits_the_explicit_choice_until_the_user_picks_one() {
        let implicit = page_locale_script(&setting("zh-CN", false));
        assert!(implicit.contains("\"language\":null"), "{implicit}");

        let explicit = page_locale_script(&setting("en-US", true));
        assert!(explicit.contains("\"language\":\"en-US\""), "{explicit}");
    }

    /// 核心只认 zh / en 两个偏好值，其余语言必须留空让页面自己探测。
    #[test]
    fn script_only_forwards_a_core_supported_preference() {
        assert!(page_locale_script(&setting("zh-CN", true)).contains("\"preference\":\"zh\""));
        assert!(page_locale_script(&setting("en-US", true)).contains("\"preference\":\"en\""));
        assert!(page_locale_script(&setting("ko-KR", true)).contains("\"preference\":null"));
    }
}

#[cfg(test)]
mod platform_tests {
    use super::platform_script;

    #[test]
    fn darwin_script_marks_the_document_root_before_page_scripts() {
        let script = platform_script("darwin");
        assert!(script.contains("dataset.platform"));
        assert!(script.contains("\"darwin\""));
        assert!(script.contains("DOMContentLoaded"));
    }

    #[test]
    fn other_platforms_inject_no_platform_script() {
        assert!(platform_script("").is_empty());
    }
}

#[cfg(test)]
mod traffic_light_tests {
    use super::{TRAFFIC_LIGHT_INSET_X, TRAFFIC_LIGHT_INSET_Y};

    #[test]
    fn macos_traffic_lights_use_the_official_hidden_inset_position() {
        assert_eq!(TRAFFIC_LIGHT_INSET_X, 16.0);
        assert_eq!(TRAFFIC_LIGHT_INSET_Y, 18.0);
    }
}

#[cfg(test)]
mod shell_frame_tests {
    use super::shell_frame_for;

    #[test]
    fn transparent_shells_draw_their_own_frame_where_the_os_stops_rounding() {
        assert!(!shell_frame_for(false), "不透明窗沿用系统外框");
        assert_eq!(
            shell_frame_for(true),
            cfg!(target_os = "linux") || cfg!(windows),
            "Windows 透明窗拿不到 DWM 圆角，Linux 没有装饰边框，两边都要壳层自绘"
        );
    }
}

#[cfg(test)]
mod menu_tests {
    use super::{fullscreen_menu_label_key, menu_action_window_label};

    #[test]
    fn menu_actions_prefer_the_focused_shell_window_in_any_iteration_order() {
        let windows = [("main", false), ("window-1", true)];
        assert_eq!(menu_action_window_label(windows), Some("window-1"));
        assert_eq!(
            menu_action_window_label(windows.into_iter().rev()),
            Some("window-1")
        );
    }

    #[test]
    fn menu_actions_target_main_when_it_is_focused() {
        assert_eq!(
            menu_action_window_label([("main", true), ("window-1", false)]),
            Some("main")
        );
    }

    #[test]
    fn menu_actions_fall_back_to_main_when_all_windows_are_unfocused() {
        assert_eq!(
            menu_action_window_label([("window-1", false), ("main", false)]),
            Some("main")
        );
    }

    #[test]
    fn menu_actions_target_a_focused_secondary_window_without_main() {
        assert_eq!(
            menu_action_window_label([("window-1", true)]),
            Some("window-1")
        );
    }

    #[test]
    fn menu_actions_have_no_target_without_a_focused_shell_or_main() {
        assert_eq!(menu_action_window_label([("window-1", false)]), None);
        assert_eq!(menu_action_window_label([]), None);
    }

    #[test]
    fn fullscreen_menu_label_tracks_native_fullscreen_state() {
        assert_eq!(fullscreen_menu_label_key(false), "menu.enter_fullscreen");
        assert_eq!(fullscreen_menu_label_key(true), "menu.exit_fullscreen");
    }
}

#[cfg(test)]
mod security_tests {
    use serde_json::Value;

    fn capability() -> Value {
        serde_json::from_str(include_str!("../../capabilities/default.json")).unwrap()
    }

    /// 主窗口把 DSH 作为自身文档加载，而 DSH 由本机 HTTP 服务提供（`http://127.0.0.1:PORT`），
    /// 不属于 Tauri 本地协议，必须由单独的 `hosted-shell` 能力开放——否则 DSH 文档里的壳层
    /// 调不动任何 IPC（`event.emit_to is not allowed on ...`）。那份能力只允许本机回环；
    /// 默认能力保持纯本地，不向任何 URL 开放。
    #[test]
    fn shell_capability_only_trusts_loopback_origins() {
        let default = capability();
        assert_eq!(default["local"], true);
        assert!(
            default.get("remote").is_none(),
            "默认能力只服务本地页面，不得开放给任何 URL"
        );

        let hosted: Value =
            serde_json::from_str(include_str!("../../capabilities/hosted-shell.json")).unwrap();
        assert_eq!(hosted["local"], false, "hosted-shell 只对回环页面生效");
        let urls = hosted["remote"]["urls"]
            .as_array()
            .expect("hosted-shell 必须声明 remote.urls");
        assert!(!urls.is_empty(), "文档即 DSH 时壳层需要在本机 HTTP 源上调 IPC");
        for url in urls {
            let pattern = url.as_str().expect("remote.urls 的元素必须是字符串");
            assert!(
                pattern.starts_with("http://127.0.0.1:") || pattern.starts_with("http://localhost:"),
                "remote.urls 只允许本机回环，实际是 {pattern}"
            );
        }
    }

    #[test]
    fn native_appearance_effects_are_local_shell_only() {
        let appearance: Value =
            serde_json::from_str(include_str!("../../capabilities/appearance-effects.json"))
                .unwrap();
        assert!(appearance.get("remote").is_none());

        let default_permissions = capability()["permissions"]
            .as_array()
            .expect("permissions must be an array")
            .clone();
        assert!(
            !default_permissions
                .iter()
                .any(|permission| { permission.as_str() == Some("core:window:allow-set-effects") })
        );
    }

    #[test]
    fn http_scope_is_limited_to_remote_asset_hosts() {
        let capability = capability();
        let permissions = capability["permissions"]
            .as_array()
            .expect("permissions must be an array");
        let mut scoped: Vec<String> = Vec::new();
        for permission in permissions {
            let Some(allow) = permission.get("allow").and_then(Value::as_array) else {
                continue;
            };
            for entry in allow {
                if let Some(url) = entry.get("url").and_then(Value::as_str) {
                    scoped.push(url.to_string());
                }
            }
        }
        assert_eq!(
            scoped,
            vec!["https://*.githubusercontent.com/*".to_string()]
        );
    }

    #[test]
    fn shell_windows_are_scoped_by_label() {
        let capability = include_str!("../../capabilities/default.json");
        assert!(capability.contains("\"remote-*\""));
        assert!(!capability.contains("\"*\""));
        assert!(capability.contains("\"window-*\""));
    }

    #[test]
    fn webview_security_features_are_not_disabled() {
        let source = include_str!("builder.rs");
        let smart_screen = ["ms", "SmartScreen", "Protection"].concat();
        assert!(!source.contains(smart_screen.as_str()));
    }
}

#[cfg(test)]
mod macos_bundle_tests {
    use serde_json::Value;

    #[test]
    fn macos_media_capture_permissions_are_declared() {
        let config: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let macos = &config["bundle"]["macOS"];
        assert_eq!(
            macos["hardenedRuntime"].as_bool(),
            Some(true),
            "entitlements 只在开启 Hardened Runtime 的签名上生效"
        );
        assert_eq!(macos["infoPlist"].as_str(), Some("Info.plist"));
        assert_eq!(macos["entitlements"].as_str(), Some("Entitlements.plist"));

        let info_plist = include_str!("../../Info.plist");
        assert!(info_plist.contains("<key>NSMicrophoneUsageDescription</key>"));
        assert!(info_plist.contains("<key>NSCameraUsageDescription</key>"));
        assert!(
            info_plist.contains("<key>LSUIElement</key>") && info_plist.contains("<true/>"),
            "supervisor bundle 只做宿主，Dock 身份必须留给嵌套的 Electron runtime"
        );
