//! 命令行集成：安装后在用户 PATH 中注册 `dsh` / `pnpm` 命令。
//!
//! `dsh` 与捆绑的 `pnpm` 都是 Node 脚本（`lib/bin.js` / `bin/pnpm.cjs`），并非原生
//! 可执行文件，因此生成包装脚本（shim）并注册到用户 PATH：
//!
//! - Windows：`%LOCALAPPDATA%\deepseek-harness\bin\dsh.cmd` / `dsh.ps1` 与
//!   `pnpm.cmd` / `pnpm.ps1`，通过 `HKCU\Environment\Path` 注册并广播
//!   `WM_SETTINGCHANGE`；
//! - macOS/Linux：`~/.local/bin/dsh` 与 `~/.local/bin/pnpm`，必要时向
//!   `~/.zshrc` / `~/.bashrc` 幂等更新 PATH 导出块（只动自身标记块、保留
//!   用户其余配置；写入前备份临时文件 + rename，失败自动回滚）。
//!
//! shim 的运行时固定为随包 Electron（Node 模式）：桌面端自己的子进程通过 `DSH_NODE`
//! 注入同一个二进制。只有 `node` 启动器在没有 `DSH_NODE` 时转发 PATH 上用户自己的
//! node（排除本 shim 目录），避免把用户终端与其它应用的 `node` 抢成随包 Electron
//! （issue #1486）；`pnpm` shim 还额外优先转发用户自己安装的 pnpm。
//! shim 不重定向 stdin/stdout、不修改工作目录，保证交互式命令可用，
//! 并透传全部参数与退出码。
//!
//! 模块划分（参考 `service/download/`）：
//! - [`shim`]：shim 脚本内容生成与落盘
//! - [`path`]：bin 目录定位、PATH 注册（注册表 / shell rc）、用户 pnpm 探测
//! - [`core`]：对外接口（状态 / 启用 / 清理）

mod core;
pub mod ownership;
mod path;
mod shim;

pub use core::{
    cleanup_persistent_path, ensure_shims, get_status, ownership_status, sync_from_settings,
    CliLinkStatus,
};
pub(crate) use core::{
    ensure_internal_pnpm_shims, ensure_locked, remove_locked, revoke_locked,
    sync_from_settings_locked, with_cli_sync,
};
// 数据目录（issue #871）在 Unix 上复用同一套「标记块 + 备份写回」原语，
// 免得再抄一份 rc 文件读写的实现。
#[cfg(windows)]
pub(crate) use path::find_user_pnpm_executable;
#[cfg(windows)]
pub(crate) use path::{
    delete_user_env, expand_env, notify_environment_change, read_user_env, write_user_env,
};
pub use path::get_bin_dir;
#[cfg(windows)]
pub(crate) use path::find_user_node;
pub(crate) use path::{find_user_pnpm, pnpm_env_value};
#[cfg(unix)]
pub(crate) use path::{strip_rc_block, upsert_rc_block, write_rc_with_backup};
pub use shim::is_generated_shim;
pub(crate) use shim::trusted_public_pnpm_shim_dir;
