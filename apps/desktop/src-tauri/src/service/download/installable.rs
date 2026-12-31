use crate::AppHandle;
use crate::config;
use crate::service::core::CoreSource;
use async_trait::async_trait;
use std::path::PathBuf;
use tauri::Runtime;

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
    use super::{InstallKind, tasks};
    use crate::config;

    fn dsh_core_installed<R: tauri::Runtime>(app: &crate::AppHandle<R>) -> bool {
        let dsh = super::Dsh;
        crate::config::core_entry_exists(&crate::service::core::active_dsh_binary(app))
            && crate::service::core::app_core_meets_baseline(app)
            && !dsh.format_mismatch(app)
    }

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

    const ISOLATION_CHILD: &str = "DSH_TEST_INSTALLABLE_ISOLATION";
    const MANAGED_ROOT_CHILD: &str = "DSH_TEST_MANAGED_ROOT_PRESERVATION";
    const MANUAL_LOCAL_CHILD: &str = "DSH_TEST_MANUAL_LOCAL_PRESERVATION";

    fn isolated_scratch(
        env_key: &str,
        test_name: &str,
    ) -> Option<std::path::PathBuf> {
        if let Some(root) = std::env::var_os(env_key) {
            return Some(std::path::PathBuf::from(root));
        }
        let scratch = tempfile::tempdir().unwrap();
        let user_bin = scratch.path().join("user-bin");
        std::fs::create_dir_all(&user_bin).unwrap();
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", test_name, "--nocapture"])
            .env(env_key, scratch.path())
            .env("PATH", &user_bin)
            .env("PNPM_HOME", scratch.path().join("pnpm-home"))
            .env("HOME", scratch.path())
            .env("USERPROFILE", scratch.path())
            .env("APPDATA", scratch.path().join("AppData/Roaming"))
            .env("LOCALAPPDATA", scratch.path().join("AppData/Local"))
            .env("XDG_DATA_HOME", scratch.path().join(".local/share"))
            .env("DSH_HOME", scratch.path().join(".dsh"))
            .env("DSH_E2E_HOME", scratch.path())
            .env("DSH_DOWNLOAD_CACHE_DIR", scratch.path().join("dependencies"))
            .env("TAURI_WEBDRIVER_PORT", "4445")
            .env_remove("DSH_CLI_PATH")
            .env_remove("NPM_CONFIG_PREFIX")
            .env_remove("npm_config_prefix")
            .env_remove("MISE_DATA_DIR");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        None
    }

    fn write_pnpm_local_core(scratch: &std::path::Path, version: &str) -> std::path::PathBuf {
        let pnpm_home = scratch.join("pnpm-home");
        let local_bin = pnpm_home.join("bin").join(if cfg!(windows) {
            "dsh.cmd"
        } else {
            "dsh"
        });
        std::fs::create_dir_all(local_bin.parent().unwrap()).unwrap();
        std::fs::write(&local_bin, "local dsh fixture").unwrap();
        let package = pnpm_home.join(
            "global/v11/366a1d-18f20063dec3b9c2-0/node_modules/@deepseek-ai/dsh",
        );
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(
            package.join("package.json"),
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}"}}"#),
        )
        .unwrap();
        std::fs::write(package.join("lib/bin.js"), "local entry").unwrap();
        package
    }

    fn write_managed_npm_slot(slot: &std::path::Path, version: &str) {
        let package = slot.join("node_modules/@deepseek-ai/dsh");
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(
            package.join("package.json"),
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}"}}"#),
        )
        .unwrap();
        std::fs::write(package.join("lib/bin.js"), "managed entry").unwrap();
        std::fs::write(
            slot.join("package.json"),
            format!(r#"{{"dependencies":{{"@deepseek-ai/dsh":"{version}"}}}}"#),
        )
        .unwrap();
        std::fs::write(
            slot.join(".dsh-pkg-directory.json"),
            format!(r#"{{"tag":"dsh-{version}-1"}}"#),
        )
        .unwrap();
    }

    fn remove_pnpm_local_core(scratch: &std::path::Path, package: &std::path::Path) {
        std::fs::remove_dir_all(package).unwrap();
        let local_bin = scratch.join("pnpm-home/bin").join(if cfg!(windows) {
            "dsh.cmd"
        } else {
            "dsh"
        });
        let _ = std::fs::remove_file(local_bin);
    }

    #[test]
    fn pnpm_isolated_local_core_satisfies_runtime_checks_without_managed_core() {
        let Some(scratch) = isolated_scratch(
            ISOLATION_CHILD,
            "service::download::installable::tests::pnpm_isolated_local_core_satisfies_runtime_checks_without_managed_core",
        ) else {
            return;
        };
        let pnpm_home = scratch.join("pnpm-home");
        let local_bin = pnpm_home.join("bin").join(if cfg!(windows) {
            "dsh.cmd"
        } else {
            "dsh"
        });
        std::fs::create_dir_all(local_bin.parent().unwrap()).unwrap();
        std::fs::write(&local_bin, "local dsh fixture").unwrap();
        let package = pnpm_home.join(
            "global/v11/366a1d-18f20063dec3b9c2-0/node_modules/@deepseek-ai/dsh",
        );
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(
            package.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.4.1"}"#,
        )
        .unwrap();
        std::fs::write(package.join("lib/bin.js"), "local entry").unwrap();
        crate::service::core::write_test_native_binding(&package);
        let user_pnpm = scratch.join("user-bin").join(if cfg!(windows) {
            "pnpm.cmd"
        } else {
            "pnpm"
        });
        std::fs::write(&user_pnpm, "user pnpm fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&user_pnpm, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override =
            Some(tauri::utils::config::AppDirectoriesOverride::Root(
                scratch.join("app-data"),
            ));
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::Local
        );
        assert_eq!(
            crate::service::core::active_version(app).as_deref(),
            Some("0.4.1")
        );
        assert_eq!(
            crate::service::core::installed_core_version(app).as_deref(),
            Some("0.4.1")
        );
        assert_eq!(
            crate::service::core::active_dsh_binary(app),
            package.join("lib/bin.js")
        );
        assert!(dsh_core_installed(app));
        assert!(super::pnpm_installed(app));
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string());
        });
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::Local
        );
        super::record_dsh_mapping(app);
        assert_eq!(
            config::dependencies::read_mapping(app).get("dsh"),
            Some(None)
        );
        assert_eq!(
            config::dependencies::read_mapping(app)
                .get(config::dependencies::DEP_DSH_MANAGED),
            None
        );
        let same_version = crate::service::download::LatestDshPkg {
            tag: "dsh-0.4.1-49897955952".into(),
            commit: "49897955952".into(),
            asset_url: "https://example.invalid/core.asar.zip".into(),
            digest: Some("digest".into()),
        };
        assert!(!crate::service::workflow::dsh_task_outdated(
            app,
            true,
            Some(&same_version),
            None
        ));
        assert!(!crate::service::workflow::dsh_task_outdated(
            app,
            false,
            None,
            Some("0.4.1")
        ));
        let newer_version = crate::service::download::LatestDshPkg {
            tag: "dsh-0.4.2-49897955953".into(),
            commit: "49897955953".into(),
            asset_url: "https://example.invalid/core.asar.zip".into(),
            digest: Some("digest".into()),
        };
        assert!(crate::service::workflow::dsh_task_outdated(
            app,
            true,
            Some(&newer_version),
            None
        ));
        std::fs::remove_file(&user_pnpm).unwrap();
        assert!(!super::pnpm_installed(app));
        let managed = crate::config::get_pnpm_binary_path(app);
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        std::fs::write(&managed, "managed pnpm fixture").unwrap();
        assert!(super::pnpm_installed(app));
        remove_pnpm_local_core(&scratch, &package);
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::App
        );
        assert!(!dsh_core_installed(app));
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            config::dependencies::managed_root(app, config::dependencies::DEP_DSH)
        );
        assert!(!config::core_entry_exists(&config::get_dsh_binary_path(app)));
        super::record_dsh_mapping(app);
        let mapping = config::dependencies::read_mapping(app);
        assert_eq!(mapping.get("dsh"), Some(None));
        assert_eq!(
            mapping.get(config::dependencies::DEP_DSH_MANAGED),
            None
        );
        let _ = local_bin;
    }

    #[test]
    fn local_managed_root_is_preserved_and_reused_when_app_falls_back() {
        let Some(scratch) = isolated_scratch(
            MANAGED_ROOT_CHILD,
            "service::download::installable::tests::local_managed_root_is_preserved_and_reused_when_app_falls_back",
        ) else {
            return;
        };
        let version = config::manifest::minimum_dsh_version_bundled().unwrap();
        let package = write_pnpm_local_core(&scratch, &version);
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override =
            Some(tauri::utils::config::AppDirectoriesOverride::Root(
                scratch.join("app-data"),
            ));
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();
        let slot = config::dependencies::npm_deps_root(app).join(&version);
        write_managed_npm_slot(&slot, &version);
        config::dependencies::record(
            app,
            config::dependencies::DEP_DSH,
            Some(slot.clone()),
        );
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = None;
            setting.core_asar = false;
            setting.dsh_core_version = Some(version.clone());
        });
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::Local
        );
        assert_eq!(
            crate::service::core::active_version(app).as_deref(),
            Some(version.as_str())
        );
        super::record_dsh_mapping(app);
        let mapping = config::dependencies::read_mapping(app);
        assert_eq!(mapping.get("dsh"), Some(None));
        assert_eq!(
            mapping.get(config::dependencies::DEP_DSH_MANAGED),
            Some(Some(slot.clone()))
        );
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            slot
        );
        assert!(dsh_core_installed(app));

        remove_pnpm_local_core(&scratch, &package);
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::App
        );
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            slot
        );
        assert_eq!(config::get_dsh_install_path(app), slot);
        assert_eq!(
            config::get_dsh_binary_path(app),
            slot.join("node_modules/@deepseek-ai/dsh/lib/bin.js")
        );
        assert!(dsh_core_installed(app));
        assert!(!crate::service::workflow::dsh_task_outdated(
            app,
            false,
            None,
            Some(version.as_str())
        ));

        config::dependencies::remove(app, config::dependencies::DEP_DSH_MANAGED);
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            slot
        );
        assert!(dsh_core_installed(app));
        super::record_dsh_mapping(app);
        assert_eq!(
            config::dependencies::read_mapping(app).get("dsh"),
            Some(Some(slot.clone()))
        );

        std::fs::remove_dir_all(&slot).unwrap();
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::App
        );
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            config::dependencies::managed_root(app, config::dependencies::DEP_DSH)
        );
        assert!(!dsh_core_installed(app));
        assert!(!config::core_entry_exists(&config::get_dsh_binary_path(app)));
        super::record_dsh_mapping(app);
        let after_removal = config::dependencies::read_mapping(app);
        assert_eq!(after_removal.get("dsh"), Some(None));
        assert_eq!(
            after_removal.get(config::dependencies::DEP_DSH_MANAGED),
            None
        );
    }

    #[test]
    fn manual_local_selection_preserves_installed_managed_root() {
        let Some(scratch) = isolated_scratch(
            MANUAL_LOCAL_CHILD,
            "service::download::installable::tests::manual_local_selection_preserves_installed_managed_root",
        ) else {
            return;
        };
        let version = config::manifest::minimum_dsh_version_bundled().unwrap();
        let package = write_pnpm_local_core(&scratch, &version);
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().app.app_directories_override =
            Some(tauri::utils::config::AppDirectoriesOverride::Root(
                scratch.join("app-data"),
            ));
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .unwrap();
        let app = app.handle();
        let slot = config::dependencies::npm_deps_root(app).join(&version);
        write_managed_npm_slot(&slot, &version);
        config::dependencies::record(
            app,
            config::dependencies::DEP_DSH,
            Some(slot.clone()),
        );
        config::update_store_dat_setting(app, |setting| {
            setting.active_core = Some("app".to_string());
            setting.core_asar = false;
            setting.dsh_core_version = Some(version.clone());
        });
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::App
        );
        tauri::async_runtime::block_on(crate::service::core::set_active(app, "local"))
            .unwrap();
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::Local
        );
        let mapping = config::dependencies::read_mapping(app);
        assert_eq!(mapping.get("dsh"), Some(None));
        assert_eq!(
            mapping.get(config::dependencies::DEP_DSH_MANAGED),
            Some(Some(slot.clone()))
        );
        remove_pnpm_local_core(&scratch, &package);
        assert_eq!(
            crate::service::core::active_source(app),
            crate::service::core::CoreSource::App
        );
        assert_eq!(
            config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            slot
        );
        assert!(dsh_core_installed(app));
        assert!(!crate::service::workflow::dsh_task_outdated(
            app,
            false,
            None,
            Some(version.as_str())
        ));
    }
}

// --- DeepSeek Harness 实现 ---
pub struct Dsh;

fn dsh_format_mismatch<R: Runtime>(app: &AppHandle<R>) -> bool {
    crate::service::core::active_source(app) == CoreSource::App
        && config::dependencies::bundled_core_dir(app).is_none()
        && config::core_archive_in(&config::get_dsh_install_path(app)).is_some()
            != config::get_store_dat_setting(app).core_asar
}

impl Dsh {
    /// 托管核心的磁盘形态是否已与 `core_asar` 设置不符：切换核心格式后必须重新下载。
    /// 随包内核随安装包分发、无法重下，不参与判定。
    pub fn format_mismatch<R: Runtime>(&self, app: &AppHandle<R>) -> bool {
        dsh_format_mismatch(app)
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
        record_dsh_mapping(app);
    }
}

pub(crate) fn record_dsh_mapping<R: Runtime>(app: &AppHandle<R>) {
    if crate::service::core::active_source(app) == CoreSource::Local {
        config::dependencies::record_dsh_system(app);
        return;
    }
    let active = config::dependencies::active_root(app, config::dependencies::DEP_DSH);
    if config::core_entry_exists(&config::get_dsh_binary_path(app)) {
        config::dependencies::record(app, InstallKind::Dsh.dependency_key(), Some(active));
    } else if crate::service::core::active_version(app).is_some() {
        config::dependencies::record(app, InstallKind::Dsh.dependency_key(), None);
    }
}

// --- pnpm 实现（dsh 的 plugin 命令依赖） ---
pub struct Pnpm;

pub(crate) fn pnpm_installed<R: Runtime>(app: &AppHandle<R>) -> bool {
    config::get_pnpm_binary_path(app).exists()
        || crate::service::cli::find_user_pnpm(app).is_some()
}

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
        pnpm_installed(app)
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
