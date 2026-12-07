//! macOS 原生窗口效果（透明窗形态 + `NSVisualEffectView` 材质）的可用性。
//!
//! issue #1711：Intel Mac + macOS 26 上透明窗一旦进入 behind-window 合成，WindowServer
//! 的帧翻转提交不再完成，整机被 watchdog 杀掉重启。这类机器只在首次启动时把「原生透明」
//! 关一次，之后用户自行打开不再干预；`DSH_MACOS_NATIVE_EFFECTS=1/0` 可强制覆盖机型判定
//! （只影响一次性关闭与设置页的风险提示，不阻止用户开透明）。

use std::sync::OnceLock;
use tauri_plugin_store::StoreExt;

const OVERRIDE_ENV: &str = "DSH_MACOS_NATIVE_EFFECTS";

pub(super) fn macos_native_effects_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        parse_override(std::env::var(OVERRIDE_ENV).ok().as_deref()).unwrap_or_else(|| !risky_host())
    })
}

/// 这台机器的窗口合成是否不适合承载透明窗与原生材质。
///
/// 其它平台没有这条合成路径，无论环境变量怎么设都不算风险机型，避免 macOS 专用开关
/// 改写 Windows / Linux 用户的透明设置。
pub(super) fn native_transparency_at_risk() -> bool {
    cfg!(target_os = "macos") && !macos_native_effects_enabled()
}

/// 风险机型上把「原生透明」关闭一次，此后用户自己再打开不再干预。
///
/// 迁移标记独立存在 store 里：`Setting` 会被前端整对象写回，把「已迁移」塞进设置字段
/// 会让用户显式开启的选择在每次启动时被重新关掉。写设置失败时不标记完成，下次启动重试。
pub(super) fn disable_native_transparency_once<R: tauri::Runtime>(app: &crate::AppHandle<R>) {
    let at_risk = native_transparency_at_risk();
    let migrated = migration_done(app);
    let transparency = crate::config::get_store_dat_setting(app).appearance.transparency;
    if !should_close_native_transparency(transparency, at_risk, migrated) {
        // 风险机型上「本来就没开」同样算处理完；正常机型不写这个标记。
        if at_risk && !migrated {
            mark_migration_done(app);
        }
        return;
    }
    match crate::config::try_update_store_dat_setting(app, |setting| {
        setting.appearance.transparency = false;
    }) {
        Ok(_) => {
            mark_migration_done(app);
            log::info!(
                "[window] native transparency disabled once: this Mac cannot composite a translucent window safely"
            );
        }
        Err(error) => log::warn!("[window] failed to disable native transparency: {error}"),
    }
}

fn should_close_native_transparency(transparency: bool, at_risk: bool, migrated: bool) -> bool {
    transparency && at_risk && !migrated
}

fn migration_done<R: tauri::Runtime>(app: &crate::AppHandle<R>) -> bool {
    app.store(crate::config::store_dat_file_name())
        .ok()
        .and_then(|store| store.get(crate::config::STORE_NATIVE_TRANSPARENCY_MIGRATION_KEY))
        .is_some_and(|value| value.as_bool() == Some(true))
}

fn mark_migration_done<R: tauri::Runtime>(app: &crate::AppHandle<R>) {
    let Ok(store) = app.store(crate::config::store_dat_file_name()) else {
        return;
    };
    store.set(
        crate::config::STORE_NATIVE_TRANSPARENCY_MIGRATION_KEY,
        serde_json::Value::Bool(true),
    );
    if let Err(error) = store.save() {
        log::warn!("[window] failed to save native transparency migration marker: {error}");
    }
}

fn risky_host() -> bool {
    let Some((cpu, product_version)) = host_identity() else {
        return false;
    };
    risky_compositor(&cpu, &product_version)
}

#[cfg(target_os = "macos")]
fn host_identity() -> Option<(String, String)> {
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "machdep.cpu.brand_string", "kern.osproductversion"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines().map(str::trim);
    let cpu = lines.next()?;
    let product_version = lines.next()?;
    (!cpu.is_empty() && !product_version.is_empty()).then(|| (cpu.to_owned(), product_version.to_owned()))
}

#[cfg(not(target_os = "macos"))]
fn host_identity() -> Option<(String, String)> {
    None
}

fn risky_compositor(cpu: &str, product_version: &str) -> bool {
    cpu.trim_start().starts_with("Intel")
        && macos_major(product_version).is_some_and(|major| major >= 26)
}

fn macos_major(product_version: &str) -> Option<u32> {
    product_version.trim().split('.').next()?.parse().ok()
}

fn parse_override(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{macos_major, parse_override, risky_compositor, should_close_native_transparency};

    /// 只在「风险机型 + 用户正开着 + 还没迁移过」时关一次；迁移后用户再开就永远不碰。
    #[test]
    fn native_transparency_is_closed_once_and_never_again() {
        assert!(should_close_native_transparency(true, true, false));
        assert!(!should_close_native_transparency(true, true, true));
        assert!(!should_close_native_transparency(false, true, false));
        assert!(!should_close_native_transparency(true, false, false));
    }

    /// macOS 专用的风险判定不得外溢到其它平台，否则一次环境变量就会改写用户的透明设置。
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn other_platforms_are_never_at_risk() {
        assert!(!super::native_transparency_at_risk());
    }

    /// 只有 Intel 机器 + macOS 26 起才算风险机型；Apple Silicon 与旧系统保持官方材质。
    #[test]
    fn only_intel_macs_on_gated_releases_are_at_risk() {
        for (cpu, product_version, expected) in [
            ("Intel(R) Core(TM) i7-1068NG7 CPU @ 2.30GHz", "26.7.3", true),
            ("Intel(R) Core(TM) i7-1068NG7 CPU @ 2.30GHz", "15.7.3", false),
            ("Apple M3 Pro", "26.7.3", false),
            ("Apple M3 Pro", "15.7", false),
        ] {
            assert_eq!(
                risky_compositor(cpu, product_version),
                expected,
                "{cpu} / {product_version}"
            );
        }
    }

    /// 读不到版本时不得武断判为风险机型，否则一次 sysctl 失败就会关掉用户的透明设置。
    #[test]
    fn unreadable_versions_are_not_treated_as_risky() {
        for product_version in ["", "beta", "v26"] {
            assert!(!risky_compositor("Intel(R) Core(TM) i7", product_version));
        }
    }

    /// 环境变量是唯一的硬开关：能覆盖到强制开，也要能强制关，噪声值当作未设置。
    #[test]
    fn override_only_accepts_the_documented_switch() {
        for value in ["1", "on", "true", " YES "] {
            assert_eq!(parse_override(Some(value)), Some(true), "{value}");
        }
        for value in ["0", "off", "false", "no"] {
            assert_eq!(parse_override(Some(value)), Some(false), "{value}");
        }
        for value in ["", "auto", "maybe"] {
            assert_eq!(parse_override(Some(value)), None, "{value}");
        }
        assert_eq!(parse_override(None), None);
    }

    #[test]
    fn product_version_major_parses_the_prefix() {
        assert_eq!(macos_major("26.7.3"), Some(26));
        assert_eq!(macos_major(" 15 "), Some(15));
        assert_eq!(macos_major(""), None);
        assert_eq!(macos_major("beta"), None);
    }
}
