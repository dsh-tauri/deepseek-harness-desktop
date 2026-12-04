// ICU 78.2 / CLDR 48 (Electron 44.7.0) 不认识 Windows 2026-10 更新新增的
// 加拿大三省时区键，Chromium 会把它解析成 undefined，客户端随即拒绝发消息
// （issue #1632）。进程启动前用 TZ 指定 IANA 时区可绕开该映射；TZ 固定后
// 运行中再改系统时区需重启才生效。
// Manitoba 的固定偏移是 tzdata 2026d 的临时兜底：该版本尚未包含 2026e 的
// 永久 UTC-5 规则，America/Winnipeg 在冬季仍会回拨一小时。

#[cfg(any(windows, test))]
fn mapped_iana_time_zone(key: &str) -> Option<&'static str> {
    match key {
        "British Columbia Standard Time" => Some("America/Vancouver"),
        "Alberta Standard Time" => Some("America/Edmonton"),
        "Manitoba Standard Time" => Some("Etc/GMT+5"),
        _ => None,
    }
}

#[cfg(windows)]
pub(super) fn windows_time_zone_key() -> Option<String> {
    use windows_sys::Win32::System::Time::{
        DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation, TIME_ZONE_ID_INVALID,
    };
    let mut info: DYNAMIC_TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    let id = unsafe { GetDynamicTimeZoneInformation(&mut info) };
    if id == TIME_ZONE_ID_INVALID {
        return None;
    }
    let len = info
        .TimeZoneKeyName
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.TimeZoneKeyName.len());
    let key = String::from_utf16_lossy(&info.TimeZoneKeyName[..len]);
    (!key.is_empty()).then_some(key)
}

pub(crate) fn apply_process_time_zone() {
    #[cfg(windows)]
    {
        if std::env::var_os("TZ").is_some() {
            return;
        }
        let Some(key) = windows_time_zone_key() else {
            return;
        };
        let Some(zone) = mapped_iana_time_zone(&key) else {
            return;
        };
        unsafe {
            std::env::set_var("TZ", zone);
        }
        log::info!("SYSTEM_TIME_ZONE: mapped {key} to {zone}");
    }
}

#[cfg(test)]
mod tests {
    use super::mapped_iana_time_zone;

    #[test]
    fn maps_new_canadian_windows_zone_ids() {
        assert_eq!(
            mapped_iana_time_zone("British Columbia Standard Time"),
            Some("America/Vancouver")
        );
        assert_eq!(
            mapped_iana_time_zone("Alberta Standard Time"),
            Some("America/Edmonton")
        );
        assert_eq!(
            mapped_iana_time_zone("Manitoba Standard Time"),
            Some("Etc/GMT+5")
        );
    }

    #[test]
    fn leaves_zones_that_icu_already_maps_untouched() {
        for key in [
            "Pacific Standard Time",
            "Mountain Standard Time",
            "Central Standard Time",
            "China Standard Time",
            "America/Vancouver",
            "",
            "British Columbia Standard Time ",
        ] {
            assert_eq!(mapped_iana_time_zone(key), None, "{key}");
        }
    }
}

#[cfg(all(test, windows))]
mod runtime_tests {
    use super::mapped_iana_time_zone;
    use std::process::Command;

    #[test]
    fn mapped_zones_keep_the_bundled_runtime_on_the_windows_offset() {
        let Some(runtime) = crate::service::workflow::test_runtime_executable() else {
            return;
        };
        for (windows, zone, offset) in [
            ("British Columbia Standard Time", "America/Vancouver", 420),
            ("Alberta Standard Time", "America/Edmonton", 360),
            ("Manitoba Standard Time", "Etc/GMT+5", 300),
        ] {
            assert_eq!(mapped_iana_time_zone(windows), Some(zone));
            let probe = format!(
                "const assert = require('node:assert/strict');\n\
                 assert.equal(Intl.DateTimeFormat().resolvedOptions().timeZone, {zone});\n\
                 assert.equal(new Date('2026-12-01T12:00:00Z').getTimezoneOffset(), {offset});",
                zone = serde_json::json!(zone),
            );
            let output = Command::new(&runtime)
                .args(["-e", probe.as_str()])
                .env("ELECTRON_RUN_AS_NODE", "1")
                .env("TZ", zone)
                .env_remove("NODE_OPTIONS")
                .env_remove("NODE_PATH")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{windows}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
