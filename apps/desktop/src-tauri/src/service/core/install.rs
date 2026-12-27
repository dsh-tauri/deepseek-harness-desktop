use crate::AppHandle;
use crate::config;
use crate::service::download::{self, npm};
use std::path::Path;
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
    let node = crate::service::workflow::electron_executable(app)?;
    let preference = config::package_manager_preference(app);
    let bundled_pnpm = config::get_pnpm_binary_path(app);
    let resolved_pnpm = preference
        .prefers_pnpm()
        .then(|| crate::service::toolchain::resolved_pnpm(app));
    let preferred_user_pnpm = resolved_pnpm.as_ref().and_then(|pnpm| {
        let supported = pnpm.compatible
            && pnpm.source != crate::service::toolchain::ToolSource::Bundled
            && pnpm
                .version
                .as_deref()
                .is_some_and(pnpm_supports_core_allow_builds);
        supported
            .then(|| pnpm.path.clone().map(std::path::PathBuf::from))
            .flatten()
            .filter(|path| path.is_file())
            .map(|path| (path, pnpm.native))
    });
    let scanned_user_pnpm = if preference.prefers_pnpm()
        && preferred_user_pnpm.is_none()
        && resolved_pnpm
            .as_ref()
            .is_some_and(|pnpm| pnpm.source == crate::service::toolchain::ToolSource::UserEnv)
    {
        crate::service::toolchain::resolved_user_pnpm_for_core_install(app)
    } else {
        None
    };
    let resolved_bundled = if preference.prefers_pnpm() {
        match resolved_pnpm.as_ref() {
            Some(pnpm)
                if pnpm.compatible
                    && pnpm.source == crate::service::toolchain::ToolSource::Bundled =>
            {
                pnpm.path
                    .clone()
                    .map(std::path::PathBuf::from)
                    .filter(|path| path.is_file())
                    .map(|path| (path, pnpm.native))
            }
            _ => crate::service::toolchain::resolved_bundled_pnpm(app),
        }
    } else {
        None
    };
    let (program, prefix) = if let Some((path, native)) = preferred_user_pnpm.or(scanned_user_pnpm) {
        if native {
            (path, None)
        } else {
            (node.clone(), Some(path))
        }
    } else if let Some((path, native)) = resolved_bundled {
        if native {
            (path, None)
        } else {
            (node.clone(), Some(path))
        }
    } else if preference.prefers_pnpm() {
        let user_pnpm_present = crate::service::cli::find_user_pnpm(app).is_some();
        return Err(match (
            resolved_pnpm.as_ref().and_then(|pnpm| pnpm.version.as_deref()),
            user_pnpm_present,
        ) {
            (Some(version), _) => format!(
                "PNPM_VERSION_UNSUPPORTED: core installation requires pnpm 10.26.0 or newer (found {version}); install the bundled pnpm or upgrade pnpm"
            ),
            (None, true) => "PNPM_VERSION_UNSUPPORTED: unable to verify pnpm version; core installation requires pnpm 10.26.0 or newer".to_string(),
            (None, false) => "PNPM_MISSING: pnpm is required to install the core".to_string(),
        });
    } else if bundled_pnpm.is_file() {
        (node.clone(), Some(bundled_pnpm))
    } else if let Some(user_pnpm) = crate::service::cli::find_user_pnpm(app) {
        (user_pnpm, None)
    } else {
        return Err("PNPM_MISSING: pnpm is required to install the core".to_string());
    };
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

    let proxy_setting = config::get_store_dat_setting(app);
    let proxy_env =
        config::proxy::proxy_child_env(&proxy_setting.proxy_url, proxy_setting.service_host());
    let mut command = Command::new(&program);
    if let Some(pnpm) = &prefix {
        command.arg(pnpm);
    }
    command
        .arg("add")
        .arg(&spec)
        .arg("--config.confirmModulesPurge=false")
        .arg("--reporter=append-only")
        .current_dir(dir)
        .env("ELECTRON_RUN_AS_NODE", "1")
        .env("npm_config_registry", registry)
        .env("pnpm_config_registry", registry)
        .env_remove("NODE_OPTIONS");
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
        Some(create_node_shim(&node)?)
    } else {
        None
    };
    if let Some(path) = std::env::var_os("PATH") {
        let mut entries = Vec::new();
        if let Some(shim) = &shim {
            entries.push(shim.path().to_path_buf());
        }
        if let Some(parent) = program.parent() {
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

    tracker.update(90.0, format!("Core {version} installed"), String::new());
    if !config::core_entry_exists(&config::dsh_binary_at(dir, app)) {
        return Err(format!(
            "CORE_INSTALL_INCOMPLETE: {version} installed without a runnable entry"
        ));
    }
    tracker.end_phase();
    Ok(())
}

fn pnpm_supports_core_allow_builds(version: &str) -> bool {
    semver::Version::parse(version).is_ok_and(|version| version >= semver::Version::new(10, 26, 0))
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

    #[test]
    fn core_install_user_pnpm_requires_allow_builds_support() {
        for (version, supported) in [
            ("10.25.9", false),
            ("10.26.0", true),
            ("10.26.1", true),
            ("11.7.0", true),
            ("12.29.0", true),
            ("9.15.0", false),
            ("invalid", false),
            ("", false),
        ] {
            assert_eq!(
                pnpm_supports_core_allow_builds(version),
                supported,
                "{version}"
            );
        }
    }
}
