//! Harness 服务进程生命周期编排（workflow）。
//!
//! 模块划分：
//! - [`process`]：本应用持有的 Harness 根进程登记（PID + Windows 句柄成对）、
//!   启动守卫、停止/退出回收、进程树终止与按 dsh 安装路径清扫历史残留
//! - [`launch`]：start / restart / launch 编排（端口自愈、补丁挂点、
//!   Windows 隐藏控制台启动）
//! - [`sweep`]：孤儿 Harness 清扫（`.harness.pid` + 端口/PID 双重确认）与
//!   Windows RedirectionGuard(448) 逃逸重拉
//! - [`daemon`]：Linux 下 Harness 独立会话与启动认领（脱离桌面壳 stdio 生命周期）
//! - [`install`]：安装环境（Harness 发行版 + pnpm + npm CLI + MinGit）
//! - [`health`]：健康检查（Rust 代理，避免 WebView CORS 问题）
//! - [`status`] / [`utils`] / [`win_inspector`] / [`win_spawn`]：既有子模块

pub mod instances;
pub mod status;
pub mod utils;
pub(crate) mod win_inspector;
#[cfg(windows)]
pub(crate) mod win_spawn;

pub(crate) mod auth;
mod diagnostics;
mod daemon;
mod health;
mod heap;
mod install;
mod launch;
mod process;
mod runtime;
mod sweep;

pub use health::{proxy_health_check, recheck_ownership, HealthCheck};
pub use diagnostics::{startup_diagnostics, StartupDiagnostics};
pub(crate) use heap::{heap_limit_info, HeapLimitInfo};
pub use install::install;
pub(crate) use install::{dsh_task_outdated, InstallFailure};
pub use launch::{launch, restart, start};
pub(crate) use launch::start_with_transition;
pub(crate) use launch::escape_inherited_redirection_guard;
pub(crate) use runtime::{electron_executable, node_command, runtime_heap_cap};
#[cfg(test)]
pub(crate) use runtime::test_runtime_executable;
pub use process::{
    acquire_core_transition, core_dir_holders, has_owned_process, owned_process_pid, stop, stop_for_installer,
    stop_on_exit, terminate_stale_harness_processes,
};
pub use sweep::sweep_orphan_harness;
pub(crate) use daemon::{should_stop_on_exit, should_stop_on_window_destroyed};

/// 当前进程是否继承了 Windows RedirectionGuard 强制执行策略（非 Windows 恒为 false）。
pub(crate) fn redirection_trust_enforced() -> bool {
    #[cfg(windows)]
    {
        sweep::redirection_trust_enforced()
    }
    #[cfg(not(windows))]
    {
        false
    }
}
