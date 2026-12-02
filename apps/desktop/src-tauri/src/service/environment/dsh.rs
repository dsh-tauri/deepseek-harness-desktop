use crate::AppHandle;
use crate::config;
use crate::service::core;
use crate::service::download::npm;
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use tokio::process::Command;

use super::{EnvTracker, Environment};

/// 核心安装目录的 pnpm build 脚本白名单（与离线包 CI 使用同一份配置）。
const ALLOW_BUILDS: &str = "packages:\n  - '.'\nallowBuilds:\n  '@deepseek-ai/dsh-subprocess-local': true\n  koffi: true\n  node-pty: true\n  protobufjs: false\n";

/// 核心引擎：以 `pnpm add @deepseek-ai/dsh@<version>` 装进托管目录。
pub struct Dsh;

impl Dsh {
    fn managed_dir(app: &AppHandle) -> PathBuf {
        config::dependencies::managed_root(app, config::dependencies::DEP_DSH)
    }
}

fn install_dir(app: &AppHandle) -> PathBuf {
    let active = config::get_dsh_install_path(app);
    let deps = config::dependencies::deps_root(app);
    if active.starts_with(&deps) {
        active
    } else {
        Dsh::managed_dir(app)
    }
}

fn output_tail(stdout: &[u8], stderr: &[u8]) -> String {
    let mut lines: Vec<String> = stdout
        .iter()
        .chain(stderr)
        .copied()
        .collect::<Vec<u8>>()
        .split(|byte| *byte == b'\n')
        .map(|line| String::from_utf8_lossy(line).trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() > 12 {
        lines = lines.split_off(lines.len() - 12);
    }
    lines.join(" | ")
}

/// 用随包 pnpm 把指定版本装进目标目录；入口不存在视为失败。
pub async fn install(
    app: &AppHandle,
    dir: &Path,
    version: &str,
    tracker: &mut EnvTracker<'_>,
) -> Result<(), String> {
    let node = crate::service::workflow::node_executable(app)?;
    let bundled_pnpm = config::get_pnpm_binary_path(app);
    // 优先用随包 pnpm（版本可校验）；没有捆绑版时回落到系统 pnpm，避免离线包/CI 里
    // 仅因缺捆绑版就装不了核心。
    let (program, prefix) = if bundled_pnpm.is_file() {
        (node.clone(), vec![bundled_pnpm.into_os_string()])
    } else if let Some(user_pnpm) = crate::service::cli::find_user_pnpm(app) {
        (user_pnpm, Vec::new())
    } else {
        return Err("PNPM_MISSING: pnpm is required to install the core".to_string());
    };
    std::fs::create_dir_all(dir).map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    let manifest = dir.join(config::DSH_MANIFEST_RELATIVE);
    if !manifest.is_file() {
        std::fs::write(&manifest, "{\"name\":\"dsh-core\",\"private\":true}\n")
            .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    }
    // pnpm 11 会在缺少 build 脚本白名单时以 ERR_PNPM_IGNORED_BUILDS 中止：核心依赖的原生
    // 模块（koffi / node-pty / subprocess-local）必须显式放行，protobufjs 保持禁用。
    let workspace = dir.join("pnpm-workspace.yaml");
    if !workspace.is_file() {
        std::fs::write(&workspace, ALLOW_BUILDS)
            .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    }

    let spec = format!("{}@{}", config::DSH_NPM_NAME, version);
    tracker.start_phase("install", &format!("安装 Harness 核心 {version}"));
    tracker.update(
        10.0,
        format!("pnpm add {spec}"),
        format!("pnpm add {spec} in {}", dir.display()),
    );

    let mut command = Command::new(&program);
    command
        .args(&prefix)
        .arg("add")
        .arg(&spec)
        .arg("--config.confirmModulesPurge=false")
        .arg("--reporter=append-only")
        .current_dir(dir)
        .env("npm_config_registry", npm::registry_base(config::detect_region()))
        .env_remove("NODE_OPTIONS");
    if let Some(path) = std::env::var_os("PATH") {
        let mut entries = Vec::new();
        if let Some(parent) = node.parent() {
            entries.push(parent.to_path_buf());
        }
        entries.extend(std::env::split_paths(&path));
        if let Ok(joined) = std::env::join_paths(entries) {
            command.env("PATH", joined);
        }
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let output = command
        .output()
        .await
        .map_err(|error| format!("CORE_INSTALL_FAILED: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "CORE_INSTALL_FAILED: {}",
            output_tail(&output.stdout, &output.stderr)
        ));
    }

    tracker.update(90.0, format!("核心 {version} 已落盘"), String::new());
    if !config::core_entry_exists(&config::dsh_binary_at(dir, app)) {
        return Err(format!(
            "CORE_INSTALL_INCOMPLETE: {version} installed without a runnable entry"
        ));
    }
    tracker.end_phase();
    Ok(())
}

/// 解析要安装的版本：显式指定优先，否则取 npm 上的最新稳定版。
pub async fn resolve_target(app: &AppHandle, target: Option<&str>) -> Result<String, String> {
    if let Some(version) = target {
        return Ok(version.to_string());
    }
    if let Some(latest) = npm::fetch_latest(app).await? {
        return Ok(latest);
    }
    let versions = npm::fetch_versions(app).await?;
    versions
        .into_iter()
        .find(|version| !npm::is_preview_version(version))
        .ok_or_else(|| "CORE_VERSION_UNAVAILABLE: npm registry lists no installable core".to_string())
}

#[async_trait]
impl Environment for Dsh {
    fn key(&self) -> &'static str {
        config::dependencies::DEP_DSH
    }

    fn title(&self) -> &'static str {
        "Harness 核心"
    }

    fn version(&self, app: &AppHandle) -> Option<String> {
        config::get_dsh_version(app)
    }

    fn installed(&self, app: &AppHandle) -> bool {
        // 文件在盘还不够：清单的最低支持核心版本被顶高后，托管目录里的旧文件要让位给
        // 重新安装，否则启动永远停在校验失败（issue #1374）。
        config::core_entry_exists(&crate::service::core::active_dsh_binary(app))
            && core::app_core_meets_baseline(app)
    }

    fn record_mapping(&self, app: &AppHandle) {
        let active = config::dependencies::active_root(app, config::dependencies::DEP_DSH);
        if config::core_entry_exists(&config::get_dsh_binary_path(app)) {
            config::dependencies::record(app, config::dependencies::DEP_DSH, Some(active));
        } else if core::active_version(app).is_some() {
            config::dependencies::record(app, config::dependencies::DEP_DSH, None);
        }
    }

    fn phases(&self) -> usize {
        1
    }

    async fn ensure(
        &self,
        app: &AppHandle,
        target: Option<&str>,
        tracker: &mut EnvTracker<'_>,
    ) -> Result<bool, String> {
        let bundled_active = config::dependencies::bundled_core_dir(app)
            .is_some_and(|bundled| config::get_dsh_install_path(app) == bundled);
        if bundled_active && self.installed(app) {
            self.record_mapping(app);
            tracker.skip_phases(self.phases());
            return Ok(false);
        }
        // 随包归档（便携包、安装器未执行解压的降级形态）：解出来就是托管根，
        // 不必再联网解析要装哪个版本——离线机器上那一步必然失败。
        if !self.installed(app) && super::bundle::pending(app, config::dependencies::DEP_DSH) {
            super::bundle::install(app, config::dependencies::DEP_DSH, tracker).await?;
            self.record_mapping(app);
            return Ok(true);
        }
        let wanted = resolve_target(app, target).await?;
        if self.installed(app) && self.version(app).as_deref() == Some(wanted.as_str()) {
            self.record_mapping(app);
            tracker.skip_phases(self.phases());
            return Ok(false);
        }
        let dir = install_dir(app);
        install(app, &dir, &wanted, tracker).await?;
        config::dependencies::record(app, config::dependencies::DEP_DSH, Some(dir));
        Ok(true)
    }
}