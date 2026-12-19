use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::config;

use super::process::{
    HARNESS_PROCESS_EXITED_EVENT, OwnedProcess, on_owned_process_exit_at, owned_process_pid,
};
use super::status;

/// Linux 上 Harness 脱离桌面壳独立存活：独立会话、stdio 落盘，壳退出不回收，
/// 下一次启动按标记认领仍在运行的实例，避免图形栈抖动打断正在执行的会话。
pub(crate) fn isolated_harness_enabled() -> bool {
    cfg!(target_os = "linux")
}

/// 读回持久化标记里的 `pid / port / 可选 launch URL`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HarnessMarker {
    pub(super) pid: u32,
    pub(super) port: u16,
    pub(super) launch_url: Option<String>,
}

pub(super) fn parse_marker(text: &str) -> Option<HarnessMarker> {
    let mut lines = text.lines();
    let pid = lines
        .next()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|pid| *pid != 0)?;
    let port = lines
        .next()?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)?;
    let launch_url = lines
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned);
    Some(HarnessMarker {
        pid,
        port,
        launch_url,
    })
}

pub(super) fn format_marker(marker: &HarnessMarker) -> String {
    match marker.launch_url.as_deref() {
        Some(url) if !url.is_empty() => format!("{}\n{}\n{}\n", marker.pid, marker.port, url),
        _ => format!("{}\n{}\n", marker.pid, marker.port),
    }
}

pub(super) fn read_marker(path: &Path) -> Option<HarnessMarker> {
    parse_marker(&fs::read_to_string(path).ok()?)
}

pub(super) fn write_marker(path: &Path, marker: &HarnessMarker) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp_name = format!(
        ".{}.tmp-{}-{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("harness-marker"),
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    );
    let temp = path.with_file_name(temp_name);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = (|| -> io::Result<()> {
        let mut file = options.open(&temp)?;
        file.write_all(format_marker(marker).as_bytes())?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temp, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

pub(super) fn persist_marker(path: &Path, pid: u32, port: u16) {
    if let Some(existing) = read_marker(path)
        && existing.pid == pid
        && existing.port == port
    {
        return;
    }
    let marker = HarnessMarker {
        pid,
        port,
        launch_url: None,
    };
    if let Err(error) = write_marker(path, &marker) {
        log::warn!("HARNESS_MARKER_WRITE_FAILED: {}: {error}", path.display());
    }
}

pub(super) fn record_launch_url(path: &Path, pid: u32, port: u16, launch_url: &str) {
    let Some(existing) = read_marker(path) else {
        return;
    };
    if existing.pid != pid || existing.port != port {
        return;
    }
    let marker = HarnessMarker {
        pid,
        port,
        launch_url: Some(launch_url.to_string()),
    };
    if let Err(error) = write_marker(path, &marker) {
        log::warn!("HARNESS_MARKER_WRITE_FAILED: {}: {error}", path.display());
    }
}

pub(super) fn remove_marker_for_pid(path: &Path, pid: u32) {
    if read_marker(path).is_some_and(|marker| marker.pid == pid) {
        let _ = fs::remove_file(path);
    }
}

fn marker_launch_url<'a>(
    marker: &'a HarnessMarker,
    host: Option<std::net::IpAddr>,
    port: u16,
) -> Option<&'a str> {
    if marker.port != port {
        return None;
    }
    let url = marker.launch_url.as_deref()?;
    super::auth::launch_url_in(&format!("dsh web: {url}\n"), host, port).map(|_| url)
}

#[cfg(unix)]
fn process_is_harness(pid: u32, entry: &Path, profile: &str, port: u16) -> bool {
    let Some(entry) = entry.to_str() else {
        return false;
    };
    let Ok(output) = Command::new(super::utils::resolve_system_tool("ps"))
        .args(["-ww", "-p", &pid.to_string(), "-o", "command="])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let command_line = String::from_utf8_lossy(&output.stdout);
    super::process::is_adoptable_harness_command_line(command_line.trim(), entry, profile, port)
}

#[cfg(not(unix))]
fn process_is_harness(_pid: u32, _entry: &Path, _profile: &str, _port: u16) -> bool {
    false
}

pub(super) fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        if unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 {
            return true;
        }
        io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        crate::service::data_dir::process_alive(pid)
    }
}

/// 认领上一次桌面壳留下的独立 Harness。只有进程命令行确属本应用同一档案与
/// 端口的服务、端口仍在监听、标记里的 launch URL 合法时才认领；其余一律拒绝，
/// 交给原有清扫/启动路径处理。
pub(crate) fn adopt_existing(app_handle: &crate::AppHandle) -> bool {
    if !isolated_harness_enabled() {
        return false;
    }
    let pid_path = super::sweep::harness_pid_path(app_handle);
    let Some(marker) = read_marker(&pid_path) else {
        return false;
    };
    if let Some(manual_port) = config::get_store_dat_setting(app_handle).manual_port
        && manual_port != marker.port
    {
        return false;
    }
    let port = marker.port;
    let host = super::instances::host(app_handle);
    let Some(launch_url) = marker_launch_url(&marker, host, port) else {
        return false;
    };
    if !pid_alive(marker.pid) {
        log::debug!(
            "Detached Harness marker {} is stale (pid {} is not running)",
            pid_path.display(),
            marker.pid
        );
        return false;
    }
    if !super::utils::is_port_in_use(host, marker.port) {
        return false;
    }
    let profile = super::instances::current_profile()
        .unwrap_or_else(|| crate::service::profile::active_profile(app_handle));
    let entry = crate::service::core::active_dsh_binary(app_handle);
    if !process_is_harness(marker.pid, &entry, &profile, marker.port) {
        return false;
    }
    let instance = super::instances::instance();
    let Some(owned) = OwnedProcess::adopted(marker.pid) else {
        return false;
    };
    {
        let mut guard = instance
            .process
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if guard.is_some() {
            return false;
        }
        *guard = Some(owned);
    }
    instance.launching.store(false, Ordering::SeqCst);
    instance.reset_launch_url();
    {
        let generation = instance
            .launch_url
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        *generation.lock().unwrap_or_else(|error| error.into_inner()) =
            Some((marker.port, launch_url.to_string()));
    }
    super::instances::set_port(marker.port);
    super::instances::set_host(host);
    status::set_status(status::Status::Running);
    status::emit_status(app_handle);
    log::info!(
        "Reconnected to detached Harness process {} on port {}; keeping the running session",
        marker.pid,
        marker.port
    );
    let log_path = config::get_service_log_path(app_handle);
    let start_offset = fs::metadata(&log_path).map(|meta| meta.len()).unwrap_or(0);
    let _ = super::utils::spawn_detached_output_reader(
        log_path,
        start_offset,
        marker.pid,
        marker.port,
        pid_path.clone(),
    );
    spawn_adopted_monitor(app_handle.clone(), profile, pid_path, marker.pid);
    true
}

fn spawn_adopted_monitor(
    app_handle: crate::AppHandle,
    profile: String,
    pid_path: std::path::PathBuf,
    pid: u32,
) {
    let spawned = std::thread::Builder::new()
        .name("harness-adopted".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let still_owned = super::instances::scope_sync(profile.clone(), || {
                    owned_process_pid() == Some(pid) && pid_alive(pid)
                });
                if !still_owned {
                    break;
                }
            }
            super::instances::scope_sync(profile, || {
                if owned_process_pid() != Some(pid) {
                    return;
                }
                remove_marker_for_pid(&pid_path, pid);
                on_owned_process_exit_at(
                    pid,
                    |_| None,
                    |payload| {
                        status::emit_status(&app_handle);
                        super::instances::emit(&app_handle, HARNESS_PROCESS_EXITED_EVENT, payload);
                    },
                );
            });
        });
    if let Err(error) = spawned {
        log::warn!("HARNESS_ADOPT_MONITOR_FAILED: {error}");
    }
}

/// 壳正常退出时才回收 Harness；Linux 下 Electron/窗口意外结束、系统终止桌面
/// 会话属于基础设施层故障，Harness 作为独立会话继续运行，等下一次桌面启动认领。
pub(crate) fn should_stop_on_exit(explicit_requested: bool, pending_installer: bool) -> bool {
    !isolated_harness_enabled() || explicit_requested || pending_installer
}

/// 主窗口被销毁时，Linux 上只有壳自己发起的退出才回收 Harness；Electron/图形层
/// 意外丢失窗口时把 Harness 留给下一次启动认领。
pub(crate) fn should_stop_on_window_destroyed(explicit_requested: bool) -> bool {
    !isolated_harness_enabled() || explicit_requested
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_round_trips_old_two_line_and_new_url_format() {
        let old = parse_marker("1234\n3080\n").unwrap();
        assert_eq!(
            old,
            HarnessMarker {
                pid: 1234,
                port: 3080,
                launch_url: None,
            }
        );
        let new = parse_marker("4321\n3081\nhttp://127.0.0.1:3081/?token=tid\n").unwrap();
        assert_eq!(new.pid, 4321);
        assert_eq!(new.port, 3081);
        assert_eq!(
            new.launch_url.as_deref(),
            Some("http://127.0.0.1:3081/?token=tid")
        );
        assert_eq!(
            format_marker(&new),
            "4321\n3081\nhttp://127.0.0.1:3081/?token=tid\n"
        );
        assert_eq!(format_marker(&old), "1234\n3080\n");
        assert!(parse_marker("not-a-pid\n3080\n").is_none());
        assert!(parse_marker("0\n3080\n").is_none());
        assert!(parse_marker("1234\n").is_none());
    }

    #[test]
    fn adopted_url_must_match_the_configured_host_and_port() {
        let marker = parse_marker("9\n3080\nhttp://127.0.0.1:3080/?token=fresh\n").unwrap();
        assert_eq!(
            marker_launch_url(&marker, None, 3080),
            Some("http://127.0.0.1:3080/?token=fresh")
        );
        assert_eq!(marker_launch_url(&marker, None, 3081), None);
        let wrong_host = parse_marker("9\n3080\nhttp://192.168.1.2:3080/?token=fresh\n").unwrap();
        assert_eq!(marker_launch_url(&wrong_host, None, 3080), None);
        let tokenless = parse_marker("9\n3080\nhttp://127.0.0.1:3080/\n").unwrap();
        assert_eq!(marker_launch_url(&tokenless, None, 3080), None);
        let old = parse_marker("9\n3080\n").unwrap();
        assert_eq!(marker_launch_url(&old, None, 3080), None);
    }

    #[test]
    fn marker_write_round_trips_and_never_recreates_a_removed_marker() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("profiles/desktop/.harness.pid");
        write_marker(
            &path,
            &HarnessMarker {
                pid: 77,
                port: 3080,
                launch_url: None,
            },
        )
        .unwrap();
        persist_marker(&path, 77, 3080);
        assert_eq!(read_marker(&path).unwrap().launch_url, None);
        record_launch_url(&path, 77, 3080, "http://127.0.0.1:3080/?token=abc");
        assert_eq!(
            read_marker(&path).unwrap().launch_url.as_deref(),
            Some("http://127.0.0.1:3080/?token=abc")
        );
        persist_marker(&path, 77, 3080);
        assert!(
            read_marker(&path).unwrap().launch_url.is_some(),
            "persisting the same pid/port must keep the captured launch URL"
        );
        record_launch_url(&path, 78, 3080, "http://127.0.0.1:3080/?token=other");
        assert_eq!(
            read_marker(&path).unwrap().pid,
            77,
            "another process must not overwrite this marker"
        );
        remove_marker_for_pid(&path, 78);
        assert!(path.exists());
        remove_marker_for_pid(&path, 77);
        assert!(!path.exists());
        record_launch_url(&path, 77, 3080, "http://127.0.0.1:3080/?token=abc");
        assert!(
            !path.exists(),
            "a late output line must not recreate a stopped marker"
        );
    }

    #[test]
    fn exit_cleanup_only_skips_unexpected_ui_exit_on_linux() {
        assert_eq!(
            should_stop_on_exit(false, false),
            !cfg!(target_os = "linux") || false
        );
        assert!(should_stop_on_exit(true, false));
        assert!(should_stop_on_exit(false, true));
        assert_eq!(
            should_stop_on_window_destroyed(false),
            !cfg!(target_os = "linux")
        );
        assert!(should_stop_on_window_destroyed(true));
    }
}
