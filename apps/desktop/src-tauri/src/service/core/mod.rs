mod install;
mod legacy;
mod local;
mod native;
mod runtime;
mod source;
mod version;

pub use install::{format_pending, install_dir, install_into, resolve_target as resolve_install_target};
pub(crate) use install::{
    active_is_managed_npm_directory, directory_core_delivery, directory_core_uses_pkg,
    directory_slot_ready, directory_versions_from_releases, install_into_with_registry,
    is_pkg_directory_slot, pkg_release_tag_for_version, recover_interrupted_pkg_commits,
    PkgInstallSite,
};
pub(crate) use legacy::is_directory_core;
pub use legacy::retire_directory_core;
pub(crate) use local::local_core_native_node_paths;
#[cfg(test)]
pub(crate) use local::write_test_native_binding;
pub use local::{local_core_package_dir, update_local_core};
pub(crate) use native::prepare_native_bridge;
pub(crate) use runtime::prepare_active_runtime;
#[allow(unused_imports)]
pub use source::{
    CoreSource, HarnessCore, active_core_dir, active_dsh_binary, active_source, active_version,
};
pub(crate) use source::{
    CoreRef, active_core_ref, app_core_meets_baseline, app_core_version,
    core_supports_bundled_plugins, ensure_app_core_supported, fallback_core_ref,
    installed_core_version, recorded_core_identity, running_npm_root, supported_core_series,
};
pub(crate) use version::switch_format_to;
pub use version::{download_version, install_version, list, remove_version, set_active};
// 目录链接实现（Windows 符号链接 → 无特权时的 junction 回退）供插件模块复用：
// pnpm 建链后回读失败时，桌面端自行落盘内置插件入口（见 plugin::internal::materialize）。
pub(crate) use runtime::create_directory_link;
