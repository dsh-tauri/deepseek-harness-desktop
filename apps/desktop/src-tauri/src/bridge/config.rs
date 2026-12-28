//! 应用全局配置、系统偏好与 CLI Link 集成。
//!
//! 桌面端自身设置（端口/自启/语言/主题/侧边栏）的读写，以及命令行集成的
//! 状态查询；命令行集成开关的落库顺序与 CLI Link 的文件/PATH 操作绑定。

use crate::config;
use crate::service::cli;
use crate::service::update;
use crate::AppHandle;
use tauri::Manager;

/// 当前桌面端配置
#[tauri::command]
pub async fn get_app_config(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<config::Setting, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        let mut setting = config::get_store_dat_setting(&app_handle);
        setting.active_profile = crate::service::profile::active_profile(&app_handle);
        setting.port = crate::service::workflow::instances::port(&app_handle);
        setting.host =
            config::service_host_value(crate::service::workflow::instances::host(&app_handle));
        Ok(setting)
    })
    .await
}

/// 当前设置下 Harness 进程实际生效的堆上限，以及随包运行时实测的上限。
///
/// 启动链路、设置页与崩溃提示共用这一份判定：用户设置 > 进程环境
/// `NODE_OPTIONS` 里的上限 > 按物理内存算出的自动值，再按运行时实测上限收窄。
/// 运行时探测有缓存，重复调用不会反复拉起 Electron。
#[tauri::command]
pub async fn get_heap_limit_info(app_handle: AppHandle) -> Result<crate::service::workflow::HeapLimitInfo, String> {
    let binary = crate::service::workflow::electron_executable(&app_handle)?;
    let cap = crate::service::workflow::runtime_heap_cap(&binary).await;
    Ok(crate::service::workflow::heap_limit_info(
        config::get_store_dat_setting(&app_handle).harness_max_heap_mb,
        cap,
    ))
}

/// 当前 dsh 主题偏好（跟随系统 / 亮色 / 暗色）。
#[tauri::command]
pub fn get_dsh_theme(app_handle: AppHandle) -> config::DshTheme {
    config::get_dsh_theme(&app_handle)
}

/// 写入 dsh 主题偏好；写回当前档案补丁层的 `ui-theme` 条目。
#[tauri::command]
pub fn set_dsh_theme(app_handle: AppHandle, theme: config::DshTheme) -> Result<config::DshTheme, String> {
    config::set_dsh_theme(&app_handle, theme).map_err(|error| error.to_string())
}

/// 当前桌面端是否为 dev 构建（`tauri dev` / `pnpm dev:desktop`）。
///
/// 插件用它决定是否挂载只面向开发的调试入口（例如 dsh-tauri-ui 的「UI 组件」页）；
/// release 必须返回 `false`，否则调试入口会随正式包发布。插件侧没有可用的构建期
/// 开关：`dsh-tauri-tsdown` 无条件把 `process.env.NODE_ENV` 定成 `'production'`，
/// 也不替换 `import.meta.env`，因此只能由宿主在运行时告知。
#[tauri::command]
pub fn is_dev_build() -> bool {
    cfg!(debug_assertions)
}

/// 更新桌面端配置
///
/// `close_action` 对应前端的 camelCase `closeAction`，命中关闭按钮时的行为
/// （`tray` = 隐藏到托盘，`quit` = 退出应用）；取值收敛由 `update_store_dat_setting`
/// 内的 `normalize_close_action` 统一负责，此处不做二次校验以免白名单漂移。
///
/// 备份字段（backup_retention_count / backup_include_credentials）由前端
/// 设置页写入，归一化由 `normalize_backup_fields` 统一负责。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn update_app_config(
    window: crate::Window,
    app_handle: AppHandle,
    proxy_url: Option<String>,
    appearance: Option<config::Appearance>,
    port: Option<u16>,
    host: Option<String>,
    zoom_factor: Option<f64>,
    harness_max_heap_mb: Option<u32>,
    auto_start: Option<bool>,
    auto_update: Option<bool>,
    cli_link_enabled: Option<bool>,
    close_action: Option<String>,
    backup_retention_count: Option<u32>,
    backup_include_credentials: Option<bool>,
    plugin_registry: Option<String>,
    core_npm_registry: Option<String>,
) -> Result<config::Setting, String> {
    let proxy_url = proxy_url
        .as_deref()
        .map(config::proxy::normalize_proxy_url)
        .transpose()?;
    // 空串 = 交回 pnpm 自身配置；非空必须是可用的 http(s) registry 根。
    let plugin_registry = plugin_registry
        .map(|value| {
            let value = value.trim();
            if value.is_empty() {
                Ok(None)
            } else {
                config::normalize_plugin_registry(value)
                    .map(Some)
                    .ok_or_else(|| {
                        "PLUGIN_REGISTRY_INVALID: expected an http(s) registry URL".to_string()
                    })
            }
        })
        .transpose()?;
    // 空串 = 交回按地区自动选择；非空必须是可用的 http(s) registry 根。
    let core_npm_registry = core_npm_registry
        .map(|value| {
            let value = value.trim();
            if value.is_empty() {
                Ok(None)
            } else {
                config::normalize_plugin_registry(value)
                    .map(Some)
                    .ok_or_else(|| {
                        "CORE_NPM_REGISTRY_INVALID: expected an http(s) registry URL".to_string()
                    })
            }
        })
        .transpose()?;
    if let Some(port) = port
        && port == 0
    {
        return Err("port must be a positive number".to_string());
    }
    let host = host
        .as_deref()
        .map(config::parse_service_host)
        .transpose()?
        .map(|host| config::service_host_value(host));
    // 命令行集成与设置写入在同一个串行化事务内：资源先应用、设置后提交，
    // 失败时回滚资源；旧的状态刷新不能在这之间用过期设置重新写回 shim。
    let setting = cli::with_cli_sync(|| -> Result<config::Setting, String> {
        let old_setting = config::get_store_dat_setting(&app_handle);
        let mut attempted = old_setting.clone();
        if let Some(proxy_url) = proxy_url {
            attempted.proxy_url = proxy_url;
        }
        if let Some(appearance) = appearance {
            attempted.appearance = appearance;
        }
        if let Some(port) = port {
            attempted.port = port;
            // 记住用户手动选择的端口：自动避让递增后仍能回落回用户值，而不是
            // 一路顶高（issue #91，见 workflow::launch 的端口自愈逻辑）
            attempted.manual_port = Some(port);
        }
        if let Some(host) = host {
            attempted.host = host;
        }
        if let Some(zoom_factor) = zoom_factor {
            attempted.zoom_factor = zoom_factor;
        }
        if let Some(mb) = harness_max_heap_mb {
            attempted.harness_max_heap_mb = (mb != 0).then_some(mb);
        }
        if let Some(auto_start) = auto_start {
            attempted.auto_start = auto_start;
        }
        if let Some(auto_update) = auto_update {
            attempted.auto_update = auto_update;
        }
        if let Some(enabled) = cli_link_enabled {
            attempted.cli_link_enabled = enabled;
        }
        if let Some(action) = close_action {
            attempted.close_action = action;
        }
        if let Some(count) = backup_retention_count {
            attempted.backup_retention_count = count;
        }
        if let Some(include) = backup_include_credentials {
            attempted.backup_include_credentials = include;
        }
        if let Some(registry) = plugin_registry {
            attempted.plugin_registry = registry;
        }
        if let Some(registry) = core_npm_registry {
            attempted.core_npm_registry = registry;
        }
        if let Some(enabled) = cli_link_enabled {
            if enabled {
                cli::ensure_locked(&app_handle)?;
            } else {
                cli::remove_locked(&app_handle)?;
            }
        }
        let staged =
            config::stage_changed_setting_fields(&app_handle, &old_setting, &attempted);
        let (setting, value) = match staged {
            Ok(staged) => staged,
            Err(error) => {
                if let Err(rollback_error) = config::rollback_changed_setting_fields(
                    &app_handle,
                    &old_setting,
                    &attempted,
                ) {
                    log::warn!(
                        "restoring setting after save failure also failed: {rollback_error}"
                    );
                }
                if cli_link_enabled.is_some() {
                    let rollback = if old_setting.cli_link_enabled {
                        cli::ensure_locked(&app_handle).map(|_| ())
                    } else {
                        cli::remove_locked(&app_handle).map(|_| ())
                    };
                    if let Err(rollback_error) = rollback {
                        log::warn!("CLI integration rollback after setting save failed: {rollback_error}");
                    }
                }
                return Err(error);
            }
        };
        config::emit_staged_setting(&app_handle, &value);
        Ok(setting)
    })?;
    if zoom_factor.is_some() {
        for (label, window) in app_handle.webview_windows() {
            if let Err(error) = crate::desktop::zoom::apply_native_zoom(&window, setting.zoom_factor) {
                log::warn!("[zoom] window zoom was not applied ({label}): {error}");
            }
        }
    }
    // 关闭自动更新时立刻丢弃已下载的待安装包：否则用户退出前又打开开关，旧的
    // 安装包会在退出时被直接拉起安装（见 service::update::clear_pending_installer）。
    if auto_update == Some(false) {
        update::clear_pending_installer(&app_handle);
    }
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    let mut setting = setting;
    setting.active_profile = profile.clone();
    let (port, host) = crate::service::workflow::instances::scope_sync(profile, || {
        (
            crate::service::workflow::instances::port(&app_handle),
            crate::service::workflow::instances::host(&app_handle),
        )
    });
    setting.port = port;
    setting.host = config::service_host_value(host);
    Ok(setting)
}

/// 查询桌面应用是否已注册为随当前用户登录启动。
///
/// 系统启动项才是真实来源：用户可能在 Windows 任务管理器或其它平台的系统设置中
/// 改动它，因此不能用应用 store 中的布尔值代替实际状态。
#[tauri::command]
pub fn get_launch_on_login(app_handle: AppHandle) -> Result<bool, String> {
    crate::desktop::autostart::is_enabled(&app_handle)
}

/// 启用或移除桌面应用的系统登录启动项，并复查系统中的最终状态。
#[tauri::command]
pub fn set_launch_on_login(app_handle: AppHandle, enabled: bool) -> Result<bool, String> {
    crate::desktop::autostart::set_enabled(&app_handle, enabled)
}

/// 命令行集成状态（shim 文件与 PATH 注册情况）
#[tauri::command]
pub fn get_cli_link_status(app_handle: AppHandle) -> Result<cli::CliLinkStatus, String> {
    Ok(cli::get_status(&app_handle))
}

/// 工具链状态：实际解析路径、来源、兼容判断、接管开关与命令集成所有权。
#[tauri::command]
pub async fn get_toolchain_status(
    app_handle: AppHandle,
    scope: Option<String>,
) -> Result<crate::service::toolchain::ToolchainStatus, String> {
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cli::with_cli_sync(|| {
            if let Err(error) = cli::sync_from_settings_locked(&handle) {
                log::warn!("toolchain sync on status refresh failed: {error}");
            }
            Ok(crate::service::toolchain::resolve(&handle, scope.as_deref()))
        })
    })
    .await
    .map_err(|error| format!("TOOLCHAIN_STATUS_FAILED: {error}"))?
}

/// 在 CLI 同步锁内提交工具链设置：先暂存新设置并应用 shim/PATH，成功后再广播；
/// 应用失败则恢复旧设置并尽量把资源回滚到旧状态。
fn apply_toolchain_setting_locked(
    app_handle: &AppHandle,
    scope: Option<String>,
    update: impl FnOnce(&mut config::Setting),
) -> Result<crate::service::toolchain::ToolchainStatus, String> {
    let old_setting = config::get_store_dat_setting(app_handle);
    let mut attempted = old_setting.clone();
    update(&mut attempted);
    let staged = config::stage_changed_setting_fields(app_handle, &old_setting, &attempted);
    let (_, value) = match staged {
        Ok(staged) => staged,
        Err(error) => {
            if let Err(rollback_error) =
                config::rollback_changed_setting_fields(app_handle, &old_setting, &attempted)
            {
                log::warn!("restoring toolchain setting after save failure failed: {rollback_error}");
            }
            return Err(error);
        }
    };
    if let Err(error) = cli::sync_from_settings_locked(app_handle) {
        if let Err(rollback_error) = config::rollback_changed_setting_fields(
            app_handle,
            &old_setting,
            &attempted,
        )
        {
            log::warn!("restoring toolchain setting after sync failure failed: {rollback_error}");
        }
        if let Err(rollback_error) = cli::sync_from_settings_locked(app_handle) {
            log::warn!("rolling back CLI resources after sync failure failed: {rollback_error}");
        }
        return Err(error);
    }
    config::emit_staged_setting(app_handle, &value);
    Ok(crate::service::toolchain::resolve(app_handle, scope.as_deref()))
}

/// 切换 Node/npm/pnpm 的接管开关；检测到用户兼容工具时禁止重新开启。
#[tauri::command]
pub async fn set_tool_takeover(
    app_handle: AppHandle,
    tool: String,
    enabled: bool,
) -> Result<crate::service::toolchain::ToolchainStatus, String> {
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cli::with_cli_sync(|| {
            let current = crate::service::toolchain::resolve(&handle, None);
            let detected = match tool.as_str() {
                "node" => current.node.user_detected,
                "npm" => current.npm.user_detected,
                "pnpm" => current.pnpm.user_detected,
                _ => return Err(format!("TOOLCHAIN_TOOL_INVALID: {tool}")),
            };
            if detected {
                if enabled {
                    return Err(format!(
                        "TOOLCHAIN_SYSTEM_TAKEOVER: {tool} is already provided by the system"
                    ));
                }
                return Ok(current);
            }
            apply_toolchain_setting_locked(&handle, None, |setting| match tool.as_str() {
                "node" => setting.tool_takeover.node = enabled,
                "npm" => setting.tool_takeover.npm = enabled,
                "pnpm" => setting.tool_takeover.pnpm = enabled,
                _ => {}
            })
        })
    })
    .await
    .map_err(|error| format!("TOOLCHAIN_UPDATE_FAILED: {error}"))?
}

/// 切换工具链模式：自动 / 仅 DSH 使用自带运行时 / 始终使用 DSH 自带运行时。
#[tauri::command]
pub async fn set_toolchain_mode(
    app_handle: AppHandle,
    mode: String,
) -> Result<crate::service::toolchain::ToolchainStatus, String> {
    let normalized = config::normalize_toolchain_mode(&mode);
    if normalized != mode {
        return Err(format!("TOOLCHAIN_MODE_INVALID: {mode}"));
    }
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cli::with_cli_sync(|| {
            apply_toolchain_setting_locked(&handle, None, |setting| {
                setting.toolchain_mode = normalized;
            })
        })
    })
    .await
    .map_err(|error| format!("TOOLCHAIN_UPDATE_FAILED: {error}"))?
}

/// 包管理器偏好状态：当前偏好与解析出的 npm/pnpm 工具信息（issue #1834）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageManagerStatus {
    pub preference: String,
    pub npm: crate::service::toolchain::ToolInfo,
    pub pnpm: crate::service::toolchain::ToolInfo,
    pub diagnostics: std::collections::BTreeMap<String, String>,
    pub restart_required: bool,
}

fn package_manager_status(
    status: crate::service::toolchain::ToolchainStatus,
    restart_required: bool,
) -> PackageManagerStatus {
    PackageManagerStatus {
        preference: status.package_manager,
        npm: status.npm,
        pnpm: status.pnpm,
        diagnostics: status.diagnostics,
        restart_required,
    }
}

fn package_manager_restart_required(
    before: Option<&std::path::Path>,
    after: Option<&std::path::Path>,
    running: bool,
) -> bool {
    running && before != after
}

fn effective_local_entry<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    preference: config::PackageManagerPreference,
) -> Option<std::path::PathBuf> {
    let setting = config::get_store_dat_setting(app_handle);
    if setting.active_core.as_deref() == Some("app") {
        return None;
    }
    let core = crate::service::core::local_core_for_preference(app_handle, preference)?;
    let baseline = config::manifest::minimum_dsh_version(app_handle);
    crate::service::core::core_supports_bundled_plugins(&core.version, baseline.as_deref())
        .then_some(core.bin)
}

#[tauri::command]
pub async fn get_package_manager_status(
    app_handle: AppHandle,
) -> Result<PackageManagerStatus, String> {
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cli::with_cli_sync(|| {
            Ok(package_manager_status(
                crate::service::toolchain::resolve(&handle, None),
                false,
            ))
        })
    })
    .await
    .map_err(|error| format!("PACKAGE_MANAGER_STATUS_FAILED: {error}"))?
}

/// 保存包管理器偏好（`auto` / `npm` / `pnpm`），同步重写 CLI shim 并返回最新解析状态。
#[tauri::command]
pub async fn set_package_manager(
    window: crate::Window,
    app_handle: AppHandle,
    package_manager: String,
) -> Result<PackageManagerStatus, String> {
    let normalized = config::normalize_package_manager(&package_manager);
    if normalized != package_manager {
        return Err(format!("PACKAGE_MANAGER_INVALID: {package_manager}"));
    }
    let handle = app_handle.clone();
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    tauri::async_runtime::spawn_blocking(move || {
        crate::service::workflow::instances::scope_sync(profile, || {
            cli::with_cli_sync(|| {
                let current_preference =
                    config::get_store_dat_setting(&handle).package_manager_preference();
                let target_preference =
                    config::PackageManagerPreference::parse(&normalized).unwrap_or_default();
                let before = effective_local_entry(&handle, current_preference);
                let after = effective_local_entry(&handle, target_preference);
                let changes_local_entry = before != after;
                if changes_local_entry {
                    crate::service::workflow::instances::require_exclusive_profile()?;
                }
                let status = apply_toolchain_setting_locked(&handle, None, |setting| {
                    setting.package_manager = normalized;
                })?;
                let restart_required = package_manager_restart_required(
                    before.as_deref(),
                    after.as_deref(),
                    crate::service::workflow::has_owned_process(),
                );
                Ok(package_manager_status(status, restart_required))
            })
        })
    })
    .await
    .map_err(|error| format!("PACKAGE_MANAGER_UPDATE_FAILED: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::package_manager_restart_required;
    use std::path::Path;

    #[test]
    fn package_manager_restart_is_required_only_when_running_and_local_entry_changes() {
        let npm = Path::new("/cores/npm/bin.js");
        let pnpm = Path::new("/cores/pnpm/bin.js");
        assert!(package_manager_restart_required(None, Some(pnpm), true));
        assert!(!package_manager_restart_required(None, Some(pnpm), false));
        assert!(!package_manager_restart_required(Some(npm), Some(npm), true));
        assert!(package_manager_restart_required(Some(npm), Some(pnpm), true));
        assert!(!package_manager_restart_required(Some(npm), Some(pnpm), false));
        assert!(package_manager_restart_required(Some(npm), None, true));
        assert!(!package_manager_restart_required(Some(npm), None, false));
    }
}

/// 设置按任务/插件作用域（`default` 或档案/插件标识）的显式工具链覆盖。
#[tauri::command]
pub async fn set_toolchain_override(
    app_handle: AppHandle,
    scope: Option<String>,
    node: Option<String>,
    npm: Option<String>,
    pnpm: Option<String>,
) -> Result<crate::service::toolchain::ToolchainStatus, String> {
    let clean = |value: Option<String>| {
        value
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let override_setting = config::ToolchainOverrideSetting {
        node: clean(node),
        npm: clean(npm),
        pnpm: clean(pnpm),
    };
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cli::with_cli_sync(|| {
            let update_scope = scope.clone();
            apply_toolchain_setting_locked(&handle, scope, |setting| {
                crate::service::toolchain::apply_override_selection(
                    setting,
                    update_scope.as_deref(),
                    &override_setting,
                );
            })
        })
    })
    .await
    .map_err(|error| format!("TOOLCHAIN_UPDATE_FAILED: {error}"))?
}

/// 清理 DSH 内部持久 PATH 条目（仅删除有所有权记录的条目），返回剩余差异。
#[tauri::command]
pub async fn cleanup_toolchain_path(app_handle: AppHandle) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || cli::cleanup_persistent_path(&app_handle))
        .await
        .map_err(|error| format!("TOOLCHAIN_CLEANUP_FAILED: {error}"))?
}

/// 完整撤销本机命令集成与工具链接管；用户命令保留，重启后不恢复接管。
#[tauri::command]
pub async fn revoke_toolchain(
    app_handle: AppHandle,
) -> Result<crate::service::toolchain::ToolchainStatus, String> {
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        cli::with_cli_sync(|| {
            cli::revoke_locked(&handle)?;
            Ok(crate::service::toolchain::resolve(&handle, None))
        })
    })
    .await
    .map_err(|error| format!("TOOLCHAIN_REVOKE_FAILED: {error}"))?
}

/// 保存界面语言偏好。
///
/// 落盘统一存完整资源 id（`zh-CN` / `en-US` / `ko-KR` / `ru-RU` / `ar-SA`）：页面注入、
/// 壳层菜单与 `locale.preference` 都从这一份值派生，短码在任意一端补全都会让
/// 另一端拿到不一致的形态。未知语言回落默认值，不写入非法值。
#[tauri::command]
pub fn set_language(app_handle: AppHandle, lang: String) {
    let normalized = config::i18n::normalize_language(&lang)
        .unwrap_or(config::i18n::DEFAULT_LANGUAGE)
        .to_string();
    config::update_store_dat_setting(&app_handle, |setting| {
        setting.language.clone_from(&normalized);
        setting.language_explicit = true;
    });
    config::i18n::set_language(config::i18n::lang_from_setting(&normalized));
    #[cfg(target_os = "macos")]
    if let Err(error) = crate::desktop::builder::install_macos_menu(&app_handle) {
        log::warn!("[menu] failed to refresh macOS menu language: {error}");
    }
}

/// 切换侧边栏（布局状态保存在前端，保留该命令以对齐参考实现）
#[tauri::command]
pub async fn toggle_sidebar() -> Result<bool, String> {
    Ok(true)
}

/// 用当前保存的代理地址向更新源发一次真实请求，返回连通性结果
#[tauri::command]
pub async fn test_proxy(app_handle: AppHandle) -> Result<config::proxy::ProxyTestResult, String> {
    Ok(config::proxy::test(
        &config::get_store_dat_setting(&app_handle).proxy_url,
        config::PROXY_TEST_URL,
        config::PROXY_TEST_TIMEOUT,
    )
    .await)
}

/// Linux 下是否强制 Electron 走 X11（Wayland 下透明置顶窗口不可用）
#[tauri::command]
pub fn get_force_xwayland(app: AppHandle) -> bool {
    cfg!(target_os = "linux") && config::get_store_dat_setting(&app).force_xwayland
}

/// 切换强制 X11 开关（仅 Linux 支持）
#[tauri::command]
pub fn set_force_xwayland(app: AppHandle, enabled: bool) -> Result<bool, String> {
    if !cfg!(target_os = "linux") {
        return Err("FORCE_XWAYLAND_UNSUPPORTED: only Linux supports Electron X11 mode".into());
    }
    Ok(config::update_store_dat_setting(&app, |setting| {
        setting.force_xwayland = enabled;
    })
    .force_xwayland)
}
