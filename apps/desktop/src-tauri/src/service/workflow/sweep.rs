//! 孤儿 Harness 清扫：崩溃/强杀残留实例的识别与回收（issue #34 关联现象），
//! 以及 Windows RedirectionGuard(448) 逃逸重拉。

use crate::config;
use std::fs;
use std::process::Command;
#[cfg(windows)]
use std::sync::atomic::{AtomicU8, Ordering};

use super::process::{
    has_owned_process, kill_pid_tree, take_startup_sweep, terminate_stale_harness_processes,
};
use super::utils::is_port_in_use;

/// 孤儿清扫用的 PID/端口标记文件路径（两行：PID、端口）。
///
/// 应用被强杀（崩溃、任务管理器结束等）时无法执行退出清理，其 Harness 子进程
/// 会继续占用端口；下一次启动只能一路漂移端口（3080→3081→…）并触发服务端
/// "already running"，表现为应用"坏掉"。启动前据此文件识别并清理这类残留。
pub(super) fn harness_pid_path<R: tauri::Runtime>(
    app_handle: &crate::AppHandle<R>,
) -> std::path::PathBuf {
    let channel = usize::from(app_handle.config().identifier == "dsh-tauri-nightly");
    let root = config::get_dsh_data_path(app_handle);
    let name = config::HARNESS_PID_MARKER_NAMES[channel];
    match super::instances::current_profile() {
        Some(profile) => root.join("profiles").join(profile).join(name),
        None => root.join(name),
    }
}

/// 启动前清扫上次崩溃残留的孤儿 Harness。Unix 标记回收经端口与 PID 双重确认：
/// - 标记进程已死 → 仅清理陈旧标记；
/// - 端口占用者正是标记中的 PID → 本应用残留，结束其进程树并清标记；
/// - 其余情况（标记不可解析、端口被其他程序占用、无法探测占用者）一律不动，
///   绝不凭端口猜进程、绝不杀未知进程。
pub fn sweep_orphan_harness(app_handle: &crate::AppHandle) {
    if super::instances::current_profile().is_none() {
        let root = config::get_dsh_data_path(app_handle).join("profiles");
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten().filter(|entry| entry.path().is_dir()) {
                if let Some(profile) = entry.file_name().to_str() {
                    super::instances::scope_sync(profile.into(), || {
                        sweep_orphan_harness(app_handle)
                    });
                }
            }
        }
    }
    if has_owned_process() {
        return;
    }
    if super::daemon::adopt_existing(app_handle) {
        return;
    }
    // 先按命令行路径清扫所有从本应用 dsh 安装目录启动的孤儿 Harness 实例：
    // 标记文件只记录最近一次会话的 PID，应用多次崩溃/强杀会遗留更早的孤儿。
    // Windows 按入口路径与转发链状态回收，不按共享标记结束另一个仍在运行的 dev 实例。
    // 启动期只做一次：本次启动已清扫过就跳过（重复枚举同一份进程快照没有新结论）。
    if take_startup_sweep() {
        if let Err(error) = terminate_stale_harness_processes(app_handle) {
            super::process::retry_startup_sweep();
            log::warn!("Startup Harness sweep failed: {error}");
        }
    } else {
        log::debug!("Skipping orphan Harness sweep: already swept during this launch");
    }
    if cfg!(windows) {
        return;
    }
    let pid_file = harness_pid_path(app_handle);
    let Ok(text) = fs::read_to_string(&pid_file) else {
        return;
    };
    let mut lines = text.lines();
    let (Some(pid), Some(port)) = (
        lines.next().and_then(|l| l.trim().parse::<u32>().ok()),
        lines.next().and_then(|l| l.trim().parse::<u16>().ok()),
    ) else {
        // 标记内容不可解析：陈旧垃圾，清掉即可
        let _ = fs::remove_file(&pid_file);
        return;
    };
    if !is_port_in_use(super::instances::host(app_handle), port) {
        // 端口已释放：残留实例早已自行退出，仅清理标记
        let _ = fs::remove_file(&pid_file);
        return;
    }
    if port_owner_pid(port) != Some(pid) {
        // 端口占用者不是我们落盘的进程（或探测不到）：可能是其他程序，不动
        return;
    }
    log::warn!("Sweeping orphaned Harness process {pid} (port {port}) left by a previous session");
    kill_pid_tree(pid);
    let _ = fs::remove_file(&pid_file);
}

/// 占用指定端口的进程 PID（LISTENING 状态）。
/// - Windows：`netstat -ano` 解析；
/// - Unix：`lsof -ti tcp:<port>`，不可用时返回 None。
///   返回 None 视为"无法确认"，调用方不会因此杀任何进程。
pub(super) fn port_owner_pid(port: u16) -> Option<u32> {
    #[cfg(windows)]
    {
        // 打包版是 GUI 进程（无控制台）：netstat 是控制台子系统程序，直接运行会
        // 新建一个可见的黑色 cmd 窗口（启动时的孤儿清扫会走到这里）。必须
        // CREATE_NO_WINDOW，否则每次启动闪一个黑窗。
        use std::os::windows::process::CommandExt;
        let output = Command::new("netstat")
            .arg("-ano")
            .creation_flags(0x08000000)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        // `fields[1]` 来自 split_whitespace，已无尾随空格：needle 只带端口后缀
        let needle = format!(":{port}");
        for line in text.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 || fields[0] != "TCP" {
                continue;
            }
            // 本地地址列（如 127.0.0.1:3080 / [::1]:3080）以 :<port> 结尾
            if !fields[1].ends_with(&needle) {
                continue;
            }
            if fields[3] == "LISTENING" {
                return fields[4].parse().ok();
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        // lsof 在 macOS 默认可用、Linux 常缺失；缺失时跳过清扫（返回 None）
        let output = Command::new(super::utils::resolve_system_tool("lsof"))
            .args(["-ti", &format!("tcp:{port}")])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .and_then(|l| l.trim().parse().ok())
    }
}

/// Windows RedirectionGuard（错误码 448 = ERROR_UNTRUSTED_MOUNT_POINT）逃逸重拉的标记路径。
#[cfg(windows)]
pub(super) fn relaunch_marker_path(app_handle: &crate::AppHandle) -> std::path::PathBuf {
    config::get_base_dir(app_handle).join(".dsh-relaunch-448")
}

/// 本进程的逃逸重拉状态。
///
/// 一次启动里多个分支（启动前策略探测、核心入口缺失、前端安装命令）都可能命中
/// 448；`RELAYING` 期间到达的并发调用必须失败而不是继续启动，否则它们会在旧实例
/// 即将退出时复位安装状态或重新进入插件核对。
#[cfg(windows)]
const ESCAPE_IDLE: u8 = 0;
#[cfg(windows)]
const ESCAPE_RELAYING: u8 = 1;
#[cfg(windows)]
const ESCAPE_FALLBACK: u8 = 2;
#[cfg(windows)]
const ESCAPE_FAILED: u8 = 3;
#[cfg(windows)]
static ESCAPE_STATE: AtomicU8 = AtomicU8::new(ESCAPE_IDLE);

/// 当前进程是否继承了 RedirectionGuard 的强制执行策略。
///
/// `EnforceRedirectionTrust=1` 时，未提权创建的 junction 会被判为「不受信任装入点」，
/// 读取一律 `ERROR_UNTRUSTED_MOUNT_POINT (448)`；应用无法在运行时关闭继承来的策略，
/// 只能像 [`relaunch_via_shell_escape`] 那样脱离被污染的进程树。
#[cfg(windows)]
pub(super) fn redirection_trust_enforced() -> bool {
    use windows_sys::Win32::System::SystemServices::PROCESS_MITIGATION_REDIRECTION_TRUST_POLICY;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessMitigationPolicy, ProcessRedirectionTrustPolicy,
    };

    let mut policy = PROCESS_MITIGATION_REDIRECTION_TRUST_POLICY::default();
    let queried = unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            ProcessRedirectionTrustPolicy,
            (&mut policy as *mut PROCESS_MITIGATION_REDIRECTION_TRUST_POLICY)
                .cast::<core::ffi::c_void>(),
            std::mem::size_of::<PROCESS_MITIGATION_REDIRECTION_TRUST_POLICY>(),
        )
    };
    if queried == 0 {
        log::debug!(
            "GetProcessMitigationPolicy(ProcessRedirectionTrustPolicy) failed: {}",
            std::io::Error::last_os_error()
        );
        return false;
    }
    redirection_trust_enforced_from_flags(unsafe { policy.Anonymous.Flags })
}

#[cfg(windows)]
fn redirection_trust_enforced_from_flags(flags: u32) -> bool {
    flags & 1 != 0
}

/// 探测 dsh 入口在当前进程上下文下的打开错误码（None=可打开）。
///
/// 448 只在「进程继承 RedirectionGuard 强制执行」时出现；干净上下文（父进程为
/// explorer 等普通进程）下 Level-1 符号链接可正常穿越。
#[cfg(windows)]
pub(super) fn dsh_bin_open_error(app_handle: &crate::AppHandle) -> Option<i32> {
    std::fs::File::open(config::get_dsh_binary_path(app_handle))
        .err()
        .and_then(|e| e.raw_os_error())
}

/// 通过 explorer 转交启动请求，脱离 RedirectionGuard 强制执行上下文后退出本进程。
///
/// Windows 11 25H2 的 RedirectionGuard 对「非提权进程创建的符号链接/联接点」盖信任章，
/// 而安装器（msiexec/RestartManager 自动重开）会在自身进程启用强制执行并随进程树继承，
/// 导致新实例跨越 pnpm 符号链接链打开 bin.js 时持续报 448——实测与等待时长无关、
/// 永不自行恢复（issue #35）。应用无法在运行时关闭继承的策略，只能脱离被污染的进程树：
/// 把启动请求转交给 explorer（单实例壳进程，干净上下文），由 explorer 创建新实例，
/// 其父进程即 explorer，不再继承强制执行（实测：explorer.exe <exe> 的子进程父进程为
/// explorer.exe，而非转交发起者）。标记写入成功后才释放单实例所有权并拉起新实例；
/// 标记写不进去时直接返回可分类错误，避免机器级强制策略下无限重拉。标记文件用于
/// 防死循环：若上次重拉未逃逸（explorer 未运行等），本次回退到常规缺失处理。
#[cfg(windows)]
pub(super) fn relaunch_via_shell_escape(app_handle: &crate::AppHandle) -> Result<(), String> {
    loop {
        match ESCAPE_STATE.compare_exchange(
            ESCAPE_IDLE,
            ESCAPE_RELAYING,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => break,
            Err(ESCAPE_RELAYING) => {
                return Err(
                    "REDIRECTION_GUARD_RELAUNCH_IN_PROGRESS: another call already initiated the relaunch in this process".into(),
                );
            }
            Err(ESCAPE_FALLBACK) => return Ok(()),
            Err(ESCAPE_FAILED) => {
                return Err(
                    "REDIRECTION_GUARD_RELAUNCH_FAILED: the earlier relaunch attempt in this process failed; restart the app from the Start menu or Explorer".into(),
                );
            }
            Err(_) => continue,
        }
    }
    let marker = relaunch_marker_path(app_handle);
    if marker.exists() {
        let _ = std::fs::remove_file(&marker);
        log::warn!("RedirectionGuard(448) relaunch did not escape, falling back to normal missing handling");
        ESCAPE_STATE.store(ESCAPE_FALLBACK, Ordering::SeqCst);
        return Ok(());
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            ESCAPE_STATE.store(ESCAPE_FAILED, Ordering::SeqCst);
            return Err(format!("REDIRECTION_GUARD_RELAUNCH_EXE_FAILED: {error}"));
        }
    };
    // 标记写不进去就不重拉：机器级强制策略下新实例如仍被强制、又没有标记兜底，
    // 会一次次拉起下一个进程再退出。必须先确认标记落盘，再释放单实例所有权。
    if let Err(error) = std::fs::write(&marker, b"1") {
        ESCAPE_STATE.store(ESCAPE_FAILED, Ordering::SeqCst);
        return Err(format!(
            "REDIRECTION_GUARD_RELAUNCH_MARKER_FAILED: {}: {error}",
            marker.display()
        ));
    }
    // 必须先释放单实例所有权再拉起新实例：否则新实例会先 claim 到旧窗口、把启动
    // 请求转发回来就退出，而旧实例随即 exit，最终两个进程都不再运行。
    #[cfg(not(debug_assertions))]
    crate::desktop::single_instance::release_for_relaunch();
    match std::process::Command::new("explorer.exe").arg(&exe).spawn() {
        Ok(_) => {
            log::warn!(
                "RedirectionGuard(448) detected, relaunching via explorer to escape enforced context: {}",
                exe.display()
            );
            // 交接正确性由上面的释放保证；这里只给 explorer 完成转交留出余量。
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::process::exit(0);
        }
        Err(e) => {
            log::warn!(
                "RedirectionGuard(448) detected but explorer spawn failed ({e}), falling back"
            );
            #[cfg(not(debug_assertions))]
            if let Err(error) = crate::desktop::single_instance::reclaim(app_handle) {
                log::error!(
                    "REDIRECTION_GUARD_RELAUNCH_RECLAIM_FAILED: {error}（explorer spawn: {e}）; exiting to avoid a duplicate instance without single-instance ownership"
                );
                std::process::exit(1);
            }
            let _ = std::fs::remove_file(&marker);
            ESCAPE_STATE.store(ESCAPE_FALLBACK, Ordering::SeqCst);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::harness_pid_path;
    use tauri::test::{mock_builder, mock_context, noop_assets};

    #[test]
    fn harness_markers_are_isolated_by_profile() {
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        let a = super::super::instances::scope_sync("marker-profile-a".into(), || {
            harness_pid_path(app.handle())
        });
        let b = super::super::instances::scope_sync("marker-profile-b".into(), || {
            harness_pid_path(app.handle())
        });
        assert_ne!(a, b);
        assert_eq!(a.parent().unwrap().file_name().unwrap(), "marker-profile-a");
        assert_eq!(a.file_name(), b.file_name());
    }

    #[cfg(windows)]
    #[test]
    fn redirection_trust_enforcement_only_reads_the_enforce_bit() {
        assert!(!super::redirection_trust_enforced_from_flags(0));
        assert!(super::redirection_trust_enforced_from_flags(1));
        assert!(!super::redirection_trust_enforced_from_flags(2));
        assert!(super::redirection_trust_enforced_from_flags(3));
    }

    #[test]
    fn harness_pid_marker_is_isolated_by_channel() {
        for (identifier, marker) in [
            ("dsh-tauri", ".harness.pid"),
            ("dsh-tauri-nightly", ".harness-nightly.pid"),
        ] {
            let mut context = mock_context(noop_assets());
            context.config_mut().identifier = identifier.into();
            let app = mock_builder().build(context).unwrap();
            let path = harness_pid_path(app.handle());
            assert_eq!(path.file_name().unwrap(), marker);
        }
    }
}
