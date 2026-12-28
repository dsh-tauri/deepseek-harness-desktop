use crate::AppHandle;
use crate::config;
use crate::service::download::{self, npm};
use crate::service::workflow;
use async_trait::async_trait;
use std::path::Path;
use std::process::Stdio;
use tokio::sync::OwnedMutexGuard;
use tokio::process::Command;

const ALLOW_BUILDS: &str = "packages:\n  - '.'\nallowBuilds:\n  '@deepseek-ai/dsh-subprocess-local': true\n  koffi: true\n  node-pty: true\n  protobufjs: false\n";
pub(crate) const PKG_DIRECTORY_MARKER: &str = ".dsh-pkg-directory.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DirectoryCoreDelivery {
    PnpmRegistry,
    PkgRelease,
}

/// 调用方是否已持有共享核心转换锁并停掉活动服务。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PkgInstallSite {
    CallerSerialized,
    Standalone,
}

pub(crate) enum PkgCommitProtection<'a, R: tauri::Runtime> {
    CallerSerialized,
    Standalone(&'a dyn PkgSlotService<R>),
}

#[async_trait]
pub(crate) trait PkgSlotService<R: tauri::Runtime>: Send + Sync {
    async fn acquire_core_transition(&self) -> Result<OwnedMutexGuard<()>, String>;
    fn require_exclusive_profile(&self) -> Result<(), String>;
    fn has_owned_process(&self) -> bool;
    async fn stop(&self, app: AppHandle<R>) -> Result<(), String>;
    async fn terminate_stale(&self, app: AppHandle<R>) -> Result<(), String>;
    async fn start(&self, app: AppHandle<R>) -> Result<(), String>;
}

pub(crate) struct SystemPkgSlotService;

#[async_trait]
impl PkgSlotService<tauri_runtime_electron::ElectronRuntime> for SystemPkgSlotService {
    async fn acquire_core_transition(&self) -> Result<OwnedMutexGuard<()>, String> {
        workflow::acquire_core_transition().await
    }

    fn require_exclusive_profile(&self) -> Result<(), String> {
        workflow::instances::require_exclusive_profile()
    }

    fn has_owned_process(&self) -> bool {
        workflow::has_owned_process()
    }

    async fn stop(&self, app: AppHandle) -> Result<(), String> {
        workflow::stop(app).await
    }

    async fn terminate_stale(&self, app: AppHandle) -> Result<(), String> {
        let handle = app.clone();
        let profile = crate::service::profile::active_profile(&app);
        tauri::async_runtime::spawn_blocking(move || {
            workflow::instances::scope_sync(profile, || {
                workflow::terminate_stale_harness_processes(&handle)
            })
        })
        .await
        .map_err(|error| format!("CORE_INSTALL_STOP_FAILED: {error}"))?
    }

    async fn start(&self, app: AppHandle) -> Result<(), String> {
        workflow::start(app).await
    }
}

#[async_trait]
pub(crate) trait PkgPayloadValidator<R: tauri::Runtime>: Send + Sync {
    async fn validate_runnable(
        &self,
        app: &AppHandle<R>,
        entry: &Path,
        version: &str,
    ) -> Result<(), String>;
}

pub(crate) struct SystemPkgPayloadValidator;

#[async_trait]
impl PkgPayloadValidator<tauri_runtime_electron::ElectronRuntime> for SystemPkgPayloadValidator {
    async fn validate_runnable(
        &self,
        app: &AppHandle<tauri_runtime_electron::ElectronRuntime>,
        entry: &Path,
        version: &str,
    ) -> Result<(), String> {
        let mut command = tokio::process::Command::from(workflow::node_command(app)?);
        command
            .arg(entry)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let output = tokio::time::timeout(std::time::Duration::from_secs(20), command.output())
            .await
            .map_err(|_| {
                format!("CORE_PAYLOAD_PROBE_TIMEOUT: dsh {version} --version did not finish")
            })?
            .map_err(|error| format!("CORE_PAYLOAD_PROBE_FAILED: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "CORE_PAYLOAD_UNRUNNABLE: dsh {version} --version failed: {}",
                output_tail(&output.stdout, &output.stderr)
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        if !stdout.lines().any(|line| line.trim() == version) {
            return Err(format!(
                "CORE_PAYLOAD_VERSION_UNVERIFIED: expected dsh {version} from --version, got {}",
                stdout.trim()
            ));
        }
        Ok(())
    }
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

fn is_active_shared_slot<R: tauri::Runtime>(app: &AppHandle<R>, dir: &Path) -> bool {
    super::active_source(app) == super::CoreSource::App
        && super::version::same_dir(
            &config::dependencies::active_root(app, config::dependencies::DEP_DSH),
            dir,
        )
}

fn runnable_pkg_directory_entry<R: tauri::Runtime>(app: &AppHandle<R>, dir: &Path) -> bool {
    std::fs::metadata(config::dsh_binary_at(dir, app))
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
}

async fn recover_interrupted_commit_slots(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut slots = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(leaf) = name
            .strip_prefix('.')
            .and_then(|value| value.strip_suffix(".backup"))
            .filter(|value| !value.is_empty() && !value.starts_with('.'))
        else {
            continue;
        };
        slots.push(root.join(leaf));
    }
    for dest in slots {
        match download::recover_interrupted_commit(&dest).await {
            Ok(true) => log::warn!(
                "INSTALL_RECOVERED: restored interrupted pkg directory core slot {} from its local backup",
                dest.display()
            ),
            Ok(false) => {}
            Err(error) => log::warn!(
                "INSTALL_RECOVERY_FAILED: {}: {error}",
                dest.display()
            ),
        }
    }
}

pub(crate) async fn recover_interrupted_pkg_commits<R: tauri::Runtime>(app: &AppHandle<R>) {
    if directory_core_uses_pkg() {
        recover_interrupted_commit_slots(&config::dependencies::npm_deps_root(app)).await;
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
    site: PkgInstallSite,
) -> Result<(), String> {
    let registry = npm::registry_base(app);
    install_into_with_registry(app, dir, version, tracker, &registry, site).await
}

pub(crate) async fn install_into_with_registry(
    app: &AppHandle,
    dir: &Path,
    version: &str,
    tracker: &mut download::ProgressTracker<'_, tauri_runtime_electron::ElectronRuntime>,
    registry: &str,
    site: PkgInstallSite,
) -> Result<(), String> {
    if is_asar_core(dir) {
        return Err(format!(
            "CORE_INSTALL_CONFLICT: {} already holds an asar core",
            dir.display()
        ));
    }
    if directory_core_uses_pkg() {
        return install_pkg_directory_into(app, dir, version, tracker, site).await;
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
    site: PkgInstallSite,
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
        match site {
            PkgInstallSite::CallerSerialized => PkgCommitProtection::CallerSerialized,
            PkgInstallSite::Standalone => {
                PkgCommitProtection::Standalone(&SystemPkgSlotService)
            }
        },
        &SystemPkgPayloadValidator,
    )
    .await?;
    tracker.update(95.0, format!("Core {version} installed"), String::new());
    if !runnable_pkg_directory_entry(app, dir) {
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
    protection: PkgCommitProtection<'_, R>,
    validator: &dyn PkgPayloadValidator<R>,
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
    if !runnable_pkg_directory_entry(app, &staged) {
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
    validator
        .validate_runnable(app, &config::dsh_binary_at(&staged, app), version)
        .await?;
    match protection {
        PkgCommitProtection::CallerSerialized => {
            let lock = download::slot_lock(dir);
            let _slot = lock.lock().await;
            download::commit_staged_install(&staged, dir, &download::install_backup_path(dir))
                .await
        }
        PkgCommitProtection::Standalone(service) => {
            commit_standalone_pkg_payload(app, service, &staged, dir).await
        }
    }
}

async fn commit_standalone_pkg_payload<R: tauri::Runtime>(
    app: &AppHandle<R>,
    service: &dyn PkgSlotService<R>,
    staged: &Path,
    dir: &Path,
) -> Result<(), String> {
    commit_pkg_payload_guarded(
        app.clone(),
        service,
        staged,
        dir,
        || is_active_shared_slot(app, dir),
        config::dsh_binary_at(dir, app),
    )
    .await
}

async fn commit_pkg_payload_guarded<R: tauri::Runtime, F: Fn() -> bool>(
    app: AppHandle<R>,
    service: &dyn PkgSlotService<R>,
    staged: &Path,
    dir: &Path,
    is_active: F,
    old_entry: std::path::PathBuf,
) -> Result<(), String> {
    let transition = service.acquire_core_transition().await?;
    let lock = download::slot_lock(dir);
    let slot = lock.lock().await;
    let backup = download::install_backup_path(dir);
    if !is_active() {
        return download::commit_staged_install(staged, dir, &backup).await;
    }
    service.require_exclusive_profile()?;
    let was_running = service.has_owned_process();
    let result = async {
        if was_running {
            service.stop(app.clone()).await?;
        }
        service.terminate_stale(app.clone()).await?;
        download::commit_staged_install(staged, dir, &backup).await
    }
    .await;
    drop(slot);
    drop(transition);
    match result {
        Ok(()) => {
            if was_running && !service.has_owned_process() {
                service.start(app.clone()).await.map_err(|error| {
                    format!("CORE_INSTALL_RESTART_FAILED: {error}")
                })?;
            }
            Ok(())
        }
        Err(error) => {
            if was_running
                && !service.has_owned_process()
                && old_entry.is_file()
                && let Err(restart) = service.start(app.clone()).await
            {
                return Err(format!(
                    "{error}; restarting the previous core failed: {restart}"
                ));
            }
            Err(error)
        }
    }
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

    #[derive(Clone, Copy)]
    enum TestEntry {
        File,
        BrokenImports,
        Missing,
        Directory,
    }

    fn pkg_directory_zip(version: &str, entry: TestEntry) -> Vec<u8> {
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
        let files: Vec<(String, String)> = files
            .into_iter()
            .map(|(path, content)| (path.to_string(), content))
            .collect();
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
        match entry {
            TestEntry::File => {
                writer
                    .start_file(
                        "deepseek-harness-pkg-linux/node_modules/@deepseek-ai/dsh/lib/bin.js",
                        FileOptions::default(),
                    )
                    .unwrap();
                writer
                    .write_all(format!("console.log('{version}')\n").as_bytes())
                    .unwrap();
            }
            TestEntry::BrokenImports => {
                writer
                    .start_file(
                        "deepseek-harness-pkg-linux/node_modules/@deepseek-ai/dsh/lib/bin.js",
                        FileOptions::default(),
                    )
                    .unwrap();
                writer
                    .write_all(b"require('@deepseek-ai/dsh-missing-runtime-dependency')\n")
                    .unwrap();
            }
            TestEntry::Directory => {
                writer
                    .add_directory(
                        "deepseek-harness-pkg-linux/node_modules/@deepseek-ai/dsh/lib/bin.js/",
                        FileOptions::default(),
                    )
                    .unwrap();
            }
            TestEntry::Missing => {}
        }
        writer.finish().unwrap().into_inner()
    }

    struct TestPkgValidator;

    #[async_trait]
    impl<R: tauri::Runtime> PkgPayloadValidator<R> for TestPkgValidator {
        async fn validate_runnable(
            &self,
            _app: &AppHandle<R>,
            entry: &Path,
            version: &str,
        ) -> Result<(), String> {
            let output = std::process::Command::new("node")
                .arg(entry)
                .arg("--version")
                .output()
                .map_err(|error| format!("CORE_PAYLOAD_PROBE_FAILED: {error}"))?;
            if !output.status.success() {
                return Err(format!(
                    "CORE_PAYLOAD_UNRUNNABLE: dsh {version} --version failed: {}",
                    output_tail(&output.stdout, &output.stderr)
                ));
            }
            let stdout = String::from_utf8_lossy(&output.stdout);
            if !stdout.lines().any(|line| line.trim() == version) {
                return Err(format!(
                    "CORE_PAYLOAD_VERSION_UNVERIFIED: expected dsh {version} from --version, got {}",
                    stdout.trim()
                ));
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn pkg_directory_publish_extracts_verified_payload_that_loads_wasm_under_the_guard() {
        use sha2::{Digest, Sha256};
        let version = "0.3.0-rc.5";
        let tag = "dsh-0.3.0-rc.5-999";
        let asset = "deepseek-harness-pkg-linux.zip";
        let bytes = pkg_directory_zip(version, TestEntry::File);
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
            PkgCommitProtection::CallerSerialized,
            &TestPkgValidator,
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
            PkgCommitProtection::CallerSerialized,
            &TestPkgValidator,
        )
        .await
        .unwrap();
        assert!(dir.join("node_modules/sharp/dist/sharp.cjs").is_file());
        assert!(dir.join("node_modules/@deepseek-ai/dsh/lib/bin.js").is_file());
        assert!(is_pkg_directory_slot(&dir));
        let existing = scratch.path().join("existing");
        std::fs::create_dir_all(&existing).unwrap();
        std::fs::write(existing.join("old-core.txt"), "old runnable core").unwrap();
        let wrong_bytes = pkg_directory_zip("0.3.0-rc.4", TestEntry::File);
        let mismatch = publish_pkg_directory_payload(
            app.handle(),
            &existing,
            asset,
            wrong_bytes.clone(),
            &format!("{:x}", Sha256::digest(&wrong_bytes)),
            tag,
            version,
            &tracker,
            PkgCommitProtection::CallerSerialized,
            &TestPkgValidator,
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
        let missing_entry = pkg_directory_zip(version, TestEntry::Missing);
        let incomplete = publish_pkg_directory_payload(
            app.handle(),
            &existing,
            asset,
            missing_entry.clone(),
            &format!("{:x}", Sha256::digest(&missing_entry)),
            tag,
            version,
            &tracker,
            PkgCommitProtection::CallerSerialized,
            &TestPkgValidator,
        )
        .await
        .unwrap_err();
        assert!(incomplete.contains("CORE_INSTALL_INCOMPLETE"), "{incomplete}");
        assert_eq!(
            std::fs::read_to_string(existing.join("old-core.txt")).unwrap(),
            "old runnable core"
        );
        let directory_entry = pkg_directory_zip(version, TestEntry::Directory);
        let incomplete_dir = publish_pkg_directory_payload(
            app.handle(),
            &existing,
            asset,
            directory_entry.clone(),
            &format!("{:x}", Sha256::digest(&directory_entry)),
            tag,
            version,
            &tracker,
            PkgCommitProtection::CallerSerialized,
            &TestPkgValidator,
        )
        .await
        .unwrap_err();
        assert!(
            incomplete_dir.contains("CORE_INSTALL_INCOMPLETE"),
            "{incomplete_dir}"
        );
        assert_eq!(
            std::fs::read_to_string(existing.join("old-core.txt")).unwrap(),
            "old runnable core"
        );
        assert!(!existing.join("package.json").exists());
        let broken_entry = pkg_directory_zip(version, TestEntry::BrokenImports);
        let unrunnable = publish_pkg_directory_payload(
            app.handle(),
            &existing,
            asset,
            broken_entry.clone(),
            &format!("{:x}", Sha256::digest(&broken_entry)),
            tag,
            version,
            &tracker,
            PkgCommitProtection::CallerSerialized,
            &TestPkgValidator,
        )
        .await
        .unwrap_err();
        assert!(unrunnable.contains("CORE_PAYLOAD_UNRUNNABLE"), "{unrunnable}");
        assert_eq!(
            std::fs::read_to_string(existing.join("old-core.txt")).unwrap(),
            "old runnable core"
        );
        assert!(!existing.join("package.json").exists());
        assert!(!existing.join(PKG_DIRECTORY_MARKER).exists());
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

    struct FakePkgService {
        events: std::sync::Mutex<Vec<&'static str>>,
        owned: std::sync::atomic::AtomicBool,
        exclusive_error: std::sync::Mutex<Option<String>>,
        transition: std::sync::Arc<tokio::sync::Mutex<()>>,
        slot_dir: std::sync::Mutex<Option<std::path::PathBuf>>,
    }

    impl FakePkgService {
        fn new(owned: bool) -> Self {
            Self {
                events: std::sync::Mutex::new(Vec::new()),
                owned: std::sync::atomic::AtomicBool::new(owned),
                exclusive_error: std::sync::Mutex::new(None),
                transition: std::sync::Arc::new(tokio::sync::Mutex::new(())),
                slot_dir: std::sync::Mutex::new(None),
            }
        }

        fn events(&self) -> Vec<&'static str> {
            self.events.lock().unwrap().clone()
        }

        fn is_owned(&self) -> bool {
            self.owned.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl<R: tauri::Runtime> PkgSlotService<R> for FakePkgService {
        async fn acquire_core_transition(&self) -> Result<OwnedMutexGuard<()>, String> {
            self.events.lock().unwrap().push("transition");
            Ok(self.transition.clone().lock_owned().await)
        }

        fn require_exclusive_profile(&self) -> Result<(), String> {
            self.events.lock().unwrap().push("exclusive");
            match self.exclusive_error.lock().unwrap().clone() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        fn has_owned_process(&self) -> bool {
            self.is_owned()
        }

        async fn stop(&self, _app: AppHandle<R>) -> Result<(), String> {
            let transition_held = self.transition.try_lock().is_err();
            let slot_held = self
                .slot_dir
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|dir| download::slot_lock(dir).try_lock().is_err());
            self.events.lock().unwrap().push(if transition_held && slot_held {
                "stop(locked)"
            } else {
                "stop(unlocked)"
            });
            self.owned
                .store(false, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        async fn terminate_stale(&self, _app: AppHandle<R>) -> Result<(), String> {
            self.events.lock().unwrap().push("terminate");
            Ok(())
        }

        async fn start(&self, _app: AppHandle<R>) -> Result<(), String> {
            self.events.lock().unwrap().push("start");
            self.owned
                .store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    fn standalone_commit_fixture() -> (
        tempfile::TempDir,
        std::path::PathBuf,
        std::path::PathBuf,
        tauri::App<tauri::test::MockRuntime>,
    ) {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().join("0.3.0-rc.5");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old-core.txt"), "old working core").unwrap();
        std::fs::write(dir.join("entry.js"), "// old entry\n").unwrap();
        let staged = scratch.path().join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("new-core.txt"), "new pkg payload").unwrap();
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        (scratch, dir, staged, app)
    }

    #[tokio::test]
    async fn standalone_active_slot_commit_holds_transition_and_slot_lock_through_stop() {
        let (_scratch, dir, staged, app) = standalone_commit_fixture();
        let service = FakePkgService::new(true);
        *service.slot_dir.lock().unwrap() = Some(dir.clone());
        let checked_under_locks = std::sync::atomic::AtomicBool::new(false);
        let is_active = || {
            let transition_held = service.transition.try_lock().is_err();
            let slot_held = download::slot_lock(&dir).try_lock().is_err();
            checked_under_locks.store(transition_held && slot_held, std::sync::atomic::Ordering::SeqCst);
            true
        };
        commit_pkg_payload_guarded(
            app.handle().clone(),
            &service,
            &staged,
            &dir,
            is_active,
            dir.join("entry.js"),
        )
        .await
        .unwrap();
        assert!(checked_under_locks.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(
            service.events(),
            vec!["transition", "exclusive", "stop(locked)", "terminate", "start"]
        );
        assert!(dir.join("new-core.txt").is_file());
        assert!(!dir.join("old-core.txt").exists());
        assert!(service.is_owned());
        assert!(service.transition.try_lock().is_ok());
        assert!(download::slot_lock(&dir).try_lock().is_ok());
    }

    #[tokio::test]
    async fn standalone_inactive_slot_commit_does_not_stop_or_activate_the_running_core() {
        let (_scratch, dir, staged, app) = standalone_commit_fixture();
        let service = FakePkgService::new(true);
        *service.slot_dir.lock().unwrap() = Some(dir.clone());
        let checked_under_locks = std::sync::atomic::AtomicBool::new(false);
        let is_active = || {
            let transition_held = service.transition.try_lock().is_err();
            let slot_held = download::slot_lock(&dir).try_lock().is_err();
            checked_under_locks.store(transition_held && slot_held, std::sync::atomic::Ordering::SeqCst);
            false
        };
        commit_pkg_payload_guarded(
            app.handle().clone(),
            &service,
            &staged,
            &dir,
            is_active,
            dir.join("entry.js"),
        )
        .await
        .unwrap();
        assert!(checked_under_locks.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(service.events(), vec!["transition"]);
        assert!(dir.join("new-core.txt").is_file());
        assert!(service.is_owned());
        assert!(download::slot_lock(&dir).try_lock().is_ok());
    }

    #[tokio::test]
    async fn standalone_active_slot_commit_refuses_to_stop_when_exclusive_check_rejects() {
        let (_scratch, dir, staged, app) = standalone_commit_fixture();
        let service = FakePkgService::new(true);
        *service.exclusive_error.lock().unwrap() = Some("CORE_IN_USE: other profile".into());
        let error = commit_pkg_payload_guarded(
            app.handle().clone(),
            &service,
            &staged,
            &dir,
            || true,
            dir.join("entry.js"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("CORE_IN_USE"), "{error}");
        assert_eq!(service.events(), vec!["transition", "exclusive"]);
        assert!(dir.join("old-core.txt").is_file());
        assert!(!dir.join("new-core.txt").exists());
        assert!(service.is_owned());
    }

    #[tokio::test]
    async fn standalone_active_slot_commit_restarts_old_core_when_commit_fails_after_stop() {
        let (_scratch, dir, _staged, app) = standalone_commit_fixture();
        let missing_staged = dir.parent().unwrap().join("missing-staged");
        let service = FakePkgService::new(true);
        *service.slot_dir.lock().unwrap() = Some(dir.clone());
        let error = commit_pkg_payload_guarded(
            app.handle().clone(),
            &service,
            &missing_staged,
            &dir,
            || true,
            dir.join("entry.js"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("INSTALL_COMMIT_FAILED"), "{error}");
        assert_eq!(
            service.events(),
            vec!["transition", "exclusive", "stop(locked)", "terminate", "start"]
        );
        assert!(dir.join("old-core.txt").is_file());
        assert!(dir.join("entry.js").is_file());
        assert!(!dir.join("new-core.txt").exists());
        assert!(service.is_owned());
        assert!(download::slot_lock(&dir).try_lock().is_ok());
    }
}
