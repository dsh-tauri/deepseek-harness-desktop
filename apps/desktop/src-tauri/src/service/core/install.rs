use crate::AppHandle;
use crate::config;
use crate::service::download::{self, npm};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::process::Command;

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

fn system_node_available(app: &AppHandle) -> bool {
    #[cfg(windows)]
    {
        crate::service::cli::find_user_node(&crate::service::cli::get_bin_dir(app)).is_some()
    }
    #[cfg(not(windows))]
    {
        let bin_dir = crate::service::cli::get_bin_dir(app);
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir != bin_dir && dir.join("node").is_file())
        })
    }
}

fn create_node_shim(program: &Path) -> Result<tempfile::TempDir, String> {
    let dir = tempfile::Builder::new()
        .prefix("dsh-core-node-shim-")
        .tempdir_in(std::env::temp_dir())
        .map_err(|error| format!("CORE_INSTALL_NODE_SHIM_FAILED: {error}"))?;
    #[cfg(windows)]
    {
        let program = program.to_string_lossy().replace('%', "%%");
        let script = format!("@echo off\r\n\"{program}\" %*\r\n");
        std::fs::write(dir.path().join("node.cmd"), script)
            .map_err(|error| format!("CORE_INSTALL_NODE_SHIM_FAILED: {error}"))?;
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let escaped = program.to_string_lossy().replace('\'', "'\\''");
        let script = format!("#!/bin/sh\nexec '{escaped}' \"$@\"\n");
        let shim = dir.path().join("node");
        std::fs::write(&shim, script)
            .map_err(|error| format!("CORE_INSTALL_NODE_SHIM_FAILED: {error}"))?;
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("CORE_INSTALL_NODE_SHIM_FAILED: {error}"))?;
    }
    Ok(dir)
}

pub async fn install_into(
    app: &AppHandle,
    dir: &Path,
    version: &str,
    tracker: &mut download::ProgressTracker<'_, tauri_runtime_electron::ElectronRuntime>,
) -> Result<(), String> {
    let registry = npm::registry_base(app);
    install_into_with_registry(app, dir, version, tracker, &registry).await
}

pub(crate) async fn install_into_with_registry(
    app: &AppHandle,
    dir: &Path,
    version: &str,
    tracker: &mut download::ProgressTracker<'_, tauri_runtime_electron::ElectronRuntime>,
    registry: &str,
) -> Result<(), String> {
    if is_asar_core(dir) {
        return Err(format!(
            "CORE_INSTALL_CONFLICT: {} already holds an asar core",
            dir.display()
        ));
    }
    let pnpm = resolve_pnpm(app)?;
    std::fs::create_dir_all(dir).map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    let manifest = dir.join(config::DSH_MANIFEST_RELATIVE);
    if !manifest.is_file() {
        std::fs::write(&manifest, "{\"name\":\"dsh-core\",\"private\":true}\n")
            .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    }
    let workspace = dir.join("pnpm-workspace.yaml");
    if !workspace.is_file() {
        std::fs::write(&workspace, ALLOW_BUILDS)
            .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    }

    let spec = format!("{}@{}", config::DSH_NPM_NAME, version);
    tracker.start_phase("install", &format!("Installing Harness core {version}"));
    tracker.update(
        10.0,
        format!("pnpm add {spec}"),
        format!("pnpm add {spec} in {}", dir.display()),
    );

    let args = vec![
        spec.clone(),
        "--config.confirmModulesPurge=false".to_string(),
        "--reporter=append-only".to_string(),
    ];
    run_pnpm_add(app, &pnpm, dir, registry, &args).await?;
    if let Err(error) = super::sharp::ensure_linux_sharp_fallback(app, dir, registry).await {
        log::warn!("{error}");
    }

    tracker.update(90.0, format!("Core {version} installed"), String::new());
    if !config::core_entry_exists(&config::dsh_binary_at(dir, app)) {
        return Err(format!(
            "CORE_INSTALL_INCOMPLETE: {version} installed without a runnable entry"
        ));
    }
    tracker.end_phase();
    Ok(())
}

pub(super) struct PnpmRuntime {
    node: PathBuf,
    program: PathBuf,
    prefix: Option<PathBuf>,
}

pub(super) fn resolve_pnpm(app: &AppHandle) -> Result<PnpmRuntime, String> {
    let node = crate::service::workflow::electron_executable(app)?;
    let bundled_pnpm = config::get_pnpm_binary_path(app);
    if bundled_pnpm.is_file() {
        Ok(PnpmRuntime {
            program: node.clone(),
            node,
            prefix: Some(bundled_pnpm),
        })
    } else if let Some(user_pnpm) = crate::service::cli::find_user_pnpm(app) {
        Ok(PnpmRuntime {
            node,
            program: user_pnpm,
            prefix: None,
        })
    } else {
        Err("PNPM_MISSING: pnpm is required to install the core".to_string())
    }
}

pub(super) async fn run_pnpm_add(
    app: &AppHandle,
    pnpm: &PnpmRuntime,
    dir: &Path,
    registry: &str,
    args: &[String],
) -> Result<(), String> {
    let proxy_setting = config::get_store_dat_setting(app);
    let proxy_env =
        config::proxy::proxy_child_env(&proxy_setting.proxy_url, proxy_setting.service_host());
    let mut command = Command::new(&pnpm.program);
    if let Some(prefix) = &pnpm.prefix {
        command.arg(prefix);
    }
    command
        .arg("add")
        .args(args)
        .current_dir(dir)
        .env("ELECTRON_RUN_AS_NODE", "1")
        .env("npm_config_registry", registry)
        .env("pnpm_config_registry", registry)
        .env_remove("NODE_OPTIONS")
        .kill_on_drop(true);
    for (key, value) in proxy_env {
        command.env(key, value);
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

    let log_path = dir.join(".core-install.log");
    let log_file = std::fs::File::create(&log_path)
        .map_err(|error| format!("CORE_INSTALL_LOG_FAILED: {error}"))?;
    let log_err = log_file
        .try_clone()
        .map_err(|error| format!("CORE_INSTALL_LOG_FAILED: {error}"))?;
    let shim = if !system_node_available(app) {
        Some(create_node_shim(&pnpm.node)?)
    } else {
        None
    };
    if let Some(path) = std::env::var_os("PATH") {
        let mut entries = Vec::new();
        if let Some(shim) = &shim {
            entries.push(shim.path().to_path_buf());
        }
        if let Some(parent) = pnpm.program.parent() {
            entries.push(parent.to_path_buf());
        }
        entries.extend(std::env::split_paths(&path));
        if let Ok(joined) = std::env::join_paths(entries) {
            command.env("PATH", joined);
        }
    }
    // 把 pnpm 输出落到核心目录内的临时日志，失败时读回尾部作为错误详情。
    let status_result = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err))
        .status()
        .await;
    if let Some(shim) = shim
        && let Err(error) = shim.close()
    {
        log::warn!("CORE_INSTALL_NODE_SHIM_CLEANUP_FAILED: {error}");
    }
    let status = match status_result {
        Ok(status) => status,
        Err(error) => {
            let _ = std::fs::remove_file(&log_path);
            return Err(format!("CORE_INSTALL_FAILED: {error}"));
        }
    };
    let output = std::fs::read(&log_path).unwrap_or_default();
    let _ = std::fs::remove_file(&log_path);
    if !status.success() {
        return Err(format!(
            "CORE_INSTALL_FAILED: {}",
            output_tail(&output, b"")
        ));
    }
    Ok(())
}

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
        .ok_or_else(|| {
            "CORE_VERSION_UNAVAILABLE: npm registry lists no installable core".to_string()
        })
}

pub fn format_pending(app: &AppHandle) -> bool {
    config::dependencies::bundled_core_dir(app).is_none()
        && config::core_entry_exists(&config::get_dsh_binary_path(app))
        && crate::service::core::app_core_meets_baseline(app)
        && (config::core_archive_in(&config::get_dsh_install_path(app)).is_some()
            != config::get_store_dat_setting(app).core_asar)
}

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
        for allowed in ["@deepseek-ai/dsh-subprocess-local", "koffi", "node-pty"] {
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
