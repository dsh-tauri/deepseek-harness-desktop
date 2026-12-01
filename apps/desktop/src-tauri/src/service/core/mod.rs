mod guard;
mod local;
mod runtime;
mod source;
mod version;

pub use local::{local_core_package_dir, update_local_core};
pub(crate) use guard::prepare_linux_guard;
pub(crate) use runtime::prepare_active_runtime;
#[allow(unused_imports)]
pub use source::{
    CoreSource, HarnessCore, active_core_dir, active_dsh_binary, active_source, active_version,
};
pub(crate) use source::{
    app_core_meets_baseline, app_core_version, ensure_app_core_supported,
};
pub use version::{install_version, list, remove_version, set_active};
// 目录链接实现（Windows 符号链接 → 无特权时的 junction 回退）供插件模块复用：
// pnpm 建链后回读失败时，桌面端自行落盘内置插件入口（见 plugin::internal::materialize）。
pub(crate) use runtime::create_directory_link;
