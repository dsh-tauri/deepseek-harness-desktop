use std::{
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use regex::Regex;
use tauri_plugin_notification::NotificationExt;
use tauri_runtime_electron::{OrphanCleanup, RuntimeExitDiagnostics};

use crate::AppHandle;

pub(crate) const RECOVERY_DELAY_ENV: &str = "DSH_UI_RECOVERY_DELAY_MS";
const RECOVERY_DISABLE_ENV: &str = "DSH_DISABLE_UI_EXIT_RECOVERY";
const RECOVERY_STATE_FILE: &str = "ui-exit-recovery.json";
const RECOVERY_WINDOW_MS: u64 = 15 * 60 * 1000;
const RECOVERY_MAX_ATTEMPTS: usize = 2;
const RECOVERY_MIN_UPTIME: Duration = Duration::from_secs(30);
const RECOVERY_RELAUNCH_DELAY_MS: u64 = 1500;
const STDERR_TAIL_LINES: usize = 12;
const STDERR_TAIL_LINE_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExitFacts {
    pub installed: bool,
    pub pending_installer: bool,
    pub exit_requested: bool,
    pub app_exiting: bool,
    pub stop_on_exit: bool,
    pub uptime: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitMode {
    A,
    B,
}

impl ExitMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExitClassification {
    pub mode: ExitMode,
    pub kind: &'static str,
}

pub(crate) fn classify(
    facts: &ExitFacts,
    diagnostics: Option<&RuntimeExitDiagnostics>,
) -> ExitClassification {
    let mode = if facts.stop_on_exit {
        ExitMode::B
    } else {
        ExitMode::A
    };
    let status = diagnostics.and_then(|value| value.electron.exit);
    let kind = if facts.pending_installer {
        "installer_handoff"
    } else if facts.exit_requested {
        "requested_exit"
    } else if facts.app_exiting {
        "electron_exit_requested"
    } else if status.is_some_and(|status| status.signal.is_some()) {
        "electron_signal_terminated"
    } else if status.and_then(|status| status.code).is_some() {
        "electron_exited"
    } else if facts.stop_on_exit {
        "host_stopped_ui"
    } else {
        "unexpected_ui_exit"
    };
    ExitClassification { mode, kind }
}

pub(crate) fn signal_label(signal: i32) -> String {
    let name = match signal {
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return format!("signal-{signal}"),
    };
    format!("{name}({signal})")
}

fn orphan_cleanup_label(cleanup: OrphanCleanup) -> &'static str {
    match cleanup {
        OrphanCleanup::None => "none",
        OrphanCleanup::Terminated => "terminated",
        OrphanCleanup::Failed => "failed",
        OrphanCleanup::JobObject => "job_object",
    }
}

pub(crate) fn diagnostic_line(
    facts: &ExitFacts,
    diagnostics: Option<&RuntimeExitDiagnostics>,
) -> String {
    let classification = classify(facts, diagnostics);
    let loop_reason = diagnostics
        .map(|value| value.reason)
        .unwrap_or("unknown");
    let runtime_exit_code = diagnostics
        .map(|value| value.runtime_exit_code.to_string())
        .unwrap_or_else(|| "unknown".into());
    let (electron_exit_code, electron_signal, killed_by_launcher, orphan_cleanup, stderr_lines) =
        match diagnostics.map(|value| &value.electron) {
            Some(electron) => (
                electron
                    .exit
                    .and_then(|status| status.code)
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "none".into()),
                electron
                    .exit
                    .and_then(|status| status.signal)
                    .map(signal_label)
                    .unwrap_or_else(|| "none".into()),
                if electron.terminated_by_host {
                    "true"
                } else {
                    "false"
                },
                orphan_cleanup_label(electron.orphan_cleanup),
                electron.stderr_tail.len(),
            ),
            None => (
                "unknown".into(),
                "unknown".into(),
                "unknown".into(),
                "unknown".into(),
                0,
            ),
        };
    format!(
        "UI_EXIT_DIAG: mode={} kind={} installed={} exit_requested={} pending_installer={} app_exiting={} stop_on_exit={} loop_reason={} runtime_exit_code={} electron_exit_code={} electron_signal={} electron_killed_by_launcher={} electron_orphan_cleanup={} electron_stderr_tail_lines={} uptime_ms={}",
        classification.mode.as_str(),
        classification.kind,
        facts.installed,
        facts.exit_requested,
        facts.pending_installer,
        facts.app_exiting,
        facts.stop_on_exit,
        loop_reason,
        runtime_exit_code,
        electron_exit_code,
        electron_signal,
        killed_by_launcher,
        orphan_cleanup,
        stderr_lines,
        facts.uptime.as_millis()
    )
}

static AUTHORIZATION_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)((?:proxy-)?authorization\s*[:=]\s*)[^\r\n]+").unwrap()
});
static BEARER_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]{8,}").unwrap());
static URL_QUERY_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)([?&](?:token|access_token|refresh_token|key|api_key|secret|password|passwd|auth|sig|signature)=)[^&\s"'<>]+"#,
    )
    .unwrap()
});
static URL_USERINFO_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([a-z][a-z0-9+.-]*://)[^/\s@]+@").unwrap()
});
static SENSITIVE_ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)((?:"|')?(?:access_token|access-token|refresh_token|refresh-token|client_secret|client-secret|private_key|private-key|api_key|api-key|apikey|authorization|x-api-key|x-auth-token|password|passwd|secret|token)(?:"|')?\s*[:=]\s*)(?:"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|["'][^\r\n]*|[^&,}\r\n]+)"#,
    )
    .unwrap()
});
const STDERR_DIAGNOSTIC_HINTS: &[&str] = &[
    "error",
    "fatal",
    "panic",
    "abort",
    "crash",
    "signal",
    "segv",
    "segmentation",
    "exception",
    "assert",
    "fail",
    "cannot",
    "unable",
    "missing",
    "refused",
    "denied",
    "timeout",
    "killed",
    "terminated",
    "exited",
    "exit code",
    "uncaught",
    "unhandled",
    "enoent",
    "eacces",
    "eperm",
    "err_",
    "warn",
    "check failed",
    "illegal instruction",
    "bus error",
    "sigkill",
    "sigterm",
    "sigsegv",
    "out of memory",
    "oom",
];

fn is_diagnostic_stderr(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    STDERR_DIAGNOSTIC_HINTS
        .iter()
        .any(|hint| lower.contains(hint))
}

pub(crate) fn redact_line(line: &str) -> String {
    if line.contains("PRIVATE KEY-----") {
        return "<redacted pem>".into();
    }
    let mut out = line.to_string();
    out = URL_USERINFO_SECRET
        .replace_all(&out, "${1}<redacted>@")
        .into_owned();
    for pattern in [
        &*AUTHORIZATION_HEADER,
        &*BEARER_TOKEN,
        &*URL_QUERY_SECRET,
        &*SENSITIVE_ASSIGNMENT,
    ] {
        out = pattern.replace_all(&out, "${1}<redacted>").into_owned();
    }
    out
}

fn is_stderr_noise(line: &str) -> bool {
    line.contains("eglGetMscRateANGLE")
        || line.contains("glXGetMscRateOML")
        || line.contains("XFree86-VidModeExtension")
}

fn truncate_chars(line: &str, max_chars: usize) -> String {
    let mut chars = line.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

pub(crate) fn sanitize_stderr_tail(lines: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = lines
        .iter()
        .rev()
        .map(|line| line.trim_end())
        .filter(|line| !line.is_empty() && !is_stderr_noise(line))
        .map(redact_line)
        .filter(|line| is_diagnostic_stderr(line))
        .map(|line| truncate_chars(&line, STDERR_TAIL_LINE_CHARS))
        .take(STDERR_TAIL_LINES)
        .collect();
    kept.reverse();
    kept
}

pub(crate) fn log_exit_diagnostics(
    facts: &ExitFacts,
    diagnostics: Option<&RuntimeExitDiagnostics>,
) {
    log::warn!("{}", diagnostic_line(facts, diagnostics));
    let Some(electron) = diagnostics.map(|value| &value.electron) else {
        return;
    };
    let lines = sanitize_stderr_tail(&electron.stderr_tail);
    for (index, line) in lines.iter().enumerate() {
        log::warn!(
            "UI_EXIT_DIAG_STDERR[{}/{}]: {}",
            index + 1,
            lines.len(),
            line
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryAction {
    Restart { attempt: usize },
    Skip(RecoverySkip),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoverySkip {
    Disabled,
    NotInstalled,
    NotUnexpected,
    Exiting,
    Unstable,
    BudgetExhausted,
    StateUnreadable,
    AppImageManual,
}

impl RecoverySkip {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NotInstalled => "not-installed",
            Self::NotUnexpected => "not-unexpected",
            Self::Exiting => "exiting",
            Self::Unstable => "unstable",
            Self::BudgetExhausted => "budget-exhausted",
            Self::StateUnreadable => "state-unreadable",
            Self::AppImageManual => "appimage-manual",
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn plan_recovery(
    installed: bool,
    unexpected: bool,
    exit_requested: bool,
    app_exiting: bool,
    disabled: bool,
    uptime: Duration,
    now_ms: u64,
    appimage_entry: bool,
    history: Result<&[u64], &str>,
) -> RecoveryAction {
    if disabled {
        return RecoveryAction::Skip(RecoverySkip::Disabled);
    }
    if !installed {
        return RecoveryAction::Skip(RecoverySkip::NotInstalled);
    }
    if !unexpected || exit_requested {
        return RecoveryAction::Skip(RecoverySkip::NotUnexpected);
    }
    if app_exiting {
        return RecoveryAction::Skip(RecoverySkip::Exiting);
    }
    if uptime < RECOVERY_MIN_UPTIME {
        return RecoveryAction::Skip(RecoverySkip::Unstable);
    }
    if appimage_entry {
        return RecoveryAction::Skip(RecoverySkip::AppImageManual);
    }
    let Ok(history) = history else {
        return RecoveryAction::Skip(RecoverySkip::StateUnreadable);
    };
    let recent = history
        .iter()
        .filter(|stamp| now_ms.saturating_sub(**stamp) <= RECOVERY_WINDOW_MS)
        .count();
    if recent >= RECOVERY_MAX_ATTEMPTS {
        return RecoveryAction::Skip(RecoverySkip::BudgetExhausted);
    }
    RecoveryAction::Restart {
        attempt: recent + 1,
    }
}

pub(crate) fn decide_recovery(
    installed: bool,
    unexpected: bool,
    exit_requested: bool,
    app_exiting: bool,
    disabled: bool,
    uptime: Duration,
    now_ms: u64,
    history: &[u64],
) -> RecoveryAction {
    plan_recovery(
        installed,
        unexpected,
        exit_requested,
        app_exiting,
        disabled,
        uptime,
        now_ms,
        false,
        Ok(history),
    )
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

fn is_appimage_entry() -> bool {
    ["APPIMAGE", "APPDIR"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
}

fn state_path(app: &AppHandle) -> PathBuf {
    crate::config::get_base_dir(app).join(RECOVERY_STATE_FILE)
}

fn read_history(path: &Path) -> Result<Vec<u64>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("UI_RECOVERY_STATE_READ_FAILED: {error}")),
    };
    let value = serde_json::from_str::<serde_json::Value>(&text)
        .map_err(|error| format!("UI_RECOVERY_STATE_INVALID: {error}"))?;
    let restarts = value
        .get("restarts")
        .and_then(|restarts| restarts.as_array())
        .ok_or_else(|| "UI_RECOVERY_STATE_INVALID: missing restarts array".to_string())?;
    let mut history = Vec::with_capacity(restarts.len());
    for item in restarts {
        let stamp = item
            .as_u64()
            .ok_or_else(|| "UI_RECOVERY_STATE_INVALID: non-integer restart timestamp".to_string())?;
        history.push(stamp);
    }
    Ok(history)
}

#[cfg(unix)]
fn sync_parent_dir(parent: &Path) -> std::io::Result<()> {
    fs::File::open(parent)?.sync_all()
}

#[cfg(not(unix))]
fn sync_parent_dir(_parent: &Path) -> std::io::Result<()> {
    Ok(())
}

fn write_history_with(
    path: &Path,
    history: &[u64],
    commit: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
    sync_parent: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let body = serde_json::json!({ "restarts": history }).to_string();
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let staged = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        drop(file);
        Ok(())
    })();
    if let Err(error) = staged {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = commit(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    sync_parent(parent)?;
    Ok(())
}

fn write_history(path: &Path, history: &[u64]) -> std::io::Result<()> {
    write_history_with(
        path,
        history,
        |temp, destination| fs::rename(temp, destination),
        sync_parent_dir,
    )
}

fn recent_history(history: &[u64], now: u64) -> Vec<u64> {
    history
        .iter()
        .copied()
        .filter(|stamp| now.saturating_sub(*stamp) <= RECOVERY_WINDOW_MS)
        .collect()
}

#[derive(Debug)]
enum RecoveryStartError {
    StateWrite(String),
    Spawn(String),
}

fn start_recovery(
    path: &Path,
    history: &[u64],
    now: u64,
    spawn: impl FnOnce() -> Result<u32, String>,
) -> Result<u32, RecoveryStartError> {
    start_recovery_with(path, history, now, write_history, spawn)
}

fn start_recovery_with(
    path: &Path,
    history: &[u64],
    now: u64,
    persist: impl FnOnce(&Path, &[u64]) -> std::io::Result<()>,
    spawn: impl FnOnce() -> Result<u32, String>,
) -> Result<u32, RecoveryStartError> {
    let mut updated = recent_history(history, now);
    updated.push(now);
    persist(path, &updated).map_err(|error| {
        RecoveryStartError::StateWrite(format!("UI_RECOVERY_STATE_WRITE_FAILED: {error}"))
    })?;
    spawn().map_err(RecoveryStartError::Spawn)
}

fn spawn_replacement() -> Result<u32, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("UI_RECOVERY_EXECUTABLE_FAILED: {error}"))?;
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut command = Command::new(&executable);
    command
        .args(&args)
        .env(RECOVERY_DELAY_ENV, RECOVERY_RELAUNCH_DELAY_MS.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        #[cfg(not(debug_assertions))]
        crate::desktop::single_instance::release_for_relaunch();
        command.creation_flags(
            DETACHED_PROCESS
                | CREATE_NEW_PROCESS_GROUP
                | CREATE_BREAKAWAY_FROM_JOB
                | CREATE_NO_WINDOW,
        );
        let child = match command.spawn() {
            Ok(child) => child,
            Err(initial) => {
                let mut retry = Command::new(&executable);
                retry
                    .args(&args)
                    .env(RECOVERY_DELAY_ENV, RECOVERY_RELAUNCH_DELAY_MS.to_string())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(
                        DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW,
                    );
                retry.spawn().map_err(|error| {
                    format!("UI_RECOVERY_SPAWN_FAILED: initial={initial}; retry={error}")
                })?
            }
        };
        return Ok(child.id());
    }
    #[cfg(not(windows))]
    {
        let child = command
            .spawn()
            .map_err(|error| format!("UI_RECOVERY_SPAWN_FAILED: {error}"))?;
        Ok(child.id())
    }
}

fn notify_recovery_failed(app: &AppHandle) {
    let title = crate::config::i18n::t("ui_exit.recovery_failed_title");
    let body = crate::config::i18n::t("ui_exit.recovery_failed_body");
    if let Err(error) = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .show()
    {
        log::warn!("UI_EXIT_RECOVERY: notify_failed error={error}");
    }
}

pub(crate) fn maybe_recover_ui(
    app: &AppHandle,
    facts: &ExitFacts,
    diagnostics: Option<&RuntimeExitDiagnostics>,
) {
    let now = now_ms();
    let disabled = std::env::var_os(RECOVERY_DISABLE_ENV)
        .is_some_and(|value| !value.is_empty() && value != "0");
    let path = state_path(app);
    let history = read_history(&path);
    let state_error = history.as_ref().err().cloned();
    let action = plan_recovery(
        facts.installed,
        !facts.stop_on_exit,
        facts.exit_requested,
        facts.app_exiting,
        disabled,
        facts.uptime,
        now,
        is_appimage_entry(),
        match &history {
            Ok(value) => Ok(value.as_slice()),
            Err(error) => Err(error.as_str()),
        },
    );
    let classification = classify(facts, diagnostics);
    match action {
        RecoveryAction::Restart { attempt } => {
            let recorded = history.unwrap_or_default();
            match start_recovery(&path, &recorded, now, spawn_replacement) {
                Ok(pid) => {
                    log::warn!(
                        "UI_EXIT_RECOVERY: action=relaunch_requested mode={} attempt={attempt} max={RECOVERY_MAX_ATTEMPTS} window_ms={RECOVERY_WINDOW_MS} budget_persisted=true handoff=unverified child_pid={pid}",
                        classification.mode.as_str()
                    );
                }
                Err(RecoveryStartError::StateWrite(error)) => {
                    log::warn!(
                        "UI_EXIT_RECOVERY: action=failed mode={} attempt={attempt} phase=budget_persist error={error}",
                        classification.mode.as_str()
                    );
                    notify_recovery_failed(app);
                }
                Err(RecoveryStartError::Spawn(error)) => {
                    log::warn!(
                        "UI_EXIT_RECOVERY: action=failed mode={} attempt={attempt} phase=spawn error={error}",
                        classification.mode.as_str()
                    );
                    notify_recovery_failed(app);
                }
            }
        }
        RecoveryAction::Skip(skip) => {
            log::warn!(
                "UI_EXIT_RECOVERY: action=skipped mode={} reason={} state_error={}",
                classification.mode.as_str(),
                skip.as_str(),
                state_error.as_deref().unwrap_or("none")
            );
            if matches!(
                skip,
                RecoverySkip::BudgetExhausted
                    | RecoverySkip::StateUnreadable
                    | RecoverySkip::AppImageManual
            ) {
                notify_recovery_failed(app);
            }
        }
    }
}

pub(crate) fn apply_recovery_startup_delay() {
    let Some(raw) = std::env::var_os(RECOVERY_DELAY_ENV) else {
        return;
    };
    unsafe {
        std::env::remove_var(RECOVERY_DELAY_ENV);
    }
    let delay = raw
        .to_string_lossy()
        .parse::<u64>()
        .unwrap_or(0)
        .min(5_000);
    if delay > 0 {
        std::thread::sleep(Duration::from_millis(delay));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri_runtime_electron::{ExitDiagnostics, ExitStatusInfo};

    fn facts() -> ExitFacts {
        ExitFacts {
            installed: true,
            pending_installer: false,
            exit_requested: false,
            app_exiting: false,
            stop_on_exit: false,
            uptime: Duration::from_secs(120),
        }
    }

    fn diagnostics(
        reason: &'static str,
        exit: Option<ExitStatusInfo>,
        terminated_by_host: bool,
        orphan_cleanup: OrphanCleanup,
        stderr_tail: Vec<&str>,
    ) -> RuntimeExitDiagnostics {
        RuntimeExitDiagnostics {
            reason,
            runtime_exit_code: 0,
            electron: ExitDiagnostics {
                exit,
                terminated_by_host,
                orphan_cleanup,
                stderr_tail: stderr_tail.into_iter().map(str::to_string).collect(),
            },
        }
    }

    #[test]
    fn external_sigkill_is_mode_a_with_signal_and_cleanup_fields() {
        let diagnostics = diagnostics(
            "electron-ipc-closed",
            Some(ExitStatusInfo {
                code: None,
                signal: Some(9),
            }),
            false,
            OrphanCleanup::Terminated,
            vec!["line one", "line two"],
        );
        let classification = classify(&facts(), Some(&diagnostics));
        assert_eq!(classification.mode, ExitMode::A);
        assert_eq!(classification.kind, "electron_signal_terminated");
        let line = diagnostic_line(&facts(), Some(&diagnostics));
        for expected in [
            "UI_EXIT_DIAG: mode=A",
            "kind=electron_signal_terminated",
            "exit_requested=false",
            "stop_on_exit=false",
            "loop_reason=electron-ipc-closed",
            "electron_exit_code=none",
            "electron_signal=SIGKILL(9)",
            "electron_killed_by_launcher=false",
            "electron_orphan_cleanup=terminated",
            "electron_stderr_tail_lines=2",
        ] {
            assert!(line.contains(expected), "missing {expected} in {line}");
        }
        assert!(!line.contains("keeping detached"));
    }

    #[test]
    fn requested_exit_and_installer_handoff_are_mode_b() {
        let requested = ExitFacts {
            exit_requested: true,
            app_exiting: true,
            stop_on_exit: true,
            ..facts()
        };
        let classification = classify(&requested, None);
        assert_eq!(classification.mode, ExitMode::B);
        assert_eq!(classification.kind, "requested_exit");
        let line = diagnostic_line(&requested, None);
        assert!(line.contains("mode=B kind=requested_exit"));
        assert!(line.contains("electron_signal=unknown"));

        let handoff = ExitFacts {
            pending_installer: true,
            app_exiting: true,
            stop_on_exit: true,
            ..facts()
        };
        let classification = classify(&handoff, None);
        assert_eq!(classification.mode, ExitMode::B);
        assert_eq!(classification.kind, "installer_handoff");
    }

    #[test]
    fn graceful_electron_exit_request_without_signal_is_not_blamed_on_external_kill() {
        let graceful = ExitFacts {
            app_exiting: true,
            ..facts()
        };
        let classification = classify(&graceful, None);
        assert_eq!(classification.mode, ExitMode::A);
        assert_eq!(classification.kind, "electron_exit_requested");
        let exited = diagnostics(
            "app-exit-requested",
            Some(ExitStatusInfo {
                code: Some(0),
                signal: None,
            }),
            true,
            OrphanCleanup::JobObject,
            vec![],
        );
        let classification = classify(&facts(), Some(&exited));
        assert_eq!(classification.kind, "electron_exited");
        let line = diagnostic_line(&facts(), Some(&exited));
        assert!(line.contains("electron_exit_code=0"));
        assert!(line.contains("electron_signal=none"));
        assert!(line.contains("electron_killed_by_launcher=true"));
        assert!(line.contains("electron_orphan_cleanup=job_object"));
    }

    #[test]
    fn signal_termination_wins_over_host_cleanup_kind_on_platforms_without_detached_harness() {
        let crash = ExitFacts {
            stop_on_exit: true,
            ..facts()
        };
        let diagnostics = diagnostics(
            "electron-ipc-closed",
            Some(ExitStatusInfo {
                code: None,
                signal: Some(11),
            }),
            false,
            OrphanCleanup::JobObject,
            vec![],
        );
        let classification = classify(&crash, Some(&diagnostics));
        assert_eq!(classification.mode, ExitMode::B);
        assert_eq!(classification.kind, "electron_signal_terminated");
        let line = diagnostic_line(&crash, Some(&diagnostics));
        assert!(line.contains("mode=B kind=electron_signal_terminated"));
        assert!(line.contains("electron_signal=SIGSEGV(11)"));
    }

    #[test]
    fn stderr_tail_redacts_credentials_filters_noise_and_keeps_newest_lines() {
        let mut lines: Vec<String> = (0..20)
            .map(|index| format!("ERROR tail-line-{index}"))
            .collect();
        lines.extend([
            "ERROR request failed https://host/path?token=super-secret-value&x=1".to_string(),
            "ERROR request failed https://alice:url-password@host/path".to_string(),
            "ERROR request failed https://:demo-pass@host/path".to_string(),
            "ERROR request failed https://demo-credential:@host/path".to_string(),
            "ERROR request failed https://api-key-token@host/path".to_string(),
            "ERROR Authorization: Basic dXNlcjpwYXNz".to_string(),
            "ERROR Authorization: Bearer abcdefghijklmnop123456".to_string(),
            "ERROR config {\"password\":\"correct horse battery staple\",\"api_key\":\"json-secret\",\"other\":\"kept\"}".to_string(),
            "ERROR truncated {\"password\":\"secret,def&ghi}tail".to_string(),
            "ERROR headers X-Api-Key: sk-live-secret123".to_string(),
            "free text without diagnostics: alice typed her private note here".to_string(),
            "Xlib:  extension \"XFree86-VidModeExtension\" missing on display \":99\".".to_string(),
            "EGL Driver message (Error) eglGetMscRateANGLE: glXGetMscRateOML failed.".to_string(),
            format!("ERROR long-line-{}", "x".repeat(500)),
        ]);
        let sanitized = sanitize_stderr_tail(&lines);
        assert!(sanitized.len() <= STDERR_TAIL_LINES);
        let joined = sanitized.join("\n");
        assert!(!joined.contains("super-secret-value"));
        assert!(!joined.contains("alice"));
        assert!(!joined.contains("url-password"));
        assert!(!joined.contains("demo-pass"));
        assert!(!joined.contains("demo-credential"));
        assert!(!joined.contains("api-key-token"));
        assert!(!joined.contains("secret,def"));
        assert!(!joined.contains("def&ghi"));
        assert!(!joined.contains("dXNlcjpwYXNz"));
        assert!(!joined.contains("abcdefghijklmnop123456"));
        assert!(!joined.contains("correct horse"));
        assert!(!joined.contains("battery"));
        assert!(!joined.contains("json-secret"));
        assert!(!joined.contains("sk-live-secret123"));
        assert!(!joined.contains("private note"));
        assert!(joined.contains("<redacted>"));
        assert!(!joined.contains("eglGetMscRateANGLE"));
        assert!(!joined.contains("XFree86-VidModeExtension"));
        assert!(joined.contains("ERROR tail-line-19"));
        assert!(!joined.contains("ERROR tail-line-0"));
        assert!(joined.contains("\"other\":\"kept\""));
        assert!(joined.contains("ERROR long-line-"));
        assert!(
            sanitized
                .iter()
                .all(|line| line.chars().count() <= STDERR_TAIL_LINE_CHARS)
        );
        assert_eq!(
            redact_line("Authorization: Basic dXNlcjpwYXNz"),
            "Authorization: <redacted>"
        );
        assert_eq!(
            redact_line("{\"password\":\"my secret words\",\"other\":\"kept\"}"),
            "{\"password\":<redacted>,\"other\":\"kept\"}"
        );
        assert_eq!(
            redact_line("secret=two words here&next=kept"),
            "secret=<redacted>&next=kept"
        );
        assert_eq!(
            redact_line("https://alice:url-password@host/path"),
            "https://<redacted>@host/path"
        );
        assert_eq!(
            redact_line("https://:demo-pass@host/path"),
            "https://<redacted>@host/path"
        );
        assert_eq!(
            redact_line("https://demo-credential:@host/path"),
            "https://<redacted>@host/path"
        );
        assert_eq!(
            redact_line("https://api-key-token@host/path"),
            "https://<redacted>@host/path"
        );
        assert_eq!(
            redact_line("ERROR config {\"password\":\"secret,def&ghi}tail"),
            "ERROR config {\"password\":<redacted>"
        );
        assert_eq!(
            redact_line(
                "ERROR config {\"password\":\"a,b&c}d\",\"other\":\"kept\"}"
            ),
            "ERROR config {\"password\":<redacted>,\"other\":\"kept\"}"
        );
        assert_eq!(
            redact_line("ERROR config {'token':'x,y&z}tail"),
            "ERROR config {'token':<redacted>"
        );
        assert_eq!(
            redact_line("-----BEGIN PRIVATE KEY-----abcdef"),
            "<redacted pem>"
        );
    }

    #[test]
    fn recovery_budget_requires_a_stable_unexpected_ui_exit() {
        let now = 1_000_000_000;
        let uptime = Duration::from_secs(120);
        assert_eq!(
            decide_recovery(true, true, false, false, false, uptime, now, &[]),
            RecoveryAction::Restart { attempt: 1 }
        );
        assert_eq!(
            decide_recovery(
                true,
                true,
                false,
                false,
                false,
                uptime,
                now,
                &[now - 1_000, now - 2_000]
            ),
            RecoveryAction::Skip(RecoverySkip::BudgetExhausted)
        );
        assert_eq!(
            decide_recovery(
                true,
                true,
                false,
                false,
                false,
                uptime,
                now,
                &[now - RECOVERY_WINDOW_MS - 1, now - RECOVERY_WINDOW_MS - 1]
            ),
            RecoveryAction::Restart { attempt: 1 }
        );
        assert_eq!(
            decide_recovery(
                true,
                true,
                false,
                false,
                false,
                Duration::from_secs(5),
                now,
                &[]
            ),
            RecoveryAction::Skip(RecoverySkip::Unstable)
        );
        assert_eq!(
            decide_recovery(true, true, true, false, false, uptime, now, &[]),
            RecoveryAction::Skip(RecoverySkip::NotUnexpected)
        );
        assert_eq!(
            decide_recovery(true, true, false, true, false, uptime, now, &[]),
            RecoveryAction::Skip(RecoverySkip::Exiting)
        );
        assert_eq!(
            decide_recovery(false, true, false, false, false, uptime, now, &[]),
            RecoveryAction::Skip(RecoverySkip::NotInstalled)
        );
        assert_eq!(
            decide_recovery(true, true, false, false, true, uptime, now, &[]),
            RecoveryAction::Skip(RecoverySkip::Disabled)
        );
    }

    #[test]
    fn recovery_history_round_trips_through_the_state_file() {
        let root = tempfile::tempdir().unwrap();
        let path: PathBuf = root.path().join("ui-exit-recovery.json");
        assert_eq!(read_history(&path).unwrap(), Vec::<u64>::new());
        write_history(&path, &[111, 222]).unwrap();
        assert_eq!(read_history(&path).unwrap(), vec![111, 222]);
        fs::write(&path, "not-json").unwrap();
        assert!(read_history(&path).is_err());
        fs::write(&path, "{\"restarts\":[111,\"bad\"]}").unwrap();
        assert!(read_history(&path).is_err());
        fs::write(&path, "{\"other\":[]}").unwrap();
        assert!(read_history(&path).is_err());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(read_history(&path).is_err());
    }

    #[test]
    fn recovery_refuses_unreadable_or_corrupt_state_without_blocking_normal_skips() {
        let now = 1_000_000_000;
        let uptime = Duration::from_secs(120);
        let eligible = |history| {
            plan_recovery(true, true, false, false, false, uptime, now, false, history)
        };
        assert_eq!(
            eligible(Err("UI_RECOVERY_STATE_INVALID: broken")),
            RecoveryAction::Skip(RecoverySkip::StateUnreadable)
        );
        assert_eq!(
            plan_recovery(
                true,
                true,
                true,
                false,
                false,
                uptime,
                now,
                false,
                Err("UI_RECOVERY_STATE_INVALID: broken")
            ),
            RecoveryAction::Skip(RecoverySkip::NotUnexpected)
        );
        assert_eq!(
            plan_recovery(
                true,
                true,
                false,
                false,
                false,
                Duration::from_secs(5),
                now,
                false,
                Err("UI_RECOVERY_STATE_INVALID: broken")
            ),
            RecoveryAction::Skip(RecoverySkip::Unstable)
        );
        assert_eq!(
            plan_recovery(
                false,
                true,
                false,
                false,
                false,
                uptime,
                now,
                false,
                Err("UI_RECOVERY_STATE_INVALID: broken")
            ),
            RecoveryAction::Skip(RecoverySkip::NotInstalled)
        );
        assert_eq!(
            plan_recovery(
                true,
                true,
                false,
                false,
                false,
                uptime,
                now,
                true,
                Ok(&[])
            ),
            RecoveryAction::Skip(RecoverySkip::AppImageManual)
        );
        assert_eq!(
            plan_recovery(
                true,
                true,
                true,
                false,
                false,
                uptime,
                now,
                true,
                Ok(&[])
            ),
            RecoveryAction::Skip(RecoverySkip::NotUnexpected)
        );
    }

    #[test]
    fn failed_history_commit_preserves_previous_budget_and_failed_persist_blocks_spawn() {
        let root = tempfile::tempdir().unwrap();
        let path: PathBuf = root.path().join("ui-exit-recovery.json");
        let now = 1_000_000_000;
        write_history(&path, &[now - 5_000]).unwrap();
        let failed = write_history_with(
            &path,
            &[now],
            |_, _| Err(std::io::Error::other("rename failed")),
            |_| Ok(()),
        );
        assert!(failed.is_err());
        assert_eq!(read_history(&path).unwrap(), vec![now - 5_000]);
        let failed = write_history_with(
            &path,
            &[now],
            |temp, destination| fs::rename(temp, destination),
            |_| Err(std::io::Error::other("parent fsync failed")),
        );
        assert!(failed.is_err());
        assert_eq!(read_history(&path).unwrap(), vec![now]);
        let mut spawned = false;
        let result = start_recovery_with(
            &path,
            &[now - 5_000],
            now,
            |_, _| Err(std::io::Error::other("disk full")),
            || {
                spawned = true;
                Ok(1)
            },
        );
        assert!(matches!(result, Err(RecoveryStartError::StateWrite(_))));
        assert!(!spawned);
        assert_eq!(read_history(&path).unwrap(), vec![now]);
        let leftovers: Vec<_> = fs::read_dir(root.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn recovery_persists_budget_before_spawn_and_never_spawns_when_persistence_fails() {
        let root = tempfile::tempdir().unwrap();
        let path: PathBuf = root.path().join("ui-exit-recovery.json");
        let now = 1_000_000_000;
        let mut observed_on_disk = Vec::new();
        let pid = start_recovery(&path, &[now - 60_000, now - RECOVERY_WINDOW_MS - 1], now, || {
            observed_on_disk = read_history(&path).unwrap();
            Ok(4242)
        })
        .unwrap();
        assert_eq!(pid, 4242);
        assert_eq!(observed_on_disk, vec![now - 60_000, now]);
        assert_eq!(read_history(&path).unwrap(), vec![now - 60_000, now]);

        let blocked = root.path().join("blocked-state");
        fs::create_dir(&blocked).unwrap();
        let mut spawned = false;
        let result = start_recovery(&blocked, &[], now, || {
            spawned = true;
            Ok(99)
        });
        assert!(matches!(result, Err(RecoveryStartError::StateWrite(_))));
        assert!(!spawned);
    }

    #[test]
    fn diagnostic_line_without_runtime_snapshot_stays_parseable() {
        let line = diagnostic_line(&facts(), None);
        for expected in [
            "mode=A",
            "kind=unexpected_ui_exit",
            "loop_reason=unknown",
            "runtime_exit_code=unknown",
            "electron_exit_code=unknown",
            "electron_signal=unknown",
            "electron_orphan_cleanup=unknown",
            "electron_stderr_tail_lines=0",
            "uptime_ms=120000",
        ] {
            assert!(line.contains(expected), "missing {expected} in {line}");
        }
    }
}
