//! 预打包核心的多版本管理：列出、切换、安装、卸载。
//!
//! 磁盘布局：激活版本固定为 `dependencies/dsh`（既有代码全部依赖该路径），
//! 历史版本存放在 `dependencies/<version>` 槽位，切换/卸载依赖既有版本行。本地
//! 核心的探测见 [`super::local`]，来源判定与活动入口见 [`super::source`]。
//!
//! 随包资源构建（离线包）不适用上面的目录互换：随包内核必须留在安装目录里
//! （`$Resources/dsh`，见 [`config::dependencies::bundled_core_dir`]），它在面板里
//! 作为固定置顶的「本地」行存在，切换只是把 `dsh` 依赖根指向目标槽位或指回随包内核。

use crate::AppHandle;
use crate::config;
use crate::service::environment::{self, EnvTracker};
use crate::service::{download, fs_guard, workflow};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::local::{find_user_dsh_bin, local_core};
use super::source::{
    CoreSource, HarnessCore, active_is_bundled, active_source, ensure_app_core_supported,
};

/// 随包内核的行 id：面板据此置顶并标记「本地」，[`set_active`] 据此切回随包内核。
const BUNDLED_CORE_ID: &str = "app-bundled";

/// `dependencies` 目录（核心槽位与激活目录 `dsh` 的共同父级）。
fn dependencies_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> PathBuf {
    config::dependencies::deps_root(app_handle)
}

/// 槽位是否可用：入口存在即为已安装（核心是普通目录树）。
fn installed_slot<R: tauri::Runtime>(dir: &Path, app: &AppHandle<R>) -> bool {
    config::core_entry_exists(&config::dsh_binary_at(dir, app))
}

/// 定位已安装的槽位：`dependencies/<slot>` 存在时返回该目录。
fn existing_slot_dir<R: tauri::Runtime>(app_handle: &AppHandle<R>, slot: &str) -> Option<PathBuf> {
    let deps = dependencies_dir(app_handle);
    let path = safe_slot_path(&deps, slot).ok()?;
    path.is_dir().then_some(path)
}

/// 构造槽位路径，并拒绝越出 dependencies 根目录的既有路径或符号链接。
fn safe_slot_path(deps: &Path, slot: &str) -> Result<PathBuf, String> {
    fs_guard::validate_id(slot)?;
    let path = deps.join(slot);
    if path.exists() {
        fs_guard::ensure_within(&path, deps)?;
    }
    Ok(path)
}

/// 读取发行版目录 `package.json` 中 `@deepseek-ai/dsh` 依赖版本。
fn read_manifest_dsh_version(dir: &Path) -> Option<String> {
    config::dsh_version_at(&config::manifest_in(dir))
}

/// 核心列表：本地核心 + npm 上的各发行版本（按版本去重）。
///
/// 版本行数据源为 npm registry：预览版（预发布段含 preview/beta/alpha/canary/next）
/// 照常列出供手动安装，仅带「预览版」标记、不参与更新提示。拉取失败（离线/限流）
/// 时降级为磁盘扫描，只列出本地、激活与已安装的历史版本。
pub async fn list(app_handle: &AppHandle) -> Vec<HarnessCore> {
    match download::npm::fetch_versions(app_handle).await {
        Ok(versions) => rows_with_catalog(app_handle, versions, true),
        Err(error) => {
            log::warn!(
                "Failed to fetch dsh versions from npm ({}), falling back to disk scan",
                error
            );
            rows_with_catalog(app_handle, Vec::new(), false)
        }
    }
}

/// 只用本地信息（激活记录 + 磁盘槽位）构造核心列表，不联网。
fn list_local(app_handle: &AppHandle) -> Vec<HarnessCore> {
    rows_with_catalog(app_handle, Vec::new(), false)
}

/// 按给定版本清单构造核心列表（`versions` 为空即离线/本地视图）。
fn rows_with_catalog(
    app_handle: &AppHandle,
    versions: Vec<String>,
    remote_catalog_available: bool,
) -> Vec<HarnessCore> {
    let source = active_source(app_handle);
    let local = local_core(app_handle);
    let local_bin = local
        .as_ref()
        .map(|core| core.bin.to_string_lossy().into_owned())
        .or_else(|| find_user_dsh_bin(app_handle).map(|bin| bin.to_string_lossy().into_owned()));

    let mut rows: Vec<HarnessCore> = vec![HarnessCore {
        id: "local".to_string(),
        source: CoreSource::Local,
        version: local
            .as_ref()
            .map(|core| core.version.clone())
            .unwrap_or_default(),
        path: local_bin.clone().unwrap_or_default(),
        dir: local
            .as_ref()
            .map(|core| core.package_dir.to_string_lossy().into_owned())
            .unwrap_or_default(),
        present: local.is_some(),
        active: source == CoreSource::Local,
        removable: false,
        preview: false,
        orphaned: false,
        bundled: false,
        error: None,
    }];

    // 随包资源构建（离线包）：随包内核独立成一行并置顶（`app-bundled`），用户仍可安装
    // 其它版本（槽位在 AppData）并切换，也可以切回它。
    let bundled_dir = config::dependencies::bundled_core_dir(app_handle);
    let bundled_active = active_is_bundled(app_handle);
    if let Some(dir) = &bundled_dir {
        let version = read_manifest_dsh_version(dir).unwrap_or_default();
        let dir_str = dir.to_string_lossy().into_owned();
        rows.insert(
            0,
            HarnessCore {
                id: BUNDLED_CORE_ID.to_string(),
                source: CoreSource::App,
                version,
                path: dir_str.clone(),
                dir: dir_str,
                present: config::core_entry_exists(&config::dsh_binary_at(dir, app_handle)),
                active: bundled_active,
                removable: false,
                preview: false,
                orphaned: false,
                bundled: true,
                error: None,
            },
        );
    }

    // 激活的预打包信息：记录版本（可空，旧安装无记录）+ 安装目录状态
    let active_record = config::get_dsh_core_version(app_handle);
    let active_dir = config::get_dsh_install_path(app_handle);
    let active_present = config::core_entry_exists(&config::get_dsh_binary_path(app_handle));
    let manifest_version = config::get_dsh_version(app_handle).or_else(|| {
        (source == CoreSource::App && active_present)
            .then(|| read_manifest_dsh_version(&active_dir))
            .flatten()
    });
    // 就地安装的激活副本（`dependencies/dsh`）的版本身份只认 store 记录：记录与清单
    // 不一致说明记录停在上一次安装，任何版本行都不能认领这份目录（issue #790）。
    let installed_release = (!bundled_active && active_present)
        .then(|| trusted_release_version(active_record.as_deref(), manifest_version.as_deref()))
        .flatten();

    // 版本行：npm registry（最新在前）按版本去重后逐行呈现
    let mut active_rendered = false;
    for version in &versions {
        let in_place = installed_release.as_deref() == Some(version.as_str());
        let is_active = in_place && source == CoreSource::App;
        if in_place {
            active_rendered = true;
        }
        let slot = existing_slot_dir(app_handle, version).filter(|dir| installed_slot(dir, app_handle));
        let removable = !in_place && slot.is_some();
        let (present, path, dir) = if in_place {
            let active = active_dir.to_string_lossy().into_owned();
            (active_present, active.clone(), active)
        } else if let Some(slot) = slot {
            let slot = slot.to_string_lossy().into_owned();
            (true, slot.clone(), slot)
        } else {
            (false, String::new(), String::new())
        };
        rows.push(HarnessCore {
            id: format!("app-{version}"),
            source: CoreSource::App,
            version: version.clone(),
            path,
            dir,
            present,
            active: is_active,
            removable,
            preview: download::npm::is_preview_version(version),
            orphaned: false,
            bundled: false,
            error: None,
        });
    }

    // 激活副本没能对上任何版本行（离线/版本已下架/记录与清单不一致）：补一行没有
    // 版本身份的旧激活行，按清单引擎版本如实呈现为「已安装」。它没有槽位目录，
    // 因此不提供卸载（issue #790）。
    if !active_rendered && active_present && !bundled_active {
        rows.push(HarnessCore {
            id: "app".to_string(),
            source: CoreSource::App,
            version: manifest_version.clone().unwrap_or_default(),
            path: active_dir.to_string_lossy().into_owned(),
            dir: active_dir.to_string_lossy().into_owned(),
            present: true,
            active: source == CoreSource::App,
            removable: false,
            orphaned: false,
            bundled: false,
            preview: manifest_version
                .as_deref()
                .is_some_and(download::npm::is_preview_version),
            error: None,
        });
    }

    // 磁盘扫描：目录清单拉取失败/版本已下架/旧 pkg 槽位（`dsh-<tag>`）时，把已安装
    // 但不在清单里的槽位补进列表，按版本去重。
    let mut seen_versions: HashSet<String> = versions.iter().cloned().collect();
    let mut seen_slots: HashSet<String> = versions.iter().cloned().collect();
    if !bundled_active && let Some(version) = &installed_release {
        seen_versions.insert(version.clone());
    }
    if let Ok(entries) = std::fs::read_dir(dependencies_dir(app_handle)) {
        for entry in entries.flatten() {
            let slot = entry.file_name().to_string_lossy().into_owned();
            if slot == "dsh" || !entry.path().is_dir() {
                continue;
            }
            if safe_slot_path(&dependencies_dir(app_handle), &slot).is_err() || !seen_slots.insert(slot.clone()) {
                continue;
            }
            let version = read_manifest_dsh_version(&entry.path()).unwrap_or_default();
            if version.is_empty() {
                continue;
            }
            let present = installed_slot(&entry.path(), app_handle);
            let orphaned = remote_catalog_available && !seen_versions.contains(&version);
            if !orphaned && !seen_versions.insert(version.clone()) {
                continue;
            }
            let dir = entry.path().to_string_lossy().into_owned();
            rows.push(HarnessCore {
                id: format!("app-{slot}"),
                source: CoreSource::App,
                version: version.clone(),
                path: dir.clone(),
                dir,
                present,
                active: false,
                removable: true,
                preview: download::npm::is_preview_version(&version),
                orphaned,
                bundled: false,
                error: None,
            });
        }
    }

    rows
}

/// 就地安装的激活副本的版本身份：只认 store 记录，且记录必须与清单里的引擎版本一致。
fn trusted_release_version(recorded: Option<&str>, manifest_version: Option<&str>) -> Option<String> {
    let recorded = recorded?;
    (Some(recorded) == manifest_version).then(|| recorded.to_string())
}

/// 停止并清扫旧核心进程，确保核心来源变更时不会继续使用旧入口。
async fn stop_harness_for_core_switch(app_handle: &AppHandle) -> Result<(), String> {
    workflow::instances::require_exclusive_profile()?;
    if workflow::has_owned_process() {
        workflow::stop(app_handle.clone()).await?;
    }
    let handle = app_handle.clone();
    let profile = crate::service::profile::active_profile(app_handle);
    tauri::async_runtime::spawn_blocking(move || {
        workflow::instances::scope_sync(profile, || {
            workflow::terminate_stale_harness_processes(&handle)
        })
    })
    .await
    .map_err(|e| format!("CORE_SWITCH_STOP_FAILED: {e}"))??;
    Ok(())
}

/// 切换活动核心（持久化 + 预打包版本目录互换；服务重启由前端负责）。
///
/// `id` 取值：`local` | `app`（无版本记录的旧激活行）| `app-bundled`（随包内核）| `app-<slot>`。
pub async fn set_active(app_handle: &AppHandle, id: &str) -> Result<HarnessCore, String> {
    let transition_guard = if id == "app" || id == BUNDLED_CORE_ID || id == "local" {
        Some(workflow::acquire_core_transition().await?)
    } else {
        None
    };
    if id == "local" {
        let Some(core) = local_core(app_handle) else {
            return Err("CORE_LOCAL_NOT_FOUND: no local core detected".to_string());
        };
        // 低于最低支持版本的本地核心无法加载随包插件（issue #596）。
        let baseline = config::manifest::minimum_dsh_version(app_handle);
        if !super::source::core_supports_bundled_plugins(&core.version, baseline.as_deref()) {
            return Err(format!(
                "CORE_LOCAL_UNSUPPORTED: local dsh {} is outside the supported 0.2 series; install a supported version with npm or select a managed core in Settings > Core",
                core.version,
            ));
        }
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::Local.as_str().to_string());
        });
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, None);
    } else if id == BUNDLED_CORE_ID {
        // 切回随包内核：它始终在安装目录里，只需把 dsh 依赖根指回去。
        let Some(bundled) = config::dependencies::bundled_core_dir(app_handle) else {
            return Err("CORE_BUNDLED_NOT_FOUND: this install ships no bundled core".to_string());
        };
        if !config::core_entry_exists(&config::dsh_binary_at(&bundled, app_handle)) {
            return Err("CORE_BUNDLED_NOT_FOUND: bundled core files are missing".to_string());
        }
        ensure_app_core_supported(
            &bundled,
            None,
            config::manifest::minimum_dsh_version(app_handle).as_deref(),
        )?;
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
            setting.dsh_core_version = None;
        });
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(bundled));
    } else if id == "app" {
        ensure_app_core_supported(
            &config::get_dsh_install_path(app_handle),
            None,
            config::manifest::minimum_dsh_version(app_handle).as_deref(),
        )?;
        if !config::core_entry_exists(&config::get_dsh_binary_path(app_handle)) {
            return Err("CORE_APP_NOT_FOUND: managed core is not installed".to_string());
        }
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
        });
        config::dependencies::record(
            app_handle,
            config::dependencies::DEP_DSH,
            Some(config::get_dsh_install_path(app_handle)),
        );
    } else if let Some(slot) = id.strip_prefix("app-") {
        switch_app_version(app_handle, slot).await?;
    } else {
        return Err(format!("CORE_INVALID_ID: {id}"));
    }
    drop(transition_guard);

    // 回包只用本地列表构造，不再调用联网的 `list()`：核心切换是本地操作。
    list_local(app_handle)
        .into_iter()
        .find(|core| core.active)
        .ok_or_else(|| "CORE_NOT_FOUND: active core disappeared after switch".to_string())
}

async fn rename_active_with_resweep(
    app_handle: &AppHandle,
    active_dir: &Path,
    backup_dir: &Path,
) -> Result<(), std::io::Error> {
    const SWEEP_ROUNDS: u32 = 2;
    for round in 1..=SWEEP_ROUNDS {
        let Err(error) = std::fs::rename(active_dir, backup_dir) else {
            return Ok(());
        };
        log::warn!("core dir locked (round {round}/{SWEEP_ROUNDS}), sweeping again: {error}");
        let handle = app_handle.clone();
        let profile = crate::service::profile::active_profile(app_handle);
        tauri::async_runtime::spawn_blocking(move || {
            workflow::instances::scope_sync(profile, || {
                workflow::terminate_stale_harness_processes(&handle)
            })
        })
        .await
        .map_err(std::io::Error::other)?
        .map_err(std::io::Error::other)?;
    }
    download::rename_with_retry(active_dir, backup_dir).await
}

async fn switch_app_version(app_handle: &AppHandle, slot: &str) -> Result<(), String> {
    let _transition_guard = workflow::acquire_core_transition().await?;
    workflow::instances::require_exclusive_profile()?;
    let deps = dependencies_dir(app_handle);
    let active_dir = deps.join("dsh");
    fs_guard::validate_id(slot)?;
    let recorded = config::get_dsh_core_version(app_handle);
    let target_dir = existing_slot_dir(app_handle, slot)
        .ok_or_else(|| format!("CORE_VERSION_NOT_DOWNLOADED: {slot}"))?;
    let target_version = read_manifest_dsh_version(&target_dir).unwrap_or_else(|| slot.to_string());
    if recorded.as_deref() == Some(target_version.as_str())
        && config::core_entry_exists(&config::get_dsh_binary_path(app_handle))
    {
        // 激活目录已是目标版本 → 仅切来源标记（如 local → app 同版本）
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
        });
        return Ok(());
    }
    if !installed_slot(&target_dir, app_handle) {
        return Err(format!("CORE_VERSION_NOT_DOWNLOADED: {slot}"));
    }
    ensure_app_core_supported(
        &target_dir,
        Some(&target_version),
        config::manifest::minimum_dsh_version(app_handle).as_deref(),
    )?;

    // 随包资源构建：随包内核必须留在安装目录（`$Resources/dsh`，Windows 是安装器解压
    // 出来的 `<安装目录>/dependencies/dsh`），不能互换——改为把 `dsh` 依赖根指向槽位
    // 本身（切回随包内核见 `set_active` 的 bundled 分支）。
    if config::dependencies::bundled_core_dir(app_handle).is_some() {
        stop_harness_for_core_switch(app_handle).await?;
        config::update_store_dat_setting(app_handle, |setting| {
            setting.active_core = Some(CoreSource::App.as_str().to_string());
            setting.dsh_core_version = Some(target_version.clone());
        });
        config::dependencies::record(app_handle, config::dependencies::DEP_DSH, Some(target_dir));
        return Ok(());
    }

    if workflow::has_owned_process() {
        workflow::stop(app_handle.clone()).await.map_err(|error| {
            format!(
                "CORE_SWITCH_STOP_FAILED: failed to stop harness before core switch at {}: {error}",
                active_dir.display()
            )
        })?;
    }
    {
        let handle = app_handle.clone();
        let profile = crate::service::profile::active_profile(app_handle);
        tauri::async_runtime::spawn_blocking(move || {
            workflow::instances::scope_sync(profile, || {
                workflow::terminate_stale_harness_processes(&handle)
            })
        })
        .await
        .map_err(|error| format!("CORE_SWITCH_STOP_FAILED: {error}"))??;
    }

    // 1. 当前激活目录让出激活位：改名为自己的版本槽位（旧备份先移到临时位置）
    let backup_slot = recorded.clone().unwrap_or_else(|| {
        config::get_dsh_version(app_handle).unwrap_or_else(|| "unknown".to_string())
    });
    let backup_dir = safe_slot_path(&deps, &backup_slot)?;

    let holding = deps.join(format!(".backup-holding-{}", std::process::id()));
    let stale_backup = deps.join(format!(".backup-stale-{}", std::process::id()));

    if backup_dir.exists() {
        download::rename_with_retry(&backup_dir, &holding)
            .await
            .map_err(|error| {
                format!(
                    "CORE_SWITCH_FAILED: {} -> {}: {error}",
                    backup_dir.display(),
                    holding.display()
                )
            })?;
    }

    if active_dir.exists()
        && let Err(error) = rename_active_with_resweep(app_handle, &active_dir, &backup_dir).await
    {
        if holding.exists() {
            let _ = download::rename_with_retry(&holding, &backup_dir).await;
        }
        let holders = workflow::core_dir_holders(&active_dir);
        log::error!("CORE_SWITCH_HOLDERS: {holders:?}");
        let holders = if holders.is_empty() {
            "no holders detected (diagnostic may be incomplete)".to_string()
        } else {
            holders.join("; ")
        };
        return Err(format!(
            "CORE_SWITCH_FAILED: {} -> {}: {error} (holders: {holders})",
            active_dir.display(),
            backup_dir.display()
        ));
    }

    if let Err(error) = download::rename_with_retry(&target_dir, &active_dir).await {
        let rollback1 = download::rename_with_retry(&backup_dir, &active_dir).await;
        let rollback2 = if holding.exists() {
            download::rename_with_retry(&holding, &backup_dir).await
        } else {
            Ok::<(), std::io::Error>(())
        };
        return Err(format!(
            "CORE_SWITCH_FAILED: {} -> {}: {error} (rollback active: {}, rollback backup: {})",
            target_dir.display(),
            active_dir.display(),
            rollback1.is_ok(),
            rollback2.is_ok()
        ));
    }

    if holding.exists() && !download::remove_dir_with_retry(&holding).await {
        log::warn!(
            "CORE_SWITCH_WARNING: failed to remove stale backup {} after successful switch",
            holding.display()
        );
        if let Err(error) = download::rename_with_retry(&holding, &stale_backup).await {
            log::warn!(
                "CORE_SWITCH_WARNING: failed to rename stale backup to {}: {error}",
                stale_backup.display()
            );
        }
    }

    config::update_store_dat_setting(app_handle, |setting| {
        setting.active_core = Some(CoreSource::App.as_str().to_string());
        setting.dsh_core_version = Some(target_version);
    });
    record_managed_core(app_handle);
    Ok(())
}

/// 把 `dsh` 映射写回托管根（预打包核心的激活目录）。
fn record_managed_core(app_handle: &AppHandle) {
    config::dependencies::record(
        app_handle,
        config::dependencies::DEP_DSH,
        Some(dependencies_dir(app_handle).join("dsh")),
    );
}

/// 用 pnpm 安装指定版本到历史槽位 `dependencies/<version>`（不激活，切换由
/// `set_active` 完成）。幂等：已安装时直接返回该版本行。
pub async fn install_version(app_handle: &AppHandle, version: &str) -> Result<HarnessCore, String> {
    fs_guard::validate_id(version)?;
    let dest = safe_slot_path(&dependencies_dir(app_handle), version)?;
    if installed_slot(&dest, app_handle) {
        return Ok(row_for_slot(app_handle, version, &dest));
    }
    let window = crate::utils::operation_window(app_handle)
        .ok_or("WINDOW_NOT_FOUND: current profile window missing")?;
    let mut tracker: EnvTracker<'_> = download::ProgressTracker::new(&window, 1);
    environment::install_core_into(app_handle, &dest, version, &mut tracker).await?;
    log::info!("Installed dsh core {version} to {}", dest.display());
    Ok(row_for_slot(app_handle, version, &dest))
}

/// 卸载已安装的历史版本（激活中的版本不可卸载）。
///
/// 删除**不会**先停服务：绝大多数卸载针对的是没在跑的已安装版本，其目录没有被任何
/// 进程持有；无条件停服会连带中断用户当前正在使用的核心会话。只有直接删除因句柄
/// 锁定失败时才走「停服务 → 重试」的慢路径。
pub async fn remove_version(app_handle: &AppHandle, id: &str) -> Result<(), String> {
    if id == BUNDLED_CORE_ID {
        return Err(
            "CORE_BUNDLED_PROTECTED: the bundled core ships with the app and cannot be removed"
                .to_string(),
        );
    }
    let Some(slot) = id.strip_prefix("app-") else {
        return Err(format!("CORE_INVALID_ID: {id}"));
    };
    fs_guard::validate_id(slot)?;
    let recorded = config::get_dsh_core_version(app_handle);
    let dir = existing_slot_dir(app_handle, slot)
        .ok_or_else(|| format!("CORE_VERSION_NOT_FOUND: {slot}"))?;
    let version = read_manifest_dsh_version(&dir).unwrap_or_else(|| slot.to_string());
    if recorded.as_deref() == Some(version.as_str()) && active_source(app_handle) == CoreSource::App {
        return Err(format!(
            "CORE_ACTIVE_VERSION: cannot remove in-use version {version}"
        ));
    }

    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {
            log::info!("Removed dsh core slot {slot} at {}", dir.display());
            return Ok(());
        }
        Err(error) => {
            log::warn!("dsh core slot {slot} is locked ({error}); stopping the service before retry");
        }
    }

    if workflow::has_owned_process()
        && let Err(error) = workflow::stop(app_handle.clone()).await
    {
        log::warn!("failed to stop harness before core removal: {error}");
    }
    if !download::remove_dir_with_retry(&dir).await {
        return Err(format!("CORE_REMOVE_FAILED: cannot remove {}", dir.display()));
    }
    log::info!("Removed dsh core slot {slot} after stopping the service");
    Ok(())
}

/// 构造某个已安装槽位的核心行（安装完成/已存在时返回）。
fn row_for_slot(app_handle: &AppHandle, slot: &str, dir: &Path) -> HarnessCore {
    let version = read_manifest_dsh_version(dir).unwrap_or_else(|| slot.to_string());
    let active = config::get_dsh_core_version(app_handle).as_deref() == Some(version.as_str())
        && active_source(app_handle) == CoreSource::App;
    let dir_str = dir.to_string_lossy().into_owned();
    HarnessCore {
        id: format!("app-{slot}"),
        source: CoreSource::App,
        version: version.clone(),
        path: dir_str.clone(),
        dir: dir_str,
        present: true,
        active,
        removable: true,
        preview: download::npm::is_preview_version(&version),
        orphaned: false,
        bundled: false,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_paths_cannot_escape_the_dependency_root() {
        let root = tempfile::tempdir().unwrap();
        let deps = root.path().join("dependencies");
        std::fs::create_dir_all(&deps).unwrap();
        assert!(safe_slot_path(&deps, "0.2.2-rc.5").is_ok());
        for slot in ["..", "../escape", "a/b", "a\\b", ""] {
            assert!(safe_slot_path(&deps, slot).is_err(), "{slot} must be rejected");
        }
    }

    #[test]
    fn slot_symlink_outside_the_root_is_rejected() {
        let root = tempfile::tempdir().unwrap();
        let deps = root.path().join("dependencies");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(&deps).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let link = deps.join("0.2.3");
        if crate::service::core::runtime::create_directory_link(&outside, &link).is_err() {
            return;
        }
        assert!(safe_slot_path(&deps, "0.2.3").is_err());
    }

    #[test]
    fn trusted_release_version_requires_record_and_manifest_to_agree() {
        assert_eq!(
            trusted_release_version(Some("0.2.2-rc.5"), Some("0.2.2-rc.5")).as_deref(),
            Some("0.2.2-rc.5")
        );
        assert_eq!(trusted_release_version(Some("0.2.2-rc.5"), Some("0.2.3")), None);
        assert_eq!(trusted_release_version(None, Some("0.2.2-rc.5")), None);
        assert_eq!(trusted_release_version(Some("0.2.2-rc.5"), None), None);
    }
}