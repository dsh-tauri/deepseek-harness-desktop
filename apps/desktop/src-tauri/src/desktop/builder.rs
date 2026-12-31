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

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

#[cfg(target_os = "macos")]
use tauri::menu::Submenu;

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
    if let Err(e) = crate::service::migrate::heal_shadowed_bundled_plugins(&app_handle) {
        log::warn!("bundled plugin shadow self-heal skipped: {e}");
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
        if let Err(e) = crate::service::cli::sync_from_settings(&app_handle) {
            log::warn!("cli link self-heal failed: {e}");
        }
    });
}

pub fn tray(app: &crate::AppHandle) -> tauri::Result<()> {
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
fn retry_tray_on_watcher(app: crate::AppHandle) {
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

fn build_tray(app: &crate::AppHandle) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    let icon = tauri::image::Image::from_bytes(include_bytes!("../../icons/macos-tray.png"))?;
    #[cfg(not(target_os = "macos"))]
    let icon = app.default_window_icon().unwrap().clone();

    let open_label = crate::config::i18n::t("menu.open_panel");
    let copy_login_link_label = crate::config::i18n::t("menu.copy_login_link");
    let reload_label = crate::config::i18n::t("menu.reload_page");
    let quit_label = crate::config::i18n::t("menu.quit");
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", open_label, true, None::<&str>)?,
            &MenuItem::with_id(
                app,
                "copy-login-link",
                copy_login_link_label,
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(app, "reload", reload_label, true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", quit_label, true, None::<&str>)?,
        ],
    )?;

    fn handle_menu_event(app: &crate::AppHandle, event: &MenuEvent) {
        match tray_action(event.id().as_ref()) {
            TrayAction::Open => show_main_window(app),
            TrayAction::Reload => {
                crate::desktop::renderer_recovery::reload_main_window(app);
            }
            TrayAction::CopyLoginLink => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let outcome = crate::bridge::system_os::copy_login_link_for_window(
                        &app,
                        MAIN_WINDOW_LABEL,
                    )
                    .await;
                    match outcome {
                        Ok(()) => log::info!("[tray] login link copied to clipboard"),
                        Err(error) => log::warn!("[tray] COPY_LOGIN_LINK_FAILED: {error}"),
                    }
                });
            }
            TrayAction::Quit => {
                app.exit(0);
            }
            TrayAction::Ignore => {}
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayAction {
    Open,
    Reload,
    CopyLoginLink,
    Quit,
    Ignore,
}

fn tray_action(id: &str) -> TrayAction {
    match id {
        "open" => TrayAction::Open,
        "reload" => TrayAction::Reload,
        "copy-login-link" => TrayAction::CopyLoginLink,
        "quit" => TrayAction::Quit,
        _ => TrayAction::Ignore,
    }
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
    let remote_switch = MenuItem::with_id(
        app,
        "desktop-remote-switch",
        crate::config::i18n::t("menu.remote_switch"),
        true,
        None::<&str>,
    )?;
    let remote_local = MenuItem::with_id(
        app,
        "desktop-remote-local",
        crate::config::i18n::t("menu.remote_local"),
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
    let remote_separator = PredefinedMenuItem::separator(app)?;
    let remote_menu = Submenu::with_id_and_items(
        app,
        "desktop-remote-menu",
        crate::config::i18n::t("menu.remote"),
        true,
        &[&remote_switch, &remote_local, &remote_separator, &remote_machines, &remote_sync],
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

#[cfg(test)]
mod tray_tests {
    use super::{TrayAction, tray_action};

    #[test]
    fn tray_menu_routes_each_item_to_its_action() {
        assert_eq!(tray_action("open"), TrayAction::Open);
        assert_eq!(tray_action("reload"), TrayAction::Reload);
        assert_eq!(tray_action("copy-login-link"), TrayAction::CopyLoginLink);
        assert_eq!(tray_action("quit"), TrayAction::Quit);
        assert_eq!(tray_action("copy-login-link-extra"), TrayAction::Ignore);
        assert_eq!(tray_action("desktop-copy-run-logs"), TrayAction::Ignore);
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

/// 是否把主窗建成原生透明窗（ARGB）。
///
/// 窗口形态在建窗时定型：不透明窗与透明窗不能运行中互换，因此按当前设置一次性决定。
///
/// issue #1737：Linux 此前恒为透明，页面一旦出现全视口壁纸层 + backdrop-filter
/// （dsh-any-background 等），Chromium 会在首帧后停止提交，窗口冻结在启动帧而
/// DOM/JS 照常运行。改为与 Windows/macOS 一致：透明只在用户显式开启时生效，
/// `DSH_OPAQUE_WINDOW` 仍然强制不透明。
fn shell_window_transparent(appearance: &crate::config::Appearance) -> bool {
    #[cfg(target_os = "linux")]
    let forced_opaque = crate::shell_window_opaque();
    #[cfg(not(target_os = "linux"))]
    let forced_opaque = false;
    shell_window_transparent_for(appearance.transparency, forced_opaque)
}

fn shell_window_transparent_for(transparency: bool, forced_opaque: bool) -> bool {
    !forced_opaque && transparency
}

/// Windows 11 22H2 起 DWM 才提供 Acrylic/Mica 背景材质。
///
/// 透明窗会强制关掉 thick frame，DWM 因此既不给圆角也不给阴影；改用不透明窗加
/// `backgroundMaterial` 能把系统外框、圆角和阴影一起拿回来，只有系统材质可用时才走这条路。
#[cfg(windows)]
fn windows_supports_backdrop_material() -> bool {
    use std::sync::OnceLock;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .and_then(|key| key.get_value::<String, _>("CurrentBuildNumber"))
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .is_some_and(|build| build >= 22621)
    })
}

fn shell_window_material_for(transparent: bool, blur: bool, material_supported: bool) -> bool {
    transparent && blur && material_supported
}

fn shell_window_material(appearance: &crate::config::Appearance) -> bool {
    #[cfg(windows)]
    {
        shell_window_material_for(
            appearance.transparency,
            appearance.blur,
            windows_supports_backdrop_material(),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = appearance;
        false
    }
}

fn shell_window_native_transparent(appearance: &crate::config::Appearance) -> bool {
    shell_window_transparent(appearance) && !shell_window_material(appearance)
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

/// 系统「双击标题栏」偏好（缩放 / 最小化 / 无操作）。官方客户端靠原生标题栏接管，
/// 这里把同一个动作注入给壳层，让它复刻到文档的拖拽区域上。
#[cfg(target_os = "macos")]
fn macos_double_click_script() -> String {
    let action = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleActionOnDoubleClick"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_lowercase())
        .unwrap_or_default();
    let action = match action.as_str() {
        "minimize" => "minimize",
        "none" => "none",
        _ => "maximize",
    };
    format!("window.__DSH_DOUBLE_CLICK_ACTION__ = \"{action}\";")
}

fn with_shell_chrome<'a>(
    app: &'a crate::AppHandle<ElectronRuntime>,
    builder: WebviewWindowBuilder<'a, ElectronRuntime, crate::AppHandle<ElectronRuntime>>,
) -> tauri::Result<WebviewWindowBuilder<'a, ElectronRuntime, crate::AppHandle<ElectronRuntime>>> {
    let appearance = crate::config::get_store_dat_setting(app).appearance;
    let transparent = shell_window_transparent(&appearance);
    let material = shell_window_material(&appearance);
    let native_transparent = shell_window_native_transparent(&appearance);
    let frame = shell_frame_for(native_transparent);
    // 窗口透明与否一律在建窗时定型，改动必须重启才生效（Linux 自 issue #1737 起同样如此：
    // 常透明窗在全视口壁纸层 + backdrop-filter 场景下会冻结渲染）。
    let live_transparency = false;
    // 材质窗的模糊在建窗时选定，改动必须重启；没有材质的透明窗只靠 CSS 模糊，可以实时切换。
    let live_blur = cfg!(target_os = "macos") || !material;
    // 风险机型不阻止用户开透明，但要在设置页把代价说清楚。
    let transparency_risk = super::window_effects::native_transparency_at_risk();
    #[cfg(target_os = "macos")]
    let theme = crate::config::get_dsh_theme(app);
    // 材质窗必须以不透明窗创建（保住 thick frame → DWM 圆角/边框/阴影），但 Electron 的
    // backgroundColor 得在建窗时就透明：运行时 set_background_color 在不透明窗上会被钳回不透明，
    // 建窗参数是唯一能把透明底色带到 Electron 的通道。macOS 的材质在 webContents 之下，
    // 底色必须透明，否则那层不透明底色会把材质盖住；不透明窗则先铺主题底色，避免首帧闪白。
    #[cfg(target_os = "macos")]
    let clear = if transparent {
        Some(tauri::webview::Color(0, 0, 0, 0))
    } else {
        crate::config::window_background(theme, None)
    };
    #[cfg(not(target_os = "macos"))]
    let clear = material.then_some(tauri::webview::Color(0, 0, 0, 0));
    let builder = builder
        .transparent(native_transparent)
        .initialization_script(native_notifications_script(app))
        .initialization_script(shell_platform_script())
        .initialization_script(format!(
            "window.__DSH_TRANSPARENT__ = {transparent}; window.__DSH_FRAME__ = {frame}; \
             window.__DSH_MATERIAL_WINDOW__ = {material}; window.__DSH_STARTUP_BLUR__ = {}; \
             window.__DSH_LIVE_TRANSPARENCY__ = {live_transparency}; window.__DSH_LIVE_BLUR__ = {live_blur}; \
             window.__DSH_TRANSPARENCY_RISK__ = {transparency_risk}; \
             window.__DSH_STORE_FILE__ = {};",
            serde_json::json!(appearance.blur),
            serde_json::json!(crate::config::store_dat_file_name())
        ))
        .inner_size(1280.0, 840.0)
        .min_inner_size(860.0, 620.0)
        .resizable(true);

    // `WebviewWindowBuilder::effects` 在 tauri-runtime-electron 里没有落到建窗参数上，
    // 材质只能在建窗后由 apply_shell_window_material 通过 set_effects 补上。
    let builder = match clear {
        Some(color) => builder.background_color(color),
        None => builder,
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
        .initialization_script(macos_double_click_script())
        .traffic_light_position(tauri::LogicalPosition::new(
            TRAFFIC_LIGHT_INSET_X,
            TRAFFIC_LIGHT_INSET_Y,
        ))
        .theme(match theme {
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

/// 主窗口壳层注入的初始主题：偏好原样下发，`system` 留给渲染进程在首帧前解析。
///
/// 建窗阶段拿不到窗口外观，这里若把 `system` 折成亮色，深色系统上整块引导页会先按
/// 亮色画出来（issue #1696）。
fn main_shell_theme(app: &crate::AppHandle<ElectronRuntime>) -> crate::desktop::shell::Theme {
    use crate::desktop::shell::Theme;
    match crate::config::get_dsh_theme(app) {
        crate::config::DshTheme::Light => Theme::Light,
        crate::config::DshTheme::Dark => Theme::Dark,
        crate::config::DshTheme::System => Theme::System,
    }
}

/// 壳层注入是窗口 UI 的唯一来源，debug 下 `dist.shell/shell.mjs` 缺失时必须在建窗前
/// 明确失败；否则窗口建出来没有任何界面，也不会在文件补上后自愈。
fn shell_injection(
    app: &crate::AppHandle<ElectronRuntime>,
) -> tauri::Result<crate::desktop::shell::ShellInjection> {
    let appearance = crate::config::get_store_dat_setting(app).appearance;
    let recovery = crate::desktop::renderer_recovery::local_page_url(
        app,
        crate::desktop::renderer_recovery::RECOVERY_PAGE,
    )
    .map_err(|error| tauri::Error::Io(std::io::Error::other(error)))?;
    crate::desktop::shell::ShellInjection::new(
        main_shell_theme(app),
        appearance.translucent(),
        recovery.as_str(),
    )
        .ok_or_else(|| {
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
    let main_view: &crate::Webview = webview_window.as_ref();
    crate::desktop::renderer_recovery::install(app, main_view, MAIN_WINDOW_LABEL);
    #[cfg(windows)]
    apply_windows_window_icon(&webview_window);
    apply_window_background(app, &webview_window);
    #[cfg(any(windows, target_os = "macos"))]
    apply_shell_window_material(app, &webview_window);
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
    // 材质窗的透明底色已在建窗时带上；不透明窗上运行时清底会被 Electron 钳回不透明。
    if shell_window_material(&appearance) {
        return;
    }
    if let Err(error) = window.as_ref().set_background_color(Some(color)) {
        log::debug!("[theme] window background color not applied: {error}");
    }
}

/// 透明窗拿不到 DWM 外框；改用不透明窗加系统材质后，圆角、边框和阴影由系统绘制。
#[cfg(windows)]
fn apply_shell_window_material(
    app: &crate::AppHandle<ElectronRuntime>,
    window: &crate::WebviewWindow<ElectronRuntime>,
) {
    if !shell_window_material(&crate::config::get_store_dat_setting(app).appearance) {
        return;
    }
    let effects = tauri::window::EffectsBuilder::new()
        .effects([
            tauri::window::Effect::Acrylic,
            tauri::window::Effect::Mica,
            tauri::window::Effect::UnderWindowBackground,
        ])
        .state(tauri::window::EffectState::Active)
        .build();
    if let Err(error) =
        tauri_runtime_electron::window::Window::from(window.clone()).set_effects(effects)
    {
        log::warn!("[material] native backdrop material not applied: {error}");
    }
}

/// macOS 磨砂：建窗参数带不进材质（Tauri 的 `.effects()` 只走 `raw_window_handle`，
/// 跨进程对 Electron 无效），建窗后经运行时扩展把 `sidebar` + `active` 交给 Electron，
/// 由原生桥插 `NSVisualEffectView`，与官方客户端同一材质。
///
/// 只有真正开了透明 + 模糊才插：材质会把窗口改成非不透明 + behind-window 合成，
/// 用户没要磨砂时白付这份合成代价（issue #1711）。
#[cfg(target_os = "macos")]
fn apply_shell_window_material(
    app: &crate::AppHandle<ElectronRuntime>,
    window: &crate::WebviewWindow<ElectronRuntime>,
) {
    // 材质跟随窗口外观：外观若停在系统亮色，暗色侧栏叠在亮色磨砂上会洗成一片灰。
    // 官方客户端让 nativeTheme 跟 DSH 主题同源，这里在建窗后显式对齐一次。
    let appearance = match crate::config::get_dsh_theme(app) {
        crate::config::DshTheme::System => None,
        crate::config::DshTheme::Light => Some(tauri::Theme::Light),
        crate::config::DshTheme::Dark => Some(tauri::Theme::Dark),
    };
    if let Err(error) = window.set_theme(appearance) {
        log::warn!("[material] window appearance not applied: {error}");
    }
    let material_enabled = crate::config::get_store_dat_setting(app)
        .appearance
        .native_blur_enabled();
    if !material_enabled {
        return;
    }
    let effects = tauri::window::EffectsBuilder::new()
        .effects([tauri::window::Effect::Sidebar])
        .state(tauri::window::EffectState::Active)
        .build();
    if let Err(error) = tauri_runtime_electron::window::Window::from(window.clone()).set_effects(effects) {
        log::warn!("[material] sidebar vibrancy not applied: {error}");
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
        Some(script) => webview_builder.initialization_script(script),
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
    let view: &crate::Webview = window.as_ref();
    crate::desktop::renderer_recovery::install(app, view, window.label());
    #[cfg(windows)]
    apply_windows_window_icon(&window);
    apply_window_background(app, &window);
    #[cfg(any(windows, target_os = "macos"))]
    apply_shell_window_material(app, &window);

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
    use super::{shell_frame_for, shell_window_material_for, shell_window_transparent_for};

    #[test]
    fn transparent_shells_draw_their_own_frame_where_the_os_stops_rounding() {
        assert!(!shell_frame_for(false), "不透明窗沿用系统外框");
        assert_eq!(
            shell_frame_for(true),
            cfg!(target_os = "linux") || cfg!(windows),
            "Windows 透明窗拿不到 DWM 圆角，Linux 没有装饰边框，两边都要壳层自绘"
        );
    }

    /// issue #1737：透明窗必须跟随设置，而不是按平台恒透明；强制不透明开关优先。
    #[test]
    fn transparent_window_follows_the_setting_instead_of_the_platform() {
        assert!(!shell_window_transparent_for(false, false), "关闭透明时必须是原生不透明窗");
        assert!(shell_window_transparent_for(true, false), "显式开启透明才建透明窗");
        assert!(!shell_window_transparent_for(true, true), "DSH_OPAQUE_WINDOW 强制不透明");
        assert!(!shell_window_transparent_for(false, true));
    }

    #[test]
    fn material_backdrop_only_replaces_the_transparent_window_when_supported() {
        assert!(shell_window_material_for(true, true, true));
        assert!(!shell_window_material_for(true, false, true), "关闭模糊后必须保留真正的透明窗");
        assert!(!shell_window_material_for(false, true, true), "不透明窗不需要系统材质");
        assert!(!shell_window_material_for(true, true, false), "Win10 没有 DWM 材质可用");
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

        let entitlements = include_str!("../../Entitlements.plist");
        assert!(entitlements.contains("<key>com.apple.security.device.audio-input</key>"));
        assert!(entitlements.contains("<key>com.apple.security.device.camera</key>"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_bundle_plists_are_valid() {
        for file in ["Info.plist", "Entitlements.plist"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
            let output = std::process::Command::new("plutil")
                .arg("-lint")
                .arg(&path)
                .output()
                .expect("plutil must be available on macOS");
            assert!(
                output.status.success(),
                "plutil -lint {} failed: {}{}",
                path.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

pub fn handler() -> impl Fn(Invoke<ElectronRuntime>) -> bool + Send + Sync + 'static {
    let handler: fn(Invoke<ElectronRuntime>) -> bool = tauri::generate_handler![
        crate::desktop::window::host_harness_document,
        crate::desktop::renderer_recovery::retry_harness_renderer,
        crate::desktop::window::begin_harness_restart,
        crate::desktop::window::get_harness_restart,
        crate::desktop::window::prepare_harness_restart,
        crate::desktop::window::resume_harness_restart,
        crate::desktop::window::finish_harness_restart,
        crate::desktop::window::prepare_harness_webview,
        crate::desktop::window::release_harness_webview,
        crate::desktop::window::update_harness_webview,
        crate::desktop::window::acquire_browser_guest,
        crate::desktop::window::release_browser_guest,
        crate::bridge::shortcuts_get,
        crate::bridge::shortcuts_edit,
        crate::bridge::shortcuts_recording,
        crate::bridge::shortcuts_close_window,
        crate::bridge::install_dependencies,
        crate::bridge::check_dsh_update,
        crate::bridge::launch_harness,
        crate::bridge::shutdown_harness,
        crate::bridge::restart_harness,
        crate::bridge::quarantine_broken_patch_layers,
        crate::bridge::strip_unresolved_patch_entries,
        crate::bridge::get_dsh_status,
        crate::bridge::get_task_manager_processes,
        crate::bridge::end_task_manager_process,
        crate::bridge::is_dev_build,
        crate::bridge::get_preinstall_plugins,
        crate::bridge::get_preinstall_pending,
        crate::bridge::install_preinstall_plugins,
        crate::bridge::install_plugin_specs,
        crate::bridge::inspect_plugin_specs,
        crate::bridge::get_local_plugin_hmr,
        crate::bridge::set_local_plugin_hmr,
        crate::bridge::pick_local_plugin_dir,
        crate::bridge::cancel_plugin_processes,
        crate::bridge::allow_plugin_versions,
        crate::bridge::allow_plugin_policy_versions,
        crate::bridge::skip_preinstall_plugins,
        crate::bridge::ensure_internal_plugins,
        crate::bridge::cancel_internal_plugins,
        crate::bridge::open_preinstall_repo,
        crate::bridge::get_dsh_plugins,
        crate::bridge::refresh_plugin_updates,
        crate::bridge::update_dsh_plugins,
        crate::bridge::remove_dsh_plugins,
        crate::bridge::disable_dsh_plugin,
        crate::bridge::enable_dsh_plugin,
        crate::bridge::report_plugin_error,
        crate::bridge::detect_plugin_recovery,
        crate::bridge::upgrade_recovery_plugins,
        crate::bridge::recover_plugin,
        crate::bridge::get_profiles,
        crate::bridge::create_profile,
        crate::bridge::set_active_profile,
        crate::bridge::remove_profile,
        crate::bridge::reset_profile,
        crate::bridge::clone_profile,
        crate::bridge::analyze_profile_migration,
        crate::bridge::migrate_profile_data,
        crate::bridge::backup_profile,
        crate::bridge::export_recovery_backup,
        crate::bridge::restore_profile,
        crate::bridge::list_backups,
        crate::bridge::delete_backup,
        crate::bridge::get_cores,
        crate::bridge::set_active_core,
        crate::bridge::get_core_asar,
        crate::bridge::set_core_asar,
        crate::bridge::download_core,
        crate::bridge::install_core,
        crate::bridge::remove_core,
        crate::bridge::update_local_core,
        crate::bridge::proxy_health_check,
        crate::bridge::harness_ownership,
        crate::bridge::get_runtime_info,
        crate::bridge::get_startup_diagnostics,
        crate::bridge::runtime_ready,
        crate::bridge::pkg_directory_repair_pending,
        crate::bridge::get_app_config,
        crate::bridge::get_dsh_theme,
        crate::bridge::set_dsh_theme,
        crate::bridge::update_app_config,
        crate::bridge::get_heap_limit_info,
        crate::bridge::test_proxy,
        crate::bridge::get_launch_on_login,
        crate::bridge::set_launch_on_login,
        crate::bridge::get_cli_link_status,
        crate::bridge::get_toolchain_status,
        crate::bridge::set_tool_takeover,
        crate::bridge::set_toolchain_mode,
        crate::bridge::set_package_manager,
        crate::bridge::set_toolchain_override,
        crate::bridge::cleanup_toolchain_path,
        crate::bridge::revoke_toolchain,
        crate::bridge::open_in_browser,
        crate::bridge::copy_service_url,
        crate::bridge::copy_login_link,
        crate::bridge::reveal_data_dir,
        crate::bridge::get_data_dir_status,
        crate::bridge::pick_data_dir,
        crate::bridge::list_data_dir_entries,
        crate::bridge::preview_data_dir_migration,
        crate::bridge::migrate_data_dir,
        crate::bridge::rollback_data_dir,
        crate::bridge::get_dependencies_root_status,
        crate::bridge::pick_dependencies_root,
        crate::bridge::preview_dependencies_root_migration,
        crate::bridge::migrate_dependencies_root,
        crate::bridge::reveal_in_folder,
        crate::bridge::open_dir,
        crate::bridge::read_service_logs,
        crate::bridge::read_run_logs,
        crate::bridge::clear_service_logs,
        crate::bridge::set_language,
        crate::bridge::toggle_sidebar,
        crate::bridge::get_dsh_theme,
        crate::bridge::check_desktop_update,
        crate::bridge::is_desktop_distro_managed,
        crate::bridge::download_desktop_update,
        crate::bridge::open_desktop_installer,
        crate::bridge::get_desktop_about,
        crate::bridge::open_external_url,
        crate::bridge::open_in_app,
        crate::bridge::read_clipboard_text,
        crate::bridge::write_clipboard_text,
        crate::desktop::window::create_app_window,
        crate::desktop::window::activate_window,
        crate::desktop::builder::sync_view_menu,
        crate::desktop::window::quit_app,
        crate::desktop::window::toggle_devtools,
        crate::bridge::log_frontend,
        crate::bridge::get_force_xwayland,
        crate::bridge::set_force_xwayland,
        crate::bridge::remote::remote,
        crate::bridge::remote::navigate_remote_harness,
        crate::bridge::remote::get_remote_devices,
        crate::bridge::remote::switch_remote_device,
        crate::bridge::remote::open_remote_device_window,
        crate::bridge::remote::switch_remote_device_window,
        crate::bridge::remote::get_remote_shell_state,
        crate::bridge::remote_bridge_ping,
        crate::bridge::remote_open_window,
    ];
    move |invoke| {
        let webview = invoke.message.webview_ref();
        let allowed = if webview.label() == webview.window().label() {
            crate::desktop::window::require_shell(webview).is_ok()
        } else {
            webview.label().starts_with("harness-")
                && guest_command_allowed(invoke.message.command())
        };
        if !allowed {
            invoke.resolver.reject("HARNESS_WEBVIEW_COMMAND_DENIED");
            return true;
        }
        handler(invoke)
    }
}

fn guest_command_allowed(command: &str) -> bool {
    matches!(
        command,
        "is_dev_build"
            | "acquire_browser_guest"
            | "release_browser_guest"
            | "open_external_url"
            | "open_in_app"
            | "get_force_xwayland"
            | "set_force_xwayland"
            | "remote_bridge_ping"
            | "remote_open_window"
            | "create_app_window"
            | "read_clipboard_text"
            | "write_clipboard_text"
            | "report_plugin_error"
    )
}

#[cfg(test)]
#[test]
fn guest_command_scope_preserves_plugin_actions_and_blocks_shell_control() {
    assert!(guest_command_allowed("create_app_window"));
    assert!(guest_command_allowed("acquire_browser_guest"));
    assert!(guest_command_allowed("release_browser_guest"));
    assert!(guest_command_allowed("open_in_app"));
    assert!(guest_command_allowed("read_clipboard_text"));
    assert!(guest_command_allowed("write_clipboard_text"));
    assert!(guest_command_allowed("report_plugin_error"));
    for command in [
        "host_harness_document",
        "prepare_harness_webview",
        "release_harness_webview",
        "update_harness_webview",
        "install_dependencies",
        "get_startup_diagnostics",
        "quit_app",
        "set_local_plugin_hmr",
        "open_in_browser",
        "copy_login_link",
    ] {
        assert!(!guest_command_allowed(command));
    }
}

fn menu_action_window_label<'a>(
    windows: impl IntoIterator<Item = (&'a str, bool)>,
) -> Option<&'a str> {
    let mut main = None;
    for (label, focused) in windows {
        if focused {
            return Some(label);
        }
        if label == MAIN_WINDOW_LABEL {
            main = Some(label);
        }
    }
    main
}

pub fn builder() -> tauri::Builder<ElectronRuntime> {
    let builder = tauri::Builder::<tauri_runtime_electron::ElectronRuntime>::new()
        .plugin(tauri_runtime_electron::init())
        .plugin(tauri_runtime_electron::window::init());

    let builder = builder
        .setup(|app| {
            let app_handle = app.handle().clone();
            crate::desktop::autostart::init(&app_handle)?;
            crate::config::detect_first_install(&app_handle);
            crate::service::update::prune_cached_installers(&app_handle);
            crate::desktop::window_effects::disable_native_transparency_once(&app_handle);
            build_main_window(&app_handle)?;
            let language = crate::config::get_store_dat_setting(&app_handle).language;
            crate::config::i18n::set_language(crate::config::i18n::lang_from_setting(&language));
            #[cfg(target_os = "macos")]
            install_macos_menu(&app_handle)?;
            tray(&app_handle)?;
            setup(app_handle.clone());
            crate::bridge::shortcuts::setup(&app_handle);
            Ok(())
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "desktop-toggle-sidebar"
            | "desktop-toggle-right-panel"
            | "desktop-open-terminal"
            | "desktop-search-chats"
            | "desktop-zoom-in"
            | "desktop-zoom-out"
            | "desktop-zoom-reset"
            | "desktop-reload-page"
            | "desktop-task-manager" => {
                if let Some(window) = app
                    .windows()
                    .into_values()
                    .find(|window| window.is_focused().unwrap_or(false))
                    && let Err(error) =
                        app.emit_to(window.label(), "macos-menu-action", event.id().as_ref())
                {
                    log::warn!("[menu] failed to emit View action: {error}");
                }
            }
            "desktop-documentation" | "desktop-feedback" | "desktop-harness-feedback" => {
                let windows = app.windows();
                let target = help_menu_window_label(
                    windows
                        .values()
                        .map(|window| (window.label(), window.is_focused().unwrap_or(false))),
                );
                if let Some(label) = target {
                    if let Err(error) = app.emit_to(label, "macos-menu-action", event.id().as_ref())
                    {
                        log::warn!("[menu] failed to emit Help action: {error}");
                    }
                } else {
                    log::warn!("[menu] HELP_WINDOW_NOT_FOUND");
                }
            }
            #[cfg(target_os = "macos")]
            "desktop-fullscreen" => {
                if let Some(window) = app
                    .windows()
                    .into_values()
                    .find(|window| window.is_focused().unwrap_or(false))
                {
                    if let Err(error) = window
                        .is_fullscreen()
                        .and_then(|is_fullscreen| window.set_fullscreen(!is_fullscreen))
                    {
                        log::warn!("[menu] FULLSCREEN_TOGGLE_FAILED: {error}");
                    }
                }
            }
            "desktop-config"
            | "desktop-profiles"
            | "desktop-plugins"
            | "desktop-harness"
            | "desktop-remote-switch"
            | "desktop-remote-local"
            | "desktop-remote-machines"
            | "desktop-remote-sync"
            | "desktop-about"
            | "desktop-copy-run-logs"
            | "desktop-toggle-devtools"
            | "desktop-check-update"
            | "desktop-restart"
            | "desktop-keyboard-shortcuts"
            | "desktop-new-window"
            | "desktop-new-chat"
            | "desktop-open-folder" => {
                let windows = app.windows();
                let target = menu_action_window_label(
                    windows
                        .values()
                        .map(|window| (window.label(), window.is_focused().unwrap_or(false))),
                );
                if let Some(label) = target {
                    if let Err(error) = app.emit_to(label, "macos-menu-action", event.id().as_ref())
                    {
                        log::warn!("[menu] failed to emit macOS menu action: {error}");
                    }
                } else {
                    log::warn!("[menu] MENU_WINDOW_NOT_FOUND: {}", event.id().as_ref());
                }
            }
            _ => {}
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if window.label() != MAIN_WINDOW_LABEL {
                    crate::desktop::renderer_recovery::mark_window_closing(
                        window.app_handle(),
                        window.label(),
                    );
                    return;
                }
                let close_action =
                    crate::config::get_store_dat_setting(window.app_handle()).close_action;
                if close_action == crate::config::CLOSE_ACTION_QUIT {
                    crate::desktop::renderer_recovery::mark_app_exiting();
                    window.app_handle().exit(0);
                    return;
                }
                api.prevent_close();
                #[cfg(target_os = "macos")]
                {
                    crate::desktop::activation::on_window_hidden(window, &close_action);
                    if let Err(error) = window.app_handle().hide() {
                        crate::desktop::activation::set_regular_policy(window.app_handle());
                        log::error!("[activation] APP_HIDE_FAILED: {error}");
                    }
                }
                #[cfg(not(target_os = "macos"))]
                let _ = window.hide();
            }
            tauri::WindowEvent::Destroyed => {
                crate::desktop::renderer_recovery::forget(window.app_handle(), window.label());
                crate::desktop::window::forget_harness_documents(
                    window.app_handle(),
                    window.label(),
                );
                if let Some(profile) =
                    crate::service::workflow::instances::release_window(window.label())
                {
                    let keep_running = window.label() == MAIN_WINDOW_LABEL
                        && !crate::service::workflow::should_stop_on_window_destroyed(
                            crate::EXIT_REQUESTED
                                .load(std::sync::atomic::Ordering::SeqCst),
                        );
                    if keep_running {
                        log::warn!(
                            "WINDOW_DESTROYED: keeping detached Harness alive after unexpected UI loss (profile={profile})"
                        );
                        return;
                    }
                    let app = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(_transition) =
                            crate::service::workflow::acquire_core_transition().await
                            && !crate::service::workflow::instances::is_attached(&profile)
                        {
                            let _ = crate::service::workflow::instances::scope(
                                profile,
                                crate::service::workflow::stop(app),
                            )
                            .await;
                        }
                    });
                }
            }
            tauri::WindowEvent::Resized(_) => {
                #[cfg(target_os = "macos")]
                {
                    sync_macos_fullscreen_menu(window);
                    if window.label() == MAIN_WINDOW_LABEL {
                        crate::desktop::activation::on_window_resized(window);
                    }
                }
            }
            #[cfg(target_os = "macos")]
            tauri::WindowEvent::Focused(true) => sync_macos_fullscreen_menu(window),
            _ => {}
        });

    #[cfg(all(not(windows), not(debug_assertions)))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        crate::utils::show_main_window(app);
    }));

    let builder = builder
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(WINDOW_STATE_FLAGS)
                .with_filter(|label| label == MAIN_WINDOW_LABEL)
                .skip_initial_state(MAIN_WINDOW_LABEL)
                .with_legacy_store(
                    crate::config::store_dat_file_name(),
                    crate::config::STORE_WINDOW_STATE_KEY,
                    MAIN_WINDOW_LABEL,
                )
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_os::init());

    #[cfg(target_os = "macos")]
    let in_app_bundle = std::env::current_exe()
        .map(|exe| exe.to_string_lossy().contains(".app/Contents/MacOS/"))
        .unwrap_or(false);
    #[cfg(not(target_os = "macos"))]
    let in_app_bundle = true;
    let builder = builder.manage(NativeNotificationsAvailable(in_app_bundle));
    let builder = if in_app_bundle {
        builder.plugin(tauri_plugin_notifications::init())
    } else {
        log::info!(
            "未运行在 .app 包内，跳过 tauri-plugin-notifications：macOS 的系统通知需要 .app 包，\
             打包后自动生效"
        );
        builder
    };

    #[cfg(not(debug_assertions))]
    let builder = builder.plugin(tauri_plugin_deep_link::init());

    builder
}
