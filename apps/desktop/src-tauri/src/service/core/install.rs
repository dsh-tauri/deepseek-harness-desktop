use crate::AppHandle;
use crate::config;
use crate::service::download::{self, npm};
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

const ALLOW_BUILDS: &str = "packages:\n  - '.'\nallowBuilds:\n  '@deepseek-ai/dsh-subprocess-local': true\n  koffi: true\n  node-pty: true\n  protobufjs: false\n";
pub(crate) const PKG_DIRECTORY_MARKER: &str = ".dsh-pkg-directory.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirectoryCoreDelivery {
    PnpmRegistry,
    PkgRelease,
}

pub(crate) fn directory_core_delivery_for_os(os: &str) -> DirectoryCoreDelivery {
    if os == "linux" {
        DirectoryCoreDelivery::PkgRelease
    } else {
        DirectoryCoreDelivery::PnpmRegistry
    }
}

pub(crate) fn directory_core_delivery() -> DirectoryCoreDelivery {
    directory_core_delivery_for_os(std::env::consts::OS)
}

pub(crate) fn directory_core_uses_pkg() -> bool {
    directory_core_delivery() == DirectoryCoreDelivery::PkgRelease
}

pub(crate) fn directory_slot_ready(dir: &Path, delivery: DirectoryCoreDelivery) -> bool {
    delivery != DirectoryCoreDelivery::PkgRelease || is_pkg_directory_slot(dir)
}

pub(crate) fn is_pkg_directory_slot(dir: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(dir.join(PKG_DIRECTORY_MARKER)) else {
        return false;
    };
    let Ok(marker) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    let Some(tag) = marker.get("tag").and_then(|value| value.as_str()) else {
        return false;
    };
    let Some(version) = download::parse_version_from_tag(tag) else {
        return false;
    };
    config::dsh_version_at(&config::manifest_in(dir)).as_deref() == Some(version.as_str())
}

pub(crate) fn release_tag_for_version(
    metas: &[download::DshPkgReleaseMeta],
    version: &str,
) -> Option<String> {
    metas
        .iter()
        .find(|meta| {
            download::parse_version_from_tag(&meta.tag).as_deref() == Some(version)
        })
        .map(|meta| meta.tag.clone())
}

pub(crate) fn directory_versions_from_releases(
    metas: &[download::DshPkgReleaseMeta],
) -> Vec<String> {
    download::npm::sorted_versions(
        metas
            .iter()
            .filter_map(|meta| download::parse_version_from_tag(&meta.tag)),
    )
}

pub(crate) async fn pkg_release_tag_for_version(
    app: &AppHandle,
    version: &str,
) -> Result<Option<String>, String> {
    let metas = download::fetch_dsh_pkg_releases(app)
        .await
        .map_err(|error| format!("CORE_RELEASE_CATALOG_FAILED: {error}"))?;
    Ok(release_tag_for_version(&metas, version))
}

pub(crate) fn active_is_managed_npm_directory<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    crate::service::core::active_source(app) == crate::service::core::CoreSource::App
        && crate::service::core::running_npm_root(app)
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
    if directory_core_uses_pkg() {
        return install_pkg_directory_into(app, dir, version, tracker).await;
    }
    let node = crate::service::workflow::electron_executable(app)?;
    let bundled_pnpm = config::get_pnpm_binary_path(app);
    let (program, prefix) = if bundled_pnpm.is_file() {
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

pub async fn resolve_target(app: &AppHandle, target: Option<&str>) -> Result<String, String> {
    if let Some(version) = target {
        return Ok(version.to_string());
    }
    if directory_core_uses_pkg() {
        let info = download::fetch_latest_dsh_pkg_info(app).await?;
        return download::parse_version_from_tag(&info.tag).ok_or_else(|| {
            "CORE_VERSION_UNAVAILABLE: latest pkg release tag has no version".to_string()
        });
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

async fn resolve_pkg_directory_tag(app: &AppHandle, version: &str) -> Result<String, String> {
    pkg_release_tag_for_version(app, version).await?.ok_or_else(|| {
        let asset = config::dsh_pkg_asset_name(false)
            .unwrap_or_else(|_| "deepseek-harness-pkg-<platform>.zip".to_string());
        format!(
            "CORE_PKG_RELEASE_MISSING: deepseek-harness-pkg has no published 0.3 directory core for dsh {version}; publish a pkg release built with dsh {version} containing {asset} and a trusted sha256 digest"
        )
    })
}

async fn install_pkg_directory_into(
    app: &AppHandle,
    dir: &Path,
    version: &str,
    tracker: &mut download::ProgressTracker<'_, tauri_runtime_electron::ElectronRuntime>,
) -> Result<(), String> {
    let tag = resolve_pkg_directory_tag(app, version).await?;
    let info = download::fetch_dsh_pkg_asset(app, &tag, Some(false))
        .await
        .map_err(|error| format!("CORE_PACKAGE_METADATA_FAILED: {error}"))?;
    let digest = info.digest.clone().ok_or_else(|| {
        format!(
            "CORE_INTEGRITY_UNAVAILABLE: trusted SHA-256 unavailable for {tag}, cannot download safely"
        )
    })?;
    let asset_name = config::dsh_pkg_asset_name(false)?;
    let mut urls = vec![info.asset_url.clone()];
    urls.extend(config::mirror_download_urls(&info.asset_url));
    tracker.start_phase("install", &format!("Installing Harness core {version}"));
    tracker.update(
        10.0,
        format!("Downloading {asset_name} ({tag})"),
        format!("Downloading {} for {tag}", info.asset_url),
    );
    let buffer = download::download_file_from_sources(tracker, urls)
        .await
        .map_err(|error| format!("CORE_DOWNLOAD_FAILED: {error}"))?;
    tracker.update(
        70.0,
        format!("Extracting {asset_name} ({tag})"),
        format!("Verifying and extracting {tag} into {}", dir.display()),
    );
    publish_pkg_directory_payload(
        app,
        dir,
        &asset_name,
        buffer,
        &digest,
        &tag,
        version,
        tracker,
    )
    .await?;
    tracker.update(95.0, format!("Core {version} installed"), String::new());
    if !config::core_entry_exists(&config::dsh_binary_at(dir, app)) {
        return Err(format!(
            "CORE_INSTALL_INCOMPLETE: {version} installed without a runnable entry"
        ));
    }
    tracker.end_phase();
    Ok(())
}

pub(crate) async fn publish_pkg_directory_payload<'a, R: tauri::Runtime>(
    app: &AppHandle<R>,
    dir: &Path,
    asset_name: &str,
    buffer: Vec<u8>,
    digest: &str,
    tag: &str,
    version: &str,
    tracker: &'a download::ProgressTracker<'a, R>,
) -> Result<(), String> {
    download::verify_sha256(&buffer, digest)
        .map_err(|error| format!("CORE_INTEGRITY_FAILED: {error}"))?;
    let parent = dir
        .parent()
        .ok_or_else(|| format!("CORE_INSTALL_DIR_INVALID: {}", dir.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("CORE_INSTALL_DIR_FAILED: {error}"))?;
    let leaf = dir
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| format!("CORE_INSTALL_DIR_INVALID: {}", dir.display()))?;
    let work = tempfile::Builder::new()
        .prefix(&format!(".{leaf}.pkg-install-"))
        .tempdir_in(parent)
        .map_err(|error| format!("CORE_INSTALL_STAGING_FAILED: {error}"))?;
    let staged = work.path().join("core");
    download::ensure_extract(tracker, asset_name.to_string(), buffer, staged.clone())
        .await
        .map_err(|error| format!("CORE_EXTRACT_FAILED: {error}"))?;
    let installed = config::dsh_version_at(&config::manifest_in(&staged));
    if installed.as_deref() != Some(version) {
        return Err(format!(
            "CORE_INSTALL_VERSION_MISMATCH: expected dsh {version}, payload declares {}",
            installed.as_deref().unwrap_or("<missing>")
        ));
    }
    if !config::core_entry_exists(&config::dsh_binary_at(&staged, app)) {
        return Err(format!(
            "CORE_INSTALL_INCOMPLETE: {version} payload installed without a runnable entry"
        ));
    }
    let marker = serde_json::json!({
        "tag": tag,
        "asset": asset_name,
        "sha256": digest.strip_prefix("sha256:").unwrap_or(digest),
    });
    std::fs::write(staged.join(PKG_DIRECTORY_MARKER), format!("{marker}\n"))
        .map_err(|error| format!("CORE_INSTALL_PROVENANCE_FAILED: {error}"))?;
    let backup = parent.join(format!(".{leaf}.backup"));
    download::commit_staged_install(&staged, dir, &backup).await?;
    Ok(())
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
    fn pkg_directory_delivery_is_linux_only() {
        assert_eq!(
            directory_core_delivery_for_os("linux"),
            DirectoryCoreDelivery::PkgRelease
        );
        assert_eq!(
            directory_core_delivery_for_os("windows"),
            DirectoryCoreDelivery::PnpmRegistry
        );
        assert_eq!(
            directory_core_delivery_for_os("macos"),
            DirectoryCoreDelivery::PnpmRegistry
        );
    }

    #[test]
    fn release_catalog_selects_the_pkg_tag_for_an_exact_version() {
        let metas = vec![
            download::DshPkgReleaseMeta {
                tag: "dsh-0.3.0-rc.5-999".into(),
                prerelease: false,
            },
            download::DshPkgReleaseMeta {
                tag: "dsh-0.3.0-rc.4-777".into(),
                prerelease: false,
            },
            download::DshPkgReleaseMeta {
                tag: "dsh-0.3.0-rc.5-888".into(),
                prerelease: false,
            },
        ];
        assert_eq!(
            release_tag_for_version(&metas, "0.3.0-rc.5").as_deref(),
            Some("dsh-0.3.0-rc.5-999")
        );
        assert_eq!(release_tag_for_version(&metas, "0.3.0-rc.6"), None);
        assert_eq!(
            directory_versions_from_releases(&metas),
            vec!["0.3.0-rc.5".to_string(), "0.3.0-rc.4".to_string()]
        );
    }

    #[test]
    fn pkg_directory_marker_must_match_the_installed_manifest_version() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().join("0.3.0-rc.5");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"deepseek-harness-pkg","private":true,"dependencies":{"@deepseek-ai/dsh":"0.3.0-rc.5"}}"#,
        )
        .unwrap();
        assert!(!is_pkg_directory_slot(&dir));
        assert!(directory_slot_ready(&dir, DirectoryCoreDelivery::PnpmRegistry));
        assert!(!directory_slot_ready(&dir, DirectoryCoreDelivery::PkgRelease));
        std::fs::write(
            dir.join(PKG_DIRECTORY_MARKER),
            r#"{"tag":"dsh-0.3.0-rc.5-999","asset":"deepseek-harness-pkg-linux.zip","sha256":"abc"}"#,
        )
        .unwrap();
        assert!(is_pkg_directory_slot(&dir));
        assert!(directory_slot_ready(&dir, DirectoryCoreDelivery::PkgRelease));
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"deepseek-harness-pkg","private":true,"dependencies":{"@deepseek-ai/dsh":"0.3.0-rc.4"}}"#,
        )
        .unwrap();
        assert!(!is_pkg_directory_slot(&dir));
    }

    fn pkg_directory_zip(version: &str, include_entry: bool) -> Vec<u8> {
        use std::io::{Cursor, Write};
        use zip::write::FileOptions;
        use zip::ZipWriter;
        let sharp = r#"'use strict'
let sharp
const errors = []
if (!sharp && Boolean(process.versions.electron) && process.platform === 'linux') {
  try { sharp = require("@img/sharp-wasm32/sharp.node") } catch (err) { errors.push(err) }
}
if (!sharp) {
  try { sharp = require("@img/sharp-linux-x64/sharp.node") } catch (err) { errors.push(err) }
}
if (!sharp) {
  const error = new Error('Could not load the "sharp" module using the linux-x64 runtime')
  error.errors = errors
  throw error
}
module.exports = sharp
"#;
        let files = vec![
            (
                "package.json".to_string(),
                format!(
                    r#"{{"name":"deepseek-harness-pkg","private":true,"dependencies":{{"@deepseek-ai/dsh":"{version}"}}}}"#
                ),
            ),
            (
                "node_modules/@deepseek-ai/dsh/package.json".to_string(),
                format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}","bin":{{"dsh":"lib/bin.js"}}}}"#),
            ),
            (
                "node_modules/sharp/package.json".into(),
                r#"{"name":"sharp","version":"0.35.5","main":"dist/sharp.cjs"}"#.into(),
            ),
            ("node_modules/sharp/dist/sharp.cjs".into(), sharp.into()),
            (
                "node_modules/@img/sharp-wasm32/package.json".into(),
                r#"{"name":"@img/sharp-wasm32","version":"0.35.5","main":"index.cjs","exports":{"./sharp.node":"./index.cjs","./package":"./package.json"}}"#.into(),
            ),
            (
                "node_modules/@img/sharp-wasm32/index.cjs".into(),
                "module.exports = { runtime: \"wasm\", sharpVersion: \"0.35.5\", vips: \"wasm-stub\" }\n".into(),
            ),
            (
                "node_modules/@img/sharp-linux-x64/package.json".into(),
                r#"{"name":"@img/sharp-linux-x64","version":"0.35.5"}"#.into(),
            ),
            (
                "node_modules/@img/sharp-linux-x64/sharp.node".into(),
                "native-trap".into(),
            ),
            (
                "node_modules/@emnapi/runtime/package.json".into(),
                r#"{"name":"@emnapi/runtime","version":"1.11.3","main":"index.js"}"#.into(),
            ),
            (
                "node_modules/@emnapi/runtime/index.js".into(),
                "module.exports = {}\n".into(),
            ),
            (
                "node_modules/tslib/package.json".into(),
                r#"{"name":"tslib","version":"2.8.1","main":"tslib.js"}"#.into(),
            ),
            ("node_modules/tslib/tslib.js".into(), "module.exports = {}\n".into()),
        ];
        let files = files.into_iter().chain(include_entry.then(|| {
            (
                "node_modules/@deepseek-ai/dsh/lib/bin.js".to_string(),
                "// dsh cli\n".to_string(),
            )
        }));
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (path, content) in files {
            writer
                .start_file(
                    format!("deepseek-harness-pkg-linux/{path}"),
                    FileOptions::default(),
                )
                .unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn pkg_directory_publish_extracts_verified_payload_that_loads_wasm_under_the_guard() {
        use sha2::{Digest, Sha256};
        let version = "0.3.0-rc.5";
        let tag = "dsh-0.3.0-rc.5-999";
        let asset = "deepseek-harness-pkg-linux.zip";
        let bytes = pkg_directory_zip(version, true);
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().join(version);
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let window = tauri::WebviewWindowBuilder::new(
            &app,
            "main",
            tauri::WebviewUrl::default(),
        )
        .build()
        .unwrap();
        let window = window.as_ref().window();
        let tracker = download::ProgressTracker::new(&window, 1);
        let failed = publish_pkg_directory_payload(
            app.handle(),
            &dir,
            asset,
            bytes.clone(),
            &"0".repeat(64),
            tag,
            version,
            &tracker,
        )
        .await
        .unwrap_err();
        assert!(failed.contains("CORE_INTEGRITY_FAILED"), "{failed}");
        assert!(!dir.exists());
        publish_pkg_directory_payload(
            app.handle(),
            &dir,
            asset,
            bytes,
            &digest,
            tag,
            version,
            &tracker,
        )
        .await
        .unwrap();
        assert!(dir.join("node_modules/sharp/dist/sharp.cjs").is_file());
        assert!(dir.join("node_modules/@deepseek-ai/dsh/lib/bin.js").is_file());
        assert!(is_pkg_directory_slot(&dir));
        let existing = scratch.path().join("existing");
        std::fs::create_dir_all(&existing).unwrap();
        std::fs::write(existing.join("old-core.txt"), "old runnable core").unwrap();
        let wrong_bytes = pkg_directory_zip("0.3.0-rc.4", true);
        let mismatch = publish_pkg_directory_payload(
            app.handle(),
            &existing,
            asset,
            wrong_bytes.clone(),
            &format!("{:x}", Sha256::digest(&wrong_bytes)),
            tag,
            version,
            &tracker,
        )
        .await
        .unwrap_err();
        assert!(mismatch.contains("CORE_INSTALL_VERSION_MISMATCH"), "{mismatch}");
        assert_eq!(
            std::fs::read_to_string(existing.join("old-core.txt")).unwrap(),
            "old runnable core"
        );
        assert!(!existing.join("package.json").exists());
        assert!(!existing.join(PKG_DIRECTORY_MARKER).exists());
        let missing_entry = pkg_directory_zip(version, false);
        let incomplete = publish_pkg_directory_payload(
            app.handle(),
            &existing,
            asset,
            missing_entry.clone(),
            &format!("{:x}", Sha256::digest(&missing_entry)),
            tag,
            version,
            &tracker,
        )
        .await
        .unwrap_err();
        assert!(incomplete.contains("CORE_INSTALL_INCOMPLETE"), "{incomplete}");
        assert_eq!(
            std::fs::read_to_string(existing.join("old-core.txt")).unwrap(),
            "old runnable core"
        );
        let probe = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/service/core/pkg-directory-core.probe.cjs");
        let output = std::process::Command::new("node")
            .arg(&probe)
            .arg(&dir)
            .output()
            .expect("node is required to verify the Electron Linux sharp guard");
        assert!(
            output.status.success(),
            "probe failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["runtime"], "wasm");
        assert_eq!(report["sharpVersion"], "0.35.5");
        assert_eq!(report["refusedNativeCode"], "ERR_DSH_SHARP_ELECTRON_LINUX");
        assert_eq!(report["dlopens"], serde_json::json!([]));
        assert_eq!(report["loadError"], serde_json::Value::Null);
    }
}
