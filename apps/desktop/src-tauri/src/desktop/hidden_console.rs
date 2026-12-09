//! Windows：给应用进程分配一个隐藏控制台，供整棵子进程树继承。
//!
//! 宿主自 Electron 迁移后是 GUI 子系统镜像：GUI 进程拿不到 `CREATE_NEW_CONSOLE`
//! 创建的控制台，只能继承父进程已有的那条；父进程没有控制台时它就彻底没有，它
//! 派生的控制台子系统后代（cmd.exe、`shell: true` 拉起的脚本）在没显式隐藏时各自
//! 新建可见窗口（issue #1724）。
//!
//! 启动最早处给自己分配一个隐藏控制台后，宿主与命令进程逐级继承同一条控制台，
//! 控制台子系统后代不再新建窗口；应用本就从终端启动（已有控制台）时保持原状。

#[cfg(windows)]
pub(crate) fn ensure() {
    use windows_sys::Win32::System::Console::{AllocConsole, GetConsoleWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

    unsafe {
        if !GetConsoleWindow().is_null() {
            return;
        }
        if AllocConsole() == 0 {
            log::warn!(
                "HIDDEN_CONSOLE_UNAVAILABLE: AllocConsole failed: {}",
                std::io::Error::last_os_error()
            );
            return;
        }
        let window = GetConsoleWindow();
        if window.is_null() {
            log::warn!("HIDDEN_CONSOLE_UNAVAILABLE: console window missing after AllocConsole");
            return;
        }
        ShowWindow(window, SW_HIDE);
    }
}

#[cfg(test)]
mod tests {
    use super::ensure;

    const FIXTURE: &str = "desktop::hidden_console::tests::allocated_console_is_hidden";
    const REPORT_ENV: &str = "DSH_HIDDEN_CONSOLE_REPORT";

    /// 分离进程（`DETACHED_PROCESS`）没有控制台，正好复现打包版应用的处境：
    /// `ensure` 必须给这种进程补一个存在但不可见的控制台。
    #[test]
    fn allocated_console_is_hidden() {
        let Some(report) = std::env::var_os(REPORT_ENV) else {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::DETACHED_PROCESS;

            let directory = tempfile::tempdir().unwrap();
            let report = directory.path().join("report.txt");
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", FIXTURE, "--nocapture", "--test-threads=1"])
                .env(REPORT_ENV, &report)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(DETACHED_PROCESS)
                .status()
                .unwrap();
            assert!(status.success(), "detached fixture failed: {status}");
            let text = std::fs::read_to_string(&report).unwrap();
            let (window, visible) = text.split_once(' ').unwrap();
            assert_ne!(window, "0x0", "ensure must allocate a console");
            assert_eq!(visible, "false", "the allocated console must stay hidden");
            return;
        };

        ensure();
        let window = unsafe { windows_sys::Win32::System::Console::GetConsoleWindow() };
        let visible = !window.is_null()
            && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(window) } != 0;
        std::fs::write(report, format!("{window:p} {visible}")).unwrap();
    }
}
