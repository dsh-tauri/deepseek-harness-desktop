use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const ANIMATOR_DIR: &str = "cua-animations";
const PACKAGE_NAME: &str = "@deepseek-ai/dsh-cua-animations";
const MANIFEST_FILE: &str = "manifest.json";
const RECORD_FILE: &str = "dsh-cua-animator.json";

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const TARGET: Option<(&str, &str)> = Some(("win32-x64", "dsh-cua-animator.exe"));
#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
const TARGET: Option<(&str, &str)> = Some(("win32-arm64", "dsh-cua-animator.exe"));
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const TARGET: Option<(&str, &str)> = Some(("darwin-x64", "dsh-cua-animator"));
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const TARGET: Option<(&str, &str)> = Some(("darwin-arm64", "dsh-cua-animator"));
#[cfg(not(any(
    all(
        target_os = "windows",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(
        target_os = "macos",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
)))]
const TARGET: Option<(&str, &str)> = None;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SyncReport {
    pub(crate) synced: usize,
    pub(crate) diagnostics: Vec<String>,
}

struct BundledAnimator {
    directory: PathBuf,
    version: String,
    compatible_plugin_versions: Vec<String>,
    sha256: String,
    executable: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn resolve_bundled_animator_at(
    resource_root: &Path,
    target: &str,
    executable: &str,
) -> Result<BundledAnimator, String> {
    let root = resource_root.join(ANIMATOR_DIR);
    let manifest_path = root.join(MANIFEST_FILE);
    let raw = fs::read_to_string(&manifest_path).map_err(|error| {
        format!(
            "CUA_ANIMATOR_RESOURCE_MISSING: {} is unavailable: {error}",
            manifest_path.display()
        )
    })?;
    let manifest: serde_json::Value = serde_json::from_str(&raw).map_err(|error| {
        format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: {} is not valid JSON: {error}",
            manifest_path.display()
        )
    })?;
    if manifest.get("package").and_then(serde_json::Value::as_str) != Some(PACKAGE_NAME) {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: {} does not describe {PACKAGE_NAME}",
            manifest_path.display()
        ));
    }
    let version = manifest
        .get("version")
        .and_then(serde_json::Value::as_str)
        .filter(|version| !version.is_empty())
        .ok_or_else(|| {
            format!(
                "CUA_ANIMATOR_RESOURCE_INVALID: {} has no package version",
                manifest_path.display()
            )
        })?
        .to_string();
    let compatible_plugin_versions = manifest
        .get("compatiblePluginVersions")
        .and_then(serde_json::Value::as_array)
        .and_then(|values| {
            values
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>()
        })
        .filter(|versions| versions.iter().any(|candidate| candidate == &version))
        .ok_or_else(|| {
            format!(
                "CUA_ANIMATOR_RESOURCE_INVALID: {} has no valid compatiblePluginVersions list for {version}",
                manifest_path.display()
            )
        })?;
    let directory = root.join(target);
    let binary = directory.join(executable);
    let bytes = fs::read(&binary).map_err(|error| {
        format!(
            "CUA_ANIMATOR_RESOURCE_MISSING: {} is unavailable: {error}",
            binary.display()
        )
    })?;
    if bytes.is_empty() {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: {} is empty",
            binary.display()
        ));
    }
    let record_path = directory.join(RECORD_FILE);
    let record_raw = fs::read_to_string(&record_path).map_err(|error| {
        format!(
            "CUA_ANIMATOR_RESOURCE_MISSING: {} is unavailable: {error}",
            record_path.display()
        )
    })?;
    let record: serde_json::Value = serde_json::from_str(&record_raw).map_err(|error| {
        format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: {} is not valid JSON: {error}",
            record_path.display()
        )
    })?;
    let sha256 = sha256_hex(&bytes);
    if record.get("platform").and_then(serde_json::Value::as_str) != Some(target)
        || record.get("sha256").and_then(serde_json::Value::as_str) != Some(sha256.as_str())
    {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: {} does not match its build record for {target}",
            binary.display()
        ));
    }
    if target.starts_with("darwin-") && !directory.join("WindowBorder.metal").is_file() {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_MISSING: {} is missing the border shader WindowBorder.metal",
            directory.display()
        ));
    }
    if target.starts_with("win32-") && !directory.join(format!("{executable}.config")).is_file() {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_MISSING: {} is missing {executable}.config",
            directory.display()
        ));
    }
    Ok(BundledAnimator {
        directory,
        version,
        compatible_plugin_versions,
        sha256,
        executable: executable.to_string(),
    })
}

fn find_plugin_directories(core_root: &Path) -> Vec<PathBuf> {
    fn push(directory: PathBuf, discovered: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
        if !directory.join("package.json").is_file() {
            return;
        }
        let real = fs::canonicalize(&directory).unwrap_or(directory);
        if seen.insert(real.clone()) {
            discovered.push(real);
        }
    }

    let node_modules = core_root.join("node_modules");
    let mut discovered = Vec::new();
    let mut seen = HashSet::new();
    push(node_modules.join(PACKAGE_NAME), &mut discovered, &mut seen);
    let pnpm = node_modules.join(".pnpm");
    if let Ok(entries) = fs::read_dir(&pnpm) {
        for entry in entries.flatten() {
            push(
                entry.path().join("node_modules").join(PACKAGE_NAME),
                &mut discovered,
                &mut seen,
            );
        }
    }
    push(
        node_modules
            .join("@deepseek-ai/dsh/node_modules")
            .join(PACKAGE_NAME),
        &mut discovered,
        &mut seen,
    );
    discovered.sort();
    discovered
}

fn copy_tree(source: &Path, destination: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| format!("cannot inspect {}: {error}", source.display()))?;
    if metadata.file_type().is_symlink() {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: refusing symlink {}",
            source.display()
        ));
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination)
            .map_err(|error| format!("cannot create {}: {error}", destination.display()))?;
        for entry in fs::read_dir(source)
            .map_err(|error| format!("cannot read {}: {error}", source.display()))?
        {
            let entry =
                entry.map_err(|error| format!("cannot read {}: {error}", source.display()))?;
            copy_tree(&entry.path(), &destination.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if !metadata.is_file() {
        return Err(format!(
            "CUA_ANIMATOR_RESOURCE_INVALID: unsupported file type {}",
            source.display()
        ));
    }
    fs::copy(source, destination).map_err(|error| {
        format!(
            "cannot copy {} to {}: {error}",
            source.display(),
            destination.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode();
        let _ = fs::set_permissions(destination, fs::Permissions::from_mode(mode));
    }
    Ok(())
}

fn install_animator(
    plugin_directory: &Path,
    animator: &BundledAnimator,
    target: &str,
) -> Result<(), String> {
    let bin = plugin_directory.join("native/bin");
    fs::create_dir_all(&bin).map_err(|error| {
        format!(
            "cannot create animator directory {}: {error}",
            bin.display()
        )
    })?;
    let destination = bin.join(target);
    let staging = bin.join(format!(
        ".{target}.staging-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let result = (|| {
        copy_tree(&animator.directory, &staging)?;
        let copied = staging.join(&animator.executable);
        let copied_sha = fs::read(&copied).map_err(|error| {
            format!("cannot read copied animator {}: {error}", copied.display())
        })?;
        if sha256_hex(&copied_sha) != animator.sha256 {
            return Err(format!(
                "CUA_ANIMATOR_COPY_CORRUPT: copied animator {} does not match its build record",
                copied.display()
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&copied, fs::Permissions::from_mode(0o755)).map_err(|error| {
                format!(
                    "cannot mark animator executable {}: {error}",
                    copied.display()
                )
            })?;
        }
        if destination.exists() {
            fs::remove_dir_all(&destination).map_err(|error| {
                format!(
                    "cannot replace animator directory {}: {error}",
                    destination.display()
                )
            })?;
        }
        fs::rename(&staging, &destination)
            .map_err(|error| format!("cannot publish animator {}: {error}", destination.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn sync_cua_animator_at(
    core_root: &Path,
    resource_root: &Path,
    target: &str,
    executable: &str,
) -> SyncReport {
    let animator = match resolve_bundled_animator_at(resource_root, target, executable) {
        Ok(animator) => animator,
        Err(diagnostic) => {
            return SyncReport {
                synced: 0,
                diagnostics: vec![diagnostic],
            };
        }
    };
    let plugin_directories = find_plugin_directories(core_root);
    sync_plugin_directories(&plugin_directories, &animator, target)
}

fn sync_plugin_directories(
    plugin_directories: &[PathBuf],
    animator: &BundledAnimator,
    target: &str,
) -> SyncReport {
    let mut report = SyncReport::default();
    for plugin_directory in plugin_directories {
        let package_json = plugin_directory.join("package.json");
        let version = fs::read_to_string(&package_json)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|value| {
                value
                    .get("version")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            });
        let Some(version) = version else {
            report.diagnostics.push(format!(
                "CUA_ANIMATOR_DISABLED: cannot read the loaded animation plugin version from {}",
                package_json.display()
            ));
            continue;
        };
        if !animator
            .compatible_plugin_versions
            .iter()
            .any(|candidate| candidate == &version)
        {
            report.diagnostics.push(format!(
                "CUA_ANIMATOR_VERSION_MISMATCH: bundled animator {} cannot drive {PACKAGE_NAME} {} at {}; compatible plugin versions: {}",
                animator.version,
                version,
                plugin_directory.display(),
                animator.compatible_plugin_versions.join(", ")
            ));
            continue;
        }
        match install_animator(plugin_directory, animator, target) {
            Ok(()) => report.synced += 1,
            Err(diagnostic) => report.diagnostics.push(format!(
                "CUA_ANIMATOR_SYNC_FAILED: {}: {diagnostic}",
                plugin_directory.display()
            )),
        }
    }
    report
}

fn resolve_installed_plugin_directories(package_dir: &Path) -> Vec<PathBuf> {
    fn push(directory: PathBuf, discovered: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
        if !directory.join("package.json").is_file() {
            return;
        }
        let real = fs::canonicalize(&directory).unwrap_or(directory);
        if seen.insert(real.clone()) {
            discovered.push(real);
        }
    }

    let real = fs::canonicalize(package_dir).unwrap_or_else(|_| package_dir.to_path_buf());
    let mut discovered = Vec::new();
    let mut seen = HashSet::new();
    if let Some(scope) = real.parent() {
        push(scope.join("dsh-cua-animations"), &mut discovered, &mut seen);
    }
    push(
        real.join("node_modules").join(PACKAGE_NAME),
        &mut discovered,
        &mut seen,
    );
    discovered
}

fn sync_cua_animator_for_package_at(
    package_dir: &Path,
    resource_root: &Path,
    target: &str,
    executable: &str,
) -> SyncReport {
    let animator = match resolve_bundled_animator_at(resource_root, target, executable) {
        Ok(animator) => animator,
        Err(diagnostic) => {
            return SyncReport {
                synced: 0,
                diagnostics: vec![diagnostic],
            };
        }
    };
    let plugin_directories = resolve_installed_plugin_directories(package_dir);
    sync_plugin_directories(&plugin_directories, &animator, target)
}

pub(crate) fn sync_cua_animator(core_root: &Path, resource_root: &Path) -> SyncReport {
    let Some((target, executable)) = TARGET else {
        return SyncReport::default();
    };
    sync_cua_animator_at(core_root, resource_root, target, executable)
}

pub(crate) fn sync_cua_animator_for_package(
    package_dir: &Path,
    resource_root: &Path,
) -> SyncReport {
    let Some((target, executable)) = TARGET else {
        return SyncReport::default();
    };
    sync_cua_animator_for_package_at(package_dir, resource_root, target, executable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_json(path: &Path, value: serde_json::Value) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value.to_string()).unwrap();
    }

    fn fixture(
        root: &Path,
        target: &str,
        executable: &str,
        plugin_version: &str,
    ) -> (PathBuf, PathBuf) {
        let resources = root.join("resources");
        let animator = resources.join(ANIMATOR_DIR).join(target);
        let binary = animator.join(executable);
        let bytes = b"official animator binary fixture";
        fs::create_dir_all(&animator).unwrap();
        fs::write(&binary, bytes).unwrap();
        fs::write(animator.join(format!("{executable}.config")), "{}").unwrap();
        fs::write(animator.join("WindowBorder.metal"), "shader").unwrap();
        write_json(
            &animator.join(RECORD_FILE),
            serde_json::json!({
                "platform": target,
                "sha256": sha256_hex(bytes),
            }),
        );
        write_json(
            &resources.join(ANIMATOR_DIR).join(MANIFEST_FILE),
            serde_json::json!({
                "schema": 1,
                "package": PACKAGE_NAME,
                "version": "0.3.0-rc.5",
                "compatiblePluginVersions": ["0.3.0-rc.4", "0.3.0-rc.5"],
                "targets": { target: { "platform": target.split('-').next().unwrap() } },
            }),
        );
        let core = root.join("core");
        let plugin = core.join("node_modules").join(PACKAGE_NAME);
        write_json(
            &plugin.join("package.json"),
            serde_json::json!({
                "name": PACKAGE_NAME,
                "version": plugin_version,
            }),
        );
        (core, resources)
    }

    #[test]
    fn syncs_matching_directory_core_plugin_and_replaces_previous_animator() {
        let root = tempfile::tempdir().unwrap();
        let (core, resources) = fixture(
            root.path(),
            "win32-x64",
            "dsh-cua-animator.exe",
            "0.3.0-rc.4",
        );
        let destination = core
            .join("node_modules")
            .join(PACKAGE_NAME)
            .join("native/bin/win32-x64");
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("dsh-cua-animator.exe"), "old").unwrap();

        let report = sync_cua_animator_at(&core, &resources, "win32-x64", "dsh-cua-animator.exe");
        assert_eq!(report.synced, 1, "{report:?}");
        assert!(report.diagnostics.is_empty(), "{report:?}");
        assert_eq!(
            fs::read(destination.join("dsh-cua-animator.exe")).unwrap(),
            b"official animator binary fixture"
        );
        assert!(destination.join("dsh-cua-animator.exe.config").is_file());
        assert!(destination.join(RECORD_FILE).is_file());
    }

    #[test]
    fn finds_animator_in_pnpm_store_and_skips_mismatched_plugin_versions() {
        let root = tempfile::tempdir().unwrap();
        let (core, resources) = fixture(
            root.path(),
            "darwin-arm64",
            "dsh-cua-animator",
            "0.3.0-rc.4",
        );
        let plugin = core
            .join("node_modules/.pnpm")
            .join("@deepseek-ai+dsh-cua-animations@0.3.0-rc.4")
            .join("node_modules")
            .join(PACKAGE_NAME);
        write_json(
            &plugin.join("package.json"),
            serde_json::json!({ "name": PACKAGE_NAME, "version": "0.3.0-rc.4" }),
        );
        let report = sync_cua_animator_at(&core, &resources, "darwin-arm64", "dsh-cua-animator");
        assert_eq!(report.synced, 2, "{report:?}");
        assert!(
            plugin
                .join("native/bin/darwin-arm64/dsh-cua-animator")
                .is_file()
        );
        assert!(
            plugin
                .join("native/bin/darwin-arm64/WindowBorder.metal")
                .is_file()
        );

        let mismatch = root.path().join("mismatch");
        let (core, resources) =
            fixture(&mismatch, "win32-x64", "dsh-cua-animator.exe", "0.3.0-rc.6");
        let report = sync_cua_animator_at(&core, &resources, "win32-x64", "dsh-cua-animator.exe");
        assert_eq!(report.synced, 0, "{report:?}");
        assert!(
            report
                .diagnostics
                .iter()
                .any(|line| line.contains("CUA_ANIMATOR_VERSION_MISMATCH"))
        );
        assert!(
            !core
                .join("node_modules")
                .join(PACKAGE_NAME)
                .join("native")
                .exists()
        );
    }

    #[test]
    fn accepts_both_compatible_plugin_versions_and_rejects_other_versions() {
        for version in ["0.3.0-rc.4", "0.3.0-rc.5"] {
            let root = tempfile::tempdir().unwrap();
            let (core, resources) = fixture(
                root.path(),
                "win32-x64",
                "dsh-cua-animator.exe",
                version,
            );
            let report =
                sync_cua_animator_at(&core, &resources, "win32-x64", "dsh-cua-animator.exe");
            assert_eq!(report.synced, 1, "{version}: {report:?}");
            assert!(report.diagnostics.is_empty(), "{version}: {report:?}");
        }
        for version in ["0.3.0-rc.3", "0.3.0-rc.6", "0.4.0-rc.1"] {
            let root = tempfile::tempdir().unwrap();
            let (core, resources) = fixture(
                root.path(),
                "win32-x64",
                "dsh-cua-animator.exe",
                version,
            );
            let report =
                sync_cua_animator_at(&core, &resources, "win32-x64", "dsh-cua-animator.exe");
            assert_eq!(report.synced, 0, "{version}: {report:?}");
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|line| line.contains("CUA_ANIMATOR_VERSION_MISMATCH")),
                "{version}: {report:?}"
            );
            assert!(
                !core
                    .join("node_modules")
                    .join(PACKAGE_NAME)
                    .join("native")
                    .exists()
            );
        }
    }

    #[test]
    fn reports_missing_or_corrupted_bundled_animator_without_touching_plugins() {
        let root = tempfile::tempdir().unwrap();
        let (core, resources) = fixture(
            root.path(),
            "win32-x64",
            "dsh-cua-animator.exe",
            "0.3.0-rc.4",
        );
        fs::remove_file(
            resources
                .join(ANIMATOR_DIR)
                .join("win32-x64/dsh-cua-animator.exe"),
        )
        .unwrap();
        let report = sync_cua_animator_at(&core, &resources, "win32-x64", "dsh-cua-animator.exe");
        assert_eq!(report.synced, 0);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|line| line.contains("CUA_ANIMATOR_RESOURCE_MISSING"))
        );
        assert!(
            !core
                .join("node_modules")
                .join(PACKAGE_NAME)
                .join("native")
                .exists()
        );

        let corrupted = root.path().join("corrupted");
        let (core, resources) = fixture(
            &corrupted,
            "win32-x64",
            "dsh-cua-animator.exe",
            "0.3.0-rc.4",
        );
        fs::write(
            resources
                .join(ANIMATOR_DIR)
                .join("win32-x64/dsh-cua-animator.exe"),
            "tampered",
        )
        .unwrap();
        let report = sync_cua_animator_at(&core, &resources, "win32-x64", "dsh-cua-animator.exe");
        assert_eq!(report.synced, 0);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|line| line.contains("CUA_ANIMATOR_RESOURCE_INVALID"))
        );
        assert!(
            !core
                .join("node_modules")
                .join(PACKAGE_NAME)
                .join("native")
                .exists()
        );
    }

    #[test]
    fn syncs_local_core_package_from_sibling_scope_directory() {
        let root = tempfile::tempdir().unwrap();
        let (core, resources) = fixture(
            root.path(),
            "win32-x64",
            "dsh-cua-animator.exe",
            "0.3.0-rc.4",
        );
        let scope = core.join("node_modules/@deepseek-ai");
        let dsh = scope.join("dsh");
        write_json(
            &dsh.join("package.json"),
            serde_json::json!({ "name": "@deepseek-ai/dsh", "version": "0.3.0-rc.4" }),
        );
        let report =
            sync_cua_animator_for_package_at(&dsh, &resources, "win32-x64", "dsh-cua-animator.exe");
        assert_eq!(report.synced, 1, "{report:?}");
        assert!(
            scope
                .join("dsh-cua-animations")
                .join("native/bin/win32-x64/dsh-cua-animator.exe")
                .is_file()
        );
    }
}
