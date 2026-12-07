use std::ffi::{OsStr, OsString};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::{ffi::OsStrExt, ffi::OsStringExt, process::CommandExt};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 登录 PATH 辅助进程的上限：Electron 运行时启动叠加登录 shell 实测需要 4.4–7.9 秒
/// （issue #1709），3 秒上限每次都超时，PATH 永远是 launchd 继承值。
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

/// `confstr(_CS_PATH)` 不可用时的兜底目录。
const FALLBACK_SYSTEM_PATH: &str = "/usr/bin:/bin";

pub fn print() -> Result<(), String> {
    let inherited = std::env::var_os("PATH");
    fix_path_env::fix().map_err(|error| error.to_string())?;
    let restored = std::env::var_os("PATH");
    let mut paths = Vec::new();
    for value in restored.iter().chain(inherited.iter()) {
        for path in std::env::split_paths(value) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    let path = std::env::join_paths(paths).map_err(|error| error.to_string())?;
    std::io::stdout()
        .write_all(path.as_bytes())
        .map_err(|error| error.to_string())
}

pub fn restore(executable: &std::path::Path) -> Result<(), String> {
    // 先把系统工具目录并入 PATH：辅助进程再慢或彻底起不来，标准工具也必须找得到
    // （issue #1709）。
    let inherited = std::env::var_os("PATH");
    let floored = with_system_path(inherited.as_deref(), &system_path())?;
    // SAFETY: run() 在日志与运行时线程启动前恢复 PATH。
    unsafe { std::env::set_var("PATH", floored) };
    let mut output = tempfile::tempfile().map_err(|error| error.to_string())?;
    let mut child = Command::new(executable)
        .arg("--print-login-path")
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|error| error.to_string())?)
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + HELPER_TIMEOUT;
    loop {
        let error = match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => return Err(format!("login PATH helper exited with {status}")),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Ok(None) => format!("login PATH helper timed out after {HELPER_TIMEOUT:?}"),
            Err(error) => format!("login PATH helper wait failed: {error}"),
        };
        let group_killed = unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
        let group_error = (group_killed != 0).then(std::io::Error::last_os_error);
        let _ = child.kill();
        child
            .wait()
            .map_err(|cleanup| format!("{error}; reap failed: {cleanup}"))?;
        if let Some(cleanup) = group_error {
            if cleanup.raw_os_error() != Some(libc::ESRCH) {
                return Err(format!("{error}; process group cleanup failed: {cleanup}"));
            }
        }
        return Err(error);
    }
    output
        .seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    output
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > 1_048_576 || bytes.contains(&0) || bytes.is_empty() {
        return Err("invalid login PATH helper output".into());
    }
    // SAFETY: run() 在日志与运行时线程启动前恢复 PATH。
    unsafe { std::env::set_var("PATH", OsString::from_vec(bytes)) };
    Ok(())
}

/// `confstr(_CS_PATH)`：POSIX 保证能找到全部标准工具的 `PATH`。
fn system_path() -> OsString {
    let mut buffer = vec![0 as libc::c_char; 4096];
    // SAFETY: 指针与长度来自同一个存活缓冲区，confstr 只写入该范围。
    let written = unsafe { libc::confstr(libc::_CS_PATH, buffer.as_mut_ptr(), buffer.len()) };
    if written == 0 || written as usize > buffer.len() {
        return OsString::from(FALLBACK_SYSTEM_PATH);
    }
    let bytes = buffer[..written as usize - 1]
        .iter()
        .map(|byte| *byte as u8)
        .collect::<Vec<u8>>();
    if bytes.is_empty() {
        return OsString::from(FALLBACK_SYSTEM_PATH);
    }
    OsString::from_vec(bytes)
}

/// 继承的 `PATH` 之后补上系统工具目录，已有的目录不重复。
fn with_system_path(inherited: Option<&OsStr>, system: &OsStr) -> Result<OsString, String> {
    let mut paths = Vec::new();
    for value in inherited.into_iter().chain(std::iter::once(system)) {
        for path in std::env::split_paths(value) {
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    std::env::join_paths(paths).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// 回归（issue #1709）：launchd 的 `PATH` 不含 `/bin` 时，兜底必须把系统工具
    /// 目录补在后面，既不覆盖用户目录也不重复。
    #[test]
    fn system_path_floor_appends_missing_standard_dirs() {
        let inherited = OsStr::new("/usr/local/Cellar:/opt/homebrew/Cellar");
        let merged = with_system_path(Some(inherited), OsStr::new("/usr/bin:/bin")).unwrap();
        let parts: Vec<_> = std::env::split_paths(&merged).collect();
        assert_eq!(
            parts,
            [
                Path::new("/usr/local/Cellar").to_path_buf(),
                Path::new("/opt/homebrew/Cellar").to_path_buf(),
                Path::new("/usr/bin").to_path_buf(),
                Path::new("/bin").to_path_buf(),
            ]
        );
    }

    #[test]
    fn system_path_floor_keeps_existing_dirs_once() {
        let inherited = OsStr::new("/usr/bin:/opt/homebrew/bin:/bin");
        let merged = with_system_path(Some(inherited), OsStr::new("/usr/bin:/bin")).unwrap();
        assert_eq!(merged, OsString::from("/usr/bin:/opt/homebrew/bin:/bin"));
    }

    #[test]
    fn confstr_reports_the_standard_tool_directories() {
        let system = system_path();
        assert!(
            std::env::split_paths(&system)
                .any(|path| path == Path::new("/bin") || path == Path::new("/usr/bin")),
            "confstr(_CS_PATH) must name a standard tool directory, got {system:?}"
        );
    }
}
