//! Harness 服务启动编排：`start` / `restart` / `launch`，含端口自愈
//! （避让递增 + 回落、等待释放）、补丁挂点与 Windows 隐藏控制台启动。

use crate::config;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use tauri::Manager;

#[cfg(unix)]
use super::process::{signal_exit_code, warn_if_inotify_watch_limit_low};
use super::process::{
    HARNESS_PROCESS_EXITED_EVENT, LaunchGuard, OwnedProcess, has_owned_process, launch_guard,
    on_owned_process_exit_at, register_owned_process, stop, take_startup_sweep,
    terminate_stale_harness_processes,
};
use super::status;
#[cfg(windows)]
use super::sweep::{dsh_bin_open_error, relaunch_marker_path, relaunch_via_shell_escape};
use super::utils::{append_log, rotate_service_log, spawn_output_readers, wait_for_port_release};
use super::win_inspector;

#[cfg(windows)]
type HarnessChild = std::sync::Arc<std::os::windows::io::OwnedHandle>;
#[cfg(unix)]
type HarnessChild = std::process::Child;

pub(super) struct LaunchPlan {
    pub(super) setting: config::Setting,
    pub(super) profile: String,
    pub(super) dsh_binary: PathBuf,
    pub(super) core_dir: PathBuf,
    /// 仅本地核心生效时的包目录，用于补齐 pnpm 隔离布局的 native binding 解析路径。
    pub(super) local_core_dir: Option<PathBuf>,
    pub(super) profile_root: PathBuf,
    pub(super) dsh_home: PathBuf,
    pub(super) base: PathBuf,
    pub(super) bin_dir: PathBuf,
    pub(super) pnpm_root: PathBuf,
    pub(super) pnpm_binary: PathBuf,
    pub(super) pid_path: PathBuf,
    pub(super) resources: Option<PathBuf>,
    pub(super) git_dir: Option<PathBuf>,
    pub(super) user_pnpm: Option<PathBuf>,
    /// 本次启动的活动核心版本；内置插件补丁层按它决定默认启停。
    pub(super) core_version: Option<String>,
}

/// 端口释放等待上限：刚结束/清扫过上个会话的残留 dsh 进程后，TCP 端口释放
/// 存在短暂滞后（taskkill 返回 ≠ 端口已可复用）。等待窗口内端口回落为空闲则
/// 复用配置端口；到期仍未释放才按“真占用”逐级递增。
const PORT_RELEASE_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

fn fatal_report_path(log_path: &Path) -> PathBuf {
    static NEXT_REPORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT_REPORT.fetch_add(1, Ordering::Relaxed);
    log_path.with_file_name(format!(
        "harness-fatal-{}-{timestamp}-{sequence}.json",
        std::process::id()
    ))
}

fn log_fatal_report(log_path: &PathBuf, report_path: &Path) {
    if report_path.is_file() {
        let line = format!("ERROR HARNESS_FATAL_REPORT: {}", report_path.display());
        append_log(log_path, &line);
        log::error!("{line}");
    }
}

/// 是否给 Harness 进程注入原生桥（`--require asar-native.cjs`）。
///
/// 归档核心需要物化钩子，按 `argv[1]` 是否落在 `.asar` 里判定；Linux 上无论核心
/// 来自归档还是普通目录都要注入 sharp 护栏（issue #1641）：Electron 可执行文件
/// 导出的系统 GLib 会抢在 libvips 自带的那份之前解析 `g_object_*`，断言刷屏后
/// SIGTRAP 杀掉整个 Harness，而本地核心下 `argv[1]` 不含 `.asar`，旧判定让护栏
/// 整体不加载。
fn needs_native_bridge(dsh_binary: &Path) -> bool {
    cfg!(target_os = "linux") || config::asar_ancestor(dsh_binary).is_some()
}

fn build_harness_args(
    dsh_binary: &Path,
    profile: &str,
    patch: Option<&Path>,
    host: Option<std::net::IpAddr>,
    port: u16,
    heap_mb: Option<u32>,
    report_path: &Path,
    use_system_ca: bool,
) -> Vec<OsString> {
    let mut args = Vec::with_capacity(15);
    args.extend(super::heap::heap_option_arg(heap_mb));
    let mut directory = OsString::from("--report-directory=");
    directory.push(report_path.parent().unwrap_or(Path::new(".")));
    let mut filename = OsString::from("--report-filename=");
    filename.push(report_path.file_name().unwrap_or_default());
    args.extend([
        OsString::from("--report-on-fatalerror"),
        directory,
        filename,
    ]);
    let carrier = profile == crate::service::profile::DESKTOP_PROFILE
        || config::asar_ancestor(dsh_binary).is_some();
    if carrier {
        args.extend(crate::service::profile::carrier_node_args(
            profile == crate::service::profile::DESKTOP_PROFILE,
        ));
    }
    args.extend([
        dsh_binary.as_os_str().to_os_string(),
        OsString::from("--profile"),
        OsString::from(profile),
    ]);
    if let Some(patch) = patch {
        args.push(OsString::from("--patch"));
        args.push(patch.as_os_str().to_os_string());
    }
    // 只传具体地址；留空时交给核心自身的回环默认值，行为与旧版一致。
    if let Some(host) = host {
        args.push(OsString::from("--host"));
        args.push(OsString::from(host.to_string()));
    }
    args.extend([
        OsString::from("--port"),
        OsString::from(port.to_string()),
        OsString::from("--no-open"),
    ]);
    if use_system_ca {
        let script = args
            .iter()
            .position(|arg| arg.as_os_str() == dsh_binary.as_os_str())
            .unwrap_or(3);
        args.insert(script, OsString::from(SYSTEM_CA_FLAG));
    }
    args
}

const SYSTEM_CA_FLAG: &str = "--use-system-ca";

fn append_node_path(existing: Option<&OsStr>, additions: &[PathBuf]) -> Option<OsString> {
    if additions.is_empty() {
        return None;
    }
    let mut entries: Vec<PathBuf> = existing
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    let mut added = false;
    for path in additions {
        if !entries.contains(path) {
            entries.push(path.clone());
            added = true;
        }
    }
    added.then(|| std::env::join_paths(entries).ok()).flatten()
}

/// issue #1530：核心 Node 自带 CA bundle，不认系统/代理信任库，TLS 中间人代理下
/// `fetch` / undici 一律 `UNABLE_TO_VERIFY_LEAF_SIGNATURE`，远程插件查 release、
/// 访问远端接口全挂；桌面 Rust 侧读系统信任库所以看起来一切正常。
///
/// flag 走命令行而非 `NODE_OPTIONS`：后者会被堆逻辑改写并可能被用户自带的
/// `--require` 抢先，命令行在 Node 的选项解析里更靠前。Node < 22.15 不认识这个
/// flag，只能降级为不注入（此时核心保持原行为，不会因为未知参数启动失败）。
///
/// 门槛本身只有一处定义：[`config::proxy::node_supports_system_ca`]。它只防“炸”
/// （运行时不认这个开关 → Node 以 "bad option" 退出 → 核心起不来），**不保证**给了
/// 开关就有效果：认得开关与开关在本平台生效是两件事（Node 23.8 认得，但只有
/// Windows 与 macOS 接上了实现）。
fn should_use_system_ca(node: &Path, node_version: Option<&str>) -> bool {
    if inherited_has_system_ca_flag() {
        log::info!("--use-system-ca is already supplied through NODE_OPTIONS, not adding it again");
        return false;
    }
    if !system_ca_supported(node_version) {
        log::info!(
            "Skipping --use-system-ca for the Harness process: runtime {} reports node {node_version:?} (the runtime does not know this switch)",
            node.display()
        );
        return false;
    }
    log::info!(
        "Using the system trust store for the Harness process (--use-system-ca, runtime={})",
        node.display()
    );
    true
}

/// 运行时是否认识 `--use-system-ca`；版本未知时按“不认识”处理（不注入）。
///
/// 门槛与 CLI shim、插件安装子进程共用一份：[`config::proxy::node_supports_system_ca`]。
fn system_ca_supported(node_version: Option<&str>) -> bool {
    node_version.is_some_and(config::proxy::node_supports_system_ca)
}

fn inherited_has_system_ca_flag() -> bool {
    std::env::var("NODE_OPTIONS").is_ok_and(|options| node_options_has_system_ca_flag(&options))
}

/// 该 flag 没有取值形式，因此只认整词相等，`--use-system-ca-xxx` 不算。
fn node_options_has_system_ca_flag(node_options: &str) -> bool {
    node_options
        .split_whitespace()
        .any(|token| token.trim_matches(['"', '\'']) == SYSTEM_CA_FLAG)
}

/// 从起始端口向上查找第一个空闲端口，绝不结束未知的端口占用进程。
fn find_available_port(
    host: Option<std::net::IpAddr>,
    start: u16,
    dsh_binary: &Path,
) -> Result<u16, String> {
    find_available_port_by(start, |port| {
        prepare_port(host, dsh_binary, port).map(|free| !free)
    })
}

fn prepare_port(
    host: Option<std::net::IpAddr>,
    dsh_binary: &Path,
    port: u16,
) -> Result<bool, String> {
    if !super::utils::is_port_in_use(host, port) {
        return Ok(true);
    }
    #[cfg(windows)]
    {
        super::process::reclaim_orphan_port(host, dsh_binary, port)
    }
    #[cfg(not(windows))]
    {
        let _ = (host, dsh_binary);
        log::warn!(
            "PORT_OWNER: port={port} pid={:?} ownership=unknown",
            super::sweep::port_owner_pid(port)
        );
        Ok(false)
    }
}

/// 按调用方提供的占用判定查找第一个空闲端口。
///
/// 将扫描决策与真实套接字状态分离，使单测能确定性验证递增与溢出，不在函数
/// 返回后再次探测系统端口；后者存在不可消除的 TOCTOU，任何端口段都可能被
/// 其他进程在两次探测之间占用。
fn find_available_port_by(
    start: u16,
    mut is_in_use: impl FnMut(u16) -> Result<bool, String>,
) -> Result<u16, String> {
    let mut port = start;
    loop {
        if !is_in_use(port)? {
            return Ok(port);
        }
        log::warn!("Port {port} is occupied, trying the next port");
        port = port.checked_add(1).ok_or_else(|| {
            "PORT_EXHAUSTED: no available TCP port after the configured port".to_string()
        })?;
    }
}

/// 启动时端口自愈决策（纯函数，便于单测）。
///
/// 自动避让递增（配置端口被占 → 逐级顶高）遗留的非默认端口只在回落目标
/// （用户手动端口或默认端口）空闲时才回落；回落目标被占则维持当前端口，
/// 留给 `find_available_port` 逐级递增。用户手动设置的端口经 `manual_port`
/// 记录，回落目标即用户值；从未手动设置时回落目标是默认端口（3080/3081）。
/// 返回值与 `configured` 相同表示无需自愈。
fn resolve_heal_port(configured: u16, heal_target: u16, heal_target_free: bool) -> u16 {
    if configured != heal_target && heal_target_free {
        heal_target
    } else {
        configured
    }
}

/// Windows RedirectionGuard(448)：安装器/更新器把强制执行策略带进进程树后，普通
/// 用户创建的 junction 一律不可读（os error 448，Node 侧映射为 -4094）。core.asar
/// 本身可读时旧的「入口缺失才探测」路径根本不触发，插件核对会一路失败；因此在任何
/// 启动/安装动作之前探测一次，命中即转交 explorer 重拉，脱离被污染的进程树。标记
/// 文件与进程内互斥负责防死循环；只有干净上下文才清掉上一次留下的标记。
#[cfg(windows)]
pub(crate) fn escape_inherited_redirection_guard(
    app_handle: &crate::AppHandle,
) -> Result<(), String> {
    if super::redirection_trust_enforced() {
        log::warn!(
            "RedirectionGuard(448) is enforced in this process, relaunching via explorer before startup checks"
        );
        // 交接标记必须留给接替进程读取：并发入口可能在本进程退出的窗口内再次进入
        // 这里，无条件清理会让仍被强制的接替进程找不到标记而再次重拉。
        return relaunch_via_shell_escape(app_handle);
    }
    let _ = std::fs::remove_file(relaunch_marker_path(app_handle));
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn escape_inherited_redirection_guard(
    _app_handle: &crate::AppHandle,
) -> Result<(), String> {
    Ok(())
}

/// 检测并启动 Harness 服务
pub async fn start(app_handle: crate::AppHandle) -> Result<(), String> {
    start_with_optional_transition(app_handle, None).await
}

pub(crate) async fn start_with_transition(
    app_handle: crate::AppHandle,
    transition: tokio::sync::OwnedMutexGuard<()>,
) -> Result<(), String> {
    start_with_optional_transition(app_handle, Some(transition)).await
}

async fn start_with_optional_transition(
    app_handle: crate::AppHandle,
    transition: Option<tokio::sync::OwnedMutexGuard<()>>,
) -> Result<(), String> {
    // 先于 `installed` 判断：未安装时安装流程也在当前进程里跑 pnpm，继承的强制
    // 策略同样会让新建的 junction 读不回来，必须在任何安装动作前脱离。
    #[cfg(windows)]
    escape_inherited_redirection_guard(&app_handle)?;

    let setting = config::get_store_dat_setting(&app_handle);
    // 活动核心的入口：本地核心存在时优先本地（需求 3），否则预打包
    let dsh_binary_path = crate::service::core::active_dsh_binary(&app_handle);

    if !setting.installed {
        log::debug!("Harness not installed, skipping startup");
        return Ok(());
    }
    if !config::core_entry_exists(&dsh_binary_path) {
        // Windows RedirectionGuard(448)：安装器继承的强制执行上下文永不自行恢复，
        // 先尝试通过 explorer 逃逸重拉（见 relaunch_via_shell_escape 注释），
        // 成功则本进程退出；未命中（重拉未逃逸/非 448）才走常规缺失处理。
        #[cfg(windows)]
        if dsh_bin_open_error(&app_handle) == Some(448) {
            // 重拉本身失败（标记/可执行文件不可用或并发交接未完成）不是「核心缺失」，
            // 必须把可分类错误抛给启动编排，绝不能继续把 installed 复位。
            relaunch_via_shell_escape(&app_handle)?;
        }
        let mut setting = config::get_store_dat_setting(&app_handle);
        setting.installed = false;
        config::set_store_dat_setting(&app_handle, setting);
        // 状态变更需要 info 级落盘：这是「store 显示未安装」的源头之一
        // （核心文件短暂缺失被复位），自更新后自动重开走进安装分支多由此触发。
        log::info!("Runtime files missing (node/dsh), resetting installed flag");
        return Ok(());
    }

    if has_owned_process() {
        log::info!("Owned Harness process is already running");
        status::set_status(status::Status::Running);
        status::emit_status(&app_handle);
        return Ok(());
    }

    log::info!("Starting Harness service");
    status::set_status(status::Status::Starting);
    status::emit_status(&app_handle);
    if let Err(e) = launch_with_optional_transition(app_handle.clone(), transition).await {
        if crate::service::core::active_source(&app_handle) == crate::service::core::CoreSource::Local {
            log::error!(
                "Harness startup failed with local core active; \
                 attempting fallback to app-bundled core: {e}"
            );
            crate::service::core::set_active(&app_handle, "app-bundled")
                .await
                .ok();
            crate::service::workflow::status::set_status(crate::service::workflow::status::Status::Stopped);
            crate::service::workflow::status::emit_status(&app_handle);
        }
        return Err(e);
    }
    // 之后由 scheduler/task/tick_check_dsh_process/mod.rs 检测状态

    Ok(())
}

/// 重启 Harness 服务
pub async fn restart(app_handle: crate::AppHandle) -> Result<(), String> {
    log::info!("Restarting Harness service");

    // 1. 停止现有服务
    stop(app_handle.clone()).await?;

    // 2. 重新启动
    start(app_handle).await?;

    Ok(())
}

/// 把 active profile 的 `cordis.yml` 重置为官方空根。
///
/// dsh 的 Loader 在插件 dispose 时会把组合后的整棵 entry 树回写进
/// `cordis.yml`（dsh-app-boot：plugin self-disposing persists the current
/// tree）。上一轮被杀/崩溃的 dsh 若留下组合行，新 boot 会读到已含 bundle 行的
/// 文件，再叠加同一批 patch → `duplicate loader entry`。spawn 前与「早期退出
/// 重试」各调用一次，把竞态窗口关闭到最小；文件已是空根时静默跳过。
fn reset_active_profile_root(profile_root: &Path) {
    if !profile_root.is_dir() {
        return;
    }
    let root_config = profile_root.join("cordis.yml");
    const PROFILE_ROOT_EMPTY: &str = "# dsh profile root — an empty entry list. The tree is composed as patches:\n# each bundle in package.json's dsh.profile.bundles, then cordis.patch.yml, then any\n# --patch overlays. Edit cordis.patch.yml, not this file.\n[]\n";
    if std::fs::read_to_string(&root_config).ok().as_deref() != Some(PROFILE_ROOT_EMPTY) {
        if let Err(e) = std::fs::write(&root_config, PROFILE_ROOT_EMPTY) {
            log::warn!("PROFILE_ROOT_RESET_FAILED: {}: {e}", root_config.display());
        } else {
            log::info!(
                "Reset stale profile root before spawn: {}",
                root_config.display()
            );
        }
    }
}

fn wait_harness(
    child: &mut HarnessChild,
    timeout: Option<std::time::Duration>,
) -> Result<Option<Option<i64>>, String> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, INFINITE, WaitForSingleObject,
        };

        let handle = child.as_raw_handle();
        let millis = timeout.map_or(INFINITE, |value| value.as_millis() as u32);
        match unsafe { WaitForSingleObject(handle, millis) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0;
                Ok(Some(
                    (unsafe { GetExitCodeProcess(handle, &mut code) } != 0)
                        .then_some(i64::from(code)),
                ))
            }
            _ => Err(format!(
                "PROCESS_WAIT_FAILED: {}",
                std::io::Error::last_os_error()
            )),
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;

        // issue #1490：Unix 被信号终止时 ExitStatus::code() 为空，改用负信号号上报，
        // 让退出日志写出 "terminated by SIGSEGV"；退出载荷仍是空退出码。
        fn exit_code(exit: std::process::ExitStatus) -> Option<i64> {
            exit.code()
                .map(i64::from)
                .or_else(|| exit.signal().map(signal_exit_code))
        }

        let Some(timeout) = timeout else {
            return child
                .wait()
                .map(|exit| Some(exit_code(exit)))
                .map_err(|error| format!("PROCESS_WAIT_FAILED: {error}"));
        };
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(exit)) => return Ok(Some(exit_code(exit))),
                Ok(None) if std::time::Instant::now() >= deadline => return Ok(None),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(error) => return Err(format!("PROCESS_WAIT_FAILED: {error}")),
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "supervision needs the exit sink, log target, readiness sender, guards, and four injected steps"
)]
fn supervise_harness(
    mut on_exit: impl FnMut(u32, Option<i64>, Option<&Path>),
    log_path: &PathBuf,
    started: &mut Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
    guards: (LaunchGuard, tokio::sync::OwnedMutexGuard<()>),
    mut spawn: impl FnMut(
        &Path,
    ) -> Result<
        (
            OwnedProcess,
            HarnessChild,
            std::io::Result<std::sync::mpsc::Receiver<bool>>,
        ),
        String,
    >,
    mut reset: impl FnMut(),
    mut persist: impl FnMut(u32),
    mut probe: impl FnMut(
        &mut HarnessChild,
        Option<std::time::Duration>,
    ) -> Result<Option<Option<i64>>, String>,
) -> Result<(), String> {
    let mut guards = Some(guards);
    let mut previous_exit = None;
    for attempt in 1..=3 {
        let report_path = fatal_report_path(log_path);
        let registered = register_owned_process(previous_exit.map(|(pid, _)| pid), || {
            if previous_exit.is_some() {
                reset();
            }
            let (owned, child, signature) = spawn(&report_path)?;
            #[cfg(unix)]
            let mut child = child;
            let pid = owned.pid;
            let signature = match signature {
                Ok(signature) => {
                    persist(pid);
                    Ok(signature)
                }
                Err(error) => {
                    let error = format!("PROCESS_START_FAILED: spawn output reader: {error}");
                    #[cfg(windows)]
                    let cleanup = {
                        use std::os::windows::io::AsRawHandle;
                        super::process::terminate_windows_process(
                            pid,
                            child.as_raw_handle(),
                            super::process::kill_pid_tree,
                        )
                    };
                    #[cfg(unix)]
                    let cleanup = (|| {
                        if child.try_wait()?.is_none() {
                            // 线程耗尽时不依赖再创建外部 kill 进程；未 reap 的 PID 不会复用。
                            unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
                            if let Err(kill) = child.kill() {
                                if child.try_wait()?.is_none() {
                                    return Err(kill);
                                }
                            }
                        }
                        child.wait().map(|_| ())
                    })()
                    .map_err(|cleanup: std::io::Error| {
                        format!("HARNESS_CLEANUP_FAILED: process {pid}: {cleanup}")
                    });
                    match cleanup {
                        Ok(()) => return Err(error),
                        Err(cleanup) => Err(format!("{error}; {cleanup}")),
                    }
                }
            };
            Ok((owned, (pid, child, signature)))
        });
        let (pid, mut child, signature) = match registered {
            Ok(Some(process)) => process,
            Ok(None) => return Err("STARTUP_CANCELLED: Harness launch was stopped".into()),
            Err(error) => {
                if let Some((pid, code)) = previous_exit {
                    on_exit(pid, code, None);
                }
                return Err(error);
            }
        };
        let signature = signature?;
        log::info!("Harness process spawned and registered: pid={pid}, attempt={attempt}");
        if let Some(started) = started.take() {
            let _ = started.send(Ok(()));
        }
        let mut wait = |timeout| {
            let result = probe(&mut child, timeout);
            if let Err(error) = &result {
                log::error!(
                    "{error}; terminating this Harness process before releasing its monitor"
                );
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsRawHandle;
                    super::process::terminate_windows_process(
                        pid,
                        child.as_raw_handle(),
                        super::process::kill_pid_tree,
                    )?;
                }
                #[cfg(unix)]
                {
                    super::process::kill_pid_tree(pid);
                    child
                        .wait()
                        .map_err(|cleanup| format!("{error}; cleanup failed: {cleanup}"))?;
                }
                on_exit(pid, None, Some(&report_path));
            }
            result
        };
        let code = match wait(Some(std::time::Duration::from_millis(2500)))? {
            Some(code) => code,
            None => {
                let (launch, transition) = guards.take().unwrap();
                drop(launch);
                drop(transition);
                let code = wait(None)?.flatten();
                on_exit(pid, code, Some(&report_path));
                return Ok(());
            }
        };
        // 子孙进程可能继承 stderr 写端；只等本轮签名，不能等无界 EOF。
        let duplicate = matches!(
            signature.recv_timeout(std::time::Duration::from_millis(250)),
            Ok(true)
        );
        if code == Some(1) && duplicate && attempt < 3 {
            log_fatal_report(log_path, &report_path);
            log::warn!(
                "DUPLICATE_LOADER_ENTRY: dsh exited early with duplicate loader entry \
                 (pid={pid}, code=1); resetting profile root and relaunching (attempt {attempt}/3)"
            );
            previous_exit = Some((pid, code));
            continue;
        }
        on_exit(pid, code, Some(&report_path));
        return Ok(());
    }
    unreachable!()
}

/// 启动 Harness 服务进程
pub async fn launch(app_handle: crate::AppHandle) -> Result<(), String> {
    launch_with_optional_transition(app_handle, None).await
}

async fn launch_with_optional_transition(
    app_handle: crate::AppHandle,
    transition: Option<tokio::sync::OwnedMutexGuard<()>>,
) -> Result<(), String> {
    // start 是常规启动入口，auto_start 关闭时前端还会走 launch_harness 直接调
    // launch；两处都必须先做逃逸探测（448 下插件核对必失败，见
    // [`escape_inherited_redirection_guard`]）。
    #[cfg(windows)]
    escape_inherited_redirection_guard(&app_handle)?;

    // 启动分段计时（issue #766）：只写日志，不改控制流。每段一行 `STARTUP_PHASE`，
    // `ms` 是本段耗时、`total` 是本次 launch 的累计耗时。启动慢的归因过去只能靠
    // 时间戳猜测（同一进程内 auto_start 与前端 invoke 并发交错），埋点后可直接
    // 从 desktop.log 读出「哪一段慢、慢多少」。
    let startup_started = std::time::Instant::now();
    let mut phase_started = startup_started;
    // 段末打点：`ms` 为上一段耗时，`total` 为 launch 累计。closure 只服务本函数，
    // 因此就地定义而不抽成独立模块/工具。
    let mark_phase = |name: &str, phase_started: &mut std::time::Instant| {
        let now = std::time::Instant::now();
        log::info!(
            "STARTUP_PHASE: name={name} ms={} total={}",
            now.duration_since(*phase_started).as_millis(),
            now.duration_since(startup_started).as_millis()
        );
        *phase_started = now;
    };
    let mut setting = config::get_store_dat_setting(&app_handle);
    setting.port = super::instances::port(&app_handle);
    // 本次启动要绑定的地址：端口自愈与 stdout 启动 URL 解析都必须以它为准。
    let host = setting.service_host();
    let _transition_guard = match transition {
        Some(guard) => guard,
        None => {
            let transition = super::process::acquire_core_transition();
            tokio::pin!(transition);
            loop {
                if launch_guard().load(Ordering::SeqCst) && has_owned_process() {
                    return Ok(());
                }
                tokio::select! {
                    guard = &mut transition => break guard?,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
                }
            }
        }
    };
    super::instances::clear_process_exit();
    let dsh_binary_path = crate::service::core::active_dsh_binary(&app_handle);

    log::debug!("Checking Harness path: {:?}", dsh_binary_path);
    // 托管核心是 asar 归档，入口在归档内部：std::fs 看不到它，只能按归档判定。
    if !config::core_entry_exists(&dsh_binary_path) {
        log::error!("Harness not installed");
        return Err("HARNESS_NOT_FOUND: Harness not installed".to_string());
    }
    if dsh_binary_path == config::get_dsh_binary_path(&app_handle) {
        let core_dir = config::get_dsh_install_path(&app_handle);
        let tag = (config::dependencies::bundled_core_dir(&app_handle).as_ref() != Some(&core_dir))
            .then(|| crate::service::core::recorded_core_identity(&app_handle))
            .flatten();
        let baseline = config::manifest::minimum_dsh_version(&app_handle);
        crate::service::core::ensure_app_core_supported(
            &core_dir,
            tag.as_deref(),
            baseline.as_deref(),
        )?;
    }
    mark_phase("resolve", &mut phase_started);

    // 从这里开始持有与核心切换共用的互斥锁：最终状态检查、启动守卫、残留清扫
    // 及新进程登记必须处于同一临界区，避免切换在检查后插入。

    // 避免重复启动（配合启动守卫，确保并发调用只拉起一个进程）
    if has_owned_process() {
        log::info!("Owned Harness process is already running, skipping launch");
        return Ok(());
    }
    if super::daemon::adopt_existing(&app_handle) {
        log::info!("Adopted detached Harness process, skipping launch");
        return Ok(());
    }
    if launch_guard()
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        log::info!("Harness launch already in progress, skipping");
        return Ok(());
    }
    let _launch_guard = LaunchGuard(launch_guard());
    // 只有持有启动守卫的这条路径清扫残留：并发启动的其它调用已在守卫处返回，
    // 不会误杀刚拉起的进程。崩溃/强杀残留的孤儿 Harness 实例（不在
    // .harness.pid 标记中）持续占用配置端口与 dependencies/dsh 的文件句柄，
    // 不清扫会导致端口一路漂移（3080→…→3085，issue #91）并让后续目录互换
    // 失败（os error 32）。按命令行路径精确匹配本应用 dsh 服务，不会误杀
    // 用户其它 node 程序。
    //
    // setup 阶段（workflow::sweep_orphan_harness）已在本次启动里清扫过一次，
    // 期间本应用没有拉起任何进程，重复枚举同一份快照没有新结论（Windows 上
    // 一次全量枚举约 0.3–0.6s），因此只在尚未清扫时才执行。
    {
        let handle = app_handle.clone();
        let profile = crate::service::profile::active_profile(&app_handle);
        tauri::async_runtime::spawn_blocking(move || {
            super::instances::scope_sync(profile, || {
                if take_startup_sweep() {
                    let result = terminate_stale_harness_processes(&handle);
                    if result.is_err() {
                        super::process::retry_startup_sweep();
                    }
                    result
                } else {
                    log::debug!(
                        "Skipping pre-launch stale Harness sweep: already swept during this launch"
                    );
                    Ok(())
                }
            })
        })
        .await
        .map_err(|error| format!("HARNESS_SWEEP_FAILED: {error}"))??;
    }

    // 端口自愈：自动避让递增（配置端口被占 → 逐级顶高）遗留的非默认端口，
    // 在回落目标（用户手动端口 manual_port，否则默认端口）空闲时回落，避免
    // 端口只增不减、一路从 3080 漂到 3084+（issue #91）。先于
    // wait_for_port_release 探测：既然放弃旧端口，就无需等它释放。
    let heal_target = setting.manual_port.unwrap_or(config::default_port());
    let entry = dsh_binary_path.clone();
    let profile = crate::service::profile::active_profile(&app_handle);
    let heal_target_free = tauri::async_runtime::spawn_blocking(move || {
        super::instances::scope_sync(profile, || {
            wait_for_port_release(host, heal_target, PORT_RELEASE_WAIT);
            prepare_port(host, &entry, heal_target)
        })
    })
    .await
    .map_err(|error| format!("HARNESS_CLEANUP_FAILED: {error}"))??;
    let healed_port = resolve_heal_port(setting.port, heal_target, heal_target_free);
    if healed_port != setting.port {
        log::info!(
            "Harness port healed from {} back to {} (no longer occupied)",
            setting.port,
            healed_port
        );
        setting.port = healed_port;
        super::instances::set_port(setting.port);
    }

    // 端口冲突时从当前值开始逐个递增，并持久化最终选择供所有调用方复用。
    // 注意：上个会话的残留 dsh 进程刚被我们结束/清扫（sweep_orphan、stop、
    // stop_on_exit），TCP 端口释放存在短暂滞后——此刻立刻探测会把“刚释放的
    // 端口”误判为仍占用，从而把配置端口永久顶高（dev 热更新下 3081→3082→…
    // 一路漂移，表现为“端口持续累加 + 首次启动超时、刷新后恢复”）。先留出
    // 窗口等配置端口回落为空闲，再决定是否真的逐级递增。
    // 有界轮询是阻塞等待，交给阻塞线程池，避免占用启动所在的 Tokio 执行线程。
    let port = setting.port;
    let entry = dsh_binary_path.clone();
    let profile = crate::service::profile::active_profile(&app_handle);
    let available_port = tauri::async_runtime::spawn_blocking(move || {
        super::instances::scope_sync(profile, || {
            if port != heal_target {
                wait_for_port_release(host, port, PORT_RELEASE_WAIT);
            }
            find_available_port(host, port, &entry)
        })
    })
    .await
    .map_err(|error| format!("HARNESS_CLEANUP_FAILED: {error}"))??;
    if available_port != setting.port {
        log::info!(
            "Harness port changed from {} to {} because the configured port is occupied",
            setting.port,
            available_port
        );
        setting.port = available_port;
        super::instances::set_port(setting.port);
    }
    super::instances::set_port(setting.port);
    super::instances::set_host(host);
    mark_phase("stale_sweep_and_port", &mut phase_started);

    // 构造环境变量：隔离的 $DSH_HOME + 隐私默认（关闭遥测）
    //
    // 建目录 + 可写性预检（issue #466）：`~/.dsh` 属主不是当前用户时（典型：此前
    // 用 sudo 运行过 dsh，macOS 的 sudo 保留 $HOME），读得到、写不了——dsh 起来后
    // 必然崩在写 cordis.yml/settings.yaml 上，前端只能看到
    // 「Harness exited early: exit status: 1」，完全不可行动。这里提前阻断并给出
    // 可直接粘贴的 chown 指引。
    let dsh_home = config::get_dsh_data_path(&app_handle);
    crate::service::perm::ensure_dir_writable(&dsh_home, "DSH_HOME_MKDIR_FAILED")?;
    // 当前档案目录同样必须在 spawn 前可写：`$DSH_HOME` 可写不代表档案可写——属主
    // 错位可能只落在 `profiles` 或 `profiles/<id>` 上（新建档案要写 `profiles`，
    // 因此父目录不可写同样是致命状态）。
    //
    // 先确保默认档案目录存在（幂等）：desktop::setup 的引导若失败（磁盘/权限抖动）
    // 或本进程没进过 setup，这里兜底。最佳努力：失败只告警，不阻断启动。
    crate::service::profile::ensure_desktop_profile(&app_handle);

    // 预检不创建目录，避免抢先建出半初始化档案（issue #452）。
    crate::service::perm::ensure_writable_path(
        &crate::service::plugin::profile_dir(&app_handle),
        &dsh_home,
        "PROFILE_NOT_WRITABLE",
    )?;

    // 核心 bundle 层自愈（issue #452）：当前档案的 `dsh.profile.bundles` 必须带
    // 桌面端内嵌 web UI 依赖的 `@deepseek-ai/dsh-base` + `@deepseek-ai/dsh-web-app`
    // （顺序即补丁层应用顺序）。档案目录被 CLI/外部初始化过（`dsh plugin add`
    // 对无清单目录只写 dsh-base）、首次初始化中途失败、用户手工编辑清单都会剥掉
    // web 层，此时宿主不提供 webServer/connection/webRuntime，内置插件与市场插件
    // 全部停在 pending，服务启动必然失败——日志只显示「N entries did not
    // activate / waiting for service: webServer」，看不出根因。缺失时按官方 web
    // 模板补齐（只补不删，用户插件条目原样保留），本轮启动即可恢复。必须在
    // 任何插件操作与 spawn 之前做。最佳努力：失败只告警，不阻断启动。
    if let Err(e) = crate::service::profile::ensure_active_profile_core_bundles(&app_handle) {
        log::warn!("ensure active profile core bundles failed: {e}");
    }
    mark_phase("profile_prepare", &mut phase_started);

    // Linux 起步前探测 inotify 监视上限：harness 服务（dsh web）用 chokidar 递归
    // 监视 profile 目录，上限过低会在启动一瞬间抛 ENOSPC 直接退出（issue #116）。
    // 进程无法自我调高该参数，这里只做告警（启动日志 + 读取 run logs 中的环境信息），
    // 前端据服务日志的 ENOSPC 特征给出「调高 fs.inotify.max_user_watches」的针对性提示。
    #[cfg(unix)]
    warn_if_inotify_watch_limit_low();

    // Windows：剥离历史遗留的 `dsh-win-terminal-inspector` 注入行（幂等，官方核心
    // 自 0.1.0-rc.8 起内置 inspector）。最佳努力：失败只告警，不阻断启动。
    if let Err(e) = win_inspector::apply(&app_handle) {
        log::warn!("win32 legacy patch cleanup failed: {e}");
    }
    // 启动时确保 profile 的 .npmrc 写入 confirmModulesPurge=false（幂等、保留
    // 已有配置）。最佳努力：失败只告警，不阻断启动。
    if let Err(e) = crate::service::plugin::ensure_profile_npmrc(&app_handle) {
        log::warn!("ensure profile .npmrc failed: {e}");
    }
    // 弃用插件退役：清单 plugins.depercated 登记的插件若还在档案里，启动前移除。
    // 它们与新核心不兼容，留着会被 loader 展开成启动白屏（Failed to load plugins），
    // 而界面已不列这些 id，用户没有别的卸载入口。最佳努力：失败只告警，不阻断启动。
    if let Err(e) = crate::service::plugin::retire_deprecated_plugins(&app_handle) {
        log::warn!("retire deprecated plugins failed: {e}");
    }
    mark_phase("retire_deprecated_plugins", &mut phase_started);
    if let Err(e) = crate::service::plugin::ensure_internal_plugins(&app_handle).await {
        if crate::service::plugin::is_internal_plugin_startup_failure(&e) {
            log::error!("ensure internal plugins blocked startup: {e}");
            return Err(e);
        }
        log::warn!("ensure internal plugins failed: {e}");
    }
    mark_phase("ensure_internal_plugins", &mut phase_started);
    // 预装插件完整性自检：清单引用的预装插件若在 node_modules 缺失产物，服务
    // 启动时 loader 会对每个缺失插件抛 ERR_MODULE_NOT_FOUND 而整体失败（issue
    // #90，日志特征 `Cannot find package`）。用 `pnpm install` 以现有 manifest +
    // lockfile 为准重建依赖图修复；普通修复失败只告警并给缺失插件记录错误标记
    // （启动失败场景由前端 recovery 对话框兜底，见 service::plugin::recovery），
    // 只有进程清理/协调器失败会作为 Err 传上来并终止启动。
    if let Err(e) = crate::service::plugin::ensure_preset_plugins(&app_handle).await {
        log::error!("ensure preset plugins blocked by unconfirmed process cleanup: {e}");
        return Err(e);
    }
    mark_phase("ensure_preset_plugins", &mut phase_started);
    if let Err(e) = crate::service::core::prepare_active_runtime(&app_handle).await {
        log::error!("prepare active core runtime failed: {e}");
        return Err(e);
    }
    mark_phase("prepare_active_runtime", &mut phase_started);
    let profile = crate::service::profile::active_profile(&app_handle);
    let core_source = crate::service::core::active_source(&app_handle);
    let core_dir = crate::service::core::active_core_dir(&app_handle);
    let local_core_dir =
        (core_source == crate::service::core::CoreSource::Local).then(|| core_dir.clone());
    let plan = LaunchPlan {
        setting,
        profile_root: crate::service::profile::profile_dir_of(&app_handle, &profile),
        profile,
        dsh_binary: dsh_binary_path,
        core_dir,
        local_core_dir,
        dsh_home,
        base: config::get_base_dir(&app_handle),
        bin_dir: crate::service::cli::get_bin_dir(&app_handle),
        pnpm_root: config::get_pnpm_install_path(&app_handle),
        pnpm_binary: config::get_pnpm_binary_path(&app_handle),
        pid_path: super::sweep::harness_pid_path(&app_handle),
        resources: app_handle.path().resource_dir().ok(),
        git_dir: config::get_git_cmd_dir(&app_handle),
        user_pnpm: crate::service::cli::find_user_pnpm(&app_handle),
        core_version: crate::service::core::active_version(&app_handle),
    };
    let notifications = Arc::new(OnceLock::new());
    let _ = notifications.set(app_handle);
    launch_prepared(
        plan,
        (_launch_guard, _transition_guard),
        notifications,
        #[cfg(windows)]
        None,
    )
    .await
}

pub(super) async fn launch_prepared(
    plan: LaunchPlan,
    guards: (LaunchGuard, tokio::sync::OwnedMutexGuard<()>),
    notifications: Arc<OnceLock<crate::AppHandle>>,
    #[cfg(windows)] job: Option<Arc<super::win_spawn::ProcessJob>>,
) -> Result<(), String> {
    let prepared_started = std::time::Instant::now();
    let mut phase_started = prepared_started;
    let mark_phase = |name: &str, phase_started: &mut std::time::Instant| {
        let now = std::time::Instant::now();
        log::info!(
            "STARTUP_PHASE: name={name} ms={} prepared_total={}",
            now.duration_since(*phase_started).as_millis(),
            now.duration_since(prepared_started).as_millis()
        );
        *phase_started = now;
    };
    let LaunchPlan {
        setting,
        profile: active_profile,
        dsh_binary: dsh_binary_path,
        core_dir,
        local_core_dir,
        profile_root,
        dsh_home,
        base,
        bin_dir,
        pnpm_root,
        pnpm_binary,
        pid_path,
        resources,
        git_dir,
        user_pnpm,
        core_version,
    } = plan;
    let native_bridge = if needs_native_bridge(&dsh_binary_path) {
        Some(crate::service::core::prepare_native_bridge(&bin_dir)?)
    } else {
        None
    };
    // 核心自己（及其子进程）访问本机服务时必须绕过用户代理，否则绑定到内网地址后
    // 会被代理截走；no_proxy 的下发与桌面端 reqwest 客户端同源。
    let service_host = setting.service_host();
    let mut envs: HashMap<String, String> = HashMap::new();
    envs.insert(
        "DSH_HOME".to_string(),
        dsh_home.to_string_lossy().into_owned(),
    );
    envs.insert("DSH_TELEMETRY_DISABLED".to_string(), "1".to_string());
    // 上游桌面组合读取 `DSH_CLIENT_VERSION` 作为产品埋点的 resource.service.version
    // 与客户端版本元数据（Electron 壳在打包时注入）。Tauri 壳必须显式下发，否则
    // `desktop-product-telemetry` 行会因缺少 serviceVersion 校验失败，依赖它的
    // `product-analytics` 一直停在 pending。
    envs.insert(
        "DSH_CLIENT_VERSION".to_string(),
        env!("CARGO_PKG_VERSION").to_string(),
    );
    envs.insert("NO_COLOR".to_string(), "1".to_string());
    envs.insert("DSH_WEB_PORT".to_string(), setting.port.to_string());
    // 把服务实际使用的 node 路径显式交给子进程（pnpm/dsh shim 的 DSH_NODE
    // 优先）：市场（dsh-market）等子进程经 PATH 解析 node 可能与桌面端预检
    // 不一致（相对 PATH 条目 / junction / 子进程 PATH 布局差异），导致 pnpm
    // shim 报 "Node.js runtime not found"（issue #121，与 build_plugin_envs
    // 的注入保持一致）。先规范化为绝对路径：相对路径在子进程 CWD 下会解析
    // 到错误位置；已存在（上面校验过）的 node 可安全 canonicalize。用
    // dunce::canonicalize 而不是 std::fs::canonicalize：后者在 Windows 上会
    // 返回 `\\?\` verbatim 前缀，cmd.exe 无法直接启动这种路径，导致 pnpm/dsh
    // shim 报 "The system cannot find the path specified."。
    let node_abs = dunce::canonicalize(super::electron_executable(
        notifications
            .get()
            .ok_or("APP_HANDLE_UNAVAILABLE: launch handle was not set")?,
    )?)
    .map_err(|error| format!("ELECTRON_EXECUTABLE_INVALID: {error}"))?;
    envs.insert(
        "DSH_NODE".to_string(),
        node_abs.to_string_lossy().into_owned(),
    );
    // 把「随包 Electron 可执行文件」本身显式交给插件子进程。
    //
    // `DSH_NODE` 的语义是「用 Node 模式跑 dsh 内核的运行时」，它可以被用户自装的核心
    // 换成别的 Node，并不承诺「这是一个可供插件复用的 GUI Electron」。插件若想复用
    // 宿主 Electron 去拉一个透明置顶窗口（桌宠等），只能靠 `DSH_NODE` 反推，且必须自己
    // 摘掉下面那个 `ELECTRON_RUN_AS_NODE=1`，既不可靠也容易踩坑。
    //
    // `DSH_ELECTRON_PATH` 专门表达这件事：值就是桌面端自己启动 GUI 的同一个二进制，
    // 插件拉起窗口时直接用它、并自行移除 `ELECTRON_RUN_AS_NODE` 即可。与 `DSH_NODE`
    // 同源（同一个 `electron_executable` 结果），不引入第二套路径解析。
    envs.insert(
        "DSH_ELECTRON_PATH".to_string(),
        node_abs.to_string_lossy().into_owned(),
    );
    // 服务进程的可执行文件就是 Electron：不进 Node 模式会以 Chromium 启动，
    // 派生 zygote/gpu/renderer 子进程而根本不执行 dsh（前端只看到端口没人监听）。
    envs.insert("ELECTRON_RUN_AS_NODE".to_string(), "1".to_string());

    // 扩展 PATH，让 dsh 及其子进程能找到 node 与桌面端自动配置的 Git；Windows
    // 上再注入 Git Bash 的 bin 目录：persistent bash（--noprofile --norc）不执行
    // profile 脚本、PATH
    // 完全继承服务进程，若不含 Git 的 usr/bin，ls/sed/find 等 coreutils 全会
    // `command not found`（MSYS 运行时在部分环境下不会自动补 /usr/bin）。
    // 前置应用自身的 shim 目录，使市场（dsh-market）及其子进程通过名字解析的
    // `pnpm`/`dsh` 都命中桌面端 shim，从而受桌面端 pnpm 选版策略管辖
    // （轻量缓解，issue #69 系列）。
    if let Some(node_dir) = node_abs.parent()
        && let Some(existing_path) = std::env::var_os("PATH")
    {
        let git_dirs = win_inspector::git_bash_bin_dirs();
        // 只打印注入的前缀目录，完整 PATH 太长会刷屏
        for dir in &git_dirs {
            log::debug!("harness service PATH prepend: {}", dir.to_string_lossy());
        }
        let mut paths = vec![bin_dir.clone()];
        paths.push(node_dir.to_path_buf());
        if let Some(git_dir) = git_dir {
            log::debug!(
                "harness service Git PATH prepend: {}",
                git_dir.to_string_lossy()
            );
            paths.push(git_dir);
        }
        paths.extend(git_dirs);
        paths.extend(std::env::split_paths(&existing_path));
        if let Ok(new_path) = std::env::join_paths(paths) {
            envs.insert("PATH".to_string(), new_path.to_string_lossy().into_owned());
        }
    }

    // GUI 进程可能启动在 pnpm 安装之前，继承的 PATH 因而没有 npm 全局目录。
    // 直接注入探测到的绝对路径，避免 dsh-market 的 pnpm --version 落到自身 shim
    // 后又因 PATH 看不到真正的 pnpm（issue #139）。
    if let Some(user_pnpm) = user_pnpm.as_deref() {
        // Unix mise shim 依赖调用路径中的 argv[0]；只做字面绝对化，不能解析
        // `pnpm -> mise` 链接。Windows 仍由同一辅助函数处理连接点与 `\\?\`。
        if let Some(pnpm_value) = crate::service::cli::pnpm_env_value(user_pnpm, &bin_dir) {
            envs.insert("DSH_PNPM".to_string(), pnpm_value);
        }
    }
    if let Some(handle) = notifications.get() {
        crate::service::toolchain::apply_to_env(handle, Some(&active_profile), &mut envs);
    }

    // 让市场子进程的 pnpm 与桌面端同一套受控策略（store 主版本感知、避免落到系统
    // homebrew pnpm）。与插件安装路径的 ensure_pnpm 版本感知一致，但启动阶段绝不
    // 触发下载；捆绑版未安装或与 store 不匹配时不注入（交由用户 pnpm）。探测被正常
    // 安装占住或探针自身失败只告警，只有进程清理未确认才终止启动。
    match crate::service::plugin::harness_prefer_bundled_pnpm_from(
        &profile_root,
        &pnpm_root,
        &pnpm_binary,
        user_pnpm.as_deref(),
        &node_abs,
        &bin_dir,
    )
    .await
    {
        Ok(true) => {
            envs.insert("DSH_PREFER_BUNDLED_PNPM".to_string(), "1".to_string());
        }
        Ok(false) => {}
        Err(e) if crate::service::plugin::is_process_cleanup_failure(&e) => {
            log::error!("prefer bundled pnpm blocked by unconfirmed process cleanup: {e}");
            return Err(e);
        }
        Err(e) => log::warn!("prefer bundled pnpm probe failed, keeping user pnpm: {e}"),
    }

    // 桌面端代理设置（issue #110）：核心（dsh-http-proxy）在启动时读
    // `http_proxy` / `https_proxy` / `no_proxy` 发布代理策略，再给**它自己** spawn
    // 的子进程补 `NODE_USE_ENV_PROXY`；桌面端 spawn 的这个服务进程不在那条链路上，
    // 必须显式下发，否则配置页的代理只作用于桌面端自身的下载与更新请求。
    // 最佳努力：空值返回空 map，不覆盖用户已有的同名环境变量。
    envs.extend(config::proxy::proxy_child_env(&setting.proxy_url, service_host));

    envs.insert("DSH_TAURI_EMBEDDED".to_string(), "0".to_string());
    envs.insert("DSH_TAURI_DESKTOP".to_string(), "1".to_string());
    if let Some(local_core_dir) = local_core_dir.as_deref() {
        let additions = crate::service::core::local_core_native_node_paths(local_core_dir);
        if let Some(value) = append_node_path(std::env::var_os("NODE_PATH").as_deref(), &additions)
        {
            log::info!(
                "Added local core native package directories to NODE_PATH: {}",
                additions
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            envs.insert(
                "NODE_PATH".to_string(),
                value.to_string_lossy().into_owned(),
            );
        }
    }
    if let Some(version) = core_version.as_deref() {
        envs.insert("DSH_TAURI_CORE_VERSION".to_string(), version.to_string());
    }

    // issue #1064 / #1531：AppImage 注入的旧库与 Python 运行时不能泄漏给核心进程及其
    // 拉起的外部应用。Python 两项是覆盖式环境表表达不了的「移除」，只能在 spawn 边界
    // 用 env_remove / 环境块剔除落地，两侧（Unix Command、Windows CreateProcessW）都要覆盖。
    #[cfg(target_os = "linux")]
    let appimage_library_path = crate::utils::child_library_path(
        std::env::var_os("APPDIR").as_deref(),
        std::env::var_os("LD_LIBRARY_PATH").as_deref(),
    );
    // 保留的条目直接进覆盖式环境表；需要「移除」的条目只能在 spawn 边界剔除。
    let mut removed_env: Vec<&str> = Vec::new();
    let appdir = std::env::var_os("APPDIR");
    for name in ["PYTHONHOME", "PYTHONPATH"] {
        let value = std::env::var_os(name);
        match crate::utils::appimage_python_env(appdir.as_deref(), name, value.as_deref()) {
            Some(Some(kept)) => {
                envs.insert(name.to_string(), kept.to_string_lossy().into_owned());
            }
            Some(None) => removed_env.push(name),
            None => {}
        }
    }

    // 日志文件（前端日志面板读取）。
    // 每次真实启动前轮转：只保留最近 3 次启动的日志，旧文件后退为
    // `dsh-web.log.1` / `dsh-web.log.2`，避免单文件随多次启动无限增长。
    let log_path = config::service_log_path_from(&base, Some(&active_profile));
    fs::create_dir_all(log_path.parent().unwrap_or(std::path::Path::new(".")))
        .map_err(|e| format!("LOG_DIR_MKDIR_FAILED: create log dir failed: {e}"))?;
    rotate_service_log(&log_path, 3);

    // 补丁层悬空 insert 预检：手写的 `insert` 条目在包被卸载（市场会拒绝卸载
    // 「仍被用户补丁引用」的插件，用户于是改走手工删依赖 / pnpm remove）或本地
    // `link:` 源被删后仍留在补丁层里，loader 会在 import 时抛 ERR_MODULE_NOT_FOUND，
    // 让整棵插件树加载失败——应用彻底起不来，用户只看到一坨 Node 堆栈。上游契约
    // 是「补丁文件存在却应用不了就大声失败」，这里不改变契约，只把同一结果提前成
    // 一条可操作的错误（哪个文件、哪一行、哪个包），错误页据此给出「移除悬空条目」
    // 的一键恢复。必须在所有插件自愈之后：那些步骤会改变安装状态。
    // 旧版桌面端禁用 bundle 时只写 patch，可能留下「bundle 仍选中但条目全部禁用」的
    // 状态；在插件依赖自愈后修复，避免组合包的 UI 覆盖层继续生效。
    let reconciliation = async {
        let _operation = crate::service::plugin::acquire_operation_lock().await?;
        let _process = crate::service::plugin::acquire_process_lock().await?;
        crate::service::plugin::disable::reconcile_disabled_bundles(&profile_root)
    }
    .await;
    match reconciliation {
        Ok(repaired) if !repaired.is_empty() => {
            log::info!("reconciled disabled plugin bundles: {}", repaired.join(", "));
        }
        Ok(_) => {}
        Err(e) => log::warn!("reconcile disabled plugin bundles failed: {e}"),
    }
    if let Err(e) = crate::service::plugin::preflight_patch_entries_at(
        &profile_root,
        &dsh_home,
        Some(&dsh_binary_path),
    ) {
        log::error!("patch layer entry preflight failed: {e}");
        return Err(e);
    }
    mark_phase("patch_entry_preflight", &mut phase_started);

    // 先问运行时自己：Electron 的 V8 cage 会把超出的请求静默钳住，不问就会把
    // 「已下发 15000」当成「已生效 15000」（issue #1631）。
    let runtime_cap = super::runtime::runtime_heap_cap(&node_abs).await;
    let inherited_heap_mb = super::heap::node_options_heap_limit_mb();
    let inherited_heap_flags = super::heap::node_options_has_heap_flags_env();
    let requested_heap_mb = super::heap::resolve_heap_limit_mb(
        setting.harness_max_heap_mb,
        inherited_heap_flags,
        super::heap::physical_memory_mb(),
    );
    let (heap_mb, runtime_clamped) =
        super::heap::clamp_launch_request(requested_heap_mb, inherited_heap_mb, runtime_cap);
    // 命令行 `--max-old-space-size` 压得住 NODE_OPTIONS 里的同名 flag，却压不住
    // `--max-old-space-size-percentage`（V8 实测：只写 percentage 时命令行上限被
    // 完全无视）。既然这次要显式下发用户设置，就把继承来的堆 flag 从子进程环境里
    // 摘掉——只删堆相关项，`--require` 等其余选项原样保留；否则「已设置 16384」
    // 仍可能是一句谎话。
    if super::heap::heap_option_arg(heap_mb).is_some()
        && let Ok(node_options) = std::env::var("NODE_OPTIONS")
        && super::heap::node_options_has_heap_flags(&node_options)
    {
        let stripped = super::heap::node_options_without_heap_flags(&node_options);
        log::info!(
            "Dropped inherited heap flags from NODE_OPTIONS for the Harness process (kept={:?})",
            stripped
        );
        envs.insert("NODE_OPTIONS".to_string(), stripped.unwrap_or_default());
    }
    // 提示里说的上限必须与进程真正拿到的上限一致，否则用户会看到「已设置 8192
    // 还提示 8192」这种自相矛盾的诊断（详见 heap.rs 的优先级说明）。
    match super::heap::effective_limit_mb(heap_mb, inherited_heap_mb) {
        Some(mb) => log::info!(
            "Starting Harness process with effective heap limit {mb} MB (requested={requested_heap_mb:?}, runtime_cap={:?}, runtime_enforced={:?}, runtime_clamped={runtime_clamped}, configured={:?}, inherited_from_node_options={:?})",
            runtime_cap.map(|cap| cap.max_request_mb),
            runtime_cap.map(|cap| cap.enforced_mb),
            setting.harness_max_heap_mb,
            inherited_heap_mb
        ),
        None if inherited_heap_flags => log::info!(
            "Starting Harness process with the heap limit inherited from NODE_OPTIONS (configured={:?})",
            setting.harness_max_heap_mb
        ),
        None => log::info!(
            "Starting Harness process with the Node default heap limit (configured={:?}, inherited_from_node_options={:?})",
            setting.harness_max_heap_mb,
            inherited_heap_mb
        ),
    }

    // dsh 的 Loader 在插件 dispose 时会把组合后的整棵 entry 树回写进
    // `cordis.yml`（dsh-app-boot：plugin self-disposing persists the current
    // tree）。上一轮被杀/崩溃的 dsh 若在「新进程 prepareProfile 重置之后、
    // Include 读取之前」完成回写，新 boot 会读到已含 bundle 组合行的文件，
    // 再叠加同一批 patch → duplicate loader entry（本会话实测特征
    // `duplicate loader entry id: dsh-tauri-worktree`）。spawn 前最后一刻重置
    // profile 根关闭常见窗口；回写恰好落在探测窗口内的残余竞态由下方
    // Windows 分支的「早期退出重试」兜底。
    reset_active_profile_root(&profile_root);

    // 本地插件热重载：把已挂载的本地路径插件源码目录折算成桌面端独占的补丁层，
    // 随启动以 `--patch` 注入核心 HMR（本地插件没有版本号可升级，改源码即时生效）。
    // 该层只在本次进程有效，每次启动都要按当前安装状态重算；没有本地插件时不传
    // `--patch`（指向不存在的文件会让核心在读取补丁层时直接失败）。
    let hmr_patch = crate::service::plugin::local_plugin_hmr_sync_at(
        &base,
        &profile_root,
        resources.as_deref(),
        setting.local_plugin_hmr,
    );
    if let Some(path) = hmr_patch.as_deref() {
        log::info!("Injecting local plugin HMR layer: {}", path.display());
    }

    if let Some(parent) = pid_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let port = setting.port;
    mark_phase("pre_spawn_setup", &mut phase_started);
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("harness-startup".into())
        .spawn(move || {
            super::instances::scope_sync(active_profile.clone(), || {
                let mut started = Some(started_tx);
                let exit_pid_path = pid_path.clone();
                let result = supervise_harness(
                    |pid, code, report_path| {
                        let released = on_owned_process_exit_at(
                            pid,
                            |_| {
                                if let Some(report_path) = report_path {
                                    log_fatal_report(&log_path, report_path);
                                }
                                code
                            },
                            |payload| {
                                if let Some(app) = notifications.get() {
                                    status::emit_status(app);
                                    super::instances::emit(
                                        app,
                                        HARNESS_PROCESS_EXITED_EVENT,
                                        payload,
                                    );
                                }
                            },
                        );
                        if released.is_some() {
                            super::daemon::remove_marker_for_pid(&exit_pid_path, pid);
                        }
                    },
                    &log_path,
                    &mut started,
                    guards,
                    |report_path| {
                        let use_system_ca = should_use_system_ca(
                            &node_abs,
                            config::get_node_version_of_path(&node_abs).as_deref(),
                        );
                        let mut args = build_harness_args(
                            &dsh_binary_path,
                            &active_profile,
                            hmr_patch.as_deref(),
                            service_host,
                            port,
                            heap_mb,
                            report_path,
                            use_system_ca,
                        );
                        if let Some(bridge) = &native_bridge {
                            args.splice(
                                0..0,
                                [
                                    OsString::from("--require"),
                                    bridge.as_os_str().to_os_string(),
                                ],
                            );
                        }
                        #[cfg(windows)]
                        {
                            use std::os::windows::io::{FromRawHandle, OwnedHandle};
                            let spawned = if let Some(job) = job.as_deref() {
                                super::win_spawn::spawn_with_hidden_console_in_job(
                                    &node_abs,
                                    &args,
                                    Some(&core_dir),
                                    &envs,
                                    job,
                                    &removed_env,
                                )
                            } else {
                                super::win_spawn::spawn_with_hidden_console_owned(
                                    &node_abs,
                                    &args,
                                    Some(&core_dir),
                                    &envs,
                                    &removed_env,
                                )
                            };
                            let (stdout, stderr, pid, handle) = spawned
                                .map_err(|error| format!("PROCESS_START_FAILED: {error}"))?;
                            let handle = Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) });
                            let signature =
                                spawn_output_readers(Some(stdout), Some(stderr), log_path.clone());
                            Ok((
                                OwnedProcess {
                                    pid,
                                    handle: handle.clone(),
                                },
                                handle,
                                signature,
                            ))
                        }
                        #[cfg(unix)]
                        {
                            use std::os::unix::process::CommandExt;
                            let mut command = Command::new(&node_abs);
                            command
                                .args(args)
                                .envs(&envs)
                                .current_dir(&core_dir)
                                .stdin(Stdio::null());
                            #[cfg(target_os = "linux")]
                            if let Some(path) = &appimage_library_path {
                                command.env("LD_LIBRARY_PATH", path);
                            }
                            for name in &removed_env {
                                command.env_remove(name);
                            }
                            if super::daemon::isolated_harness_enabled() {
                                let log = fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(&log_path)
                                    .map_err(|error| {
                                        format!("PROCESS_START_FAILED: open Harness log: {error}")
                                    })?;
                                let stderr_log = log.try_clone().map_err(|error| {
                                    format!(
                                        "PROCESS_START_FAILED: duplicate Harness log handle: {error}"
                                    )
                                })?;
                                let start_offset =
                                    log.metadata().map(|meta| meta.len()).unwrap_or(0);
                                command
                                    .stdout(Stdio::from(log))
                                    .stderr(Stdio::from(stderr_log));
                                unsafe {
                                    command.pre_exec(|| {
                                        if libc::setsid() == -1 {
                                            Err(std::io::Error::last_os_error())
                                        } else {
                                            Ok(())
                                        }
                                    });
                                }
                                let mut child = command
                                    .spawn()
                                    .map_err(|error| format!("PROCESS_START_FAILED: {error}"))?;
                                let pid = child.id();
                                let marker = super::daemon::HarnessMarker {
                                    pid,
                                    port,
                                    launch_url: None,
                                };
                                if let Err(error) = super::daemon::write_marker(&pid_path, &marker)
                                {
                                    let _ = child.kill();
                                    let _ = child.wait();
                                    return Err(format!(
                                        "HARNESS_MARKER_WRITE_FAILED: {}: {error}",
                                        pid_path.display()
                                    ));
                                }
                                let signature = super::utils::spawn_detached_output_reader(
                                    log_path.clone(),
                                    start_offset,
                                    pid,
                                    port,
                                    pid_path.clone(),
                                );
                                Ok((OwnedProcess { pid }, child, signature))
                            } else {
                                command
                                    .stdout(Stdio::piped())
                                    .stderr(Stdio::piped())
                                    .process_group(0);
                                let mut child = command
                                    .spawn()
                                    .map_err(|error| format!("PROCESS_START_FAILED: {error}"))?;
                                let pid = child.id();
                                let signature = spawn_output_readers(
                                    child.stdout.take(),
                                    child.stderr.take(),
                                    log_path.clone(),
                                );
                                Ok((OwnedProcess { pid }, child, signature))
                            }
                        }
                    },
                    || reset_active_profile_root(&profile_root),
                    |pid| {
                        super::daemon::persist_marker(&pid_path, pid, port);
                    },
                    wait_harness,
                );
                if let Err(error) = result {
                    log::error!("Harness startup supervisor failed: {error}");
                    if let Some(started) = started.take() {
                        let _ = started.send(Err(error));
                    }
                }
            });
        })
        .map_err(|error| format!("PROCESS_START_FAILED: spawn startup supervisor: {error}"))?;
    let result = started_rx
        .await
        .map_err(|error| format!("PROCESS_START_FAILED: startup supervisor ended: {error}"))?;
    mark_phase("spawn_and_register", &mut phase_started);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupied_port_advances_to_a_free_port() {
        let mut checked = Vec::new();
        let selected = find_available_port_by(3080, |port| {
            checked.push(port);
            Ok(port < 3082)
        })
        .expect("find next free port");

        assert_eq!(selected, 3082);
        assert_eq!(checked, vec![3080, 3081, 3082]);
    }

    #[test]
    fn occupied_port_reports_exhaustion_at_max_port() {
        let error = find_available_port_by(u16::MAX, |_| Ok(true)).expect_err("port exhaustion");
        assert!(error.starts_with("PORT_EXHAUSTED:"));
    }

    #[test]
    fn confirmed_orphan_cleanup_failure_does_not_advance_port() {
        let mut checked = Vec::new();
        let error = find_available_port_by(3080, |port| {
            checked.push(port);
            Err("HARNESS_CLEANUP_FAILED: retained listener".to_string())
        })
        .unwrap_err();
        assert_eq!(error, "HARNESS_CLEANUP_FAILED: retained listener");
        assert_eq!(checked, vec![3080]);
    }

    #[test]
    fn directory_core_receives_the_native_bridge_on_linux() {
        let binary = Path::new("/opt/dsh/node_modules/@deepseek-ai/dsh/lib/bin.js");
        assert_eq!(needs_native_bridge(binary), cfg!(target_os = "linux"));
    }

    #[test]
    fn archived_core_always_receives_the_native_bridge() {
        let binary = Path::new("/opt/core/core-linux-x64.asar/node_modules/@deepseek-ai/dsh/lib/bin.js");
        assert!(needs_native_bridge(binary));
    }

    fn text_args(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    /// `--patch` 必须排在子命令参数之前：`dsh` 的选项收集器在遇到第一个非选项
    /// 参数（内层应用名）之后会把剩余参数整段透传，排在其后的 `--patch` 会被内层
    /// 应用判为未知选项并立刻退出（实测）。
    #[test]
    fn patch_layer_argument_precedes_the_port_flags() {
        let patch = Path::new("D:/app-data/cordis.hmr.patch.yml");
        let args = build_harness_args(
            Path::new("D:/core/lib/bin.js"),
            "tauri",
            Some(patch),
            None,
            3080,
            None,
            Path::new("D:/app-data/logs/fatal.json"),
            false,
        );
        assert_eq!(
            text_args(&args),
            vec![
                "--report-on-fatalerror".to_string(),
                "--report-directory=D:/app-data/logs".to_string(),
                "--report-filename=fatal.json".to_string(),
                "D:/core/lib/bin.js".to_string(),
                "--profile".to_string(),
                "tauri".to_string(),
                "--patch".to_string(),
                "D:/app-data/cordis.hmr.patch.yml".to_string(),
                "--port".to_string(),
                "3080".to_string(),
                "--no-open".to_string(),
            ]
        );
    }

    #[test]
    fn host_argument_is_passed_only_for_a_concrete_bind_address() {
        let args = build_harness_args(
            Path::new("D:/core/lib/bin.js"),
            "tauri",
            None,
            Some("192.168.1.20".parse().unwrap()),
            4000,
            None,
            Path::new("D:/logs/fatal.json"),
            false,
        );
        assert_eq!(
            text_args(&args),
            vec![
                "--report-on-fatalerror".to_string(),
                "--report-directory=D:/logs".to_string(),
                "--report-filename=fatal.json".to_string(),
                "D:/core/lib/bin.js".to_string(),
                "--profile".to_string(),
                "tauri".to_string(),
                "--host".to_string(),
                "192.168.1.20".to_string(),
                "--port".to_string(),
                "4000".to_string(),
                "--no-open".to_string(),
            ]
        );

        let ipv6 = text_args(&build_harness_args(
            Path::new("D:/core/lib/bin.js"),
            "tauri",
            None,
            Some("::1".parse().unwrap()),
            4000,
            None,
            Path::new("D:/logs/fatal.json"),
            false,
        ));
        assert!(ipv6.windows(2).any(|pair| pair[0] == "--host" && pair[1] == "::1"));
    }

    #[test]
    fn desktop_carrier_keeps_original_entry_and_host_arguments() {
        let bin = Path::new("D:/core/lib/bin.js");
        let args = build_harness_args(
            bin,
            "desktop",
            Some(Path::new("D:/patch.yml")),
            None,
            3080,
            Some(4096),
            Path::new("D:/fatal.json"),
            false,
        );
        let text = text_args(&args);
        assert_eq!(text[0], "--max-old-space-size=4096");
        assert_eq!(
            &args[4..6],
            &crate::service::profile::carrier_node_args(true)
        );
        assert_eq!(
            &text[6..],
            [
                "D:/core/lib/bin.js",
                "--profile",
                "desktop",
                "--patch",
                "D:/patch.yml",
                "--port",
                "3080",
                "--no-open"
            ]
        );
    }

    #[test]
    fn fatal_report_flags_precede_the_script_path() {
        let args = build_harness_args(
            Path::new("D:/core/lib/bin.js"),
            "tauri",
            None,
            None,
            3081,
            None,
            Path::new("D:/用户 data/logs/fatal.json"),
            false,
        );
        let text = text_args(&args);
        assert_eq!(text[0], "--report-on-fatalerror");
        assert_eq!(text[1], "--report-directory=D:/用户 data/logs");
        assert_eq!(text[2], "--report-filename=fatal.json");
        assert_eq!(text[3], "D:/core/lib/bin.js");
    }

    #[test]
    fn fatal_report_paths_are_distinct_for_each_spawn_attempt() {
        let log = Path::new("D:/用户 data/logs/dsh-web.log");
        let first = fatal_report_path(log);
        let second = fatal_report_path(log);
        assert_eq!(first.parent(), Some(Path::new("D:/用户 data/logs")));
        assert_eq!(first.extension(), Some(std::ffi::OsStr::new("json")));
        assert_ne!(first, second);
    }

    #[test]
    fn fatal_report_log_only_names_this_attempts_existing_file_without_reading_it() {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("dsh-web.log");
        fs::write(&log, "existing error\n").unwrap();
        let stale = fatal_report_path(&log);
        fs::write(&stale, b"secret environment").unwrap();
        let report = fatal_report_path(&log);
        log_fatal_report(&log, &report);
        assert_eq!(fs::read_to_string(&log).unwrap(), "existing error\n");
        fs::create_dir(&report).unwrap();
        log_fatal_report(&log, &report);
        assert_eq!(fs::read_to_string(&log).unwrap(), "existing error\n");
        fs::remove_dir(&report).unwrap();
        fs::write(&report, b"\xffsecret environment").unwrap();
        log_fatal_report(&log, &report);
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!(
                "existing error\nERROR HARNESS_FATAL_REPORT: {}\n",
                report.display()
            )
        );
    }

    #[test]
    fn heap_option_stays_ahead_of_the_script_path() {
        let args = build_harness_args(
            Path::new("D:/core/lib/bin.js"),
            "tauri",
            None,
            None,
            3081,
            Some(4096),
            Path::new("D:/logs/fatal.json"),
            false,
        );
        let text = text_args(&args);
        assert_eq!(text[0], "--max-old-space-size=4096");
        assert_eq!(text[1], "--report-on-fatalerror");
        assert_eq!(text[4], "D:/core/lib/bin.js");
        assert!(!text.contains(&"--patch".to_string()));
    }

    /// issue #1530：`--use-system-ca` 是 Node 的进程级选项，必须落在脚本路径之前；
    /// 落到脚本之后会被当成 dsh 的业务参数。桌面载体（--input-type/--eval）同理。
    #[test]
    fn system_ca_flag_precedes_the_script_path() {
        let bin = Path::new("D:/core/lib/bin.js");
        let plain = text_args(&build_harness_args(
            bin,
            "tauri",
            None,
            None,
            3080,
            None,
            Path::new("D:/logs/fatal.json"),
            true,
        ));
        assert_eq!(plain[3], "--use-system-ca");
        assert_eq!(plain[4], "D:/core/lib/bin.js");

        let carrier = text_args(&build_harness_args(
            bin,
            "desktop",
            None,
            None,
            3080,
            None,
            Path::new("D:/logs/fatal.json"),
            true,
        ));
        assert_eq!(carrier[5], "--use-system-ca");
        assert_eq!(carrier[6], "D:/core/lib/bin.js");
    }

    /// 幂等：环境已给过该 flag 时不再追加，但参数布局（脚本之前）不变。
    #[test]
    fn system_ca_flag_is_not_duplicated_when_already_inherited() {
        assert!(node_options_has_system_ca_flag("--use-system-ca"));
        assert!(node_options_has_system_ca_flag(
            "--trace-warnings --use-system-ca --max-old-space-size=4096"
        ));
        assert!(node_options_has_system_ca_flag("'--use-system-ca'"));
        assert!(!node_options_has_system_ca_flag("--trace-warnings"));
        assert!(!node_options_has_system_ca_flag("--use-system-ca-enabled"));
        assert!(!node_options_has_system_ca_flag(""));
    }

    /// Node < 22.15 不认识该 flag，注入会让核心直接退出，必须降级为不注入。
    ///
    /// 这里只防“炸”，不保证“给了开关就有效果”：门槛只看运行时认不认这个开关
    /// （Node 23.8 认得，但只有 Windows 与 macOS 接上了实现）。
    #[test]
    fn system_ca_flag_only_applies_to_supported_runtimes() {
        assert!(system_ca_supported(Some("24.21.0")));
        assert!(system_ca_supported(Some("22.15.0")));
        assert!(system_ca_supported(Some("v22.15.0")));
        assert!(!system_ca_supported(Some("22.14.9")));
        assert!(!system_ca_supported(Some("20.11.1")));
        assert!(!system_ca_supported(None));
        assert!(!system_ca_supported(Some("not-a-version")));
        // 23.5–23.7 根本没有这个开关：注入会让核心直接退出。
        assert!(!system_ca_supported(Some("23.5.0")));
        assert!(!system_ca_supported(Some("23.7.0")));
    }

    struct SupervisedNode {
        root: tempfile::TempDir,
        instance: std::sync::Arc<super::super::instances::Instance>,
        started: Option<tokio::sync::oneshot::Receiver<Result<(), String>>>,
        finished: std::sync::mpsc::Receiver<Result<(), String>>,
        worker: Option<std::thread::JoinHandle<()>>,
        attempts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        spawned: std::sync::Arc<std::sync::Mutex<Option<OwnedProcess>>>,
        resets: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        transition: std::sync::Arc<tokio::sync::Mutex<()>>,
        probe_entered: std::sync::mpsc::Receiver<()>,
        probe_release: Option<std::sync::mpsc::Sender<()>>,
    }

    impl SupervisedNode {
        fn new(script: &str) -> Self {
            Self::with_probe(script, 0, false)
        }

        fn with_probe(script: &str, reader: usize, early_exit: bool) -> Self {
            use std::sync::{Arc, Mutex, atomic::AtomicUsize};

            let node = crate::service::workflow::test_runtime_executable()
                .expect("bundled Electron runtime required for supervisor tests");
            let root = tempfile::tempdir().unwrap();
            let path = root.path().to_path_buf();
            let script_path = path.join("fixture.cjs");
            fs::write(&script_path, script).unwrap();
            fs::create_dir_all(path.join("AppData/Local")).unwrap();
            fs::create_dir_all(path.join("AppData/Roaming")).unwrap();
            let envs: HashMap<String, String> = HashMap::from([
                ("HOME".into(), path.to_string_lossy().into_owned()),
                ("USERPROFILE".into(), path.to_string_lossy().into_owned()),
                (
                    "APPDATA".into(),
                    path.join("AppData/Roaming").to_string_lossy().into_owned(),
                ),
                (
                    "LOCALAPPDATA".into(),
                    path.join("AppData/Local").to_string_lossy().into_owned(),
                ),
                ("DSH_E2E_HOME".into(), path.to_string_lossy().into_owned()),
                ("ELECTRON_RUN_AS_NODE".into(), "1".into()),
                ("NODE_OPTIONS".into(), String::new()),
                ("NODE_PATH".into(), String::new()),
            ]);
            let profile = format!("supervisor-{}", path.file_name().unwrap().to_string_lossy());
            let instance = super::super::instances::instance_of(&profile);
            instance.launching.store(true, Ordering::SeqCst);
            *instance.status.lock().unwrap() = status::Status::Starting;
            let attempts = Arc::new(AtomicUsize::new(0));
            let resets = Arc::new(AtomicUsize::new(0));
            let transition = Arc::new(tokio::sync::Mutex::new(()));
            let guards = (
                LaunchGuard(instance.launching.clone()),
                transition.clone().try_lock_owned().unwrap(),
            );
            let (started_tx, started_rx) = tokio::sync::oneshot::channel();
            let (finished_tx, finished) = std::sync::mpsc::channel();
            let (probe_entered_tx, probe_entered) = std::sync::mpsc::channel();
            let (probe_release, probe_release_rx) = std::sync::mpsc::channel();
            let spawned = Arc::new(Mutex::new(None));
            let spawned_process = spawned.clone();
            let spawn_count = attempts.clone();
            let reset_count = resets.clone();
            let worker = std::thread::spawn(move || {
                let log = path.join("dsh-web.log");
                let mut started = Some(started_tx);
                let mut probe_entered_tx = Some(probe_entered_tx);
                let result = super::super::utils::with_output_reader_failure(reader, || {
                    super::super::instances::scope_sync(profile, || {
                        supervise_harness(
                            |pid, code, report_path| {
                                on_owned_process_exit_at(
                                    pid,
                                    |_| {
                                        if let Some(report_path) = report_path {
                                            log_fatal_report(&log, report_path);
                                        }
                                        code
                                    },
                                    |_| {},
                                );
                            },
                            &log,
                            &mut started,
                            guards,
                            |_| {
                                if spawn_count.fetch_add(1, Ordering::SeqCst) > 0
                                    && !fs::read_to_string(path.join("cordis.yml"))
                                        .unwrap()
                                        .ends_with("\n[]\n")
                                {
                                    return Err("FIXTURE_PROFILE_NOT_RESET: stale root".into());
                                }
                                if path.join("fail-next-spawn").exists() {
                                    return Err(
                                        "PROCESS_START_FAILED: fixture retry spawn failure".into(),
                                    );
                                }
                                fs::write(path.join("cordis.yml"), "- stale-loader-entry\n")
                                    .unwrap();
                                #[cfg(windows)]
                                {
                                    use std::os::windows::io::{FromRawHandle, OwnedHandle};
                                    let (stdout, stderr, pid, handle) =
                                        super::super::win_spawn::spawn_with_hidden_console_owned(
                                            &node,
                                            &[script_path.clone().into_os_string()],
                                            Some(&path),
                                            &envs,
                                            &[],
                                        )
                                        .map_err(
                                            |error| format!("PROCESS_START_FAILED: {error}"),
                                        )?;
                                    let handle =
                                        Arc::new(unsafe { OwnedHandle::from_raw_handle(handle) });
                                    let owned = OwnedProcess {
                                        pid,
                                        handle: handle.clone(),
                                    };
                                    *spawned_process.lock().unwrap() = Some(owned.clone());
                                    let signature = spawn_output_readers(
                                        Some(stdout),
                                        Some(stderr),
                                        log.clone(),
                                    );
                                    Ok((owned, handle, signature))
                                }
                                #[cfg(unix)]
                                {
                                    use std::os::unix::process::CommandExt;
                                    let mut child = Command::new(&node)
                                        .arg(&script_path)
                                        .envs(&envs)
                                        .current_dir(&path)
                                        .stdin(Stdio::null())
                                        .stdout(Stdio::piped())
                                        .stderr(Stdio::piped())
                                        .process_group(0)
                                        .spawn()
                                        .map_err(|error| {
                                            format!("PROCESS_START_FAILED: {error}")
                                        })?;
                                    let pid = child.id();
                                    *spawned_process.lock().unwrap() = Some(OwnedProcess { pid });
                                    let signature = spawn_output_readers(
                                        child.stdout.take(),
                                        child.stderr.take(),
                                        log.clone(),
                                    );
                                    Ok((OwnedProcess { pid }, child, signature))
                                }
                            },
                            || {
                                reset_count.fetch_add(1, Ordering::SeqCst);
                                reset_active_profile_root(&path);
                            },
                            |pid| fs::write(path.join("harness.pid"), pid.to_string()).unwrap(),
                            |child, timeout| {
                                if let Some(entered) = probe_entered_tx.take() {
                                    entered.send(()).unwrap();
                                    probe_release_rx.recv().map_err(|error| {
                                        format!("FIXTURE_PROBE_RELEASE_FAILED: {error}")
                                    })?;
                                }
                                if early_exit {
                                    let exited = wait_harness(
                                        child,
                                        Some(std::time::Duration::from_secs(20)),
                                    )?;
                                    assert!(exited.is_some(), "fixture must exit before probe returns");
                                    Ok(exited)
                                } else {
                                    wait_harness(child, timeout)
                                }
                            },
                        )
                    })
                });
                if let Some(started) = started.take() {
                    let _ = started.send(result.clone());
                }
                finished_tx.send(result).unwrap();
            });
            Self {
                root,
                instance,
                started: Some(started_rx),
                finished,
                worker: Some(worker),
                attempts,
                spawned,
                resets,
                transition,
                probe_entered,
                probe_release: Some(probe_release),
            }
        }

        fn acknowledge(&mut self) {
            self.probe_entered
                .recv_timeout(std::time::Duration::from_secs(20))
                .expect("fixture must spawn, register, and enter the startup probe");
            self.started
                .take()
                .unwrap()
                .try_recv()
                .expect("spawn acknowledgement must precede the blocked startup probe")
                .expect("fixture must spawn and register");
        }

        fn release_probe(&mut self) {
            if let Some(release) = self.probe_release.take() {
                let _ = release.send(());
            }
        }

        /// 等待日志里出现全部片段：deadline 是「多久没有新进展」，不是绝对上限。
        ///
        /// fixture 一口气写满两根管道（约 1 MiB），CI 上读端调度快慢能差一个数量级；
        /// 固定 6 秒绝对等待会把「慢」判成「挂」（issue #1384）。这里每看到日志增长就
        /// 重新计时，真卡死（不再增长）才失败，并把已读字节数带进失败信息。
        fn wait_for_log(&self, needles: &[&str]) {
            const IDLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);
            let log = self.root.path().join("dsh-web.log");
            let mut seen = 0usize;
            let mut deadline = std::time::Instant::now() + IDLE_LIMIT;
            loop {
                let text = fs::read_to_string(&log).unwrap_or_default();
                if needles.iter().all(|needle| text.contains(needle)) {
                    return;
                }
                if text.len() > seen {
                    seen = text.len();
                    deadline = std::time::Instant::now() + IDLE_LIMIT;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "supervisor fixture log stalled at {seen} bytes without {:?}",
                    needles
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }

        /// 等待 supervisor 释放核心转换锁：直接等这把锁（带上界），不再轮询布尔状态。
        ///
        /// 守卫的释放顺序是「启动守卫 → 转换锁」，因此拿到锁即等于 `launching` 已复位，
        /// 既是有明确上界的事件等待，也不再依赖轮询间隔的运气。
        fn wait_transition_released(&self) {
            let guard = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap()
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(20), self.transition.lock())
                        .await
                })
                .expect("supervisor must release the core transition");
            drop(guard);
        }

        fn cancel(&self) -> Result<(), String> {
            let owned = {
                let mut slot = self
                    .instance
                    .process
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                self.instance.launching.store(false, Ordering::SeqCst);
                slot.take()
            };
            if let Some(owned) = owned {
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsRawHandle;
                    super::super::process::terminate_windows_process(
                        owned.pid,
                        owned.handle.as_raw_handle(),
                        super::super::process::kill_pid_tree,
                    )?;
                }
                #[cfg(unix)]
                super::super::process::kill_pid_tree(owned.pid);
            }
            Ok(())
        }

        fn finish(&mut self) -> Result<(), String> {
            self.release_probe();
            let result = self
                .finished
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("supervisor must finish and reap its child");
            self.worker.take().unwrap().join().unwrap();
            result
        }
    }

    impl Drop for SupervisedNode {
        fn drop(&mut self) {
            self.release_probe();
            let _ = self.cancel();
            if let Some(worker) = self.worker.take().filter(|worker| worker.is_finished()) {
                let _ = worker.join();
            }
        }
    }

    fn assert_reader_failure_is_reaped(reader: usize) {
        let mut fixture = SupervisedNode::with_probe("setTimeout(()=>{},60000)", reader, false);
        let error = fixture.finish().unwrap_err();
        assert_eq!(
            error,
            "PROCESS_START_FAILED: spawn output reader: injected output reader spawn failure"
        );
        assert_eq!(
            fixture.started.take().unwrap().blocking_recv().unwrap(),
            Err(error)
        );
        assert_eq!(fixture.attempts.load(Ordering::SeqCst), 1);
        assert!(fixture.instance.process.lock().unwrap().is_none());
        assert!(!fixture.root.path().join("harness.pid").exists());
        assert!(!fixture.instance.launching.load(Ordering::SeqCst));
        assert!(fixture.transition.try_lock().is_ok());
        let spawned = fixture.spawned.lock().unwrap();
        let owned = spawned.as_ref().expect("fixture must create a real child");
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            assert_eq!(
                unsafe {
                    windows_sys::Win32::System::Threading::WaitForSingleObject(
                        owned.handle.as_raw_handle(),
                        0,
                    )
                },
                windows_sys::Win32::Foundation::WAIT_OBJECT_0,
                "failed reader setup must confirm the exact process exited"
            );
        }
        #[cfg(unix)]
        {
            let mut status = 0;
            assert_eq!(unsafe { libc::kill(owned.pid as libc::pid_t, 0) }, -1);
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ESRCH)
            );
            assert_eq!(
                unsafe { libc::waitpid(owned.pid as libc::pid_t, &mut status, libc::WNOHANG) },
                -1
            );
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::ECHILD)
            );
        }
    }

    #[test]
    fn supervisor_reaps_child_when_first_output_reader_spawn_fails() {
        assert_reader_failure_is_reaped(1);
    }

    #[test]
    fn supervisor_reaps_child_when_second_output_reader_spawn_fails() {
        assert_reader_failure_is_reaped(2);
    }

    #[test]
    fn supervisor_acknowledges_while_startup_probe_is_blocked() {
        let mut fixture = SupervisedNode::new("process.exit(0)");
        fixture.acknowledge();
        assert_eq!(
            fixture.finished.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        );
        fixture.release_probe();
        fixture.finish().unwrap();
        assert!(fixture.instance.process.lock().unwrap().is_none());
    }

    #[test]
    fn supervisor_acknowledges_before_probe_and_drains_both_full_pipes() {
        let mut fixture = SupervisedNode::new(
            "const fs=require('fs'); const chunk='x'.repeat(1024)+'\\n'; for(let i=0;i<512;i++){fs.writeSync(1,'OUT:'+chunk);fs.writeSync(2,'ERR:'+chunk)} fs.writeSync(1,'STDOUT_DONE\\n');fs.writeSync(2,'STDERR_DONE\\n');setTimeout(()=>{},10000)",
        );
        fixture.acknowledge();
        let pid = fixture
            .instance
            .process
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .pid;
        assert_eq!(
            fs::read_to_string(fixture.root.path().join("harness.pid")).unwrap(),
            pid.to_string()
        );
        assert!(fixture.instance.launching.load(Ordering::SeqCst));
        assert!(fixture.transition.try_lock().is_err());
        fixture.wait_for_log(&["STDOUT_DONE", "STDERR_DONE"]);
        let output = fs::read_to_string(fixture.root.path().join("dsh-web.log")).unwrap();
        assert_eq!(output.matches("OUT:").count(), 512);
        assert_eq!(output.matches("ERR:").count(), 512);
        fixture.release_probe();
        fixture.wait_transition_released();
        assert!(!fixture.instance.launching.load(Ordering::SeqCst));
        assert!(fixture.instance.process.lock().unwrap().is_some());
        fixture.cancel().unwrap();
        fixture.finish().unwrap();
        assert!(fixture.instance.process.lock().unwrap().is_none());
    }

    #[test]
    fn supervisor_retries_only_duplicate_code_one_at_most_twice() {
        for (script, attempts, resets) in [
            (
                "require('fs').writeSync(2,'duplicate loader entry id: fixture\\n');process.exit(1)",
                3,
                2,
            ),
            (
                "require('fs').writeSync(2,'Error: EADDRINUSE\\n');process.exit(1)",
                1,
                0,
            ),
            (
                "require('fs').writeSync(2,'duplicate loader entry id: fixture\\n');process.exit(0)",
                1,
                0,
            ),
        ] {
            let mut fixture = SupervisedNode::with_probe(script, 0, true);
            fixture.acknowledge();
            fixture.finish().unwrap();
            assert_eq!(
                fixture.attempts.load(Ordering::SeqCst),
                attempts,
                "{script}"
            );
            assert_eq!(fixture.resets.load(Ordering::SeqCst), resets, "{script}");
            assert!(fixture.instance.process.lock().unwrap().is_none());
            assert!(!fixture.instance.launching.load(Ordering::SeqCst));
            assert_eq!(
                *fixture.instance.status.lock().unwrap(),
                status::Status::Stopped
            );
            assert!(fixture.transition.try_lock().is_ok());
        }
    }

    #[test]
    fn supervisor_releases_ownership_and_guards_when_retry_spawn_fails() {
        let mut fixture = SupervisedNode::with_probe(
            "const fs=require('fs');fs.writeFileSync('fail-next-spawn','1');fs.writeSync(2,'duplicate loader entry id: fixture\\n');process.exit(1)",
            0,
            true,
        );
        fixture.acknowledge();
        assert_eq!(
            fixture.finish().unwrap_err(),
            "PROCESS_START_FAILED: fixture retry spawn failure"
        );
        assert_eq!(fixture.attempts.load(Ordering::SeqCst), 2);
        assert_eq!(fixture.resets.load(Ordering::SeqCst), 1);
        assert!(fixture.instance.process.lock().unwrap().is_none());
        assert_eq!(
            *fixture.instance.status.lock().unwrap(),
            status::Status::Stopped
        );
        fixture.wait_transition_released();
        assert!(!fixture.instance.launching.load(Ordering::SeqCst));
    }

    #[test]
    fn stopping_during_probe_cancels_retry_without_invalidating_monitor_handle() {
        let mut fixture = SupervisedNode::new(
            "require('fs').writeSync(2,'duplicate loader entry id: fixture\\n');setTimeout(()=>{},10000)",
        );
        fixture.acknowledge();
        fixture.wait_for_log(&["duplicate loader entry"]);
        assert!(fixture.instance.launching.load(Ordering::SeqCst));
        fixture.cancel().unwrap();
        if let Err(error) = fixture.finish() {
            assert_eq!(error, "STARTUP_CANCELLED: Harness launch was stopped");
        }
        assert_eq!(fixture.attempts.load(Ordering::SeqCst), 1);
        assert_eq!(fixture.resets.load(Ordering::SeqCst), 0);
        assert!(fixture.instance.process.lock().unwrap().is_none());
        assert!(!fixture.instance.launching.load(Ordering::SeqCst));
        assert!(fixture.transition.try_lock().is_ok());
    }

    /// 端口自愈（issue #91）：自动避让递增遗留的非默认端口，在回落目标空闲时
    /// 回落到目标（默认端口或用户手动端口），回落目标被占时维持当前端口。
    #[test]
    fn heal_port_returns_target_when_free() {
        // 自动递增遗留 3084，默认 3080 空闲 → 回落默认端口
        assert_eq!(resolve_heal_port(3084, 3080, true), 3080);
        // 用户手动 9090 空闲 → 回落用户值
        assert_eq!(resolve_heal_port(9091, 9090, true), 9090);
    }

    #[test]
    fn heal_port_keeps_current_when_target_busy_or_aligned() {
        // 回落目标被占 → 维持当前端口（留给 find_available_port 逐级递增）
        assert_eq!(resolve_heal_port(3084, 3080, false), 3084);
        // 当前端口即回落目标（已是最优）→ 不变
        assert_eq!(resolve_heal_port(3080, 3080, true), 3080);
        assert_eq!(resolve_heal_port(3080, 3080, false), 3080);
    }

    #[test]
    fn node_path_append_keeps_existing_entries_and_skips_duplicates() {
        let existing =
            std::env::join_paths([PathBuf::from("existing-a"), PathBuf::from("existing-b")])
                .unwrap();
        let merged = append_node_path(
            Some(existing.as_os_str()),
            &[PathBuf::from("existing-b"), PathBuf::from("added-c")],
        )
        .unwrap();
        let entries: Vec<PathBuf> = std::env::split_paths(&merged).collect();
        assert_eq!(
            entries,
            vec![
                PathBuf::from("existing-a"),
                PathBuf::from("existing-b"),
                PathBuf::from("added-c"),
            ]
        );
        assert!(append_node_path(None, &[]).is_none());
        assert!(
            append_node_path(Some(existing.as_os_str()), &[PathBuf::from("existing-a")]).is_none()
        );
    }
}
