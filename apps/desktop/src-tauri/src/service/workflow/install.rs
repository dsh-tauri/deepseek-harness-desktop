//! 运行时环境的启动期补齐：node / pnpm / Harness 核心（Windows 另加 Git）。
//!
//! 每个环境自己决定「已就绪就跳过、缺失或过期才安装」，本模块只负责按顺序驱动、
//! 汇总进度与收尾状态。

use crate::service::download::ProgressTracker;
use crate::service::environment::{self, Environment};

use super::process::{has_owned_process, stop, terminate_stale_harness_processes};

/// 补齐运行时环境，返回 Harness 核心是否真正落盘更新。
pub async fn install(
    app_handle: &crate::AppHandle,
    dsh_target: Option<&str>,
) -> Result<bool, String> {
    let _transition = super::process::acquire_core_transition().await?;
    super::instances::require_exclusive_profile()?;
    log::info!("Starting installation process");

    // 安装前先停止本应用持有的 Harness 服务：运行中的 node 进程会把原生模块 DLL
    // 加载进内存并锁住文件，覆盖安装必然失败（Windows os error 32）。
    if has_owned_process() {
        log::info!("Stopping running Harness service before installation");
        stop(app_handle.clone()).await?;
    }
    // 只停本应用持有的进程还不够：历史崩溃/强杀残留的孤儿 Harness 实例同样占着
    // 安装目录文件句柄。枚举与结束涉及 powershell/taskkill（同步阻塞），移出 Tokio 线程。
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
    let environments = environment::environments();
    let mut tracker = ProgressTracker::new(&window, environment::total_phases());
    log::info!("Environment list created, {} environments total", environments.len());

    let mut dsh_updated = false;
    for (index, environment) in environments.iter().enumerate() {
        log::debug!(
            "Ensuring environment {}/{}: {}",
            index + 1,
            environments.len(),
            environment.title()
        );
        let target = (environment.key() == crate::config::dependencies::DEP_DSH)
            .then_some(dsh_target)
            .flatten();
        let updated = environment.ensure(app_handle, target, &mut tracker).await?;
        if environment.key() == crate::config::dependencies::DEP_DSH {
            dsh_updated = updated;
            log::info!("Harness core updated: {updated}");
        }
    }

    log::info!("All environments completed");
    tracker.update(
        100.0,
        crate::config::i18n::t("install.done"),
        "All tasks completed".into(),
    );

    Ok(dsh_updated)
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
            "environment.ensure(",
        ] {
            assert!(
                transition < source.find(effect).unwrap(),
                "{effect} must be serialized with launch"
            );
        }
        assert!(!source.contains("drop(_transition)"));
    }
}
