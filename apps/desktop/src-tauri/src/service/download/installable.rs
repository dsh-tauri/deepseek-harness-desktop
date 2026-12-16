use crate::AppHandle;
use crate::config;
use async_trait::async_trait;
use std::path::PathBuf;

/// 安装任务的类型标识：下载源选择、完整性校验与版本记录都按它分支，
/// 而不是按任务在 `tasks` 向量里的位置索引（重排向量不应改变行为）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    Npm,
    Dsh,
    Pnpm,
    /// 仅 Windows 构造：`Git` 安装任务按 `#[cfg(windows)]` 加入任务列表。
    #[cfg_attr(not(windows), allow(dead_code))]
    Git,
}

impl InstallKind {
    /// 对应的依赖映射键（见 `config::dependencies`）
    pub fn dependency_key(self) -> &'static str {
        match self {
            InstallKind::Npm => config::dependencies::DEP_NPM,
            InstallKind::Dsh => config::dependencies::DEP_DSH,
            InstallKind::Pnpm => config::dependencies::DEP_PNPM,
            InstallKind::Git => config::dependencies::DEP_GIT,
        }
    }
}

#[async_trait]
pub trait Installable: Send + Sync {
    fn kind(&self) -> InstallKind;
    fn title(&self) -> &str;
    fn check_installed(&self, app: &AppHandle) -> bool;
    /// 固定下载地址。Harness 核心不实现：它的资产名随核心格式变化，
    /// 由安装流程按当前设置解析（见 `config::get_dsh_download_url`）。
    fn get_download_url(&self) -> Result<String, String> {
        Err(format!(
            "INSTALL_TASK_INVALID: {} has no fixed download URL",
            self.title()
        ))
    }
    /// 多个下载源：默认只有固定单源，npm 等依赖返回官方源 + 镜像兜底。
    fn get_download_urls(&self) -> Result<Vec<String>, String> {
        self.get_download_url().map(|url| vec![url])
    }
    fn get_install_path(&self, app: &AppHandle) -> PathBuf;
    /// 把该依赖当前解析出的安装根写回映射表（系统环境满足 → `null`）。
    ///
    /// 与 [`Installable::check_installed`] 同一套判定：检测到系统合规版本就不托管，
    /// 只有真正落到托管根的依赖才记录路径。
    fn record_mapping(&self, app: &AppHandle);
}

/// 依赖任务清单（唯一构造点：安装流程与映射回写共用同一组任务）。
pub fn tasks() -> Vec<Box<dyn Installable>> {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut tasks: Vec<Box<dyn Installable>> =
        vec![Box::new(Dsh), Box::new(Pnpm), Box::new(Npm)];
    #[cfg(windows)]
    tasks.push(Box::new(Git));
    tasks
}

// --- 私有 npm CLI 实现（Node 运行时由随包 Electron Node 模式提供） ---
pub struct Npm;

#[async_trait]
impl Installable for Npm {
    fn kind(&self) -> InstallKind {
        InstallKind::Npm
    }
    fn title(&self) -> &str {
        "npm"
    }
    fn get_download_url(&self) -> Result<String, String> {
        Ok(config::get_npm_download_urls()
            .into_iter()
            .next()
            .unwrap_or_default())
    }
    fn get_download_urls(&self) -> Result<Vec<String>, String> {
        Ok(config::get_npm_download_urls())
    }
    fn get_install_path(&self, app: &AppHandle) -> PathBuf {
        config::get_npm_install_path(app)
    }
    fn check_installed(&self, app: &AppHandle) -> bool {
        config::get_npm_cli_path(app).is_file()
            || crate::service::toolchain::local_user_toolchain(app).is_some()
    }
    fn record_mapping(&self, app: &AppHandle) {
        if config::get_npm_cli_path(app).is_file() {
            config::dependencies::record(
                app,
                InstallKind::Npm.dependency_key(),
                Some(config::get_npm_install_path(app)),
            );
        } else if crate::service::toolchain::local_user_toolchain(app).is_some() {
            config::dependencies::record(app, InstallKind::Npm.dependency_key(), None);
        }
    }
}

/// 回写全部依赖的映射（幂等；内容未变化时不落盘）。
pub fn record_mappings(app: &AppHandle) {
    for task in tasks() {
        task.record_mapping(app);
    }
}

#[cfg(test)]
mod tests {
    use super::{tasks, InstallKind};

    #[test]
    fn startup_tasks_do_not_download_a_standalone_node_runtime() {
        let tasks = tasks();
        let kinds: Vec<InstallKind> = tasks.iter().map(|task| task.kind()).collect();
        assert!(kinds.contains(&InstallKind::Dsh));
        assert!(kinds.contains(&InstallKind::Pnpm));
        assert!(kinds.contains(&InstallKind::Npm));
        for task in &tasks {
            assert_ne!(task.title(), "Node runtime");
            for url in task.get_download_urls().unwrap_or_default() {
                assert!(!url.contains("nodejs.org"), "unexpected Node download: {url}");
                assert!(!url.contains("node-v"), "unexpected Node download: {url}");
            }
        }
    }
}

// --- DeepSeek Harness 实现 ---
pub struct Dsh;

impl Dsh {
    /// 托管核心的磁盘形态是否已与 `core_asar` 设置不符：切换核心格式后必须重新下载。
    /// 随包内核随安装包分发、无法重下，不参与判定。
    pub fn format_mismatch(&self, app: &AppHandle) -> bool {
        config::dependencies::bundled_core_dir(app).is_none()
            && config::core_archive_in(&config::get_dsh_install_path(app)).is_some()
                != config::get_store_dat_setting(app).core_asar
    }
}

#[async_trait]
impl Installable for Dsh {
    fn kind(&self) -> InstallKind {
        InstallKind::Dsh
    }
    fn title(&self) -> &str {
        "Harness core"
    }
    fn get_install_path(&self, app: &AppHandle) -> PathBuf {
        let root = config::get_dsh_install_path(app);
        let deps = config::dependencies::deps_root(app);
        if root.starts_with(&deps) && config::core_archive_in(&root).is_some() {
            root
        } else {
            deps.join("dsh")
        }
    }
    fn check_installed(&self, app: &AppHandle) -> bool {
        // 文件在盘还不够：应用自动更新会把清单的最低支持核心版本顶高，而托管目录里
        // 还是升级前的旧文件。此时判为「未安装」才能让安装流程按记录 tag 重新下载，
        // 否则启动永远停在校验失败，重试也走同一条链路（issue #1374）。
        // 核心入口可能在 asar 归档内部（std::fs 看不到），必须走归档感知的判定。
        config::core_entry_exists(&crate::service::core::active_dsh_binary(app))
            && crate::service::core::app_core_meets_baseline(app)
            && !self.format_mismatch(app)
    }
    fn record_mapping(&self, app: &AppHandle) {
        // 记录**当前生效的根**而不是清单托管根：随包资源构建（离线包）里用户可以把内核
        // 切到 AppData 的槽位，写回托管根会把这次切换悄悄改回随包内核。
        let active = config::dependencies::active_root(app, config::dependencies::DEP_DSH);
        if config::core_entry_exists(&config::get_dsh_binary_path(app)) {
            config::dependencies::record(app, InstallKind::Dsh.dependency_key(), Some(active));
        } else if crate::service::core::active_version(app).is_some() {
            // 只有系统（本地）核心可用：该依赖由系统环境满足。
            config::dependencies::record(app, InstallKind::Dsh.dependency_key(), None);
        }
    }
}

// --- pnpm 实现（dsh 的 plugin 命令依赖） ---
pub struct Pnpm;

#[async_trait]
impl Installable for Pnpm {
    fn kind(&self) -> InstallKind {
        InstallKind::Pnpm
    }
    fn title(&self) -> &str {
        "pnpm"
    }
    fn get_download_url(&self) -> Result<String, String> {
        Ok(config::get_pnpm_download_url())
    }
    fn get_install_path(&self, app: &AppHandle) -> PathBuf {
        config::get_pnpm_install_path(app)
    }
    fn check_installed(&self, app: &AppHandle) -> bool {
        // 自带 pnpm 始终安装：用户运行时缺失/失败时兜底，也支持终端接管开关
        config::get_pnpm_binary_path(app).exists()
    }
    fn record_mapping(&self, app: &AppHandle) {
        let managed = config::get_pnpm_install_path(app);
        let bundled_present = config::get_pnpm_binary_path(app).exists();
        if bundled_present {
            config::dependencies::record(app, InstallKind::Pnpm.dependency_key(), Some(managed));
        } else if crate::service::cli::find_user_pnpm(app).is_some() {
            config::dependencies::record(app, InstallKind::Pnpm.dependency_key(), None);
        }
    }
}

// --- Windows Git 实现（插件的 git 托管依赖需要） ---
#[cfg(windows)]
pub struct Git;

#[cfg(windows)]
#[async_trait]
impl Installable for Git {
    fn kind(&self) -> InstallKind {
        InstallKind::Git
    }
    fn title(&self) -> &str {
        "Git"
    }

    fn get_download_url(&self) -> Result<String, String> {
        config::get_mingit_download_url()
    }

    fn get_install_path(&self, app: &AppHandle) -> PathBuf {
        config::get_mingit_install_path(app)
    }

    fn check_installed(&self, app: &AppHandle) -> bool {
        if let Some(system_git) = config::find_system_git_binary() {
            log::info!(
                "Detected usable system Git ({}), skipping bundled MinGit",
                system_git.display()
            );
            return true;
        }
        config::git_runtime_ready(app)
    }

    fn record_mapping(&self, app: &AppHandle) {
        let system = config::find_system_git_binary().is_some();
        let managed = config::get_mingit_install_path(app);
        config::dependencies::record(
            app,
            InstallKind::Git.dependency_key(),
            (!system).then_some(managed),
        );
    }
}
