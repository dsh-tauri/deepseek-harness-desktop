//! 依赖安装、自愈与 Harness 服务生命周期管理。
//!
//! 覆盖三块：依赖（打包 Harness / pnpm / npm CLI）的安装与「记录滞后」自愈、
//! Harness 服务进程的启停与状态查询，以及运行时三件套的就绪判断。

use std::sync::OnceLock;

use crate::config;
use crate::service::cli;
use crate::service::core;
use crate::service::download::{self, Installable, npm};
use crate::service::workflow;
use crate::AppHandle;

/// 并发安装互斥：状态位守卫进程的“是否正在安装”判断
/// （status::Status::Installing 会被失败路径/其它流程改写，不能作为互斥依据），
/// 改用独立的进程内互斥锁覆盖完整安装生命周期，避免两路并发 install 的
/// TOCTOU 与安装失败后状态卡死导致后续请求被静默跳过。
static INSTALL_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// 返回当前实际选中的核心版本，不能直接读取固定预打包目录。
fn active_dsh_version(app_handle: &AppHandle) -> Option<String> {
    core::active_version(app_handle).or_else(|| config::get_dsh_version(app_handle))
}

/// npm 目录模式下是否可跳过托管核心下载：本地核心已激活且版本与目标一致，
/// 再下载托管副本只是冗余（issue #1869）。两个版本必须都存在才判等，
/// 任一缺失都继续安装流程，避免把核心缺失误标成已安装。
fn skip_download_for_matching_local(
    local_active: bool,
    local_version: Option<&str>,
    target: Option<&str>,
) -> bool {
    local_active && local_version.is_some() && local_version == target
}

fn preserve_installed_version(
    installed_version: Option<&str>,
    managed_version: Option<&str>,
    latest_version: Option<&str>,
) -> Option<String> {
    let latest = latest_version?;
    for candidate in [installed_version, managed_version] {
        if version_order(candidate, Some(latest)) == Some(std::cmp::Ordering::Greater) {
            return candidate.map(str::to_string);
        }
    }
    None
}

#[expect(
    clippy::too_many_arguments,
    reason = "the planner mirrors the inputs already available at the install decision sites; folding them into a struct would only add a mirror type"
)]
fn plan_pkg_directory_install(
    dsh_files_ok: bool,
    installed_version: Option<&str>,
    managed_version: Option<&str>,
    latest_version: Option<&str>,
    latest_fetched: bool,
    active_slot_is_managed_npm: bool,
    active_slot_is_pkg_ready: bool,
    installed_version_has_pkg_release: bool,
) -> (Option<String>, bool) {
    let latest = latest_version.filter(|_| latest_fetched);
    if !dsh_files_ok {
        let Some(latest) = latest else {
            return match managed_version {
                Some(managed) if installed_version_has_pkg_release => {
                    (Some(managed.to_string()), true)
                }
                _ => (None, true),
            };
        };
        if let Some(newer) = preserve_installed_version(installed_version, managed_version, Some(latest)) {
            return if installed_version_has_pkg_release {
                (Some(newer), true)
            } else {
                (None, true)
            };
        }
        return (Some(latest.to_string()), true);
    }
    let Some(latest) = latest else {
        return (None, !dsh_files_ok);
    };
    if let Some(newer) = preserve_installed_version(installed_version, managed_version, Some(latest)) {
        let needs_repair = active_slot_is_managed_npm
            && dsh_files_ok
            && !active_slot_is_pkg_ready
            && installed_version_has_pkg_release;
        return if needs_repair {
            (Some(newer), true)
        } else {
            (None, false)
        };
    }
    let needs_repair =
        active_slot_is_managed_npm && dsh_files_ok && !active_slot_is_pkg_ready;
    let needs_update = !dsh_files_ok || installed_version != Some(latest);
    if needs_update || needs_repair {
        (Some(latest.to_string()), true)
    } else {
        (None, false)
    }
}

fn update_check_uses_pkg(core_asar: bool, uses_pkg_directory: bool) -> bool {
    core_asar || uses_pkg_directory
}

fn can_defer_pkg_repair_failure(
    optional_pkg_repair: bool,
    failure: &workflow::InstallFailure,
) -> bool {
    optional_pkg_repair
        && !failure.committed
        && failure.previous_core_runnable
        && (!failure.service_was_running || failure.service_restored)
}

fn resolve_installed_update(
    local_active: bool,
    record_commit: Option<&str>,
    record_tag: Option<&str>,
    installed_version: Option<&str>,
    latest: &download::LatestDshPkg,
    legacy_tags: &[(String, String)],
) -> download::UpdateCheck {
    if local_active {
        download::resolve_update(None, None, installed_version, latest, &[])
    } else {
        download::resolve_update(
            record_commit,
            record_tag,
            installed_version,
            latest,
            legacy_tags,
        )
    }
}

/// 比较两个版本的先后（`candidate` 相对 `baseline`）。
///
/// 两者都须能解析为语义化版本，否则返回 None——无从比较就不下结论，各调用点
/// 据此退回原行为：依赖自愈不误降级，更新提示不静音真实可用的更新。
fn version_order(candidate: Option<&str>, baseline: Option<&str>) -> Option<std::cmp::Ordering> {
    let candidate = semver::Version::parse(candidate?).ok()?;
    let baseline = semver::Version::parse(baseline?).ok()?;
    Some(candidate.cmp(&baseline))
}

/// 该 release 是否不构成更新：不高于当前运行核心（更旧或同版本）就不提示。
///
/// 版本无从比较时返回 false，即宁可按原样提示、也不永久静音一个可能可用的更新。
fn is_update_suppressed(latest_version: Option<&str>, active_version: Option<&str>) -> bool {
    matches!(
        version_order(latest_version, active_version),
        Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
    )
}

fn install_lock() -> &'static tokio::sync::Mutex<()> {
    INSTALL_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// 安装失败后把状态从 Installing 复位，避免后续调用被“正在安装”卡死。
/// 仅在失败路径调用；成功路径保持原有状态语义（由前端随后 launch 续接）。
fn reset_install_status(app_handle: &AppHandle) {
    workflow::status::set_status(workflow::status::Status::Stopped);
    workflow::status::emit_status(app_handle);
}

/// 按当前设置同步命令行集成（shim + PATH 注册）。
///
/// 安装/更新流程的收尾步骤，失败只记日志、不阻断主流程。
fn sync_cli_link(app_handle: &AppHandle) {
    if let Err(e) = cli::sync_from_settings(app_handle) {
        log::warn!("cli link sync failed: {e}");
    }
}

/// 一键安装依赖（打包的 Harness 发行版 + pnpm + 私有 npm CLI）
///
/// 返回是否真正执行了安装/更新：`true` 表示本次调用落盘了运行时（前端
/// 需重启服务以加载新版本），`false` 表示未发生任何安装（已是最新、记录
/// 自愈，或 GitHub 限流无法校验完整性而保持本地安装——此时前端不应重启、
/// 也不应丢弃“有新版本”提示，而应提示稍后重试）。
///
/// 启动逻辑由前端显式调用 `launch_harness` 完成，避免重复拉起进程。
#[tauri::command]
pub async fn install_dependencies(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<bool, String> {
    crate::service::workflow::escape_inherited_redirection_guard(&app_handle)?;
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {

    // 并发/重入防护：使用独立互斥锁而非依赖 Status::Installing——
    // 失败路径会复位状态，若用状态判断则一次失败后所有后续调用都会被
    // “Installation process already running” 静默跳过直到重启应用。
    let Ok(_install_guard) = install_lock().try_lock() else {
        log::info!("Installation process already running, skipping");
        return Ok(false);
    };

    core::recover_interrupted_pkg_commits(&app_handle).await;
    // 以实际安装状态为准：本地安装与 GitHub 最新 release 的 commit hash
    // 不一致时，说明上游 pkg 有更新/修复，需要自动重新下载。
    let dsh_files_ok = download::Dsh.check_installed(&app_handle);
    let npm_ok = download::Npm.check_installed(&app_handle);
    // pnpm 是 dsh plugin 子命令的运行时依赖（v0.3.0 起随环境安装）；老版本
    // 升级后 `installed` 已为 true 会跳过环境安装，捆绑 pnpm 可能从未落盘，
    // 需一并纳入"已就绪"判定，缺失时由 workflow::install 按任务补齐。
    let pnpm_ok = download::Pnpm.check_installed(&app_handle);
    // Windows 空白环境还必须有可执行的 Git，才能安装 github:/git+ssh: 插件。
    // 非 Windows 返回 true，保持原有依赖集合不变。
    let git_ok = config::git_runtime_ready(&app_handle);

    // 依赖路径映射回写：系统已有合规版本记 `null`（使用系统环境），只有真正托管在
    // 本地的内核才记路径。幂等，且内容未变化时不落盘。
    download::record_mappings(&app_handle);

    // 启动自愈捷径：记录显示未安装、但运行时文件已全部在盘。常见于桌面端自更新
    // 安装器强杀进程，或上次启动时核心文件短暂缺失被 workflow::start 复位
    // `installed`（一旦复位，此后每次启动都会走进安装分支）。此时直接补记
    // installed 收尾：不做联网核对、绝不整包重下——联网核对可能把「记录滞后」
    // 误判为真更新，而重下整目录在 Windows 上极易破坏 node_modules（历史 issue：
    // 重解压后启动报找不到 @deepseek-ai/dsh-client-ui-settings）。真更新一律由
    // 启动后的 check_dsh_update 提示用户手动安装，启动路径不该自行下载。
    if dsh_files_ok && npm_ok && pnpm_ok && git_ok {
        let setting = config::get_store_dat_setting(&app_handle);
        if !setting.installed {
            log::info!(
                "Runtime files already present although store says not installed, healing installed flag"
            );
            let mut setting = config::get_store_dat_setting(&app_handle);
            setting.installed = true;
            config::set_store_dat_setting(&app_handle, setting);
            sync_cli_link(&app_handle);
            return Ok(false);
        }
    }

    // 老版本升级后 installed 仍为 true，但可能缺少新版新增的 Windows Git 或 npm
    // 依赖。核心与 pnpm 就绪时直接走本地任务跳过 + 依赖补装，不查询 Harness
    // 最新版本，避免一次依赖自愈意外触发核心更新。
    if dsh_files_ok && pnpm_ok && (!npm_ok || !git_ok) {
        log::info!("Auxiliary dependency missing, provisioning without core update check");
        workflow::status::set_status(workflow::status::Status::Installing);
        workflow::status::emit_status(&app_handle);
        if let Err(e) = workflow::install(&app_handle, None, None).await {
            log::error!("Auxiliary dependency installation failed, resetting status: {e}");
            reset_install_status(&app_handle);
            return Err(e.message);
        }
        sync_cli_link(&app_handle);
        return Ok(false);
    }

    let installed_version = dsh_files_ok
        .then(|| core::installed_core_version(&app_handle))
        .flatten();
    let managed_version = core::app_core_version(
        &config::get_dsh_install_path(&app_handle),
        config::get_dsh_pkg_tag(&app_handle).as_deref(),
    )
    .or_else(|| config::get_dsh_version(&app_handle));
    let core_asar = config::get_store_dat_setting(&app_handle).core_asar;
    let (dsh_latest, dsh_version, dsh_need_install) = if core_asar {
        let dsh_latest = download::fetch_latest_dsh_pkg_info(&app_handle).await;
        // 已装核心高于最新稳定版（用户主动装了预览版/更高版本）时保持本地安装：
        // 自动流程不做降级，用户想要更低的版本请自己到核心面板切换。
        let latest_version = dsh_latest
            .as_ref()
            .ok()
            .and_then(|latest| download::parse_version_from_tag(&latest.tag));
        let preserve_installed = preserve_installed_version(
            installed_version.as_deref(),
            managed_version.as_deref(),
            latest_version.as_deref(),
        );
        let dsh_latest = if let Some(version) = preserve_installed {
            log::info!(
                "Keeping installed dsh version: {}",
                version
            );
            None
        } else {
            Some(dsh_latest)
        };
        // 已安装文件在盘时，用 resolve_update 甄别「记录滞后」与「真更新」：
        // 记录滞后（HealUpToDate）只修正 store 记录、绝不整包重下。
        let need = match dsh_latest.as_ref() {
            None => false,
            Some(Ok(latest)) if dsh_files_ok => {
                let record_commit = config::get_dsh_pkg_commit(&app_handle);
                let record_tag = config::get_dsh_pkg_tag(&app_handle);
                let local_active = core::active_source(&app_handle) == core::CoreSource::Local;
                let legacy_tags = if record_tag.is_none() && !local_active {
                    download::fetch_dsh_pkg_tags(&app_handle).await.unwrap_or_default()
                } else {
                    Vec::new()
                };
                match resolve_installed_update(
                    local_active,
                    record_commit.as_deref(),
                    record_tag.as_deref(),
                    installed_version.as_deref(),
                    latest,
                    &legacy_tags,
                ) {
                    download::UpdateCheck::UpToDate | download::UpdateCheck::HealUpToDate => {
                        if !local_active
                            && (record_tag.as_deref() != Some(latest.tag.as_str())
                                || record_commit.as_deref() != Some(latest.commit.as_str()))
                        {
                            log::info!(
                                "Installed Harness files already at latest release, healing stale record: {} ({})",
                                latest.tag,
                                latest.commit
                            );
                            config::set_dsh_pkg_identity(
                                &app_handle,
                                latest.commit.clone(),
                                latest.tag.clone(),
                            );
                        }
                        false
                    }
                    download::UpdateCheck::UpdateAvailable => {
                        if latest.digest.is_none() {
                            log::warn!(
                                "New dsh release {} found but trusted digest unavailable (API rate-limited), keeping local install",
                                latest.tag
                            );
                            false
                        } else {
                            true
                        }
                    }
                }
            }
            // 核心文件缺失（首次安装或目录被清空）→ 需要安装
            Some(Ok(_)) => true,
            Some(Err(e)) => {
                log::warn!(
                    "Failed to check latest dsh release info, keeping local install: {}",
                    e
                );
                !dsh_files_ok
            }
        };
        (dsh_latest, None, need)
    } else if core::directory_core_uses_pkg() {
        let latest = download::fetch_latest_dsh_pkg_info(&app_handle).await;
        let latest_fetched = latest.is_ok();
        if let Err(error) = &latest {
            log::warn!("Failed to check the latest dsh pkg directory release: {error}");
        }
        let latest_version = latest
            .as_ref()
            .ok()
            .and_then(|info| download::parse_version_from_tag(&info.tag));
        let active_slot_is_managed = core::active_is_managed_npm_directory(&app_handle);
        let active_slot_is_pkg_ready = active_slot_is_managed
            && core::is_pkg_directory_slot(&config::dependencies::active_root(
                &app_handle,
                config::dependencies::DEP_DSH,
            ));
        let high_version = preserve_installed_version(
            installed_version.as_deref(),
            managed_version.as_deref(),
            latest_version.as_deref(),
        );
        let repair_release_version = if !dsh_files_ok {
            high_version
                .clone()
                .or_else(|| latest_version.is_none().then(|| managed_version.clone()).flatten())
        } else {
            None
        };
        let release_lookup = repair_release_version.as_deref().or_else(|| {
            (active_slot_is_managed
                && dsh_files_ok
                && !active_slot_is_pkg_ready
                && installed_version.is_some()
                && installed_version.as_deref() != latest_version.as_deref())
            .then(|| installed_version.as_deref())
            .flatten()
        });
        let installed_has_pkg_release = if let Some(version) = release_lookup {
            core::pkg_release_tag_for_version(&app_handle, version)
                .await
                .ok()
                .flatten()
                .is_some()
        } else {
            installed_version.is_some()
                && installed_version.as_deref() == latest_version.as_deref()
        };
        if let Some(version) = &high_version {
            if active_slot_is_managed && !active_slot_is_pkg_ready && !installed_has_pkg_release {
                log::warn!(
                    "Installed directory core {version} has no published deepseek-harness-pkg 0.3 release yet; keeping it until the pkg directory payload is published"
                );
            } else {
                log::info!(
                    "Keeping installed dsh version above the latest pkg release: {version}"
                );
            }
        }
        let (target, need) = plan_pkg_directory_install(
            dsh_files_ok,
            installed_version.as_deref(),
            managed_version.as_deref(),
            latest_version.as_deref(),
            latest_fetched,
            active_slot_is_managed,
            active_slot_is_pkg_ready,
            installed_has_pkg_release,
        );
        if need && target.is_none() {
            let version = high_version
                .as_deref()
                .or(managed_version.as_deref())
                .unwrap_or("<unknown>");
            return Err(format!(
                "CORE_REPAIR_UNAVAILABLE: installed directory core {version} is damaged or incomplete and no published deepseek-harness-pkg 0.3 release can repair it; refusing to mark installed or downgrade automatically"
            ));
        }
        (None, target, need)
    } else {
        let latest = npm::fetch_latest(&app_handle).await;
        let latest_version = latest.as_ref().ok().cloned().flatten();
        let local_active = core::active_source(&app_handle) == core::CoreSource::Local;
        let local_version = if local_active {
            core::active_version(&app_handle)
        } else {
            None
        };
        let preserve_installed = preserve_installed_version(
            installed_version.as_deref(),
            managed_version.as_deref(),
            latest_version.as_deref(),
        );
        if let Some(version) = &preserve_installed {
            log::info!(
                "Keeping installed dsh version above the latest npm release: {}",
                version
            );
        }
        let target = preserve_installed
            .is_none()
            .then(|| latest_version.clone())
            .flatten();
        let need = if preserve_installed.is_some() {
            false
        } else if skip_download_for_matching_local(
            local_active,
            local_version.as_deref(),
            target.as_deref(),
        ) {
            log::info!(
                "Matching local core version available, skipping download: {}",
                local_version.as_deref().unwrap_or_default()
            );
            false
        } else {
            match (&latest, &target) {
                (Err(error), _) if dsh_files_ok => {
                    log::warn!(
                        "Failed to check the latest dsh version, keeping local install: {error}"
                    );
                    false
                }
                (Err(_), _) => true,
                (_, Some(version)) if dsh_files_ok => {
                    installed_version.as_deref() != Some(version.as_str())
                }
                (_, Some(_)) => true,
                _ => !dsh_files_ok,
            }
        };
        (None, target, need)
    };
    if !dsh_need_install && npm_ok && pnpm_ok && git_ok {
        log::info!("Dependencies already installed and up to date, skipping installation");
        let mut setting = config::get_store_dat_setting(&app_handle);
        if !setting.installed {
            setting.installed = true;
            config::set_store_dat_setting(&app_handle, setting);
        }
        sync_cli_link(&app_handle);
        return Ok(false);
    }

    log::info!("Dependencies missing or outdated, starting installation process");
    workflow::status::set_status(workflow::status::Status::Installing);
    workflow::status::emit_status(&app_handle);
    // 返回 dsh 是否真正落盘更新：仅重装 npm/pnpm/Git 或全部任务被跳过（例如
    // 版本相同仅记录滞后）时为 false，前端据此决定是否重启页面/保留更新提示。
    // 已装核心高于最新稳定版时上面已把安装目标清空，workflow 不会把它当过期降级。
    let active_managed_npm = core::active_is_managed_npm_directory(&app_handle);
    let active_slot_is_pkg = active_managed_npm
        && core::is_pkg_directory_slot(&config::dependencies::active_root(
            &app_handle,
            config::dependencies::DEP_DSH,
        ));
    let optional_pkg_repair = !core_asar
        && core::directory_core_uses_pkg()
        && dsh_files_ok
        && npm_ok
        && pnpm_ok
        && git_ok
        && dsh_need_install
        && dsh_version.is_some()
        && active_managed_npm
        && !active_slot_is_pkg;
    let install_target = dsh_latest.and_then(Result::ok);
    let updated = match workflow::install(&app_handle, install_target, dsh_version).await {
        Ok(updated) => updated,
        Err(failure) => {
            let deferred_repair = can_defer_pkg_repair_failure(optional_pkg_repair, &failure);
            if failure.service_restored {
                workflow::status::set_status(workflow::status::Status::Running);
                workflow::status::emit_status(&app_handle);
            } else {
                // 安装失败且没有已恢复的运行中服务时复位状态，避免后续
                // install_dependencies 命中“正在安装/启动”被静默跳过。
                reset_install_status(&app_handle);
            }
            if deferred_repair {
                log::warn!(
                    "CORE_PKG_REPAIR_DEFERRED: optional Linux pkg directory repair failed, keeping intact legacy core: {}",
                    failure.message
                );
                return Ok(false);
            }
            log::error!("Installation failed, resetting status: {}", failure.message);
            return Err(failure.message);
        }
    };
    log::debug!("Installation completed, marked as installed");
    let mut setting = config::get_store_dat_setting(&app_handle);
    setting.installed = true;
    config::set_store_dat_setting(&app_handle, setting);
    sync_cli_link(&app_handle);
    Ok(updated)

    }).await
}

/// 静默检查是否有新版 Harness 可用（只查不装，供进入页面后后台调用）。
///
/// 判定只看「正在用的核心」：最新 release 高于它才提示。历史下载槽位不参与
/// 抑制——旧实现把槽位也算「已装」，用户下载过一次新版（哪怕没切换、或切换
/// 失败留下残槽）更新提示就被永久吞掉，只能自己去核心面板手动下载。
#[tauri::command]
pub async fn check_dsh_update(
    app_handle: AppHandle,
) -> Result<Option<npm::UpdateInfo>, String> {
    if !download::Dsh.check_installed(&app_handle) {
        return Ok(None);
    }
    if crate::service::core::format_pending(&app_handle) {
        return Ok(None);
    }

    let preview_active = active_is_preview_core(&app_handle);
    let active = active_dsh_version(&app_handle);
    let core_asar = config::get_store_dat_setting(&app_handle).core_asar;
    let latest = if update_check_uses_pkg(core_asar, core::directory_core_uses_pkg()) {
        match download::fetch_latest_dsh_pkg_info(&app_handle).await {
            Ok(latest) => download::parse_version_from_tag(&latest.tag),
            Err(e) => {
                log::warn!(
                    "DSH_UPDATE_CHECK_FAILED: cannot resolve the latest dsh release while running {}: {e}",
                    active.as_deref().unwrap_or_default()
                );
                return Err(e);
            }
        }
    } else {
        match npm::fetch_latest(&app_handle).await {
            Ok(latest) => latest,
            Err(error) => {
                log::warn!(
                    "DSH_UPDATE_CHECK_FAILED: cannot resolve the latest dsh version while running {}: {error}",
                    active.as_deref().unwrap_or_default()
                );
                return Err(error);
            }
        }
    };
    let Some(latest) = latest else {
        return Ok(None);
    };

    match update_prompt(preview_active, Some(latest.as_str()), active.as_deref()) {
        UpdatePrompt::Available => {
            log::info!(
                "DSH_UPDATE_AVAILABLE: latest {} outranks the active core {}",
                latest,
                active.as_deref().unwrap_or_default()
            );
            Ok(Some(npm::UpdateInfo {
                version: latest,
                core_asar,
            }))
        }
        UpdatePrompt::NotNewer => {
            log::info!(
                "Suppressing dsh update because latest {} does not outrank the active core {}",
                latest,
                active.as_deref().unwrap_or_default()
            );
            Ok(None)
        }
        UpdatePrompt::PreviewActive => {
            log::info!("Suppressing dsh update because a preview core is active");
            Ok(None)
        }
    }
}

/// Linux 目录核心仍是无 provenance 标记的旧 npm/pnpm 安装时，检查是否真有可用的 pkg 目录产物。
///
/// 只在确实能修复时返回 true；最新 pkg release 取不到、或已装版本高于最新且无对应 pkg 发布时
/// 返回 false，避免把会保留的旧槽位反复当作待安装。runtime_ready 自身保持纯本地判定。
#[tauri::command]
pub async fn pkg_directory_repair_pending(app_handle: AppHandle) -> bool {
    core::recover_interrupted_pkg_commits(&app_handle).await;
    if !core::directory_core_uses_pkg()
        || !download::Dsh.check_installed(&app_handle)
        || !core::active_is_managed_npm_directory(&app_handle)
        || core::is_pkg_directory_slot(&config::dependencies::active_root(
            &app_handle,
            config::dependencies::DEP_DSH,
        ))
    {
        return false;
    }
    let Some(installed) = core::installed_core_version(&app_handle) else {
        return false;
    };
    let latest = download::fetch_latest_dsh_pkg_info(&app_handle).await;
    let latest_fetched = latest.is_ok();
    let latest_version = latest
        .as_ref()
        .ok()
        .and_then(|info| download::parse_version_from_tag(&info.tag));
    let installed_has_pkg_release = if installed.as_str() == latest_version.as_deref().unwrap_or_default() {
        true
    } else if latest_fetched {
        core::pkg_release_tag_for_version(&app_handle, &installed)
            .await
            .ok()
            .flatten()
            .is_some()
    } else {
        false
    };
    let (target, need) = plan_pkg_directory_install(
        true,
        Some(installed.as_str()),
        Some(installed.as_str()),
        latest_version.as_deref(),
        latest_fetched,
        true,
        false,
        installed_has_pkg_release,
    );
    need && target.is_some()
}
/// 更新提示的判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdatePrompt {
    /// 正在用的就是预览版：不提示，也绝不覆盖用户的主动选择。
    PreviewActive,
    /// 最新 release 不高于正在用的核心（已是最新或更旧）：不提示。
    NotNewer,
    /// 有高于在用核心的 release：提示。
    Available,
}

/// 是否提示有新版核心可用。
///
/// 只看正在用的核心版本，**不看磁盘上还有哪些槽位**：历史上「最新版本已在某个
/// 已装槽位里」曾被当成「无需提示」，于是一次未切换的下载、或切换失败留下的残槽
/// 就把提示永久静音，用户只能自己去核心面板手动下载。槽位只影响「要不要重新
/// 下载」，不影响「有没有新版」这个事实。
fn update_prompt(preview_active: bool, latest: Option<&str>, active: Option<&str>) -> UpdatePrompt {
    if preview_active {
        return UpdatePrompt::PreviewActive;
    }
    if is_update_suppressed(latest, active) {
        UpdatePrompt::NotNewer
    } else {
        UpdatePrompt::Available
    }
}

/// 当前运行的核心是否是用户主动选择的预览版（alpha/beta/preview）。
///
/// 预览版可能高于最新稳定 release，但不能把用户的选择降级成更旧的 rc：此时
/// 既不提示、也不许自动更新覆盖它。必须同时确认生效的是托管核心——本地核心
/// 生效时 store 里的 tag 属于上一次下载，拿它判定会把本地核心也一起静音。
fn active_is_preview_core(app_handle: &AppHandle) -> bool {
    if core::active_source(app_handle) != core::CoreSource::App {
        return false;
    }
    if config::get_store_dat_setting(app_handle).core_asar {
        config::get_dsh_pkg_tag(app_handle)
            .as_deref()
            .is_some_and(download::is_preview_tag)
    } else {
        active_dsh_version(app_handle)
            .as_deref()
            .is_some_and(npm::is_preview_version)
    }
}

/// 启动 Harness 服务
#[tauri::command]
pub async fn launch_harness(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        workflow::launch(app_handle).await
    })
    .await
}

#[tauri::command]
pub fn get_startup_diagnostics(
    window: crate::Window,
    app_handle: AppHandle,
) -> workflow::StartupDiagnostics {
    let profile = workflow::instances::window_profile(&app_handle, window.label());
    workflow::instances::scope_sync(profile, || workflow::startup_diagnostics(&app_handle))
}

/// 停止 Harness 服务
#[tauri::command]
pub async fn shutdown_harness(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(
        profile,
        async move { workflow::stop(app_handle).await },
    )
    .await
}

/// 重启 Harness 服务
#[tauri::command]
pub async fn restart_harness(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<(), String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        workflow::restart(app_handle).await
    })
    .await
}

/// 隔离解析失败的补丁层：当前档案层 + home 层（错误页「隔离损坏的补丁文件」入口）。
///
/// 补丁文件只改名保存（`.broken-<时间戳>`），内容原样保留，用户修好语法后改回原名
/// 即可恢复；不切档案、不动插件。只要有损坏层没能移走就返回错误，前端不重启——否则
/// 会立刻回到同一个解析失败。
#[tauri::command]
pub async fn quarantine_broken_patch_layers(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<crate::service::plugin::PatchQuarantineReport, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        let report = crate::service::plugin::quarantine_active_patch_layers(&app_handle);
        if report.has_failures() {
            return Err(crate::service::plugin::quarantine_failure_message(&report));
        }
        Ok(report)
    })
    .await
}

/// 移除补丁层里解析不到包的 `insert` 条目（错误页「移除悬空条目」入口）。
///
/// 与 [`quarantine_broken_patch_layers`] 的区别：语法错误只能整层隔离，悬空条目
/// 可以精确定位——只剥离判定为悬空的 insert 项，同一条目里的其它 insert、其它
/// 条目与其它配置原样保留。用户手写的补丁层绝不无声丢失：改写前先复制成
/// `<原名>.bak-<时间戳>` 备份，备份路径回传前端提示。
///
/// 判定规则与启动前预检完全一致（见 `service::plugin::patch_entries`），因此本命令
/// 移除的正是预检报出的那批条目；没有可移除项时返回空报告，前端照常重启。
#[tauri::command]
pub async fn strip_unresolved_patch_entries(
    window: crate::Window,
    app_handle: AppHandle,
) -> Result<crate::service::plugin::PatchEntryStripReport, String> {
    let profile = crate::service::workflow::instances::window_profile(&app_handle, window.label());
    crate::service::workflow::instances::scope(profile, async move {
        crate::service::plugin::strip_active_unresolved_entries(&app_handle)
    })
    .await
}

/// 获取当前 Harness 服务状态
#[tauri::command]
pub fn get_dsh_status(
    app_handle: AppHandle,
    window: crate::Window,
) -> workflow::status::Status {
    let profile = workflow::instances::window_profile(&app_handle, window.label());
    workflow::instances::scope_sync(profile, workflow::status::get_status)
}

/// 运行时文件是否已全部在盘（Dsh / pnpm / npm；Windows 还要求 Git 可用，
/// 纯本地检查、无网络）。
///
/// 判定条件与 `install_dependencies` 的「启动自愈」捷径完全一致：桌面端自更新
/// （MSI 强杀进程）后 store 可能被复位或损坏显示「未安装」，但运行时文件其实
/// 已就绪——此时前端跳过安装/下载界面，交给 install_dependencies 内部自愈
/// 补记 installed 后直接启动，避免自动重开时闪现误导用户的安装界面。
#[tauri::command]
pub async fn runtime_ready(app_handle: AppHandle) -> bool {
    core::recover_interrupted_pkg_commits(&app_handle).await;
    download::Dsh.check_installed(&app_handle)
        && download::Npm.check_installed(&app_handle)
        && download::Pnpm.check_installed(&app_handle)
        && config::git_runtime_ready(&app_handle)
}

#[cfg(test)]
mod tests {
    use super::{
        can_defer_pkg_repair_failure, install_lock, is_update_suppressed,
        plan_pkg_directory_install, preserve_installed_version, resolve_installed_update,
        skip_download_for_matching_local, update_check_uses_pkg, version_order,
    };
    use std::cmp::Ordering;

    #[test]
    fn download_skipped_only_when_local_matches_target_version() {
        assert!(skip_download_for_matching_local(
            true,
            Some("0.4.0-rc.1"),
            Some("0.4.0-rc.1")
        ));
        assert!(!skip_download_for_matching_local(
            true,
            Some("0.4.0-rc.1"),
            Some("0.4.0-rc.2")
        ));
        assert!(!skip_download_for_matching_local(true, None, None));
        assert!(!skip_download_for_matching_local(
            true,
            Some("0.4.0-rc.1"),
            None
        ));
        assert!(!skip_download_for_matching_local(
            false,
            Some("0.4.0-rc.1"),
            Some("0.4.0-rc.1")
        ));
    }

    #[test]
    fn older_latest_release_does_not_outrank_active_core() {
        // 症状回归：pkg 仓库的「Current latest」可能指向更旧的 release
        // （dsh-0.1.7-rc.2），而当前运行的核心已是更高的 0.2.0-rc.1，
        // 此时 latest 不构成更新，不得提示（更不能引导用户降级）。
        assert!(is_update_suppressed(Some("0.1.7-rc.2"), Some("0.2.0-rc.1")));
        assert!(is_update_suppressed(Some("0.2.0-rc.1"), Some("0.2.0-rc.1")));
        // 真正更高的 release 仍须提示
        assert!(!is_update_suppressed(
            Some("0.2.0-rc.1"),
            Some("0.1.7-rc.2")
        ));
        // 同一版本的 rc 序号按语义化比较，不是字符串序
        assert_eq!(
            version_order(Some("0.1.7-rc.10"), Some("0.1.7-rc.9")),
            Some(Ordering::Greater)
        );
        // 版本无从比较时不得据此静音更新提示
        assert!(!is_update_suppressed(None, Some("0.2.0-rc.1")));
        assert!(!is_update_suppressed(Some("0.2.0-rc.1"), None));
        assert!(!is_update_suppressed(
            Some("not-a-version"),
            Some("0.2.0-rc.1")
        ));
    }

    #[test]
    fn install_lock_is_exclusive_while_held() {
        let lock = install_lock();
        // 首持获得锁
        let guard = lock.try_lock();
        assert!(guard.is_ok());
        // 未释放前再次 try_lock 应失败，排除并发/重入（这正是替换 Status::Installing 守卫的目的）
        assert!(lock.try_lock().is_err());
        // 释放后可重新获取
        drop(guard);
        assert!(lock.try_lock().is_ok());
    }

    #[test]
    fn update_prompt_only_compares_the_active_core() {
        use super::UpdatePrompt;
        let prompt =
            |latest: &str, active: Option<&str>| super::update_prompt(false, Some(latest), active);
        // 「曾经下载过」不再参与判定：判定函数根本拿不到槽位列表，只要正在用的
        // 核心更旧就必须提示（症状：下载过新版但没切换 → 提示被永久吞掉）
        assert_eq!(
            prompt("0.2.2-rc.3", Some("0.2.2-rc.1")),
            UpdatePrompt::Available
        );
        assert_eq!(
            prompt("0.2.2-rc.1", Some("0.2.2-rc.1")),
            UpdatePrompt::NotNewer
        );
        assert_eq!(
            prompt("0.1.7-rc.2", Some("0.2.0-rc.1")),
            UpdatePrompt::NotNewer
        );
        // 版本无法比较（核心尚未安装/清单读不到）时宁可提示，也不静音
        assert_eq!(prompt("0.2.2-rc.3", None), UpdatePrompt::Available);
        assert_eq!(
            super::update_prompt(true, Some("0.2.2-rc.3"), Some("0.2.2-rc.1")),
            UpdatePrompt::PreviewActive
        );
    }

    #[test]
    fn newer_installed_dsh_is_preserved_from_stable_downgrade() {
        let preserve = |installed: &str, latest: &str| {
            version_order(Some(installed), Some(latest)) == Some(Ordering::Greater)
        };
        assert!(preserve("0.1.1-rc.3", "0.1.1-rc.2"));
        assert!(!preserve("0.1.1-rc.2", "0.1.1-rc.2"));
        assert!(!preserve("0.1.1-rc.1", "0.1.1-rc.2"));
    }

    #[test]
    fn local_core_update_check_ignores_managed_record() {
        let latest_same = crate::service::download::LatestDshPkg {
            tag: "dsh-0.4.1-49897955952".into(),
            commit: "49897955952".into(),
            asset_url: "https://example.invalid/core.asar.zip".into(),
            digest: Some("digest".into()),
        };
        assert_ne!(
            resolve_installed_update(
                true,
                Some("old-commit"),
                Some("dsh-0.4.1-49897955951"),
                Some("0.4.1"),
                &latest_same,
                &[],
            ),
            crate::service::download::UpdateCheck::UpdateAvailable
        );
        assert_eq!(
            resolve_installed_update(
                false,
                Some("old-commit"),
                Some("dsh-0.4.1-49897955951"),
                Some("0.4.1"),
                &latest_same,
                &[],
            ),
            crate::service::download::UpdateCheck::UpdateAvailable
        );
        let latest_newer = crate::service::download::LatestDshPkg {
            tag: "dsh-0.4.2-49897955953".into(),
            commit: "49897955953".into(),
            asset_url: "https://example.invalid/core.asar.zip".into(),
            digest: Some("digest".into()),
        };
        assert_eq!(
            resolve_installed_update(
                true,
                None,
                None,
                Some("0.4.1"),
                &latest_newer,
                &[],
            ),
            crate::service::download::UpdateCheck::UpdateAvailable
        );
    }

    #[test]
    fn higher_managed_preview_still_blocks_stable_downgrade_when_local_is_active() {
        assert_eq!(
            preserve_installed_version(Some("0.4.1"), Some("0.5.0"), Some("0.4.2")).as_deref(),
            Some("0.5.0")
        );
        assert_eq!(
            preserve_installed_version(Some("0.5.0"), Some("0.4.1"), Some("0.4.2")).as_deref(),
            Some("0.5.0")
        );
        assert_eq!(
            preserve_installed_version(Some("0.4.1"), Some("0.4.1"), Some("0.4.2")),
            None
        );
    }

    #[test]
    fn pkg_directory_plan_repairs_a_same_version_payload_from_pkg() {
        assert_eq!(
            plan_pkg_directory_install(
                true,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                true,
                true,
                false,
                true,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                true,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                true,
                true,
                true,
                true,
            ),
            (None, false)
        );
    }

    #[test]
    fn pkg_directory_plan_never_downgrades_when_installed_version_has_no_pkg_release() {
        assert_eq!(
            plan_pkg_directory_install(
                true,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.1"),
                true,
                true,
                false,
                false,
            ),
            (None, false)
        );
        assert_eq!(
            plan_pkg_directory_install(
                true,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.1"),
                true,
                true,
                false,
                true,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
    }

    #[test]
    fn pkg_directory_plan_installs_fresh_and_updates_pkg_delivered_slots() {
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                None,
                Some("0.4.0-rc.2"),
                true,
                false,
                false,
                false,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                true,
                Some("0.4.0-rc.1"),
                Some("0.4.0-rc.1"),
                Some("0.4.0-rc.2"),
                true,
                true,
                true,
                true,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                true,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.2"),
                None,
                false,
                true,
                false,
                false,
            ),
            (None, false)
        );
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                None,
                None,
                false,
                false,
                false,
                false,
            ),
            (None, true)
        );
    }

    #[test]
    fn update_check_follows_the_pkg_source_for_directory_cores_on_pkg_delivery() {
        assert!(update_check_uses_pkg(true, false));
        assert!(update_check_uses_pkg(false, true));
        assert!(!update_check_uses_pkg(false, false));
    }

    #[test]
    fn failed_optional_repair_is_deferred_only_before_commit_and_after_service_restore() {
        let failure = |committed, service_was_running, service_restored, previous_core_runnable| {
            crate::service::workflow::InstallFailure {
                message: "boom".into(),
                committed,
                service_was_running,
                service_restored,
                previous_core_runnable,
            }
        };
        assert!(!can_defer_pkg_repair_failure(
            false,
            &failure(false, true, true, true)
        ));
        assert!(can_defer_pkg_repair_failure(
            true,
            &failure(false, true, true, true)
        ));
        assert!(!can_defer_pkg_repair_failure(
            true,
            &failure(true, true, true, true)
        ));
        assert!(!can_defer_pkg_repair_failure(
            true,
            &failure(false, true, false, true)
        ));
        assert!(can_defer_pkg_repair_failure(
            true,
            &failure(false, false, false, true)
        ));
        assert!(!can_defer_pkg_repair_failure(
            true,
            &failure(false, true, true, false)
        ));
    }

    #[test]
    fn damaged_pkg_directory_core_needs_a_matching_release_instead_of_fake_success() {
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.1"),
                true,
                true,
                false,
                false,
            ),
            (None, true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                Some("0.4.0-rc.2"),
                Some("0.4.0-rc.1"),
                true,
                true,
                false,
                true,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                Some("0.4.0-rc.1"),
                Some("0.4.0-rc.2"),
                true,
                true,
                false,
                false,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                Some("0.4.0-rc.2"),
                None,
                false,
                true,
                false,
                true,
            ),
            (Some("0.4.0-rc.2".into()), true)
        );
        assert_eq!(
            plan_pkg_directory_install(
                false,
                None,
                Some("0.4.0-rc.2"),
                None,
                false,
                true,
                false,
                false,
            ),
            (None, true)
        );
    }

}
