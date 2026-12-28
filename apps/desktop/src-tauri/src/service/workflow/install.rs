//! 安装环境（打包的 Harness 发行版 + pnpm + 私有 npm CLI；Windows 缺失
//! 系统 Git 时再自动安装免安装 MinGit）。原 `workflow::install`。

use crate::config;
use crate::service::download;
use crate::service::download::Installable;

use super::process::{has_owned_process, stop, terminate_stale_harness_processes};

#[derive(Debug)]
pub struct InstallFailure {
    pub message: String,
    pub committed: bool,
    pub service_was_running: bool,
    pub service_restored: bool,
    pub previous_core_runnable: bool,
}

impl InstallFailure {
    fn early(message: String) -> Self {
        Self {
            message,
            committed: false,
            service_was_running: false,
            service_restored: false,
            previous_core_runnable: false,
        }
    }
}

impl From<String> for InstallFailure {
    fn from(message: String) -> Self {
        Self::early(message)
    }
}

impl std::fmt::Display for InstallFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

struct RunningCoreSnapshot {
    root: std::path::PathBuf,
    binary: std::path::PathBuf,
}

impl RunningCoreSnapshot {
    fn capture(app_handle: &crate::AppHandle) -> Self {
        Self {
            root: config::dependencies::active_root(
                app_handle,
                config::dependencies::DEP_DSH,
            ),
            binary: crate::service::core::active_dsh_binary(app_handle),
        }
    }

    fn matches(&self, app_handle: &crate::AppHandle) -> bool {
        self.root
            == config::dependencies::active_root(app_handle, config::dependencies::DEP_DSH)
            && self.binary == crate::service::core::active_dsh_binary(app_handle)
    }
}

pub(crate) fn dsh_task_outdated<R: tauri::Runtime>(
    app_handle: &crate::AppHandle<R>,
    core_asar: bool,
    dsh_latest: Option<&download::LatestDshPkg>,
    dsh_version: Option<&str>,
) -> bool {
    let installed_version = crate::service::core::installed_core_version(app_handle);
    let local_active =
        crate::service::core::active_source(app_handle) == crate::service::core::CoreSource::Local;
    if core_asar {
        dsh_latest.is_some_and(|info| {
            let latest_version = download::parse_version_from_tag(&info.tag);
            let version_differs = match (installed_version.as_deref(), latest_version.as_deref()) {
                (Some(a), Some(b)) => a != b,
                _ => false,
            };
            version_differs
                || (!local_active
                    && !download::record_matches_latest_release(
                        config::get_dsh_pkg_commit(app_handle).as_deref(),
                        config::get_dsh_pkg_tag(app_handle).as_deref(),
                        info,
                    ))
        })
    } else {
        dsh_version.is_some_and(|target| {
            installed_version.as_deref() != Some(target)
                || (crate::service::core::directory_core_uses_pkg()
                    && crate::service::core::active_is_managed_npm_directory(app_handle)
                    && !crate::service::core::is_pkg_directory_slot(
                        &config::dependencies::active_root(
                            app_handle,
                            config::dependencies::DEP_DSH,
                        ),
                    ))
        })
    }
}

/// 安装环境（打包的 Harness 发行版 + pnpm + 私有 npm CLI；Windows 缺失
/// 系统 Git 时再自动安装免安装 MinGit）。
///
/// 返回是否真正落盘更新了 Harness（dsh 任务实际下载并解压）；仅重装
/// Node/pnpm/Git 或全部任务被跳过时返回 false，供调用方决定是否重启页面。
pub async fn install(
    app_handle: &crate::AppHandle,
    mut dsh_latest: Option<download::LatestDshPkg>,
    dsh_version: Option<String>,
) -> Result<bool, InstallFailure> {
    let _transition = super::process::acquire_core_transition().await?;
    super::instances::require_exclusive_profile()?;
    log::info!("Starting installation process");
    let had_running = has_owned_process();
    let stopped_core = had_running.then(|| RunningCoreSnapshot::capture(app_handle));
    let mut core_committed = false;
    // dsh 任务实际下载解压时置 true
    let mut dsh_updated = false;

    let result: Result<bool, String> = async {
    // 安装前先停止本应用持有的 Harness 服务：运行中的 node 进程会把
    // 原生模块 DLL（如 sharp 的 libvips-42.dll）加载进内存并锁住文件，
    // 不停止的话覆盖解压必然失败（Windows os error 32）。
    // 进程归属以启动时记录的 PID 为准，不根据端口结束未知程序。
    if has_owned_process() {
        log::info!("Stopping running Harness service before installation");
        stop(app_handle.clone()).await?;
    }
    // 只停本应用持有的进程还不够：历史崩溃/强杀残留的孤儿 Harness 实例
    // （不在 .harness.pid 标记中）同样从 dependencies/dsh 启动、占用目录文件
    // 句柄，会导致更新切换目录失败（INSTALL_BACKUP_FAILED, os error 32）。
    // 按命令行路径精确清扫所有本应用 dsh 安装目录启动的进程。
    // 枚举/结束涉及 powershell 枚举与 taskkill（同步阻塞），移出 Tokio 线程。
    {
        let handle = app_handle.clone();
        let profile = crate::service::profile::active_profile(app_handle);
        tauri::async_runtime::spawn_blocking(move || {
            super::instances::scope_sync(profile, || terminate_stale_harness_processes(&handle))
        })
        .await
        .map_err(|e| format!("STOP_FAILED: {e}"))??;
    }

    let window = crate::utils::operation_window(app_handle)
        .ok_or("WINDOW_NOT_FOUND: current profile window missing")?;
    log::debug!("Main window obtained");
    // 依赖任务清单的唯一构造点在下载层，安装流程与映射回写共用同一组任务。
    let core_asar = config::get_store_dat_setting(app_handle).core_asar;
    let npm_registry = crate::service::download::npm::registry_base(app_handle);
    let mut tasks = download::tasks();
    if !core_asar {
        if let Some(index) = tasks
            .iter()
            .position(|task| task.kind() == download::InstallKind::Pnpm)
        {
            let pnpm = tasks.remove(index);
            tasks.insert(0, pnpm);
        }
    }
    // 必须在下载前解析 release 元数据：下载地址和摘要必须属于同一固定 tag。
    // 若先下载 latest、再因 API 限流从 Atom/HTML 解析 tag，latest 在两次请求间
    // 发生切换就会把另一份资产拿来匹配摘要，最终触发 INTEGRITY_CHECK_FAILED。
    let dsh_missing = !download::Dsh.check_installed(app_handle);
    if core_asar && dsh_latest.is_none() && dsh_missing {
        for attempt in 0..3 {
            // 安装目标跟随最新稳定发行版（推荐版本策略已废弃）：否则「提示有稳定版更新」
            // 与「安装后仍是旧推荐版」会互相打脸。
            let metadata = download::fetch_latest_dsh_pkg_info(app_handle).await;
            match metadata {
                Ok(info) => {
                    dsh_latest = Some(info);
                    break;
                }
                Err(e) if attempt < 2 => {
                    log::warn!(
                        "Retrying dsh release metadata fetch ({}/3), will retry: {}",
                        attempt + 1,
                        e
                    );
                    tokio::time::sleep(std::time::Duration::from_millis(
                        500 * (attempt as u64 + 1),
                    ))
                    .await;
                }
                Err(e) => {
                    return Err(format!(
                        "DSH_INTEGRITY_UNAVAILABLE: 无法获取 Harness 发行版的完整性校验信息（{}），请检查网络后重试",
                        e
                    ));
                }
            }
        }
    }
    // Windows Sandbox 等空白环境没有 Git；仅 Windows 加入第 4 项，若系统 Git
    // 可真实执行则 Installable 会跳过，不重复下载也不修改系统 PATH。
    // 每项均有下载/解压两个阶段，按实际平台任务数计算，避免进度提前到 100%。
    let mut tracker = download::ProgressTracker::new(&window, tasks.len() * 2);
    log::info!("Task list created, {} tasks total", tasks.len());

    for (index, task) in tasks.iter().enumerate() {
        let kind = task.kind();
        log::debug!("Processing task {}/{}", index + 1, tasks.len());
        // 已安装但版本/commit 与最新 release 不一致时强制重新下载。
        // 版本优先（与 resolve_update 的判定完全一致）：dsh 的 rc 发布会复用
        // 同一 git commit（record_commit 不变），只比 commit 会把 rc.8 之于
        // rc.7 误判为"已最新"而跳过下载——日志表现为"All installation tasks
        // completed"但实际什么都没下载，重启后仍是旧版，且前端丢掉更新提示。
        let outdated = kind == download::InstallKind::Dsh
            && dsh_task_outdated(
                app_handle,
                core_asar,
                dsh_latest.as_ref(),
                dsh_version.as_deref(),
            );
        if task.check_installed(app_handle) && !outdated {
            log::debug!(
                "Task {} already installed and up to date, skipping",
                index + 1
            );
            // 已就绪也要落映射：系统环境满足记 `null`，托管版记安装根。
            task.record_mapping(app_handle);
            tracker.skip_phases(2);
            continue;
        }

        log::info!("Task {} not installed, starting installation", index + 1);

        if kind == download::InstallKind::Dsh && !core_asar {
            let version = match dsh_version.clone() {
                Some(version) => version,
                None => crate::service::core::resolve_install_target(app_handle, None).await?,
            };
            let dest = crate::service::core::install_dir(app_handle, false, &version);
            log::info!("Installing npm core {version} into {}", dest.display());
            crate::service::core::install_into_with_registry(
                app_handle,
                &dest,
                &version,
                &mut tracker,
                &npm_registry,
                crate::service::core::PkgInstallSite::CallerSerialized,
            )
            .await?;
            core_committed = true;
            tracker.skip_phases(1);
            crate::service::core::ensure_app_core_supported(
                &dest,
                Some(&version),
                config::manifest::minimum_dsh_version(app_handle).as_deref(),
            )?;
            config::dependencies::try_record(
                app_handle,
                config::dependencies::DEP_DSH,
                Some(dest),
            )
            .map_err(|error| format!("CORE_INSTALL_FAILED: {error}"))?;
            config::set_dsh_core_version(app_handle, &version);
            dsh_updated = true;
            continue;
        }

        // 1. 下载
        tracker.start_phase("download", &format!("Downloading {}", task.title()));
        // 下载 URL 对 dsh 也是完全确定可算的（DSH_CORE_URL + 平台文件名），
        // 无需依赖 GitHub API 元数据；api.github.com 限流/被代理拦截时
        // （mac 首次启动常见）仍能拿到真实下载地址，避免整次安装被瞬时失败卡死。
        // dsh 核心默认先走 GitHub 官方直连，失败依次切换代理镜像兜底
        // （下载层会在界面上告知用户）；其余任务保持单一官方源。
        let (urls, name) = if kind == download::InstallKind::Dsh {
            // 摘要与资产必须来自同一个 release。若前面已取得 release 元数据，
            // 必须使用其中的固定 asset URL；继续请求 `releases/latest` 会在 latest
            // 发布切换或 CDN 缓存不一致时下载另一份文件，最终表现为摘要 mismatch。
            let primary = dsh_latest
                .as_ref()
                .map(|info| info.asset_url.clone())
                .filter(|url| !url.is_empty())
                .unwrap_or(config::get_dsh_download_url(
                    config::get_store_dat_setting(app_handle).core_asar,
                )?);
            let name = primary.rsplit('/').next().unwrap_or("").to_string();
            let mut urls = vec![primary.clone()];
            urls.extend(config::mirror_download_urls(&primary));
            (urls, name)
        } else {
            let urls = task.get_download_urls()?;
            let name = urls
                .first()
                .and_then(|url| url.rsplit('/').next())
                .unwrap_or("")
                .to_string();
            (urls, name)
        };
        // 取文件名用于解压类型判定；下载 URL 正常必含 '/'，但这里不 panic，
        // 防御性兜底为空串（后续 ensure_extract 会因无法判定类型而报错返回，
        // 不再让进程崩溃）。
        log::debug!("Download URL: {}", urls.join(" -> "));
        log::debug!("File name: {}", name);
        let buffer = download::download_file_from_sources(&tracker, urls).await?;
        log::info!("Download completed, file size: {} bytes", buffer.len());
        let expected_digest = match kind {
            download::InstallKind::Dsh => {
                // 元数据已在安装任务开始前获取，确保下载地址与摘要来自同一 release。
                dsh_latest
                    .as_ref()
                    .and_then(|info| info.digest.clone())
                    .ok_or_else(|| {
                        "DSH_INTEGRITY_UNAVAILABLE: trusted release digest is required".to_string()
                    })?
            }
            download::InstallKind::Npm => config::NPM_SHA256.to_string(),
            download::InstallKind::Pnpm => config::PNPM_SHA256.to_string(),
            #[cfg(windows)]
            download::InstallKind::Git => config::get_mingit_sha256()?.to_string(),
            #[cfg(not(windows))]
            download::InstallKind::Git => {
                return Err(
                    "INSTALL_TASK_INVALID: Git task not supported on this platform".to_string(),
                );
            }
        };
        download::verify_sha256(&buffer, &expected_digest)?;
        log::info!("Download integrity verified for task {}", index + 1);
        tracker.end_phase();

        // 2. 解压
        tracker.start_phase("extract", &format!("Extracting {}", task.title()));
        let dest = task.get_install_path(app_handle);
        log::debug!("Installation path: {:?}", dest);
        download::ensure_extract(&tracker, name, buffer, dest.clone()).await?;
        if kind == download::InstallKind::Dsh {
            core_committed = true;
            config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(dest));
        }
        log::info!("Extraction completed");
        // 解压落盘即建立该依赖的路径映射（新用户 / 缺少内核的场景）。
        task.record_mapping(app_handle);
        tracker.end_phase();

        // 记录本次安装对应的 release tag 与 commit，供下次启动比对
        if kind == download::InstallKind::Dsh {
            dsh_updated = true;
            if let Some(info) = &dsh_latest {
                config::set_dsh_pkg_identity(app_handle, info.commit.clone(), info.tag.clone());
            }
        }
    }

    log::info!("All installation tasks completed");
    tracker.update(
        100.0,
        "Dependencies installed".into(),
        "All tasks completed".into(),
    );

    Ok(dsh_updated)
    }.await;

    let previous_core_runnable = download::Dsh.check_installed(app_handle);
    match result {
        Ok(updated) => {
            if !updated && had_running && !core_committed && !has_owned_process() {
                let snapshot = stopped_core.as_ref().expect("running core snapshot");
                return match restore_previous_service(
                    app_handle,
                    _transition,
                    snapshot,
                    previous_core_runnable,
                )
                .await
                {
                    Ok(()) => {
                        log::warn!(
                            "Installation made no changes after stopping the running service; restored the previous core"
                        );
                        Ok(false)
                    }
                    Err(restore_error) => Err(InstallFailure {
                        message: format!(
                            "installation made no changes but restoring the previous service failed: {restore_error}"
                        ),
                        committed: false,
                        service_was_running: true,
                        service_restored: false,
                        previous_core_runnable,
                    }),
                };
            }
            Ok(updated)
        }
        Err(error) => {
            if !core_committed && had_running && !has_owned_process() && previous_core_runnable {
                let snapshot = stopped_core.as_ref().expect("running core snapshot");
                return match restore_previous_service(
                    app_handle,
                    _transition,
                    snapshot,
                    previous_core_runnable,
                )
                .await
                {
                    Ok(()) => Err(InstallFailure {
                        message: error,
                        committed: false,
                        service_was_running: true,
                        service_restored: true,
                        previous_core_runnable: true,
                    }),
                    Err(restore_error) => Err(InstallFailure {
                        message: format!(
                            "{error}; restoring the previous service failed: {restore_error}"
                        ),
                        committed: false,
                        service_was_running: true,
                        service_restored: false,
                        previous_core_runnable: true,
                    }),
                };
            }
            Err(InstallFailure {
                message: error,
                committed: core_committed,
                service_was_running: had_running,
                service_restored: false,
                previous_core_runnable,
            })
        }
    }
}

async fn restore_previous_service(
    app_handle: &crate::AppHandle,
    transition: tokio::sync::OwnedMutexGuard<()>,
    snapshot: &RunningCoreSnapshot,
    previous_core_runnable: bool,
) -> Result<(), String> {
    if !previous_core_runnable {
        return Err("previous core is no longer runnable".to_string());
    }
    if !config::get_store_dat_setting(app_handle).installed {
        return Err("installed flag no longer marks the runtime ready".to_string());
    }
    if !snapshot.matches(app_handle) {
        return Err(
            "active core changed after the previous service was stopped; refusing to start a different core"
                .to_string(),
        );
    }
    super::instances::require_exclusive_profile()?;
    super::start_with_transition(app_handle.clone(), transition).await?;
    if !has_owned_process() {
        return Err("previous core service did not start".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn installation_holds_core_transition_before_checks_and_shared_file_changes() {
        let source = include_str!("install.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        let transition = source
            .find("let _transition = super::process::acquire_core_transition().await?;")
            .unwrap();
        for effect in [
            "super::instances::require_exclusive_profile()?",
            "if has_owned_process()",
            "download::ensure_extract",
        ] {
            assert!(
                transition < source.find(effect).unwrap(),
                "{effect} must be serialized with launch"
            );
        }
        assert!(!source.contains("drop(_transition)"));
    }
}
