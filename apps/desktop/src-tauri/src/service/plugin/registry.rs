//! 插件安装源的应用侧：读取桌面设置与 `.npmrc`，生成 pnpm 参数与 registry URL。

use std::ffi::OsString;

use crate::AppHandle;
use crate::config;
use crate::config::registry as config_registry;

/// 生效安装源：桌面设置 > profile `.npmrc` > 用户 `.npmrc` > 官方源。
pub(crate) fn effective(app_handle: &AppHandle) -> String {
    let setting = config::get_store_dat_setting(app_handle).plugin_registry;
    let profile = super::installed::profile_dir(app_handle);
    let profile_npmrc = std::fs::read_to_string(profile.join(".npmrc")).ok();
    let user_npmrc =
        config::user_home_dir().and_then(|home| std::fs::read_to_string(home.join(".npmrc")).ok());
    config_registry::resolve_registry(
        setting.as_deref(),
        profile_npmrc.as_deref(),
        user_npmrc.as_deref(),
    )
}

/// 显式设置的安装源；设置值已归一化，消费侧直接使用。
pub(crate) fn configured(app_handle: &AppHandle) -> Option<String> {
    config::get_store_dat_setting(app_handle)
        .plugin_registry
        .filter(|value| !value.trim().is_empty())
}

/// `pnpm remove` 用 `--config.registry=`，其余动作使用 `--registry=`。
pub(crate) fn pnpm_args(action: &str, registry: Option<&str>) -> Vec<OsString> {
    let Some(registry) = registry.filter(|value| !value.trim().is_empty()) else {
        return Vec::new();
    };
    let argument = if action == "remove" {
        format!("--config.registry={registry}")
    } else {
        format!("--registry={registry}")
    };
    vec![OsString::from(argument)]
}

/// 读取桌面设置后生成 pnpm 参数；未设置时返回空，沿用 pnpm 自身配置。
pub(crate) fn install_args(app_handle: &AppHandle, action: &str) -> Vec<OsString> {
    pnpm_args(action, configured(app_handle).as_deref())
}

/// 把 npm 包名编码为 registry 路径（`@scope/name` → `%40scope%2Fname`）。
pub(crate) fn encode_name(name: &str) -> String {
    name.replace('@', "%40").replace('/', "%2F")
}

pub(crate) fn document_url(base: &str, name: &str) -> String {
    format!("{}{}", with_trailing_slash(base), encode_name(name))
}

pub(crate) fn version_url(base: &str, name: &str, target: &str) -> String {
    format!(
        "{}{}/{}",
        with_trailing_slash(base),
        encode_name(name),
        target
    )
}

pub(crate) fn latest_url(base: &str, name: &str) -> String {
    version_url(base, name, "latest")
}

fn with_trailing_slash(base: &str) -> String {
    if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pnpm_args_use_the_flag_each_action_accepts() {
        assert_eq!(
            pnpm_args("add", Some("https://npm.corp.example/")),
            vec![OsString::from("--registry=https://npm.corp.example/")]
        );
        assert_eq!(
            pnpm_args("update", Some("https://npm.corp.example/")),
            vec![OsString::from("--registry=https://npm.corp.example/")]
        );
        assert_eq!(
            pnpm_args("install", Some("https://npm.corp.example/")),
            vec![OsString::from("--registry=https://npm.corp.example/")]
        );
        assert_eq!(
            pnpm_args("remove", Some("https://npm.corp.example/")),
            vec![OsString::from(
                "--config.registry=https://npm.corp.example/"
            )]
        );
        assert!(pnpm_args("add", None).is_empty());
        assert!(pnpm_args("add", Some("  ")).is_empty());
    }

    #[test]
    fn registry_urls_encode_scoped_names_and_tolerate_missing_trailing_slash() {
        assert_eq!(
            document_url("https://registry.npmjs.org", "@scope/name"),
            "https://registry.npmjs.org/%40scope%2Fname"
        );
        assert_eq!(
            version_url("https://registry.npmjs.org/", "@scope/name", "latest"),
            "https://registry.npmjs.org/%40scope%2Fname/latest"
        );
        assert_eq!(
            latest_url("http://npm.corp.example/repository/", "dshmarket"),
            "http://npm.corp.example/repository/dshmarket/latest"
        );
        assert_eq!(encode_name("dshmarket"), "dshmarket");
    }
}
