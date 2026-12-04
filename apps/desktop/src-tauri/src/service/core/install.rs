//! ASAR 关闭时的核心安装：用随包 pnpm 从 npm registry 装出目录树核心。
//!
//! 核心版本号即目录名（`dependencies/<version>`），与 asar 时代按 release tag 命名的
//! 槽位并存；两种形态都能被 [`super::source`] 与 [`crate::config::dependencies`] 解析。

use crate::config;
use crate::service::download::{self, npm};
use crate::AppHandle;
use std::path::Path;
use tokio::process::Command;

/// 核心目录的 pnpm build 脚本白名单：核心依赖的原生模块必须显式放行，protobufjs 保持禁用。
const ALLOW_BUILDS: &str = "packages:\n  - '.'\nallowBuilds:\n  '@deepseek-ai/dsh-subprocess-local': true\n  koffi: true\n  node-pty: true\n  protobufjs: false\n";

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

fn is_asar_core(dir: &Path) -> bool {
    config::core_archive_in(dir).is_some()
}

/// 把指定版本装进 `dir`（目录树形态）。
///
/// 目录里已有 asar 归档（同一目录被 asar 核心占用）时拒绝安装：两种形态共用激活目录，
/// 静默覆盖会让运行中的核心在下次启动时变成另一份内容。
pub async fn install_into(
    app: &AppHandle,
    dir: &Path,
    version: &str,
    tracker: &mut download::ProgressTracker<'_, tauri_runtime_electron::ElectronRuntime>,
) -> Result<(), String> {
    if is_asar_core(dir) {
        return Err(format!(
            "CORE_INSTALL_CONFLICT: {} already holds an asar core",
            dir.display()
        ));
    }
    let node = crate::service::workflow::electron_executable(app)?;
    let bundled_pnpm = config::get_pnpm_binary_path(app);
    let (program, prefix) = if bundled_pnpm.is_file() {
        (node, Some(bundled_pnpm))
    } else if let Some(user_pnpm) = crate::service::cli::find_user_pnpm(app) {
        (user_pnpm, None)
    } else {
        return Err("PNPM_MISSING: pnpm is required to install the core".to_string());
    };
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    let manifest = dir.join(config::DSH_MANIFEST_RELATIVE);
    if !manifest.is_file() {
        std::fs::write(&manifest, "{\"name\":\"dsh-core\",\"private\":true}\n")
            .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    }
    // pnpm 11 在缺少 build 脚本白名单时会以 ERR_PNPM_IGNORED_BUILDS 中止；白名单必须
    // 与离线包 CI 使用同一份配置，否则在线安装与随包内核的原生模块行为不一致。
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
    if let Some(pnpm) = &prefix {
        command.env("ELECTRON_RUN_AS_NODE", "1");
        command.arg(pnpm);
    }
    command
        .arg("add")
        .arg(&spec)
        .arg("--config.confirmModulesPurge=false")
        .arg("--reporter=append-only")
        .current_dir(dir)
        .env("npm_config_registry", npm::registry_base(config::detect_region()))
        .env_remove("NODE_OPTIONS");
    if let Some(path) = std::env::var_os("PATH") {
        let mut entries = Vec::new();
        if let Some(parent) = program.parent() {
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
pub async fn resolve_target(
    app: &AppHandle,
    target: Option<&str>,
) -> Result<String, String> {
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

/// 盘上生效核心的形态是否与 ASAR 偏好不一致（用户还没点「切换」）。
///
/// 启动流程与更新提示据此保持现状：格式转换只在用户显式切换时发生。
pub fn format_pending(app: &AppHandle) -> bool {
    config::dependencies::bundled_core_dir(app).is_none()
        && config::core_entry_exists(&config::get_dsh_binary_path(app))
        && (config::core_archive_in(&config::get_dsh_install_path(app)).is_some()
            != config::get_store_dat_setting(app).core_asar)
}

/// 启动期安装目标：ASAR 开启时更新 `dependencies/dsh`，关闭时安装到
/// `dependencies.npm/<version>`（由调用方给出目标版本）。
pub fn install_dir(app: &AppHandle, core_asar: bool, version: &str) -> std::path::PathBuf {
    if core_asar {
        let active = config::get_dsh_install_path(app);
        let deps = config::dependencies::deps_root(app);
        if active.starts_with(&deps) {
            active
        } else {
            deps.join("dsh")
        }
    } else {
        config::dependencies::npm_deps_root(app).join(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_allowlist_keeps_native_modules_and_blocks_protobufjs() {
        for allowed in [
            "@deepseek-ai/dsh-subprocess-local",
            "koffi",
            "node-pty",
        ] {
            assert!(
                ALLOW_BUILDS
                    .lines()
                    .any(|line| line.contains(allowed) && line.trim_end().ends_with(": true")),
                "{allowed} must be allowed"
            );
        }
        assert!(ALLOW_BUILDS.contains("protobufjs: false"));
    }

    #[test]
    fn output_tail_keeps_the_last_twelve_lines() {
        let mut stdout = String::new();
        for index in 0..20 {
            stdout.push_str(&format!("line-{index}\n"));
        }
        let tail = output_tail(stdout.as_bytes(), b"");
        assert!(tail.contains("line-19"));
        assert!(!tail.contains("line-7"));
        assert!(tail.starts_with("line-8"));
    }
}
