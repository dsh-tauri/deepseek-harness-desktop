use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::APP_IDENTIFIER;

const LEGACY_IDENTIFIERS: [(&str, &str); 2] = [
    ("dsh-ti", "dsh-tauri"),
    ("dsh-ti-nightly", "dsh-tauri-nightly"),
];

pub(crate) fn legacy_identifier(current: &str) -> Option<&'static str> {
    LEGACY_IDENTIFIERS
        .iter()
        .find(|(name, _)| *name == current)
        .map(|(_, legacy)| *legacy)
}

#[cfg(windows)]
fn app_data_root() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(target_os = "macos")]
fn app_data_root() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn app_data_root() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".local").join("share"))
        })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn electron_user_data_root() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })
}

/// 把旧品牌（`dsh-tauri`）的应用数据目录整体迁移到新品牌（`dsh-ti`）。
///
/// 必须在 logger 初始化之前调用：旧目录里的日志、Store、依赖与 Electron
/// profile 都要原样带走，迁移失败时旧目录留在原处，下次启动继续重试。
pub(crate) fn migrate_legacy_app_data() {
    let Some(legacy) = legacy_identifier(APP_IDENTIFIER) else {
        return;
    };
    let Some(root) = app_data_root() else {
        return;
    };
    let migrated = match relocate_app_data(&root, legacy, APP_IDENTIFIER) {
        Ok(migrated) => migrated,
        Err(error) => {
            eprintln!("APP_DATA_MIGRATION_FAILED: {error}");
            false
        }
    };
    if migrated {
        rewrite_moved_paths(
            &root.join(APP_IDENTIFIER),
            &root.join(legacy),
            &root.join(APP_IDENTIFIER),
        );
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(config_root) = electron_user_data_root()
        && let Err(error) = relocate_app_data(&config_root, legacy, APP_IDENTIFIER)
    {
        eprintln!("ELECTRON_PROFILE_MIGRATION_FAILED: {error}");
    }
    #[cfg(target_os = "macos")]
    cleanup_legacy_macos_bundle();
}

#[cfg(target_os = "macos")]
fn cleanup_legacy_macos_bundle() {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let Some(bundle) = executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
    else {
        return;
    };
    let legacy = match bundle.file_name().and_then(|name| name.to_str()) {
        Some("DSH Ti.app") => "DSH Tauri.app",
        Some("DSH Ti Nightly.app") => "DSH Tauri Nightly.app",
        _ => return,
    };
    let Some(parent) = bundle.parent() else {
        return;
    };
    let previous = parent.join(legacy);
    if previous.is_dir()
        && let Err(error) = fs::remove_dir_all(&previous)
    {
        eprintln!("LEGACY_APP_REMOVE_FAILED: {}: {error}", previous.display());
    }
}

fn relocate_app_data(root: &Path, legacy: &str, current: &str) -> io::Result<bool> {
    let from = root.join(legacy);
    let to = root.join(current);

    if !from.is_dir() {
        return Ok(false);
    }

    match fs::symlink_metadata(&to) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::rename(&from, &to)?;
            Ok(true)
        }
        Err(error) => Err(error),
        Ok(metadata) if !metadata.is_dir() => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("destination exists and is not a directory: {}", to.display()),
        )),
        Ok(_) => {
            if fs::read_dir(&to)?.next().is_none() {
                fs::remove_dir(&to)?;
                fs::rename(&from, &to)?;
                return Ok(true);
            }
            merge_move(&from, &to)?;
            let _ = fs::remove_dir(&from);
            Ok(true)
        }
    }
}

fn merge_move(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let source = entry.path();
        let destination = to.join(entry.file_name());
        match fs::symlink_metadata(&destination) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::rename(&source, &destination)?;
            }
            Err(error) => return Err(error),
            Ok(metadata) if metadata.is_dir() && entry.file_type()?.is_dir() => {
                merge_move(&source, &destination)?;
                let _ = fs::remove_dir(&source);
            }
            Ok(_) => {}
        }
    }
    Ok(())
}

/// 把迁移后的 Store / 依赖映射里残留的旧绝对路径前缀改写成新目录。
fn rewrite_moved_paths(dir: &Path, legacy_root: &Path, current_root: &Path) {
    let legacy = legacy_root.to_string_lossy();
    let current = current_root.to_string_lossy();
    let variants = [
        (legacy.to_string(), current.to_string()),
        (
            legacy.replace('\\', "\\\\"),
            current.replace('\\', "\\\\"),
        ),
        (
            legacy.replace('\\', "/"),
            current.replace('\\', "/"),
        ),
    ];
    for relative in [Path::new(""), Path::new("dev")] {
        let Ok(entries) = fs::read_dir(dir.join(relative)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name != "dependencies.json" && !name.starts_with(".store") {
                continue;
            }
            let path = entry.path();
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let mut next = text.clone();
            for (from, to) in &variants {
                next = next.replace(from, to);
            }
            if next != text {
                let _ = fs::write(&path, next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "dsh-brand-migration-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn maps_only_the_rebranded_identifiers() {
        assert_eq!(legacy_identifier("dsh-ti"), Some("dsh-tauri"));
        assert_eq!(legacy_identifier("dsh-ti-nightly"), Some("dsh-tauri-nightly"));
        assert_eq!(legacy_identifier("dsh-tauri"), None);
        assert_eq!(legacy_identifier("other"), None);
    }

    #[test]
    fn moves_legacy_data_when_new_directory_is_absent() {
        let root = scratch("move");
        let legacy = root.join("dsh-tauri");
        fs::create_dir_all(legacy.join("dependencies/dsh")).unwrap();
        fs::write(legacy.join(".store.dat"), "settings").unwrap();
        fs::write(legacy.join("dependencies/dsh/package.json"), "{}").unwrap();

        assert!(relocate_app_data(&root, "dsh-tauri", "dsh-ti").unwrap());
        assert!(!legacy.exists());
        let current = root.join("dsh-ti");
        assert_eq!(fs::read_to_string(current.join(".store.dat")).unwrap(), "settings");
        assert!(current.join("dependencies/dsh/package.json").is_file());
        assert!(!relocate_app_data(&root, "dsh-tauri", "dsh-ti").unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replaces_an_empty_new_directory_and_moves_legacy_data() {
        let root = scratch("empty");
        let legacy = root.join("dsh-tauri");
        let current = root.join("dsh-ti");
        fs::create_dir_all(legacy.join("logs")).unwrap();
        fs::write(legacy.join("logs/desktop.log"), "old log").unwrap();
        fs::create_dir_all(current.join("logs")).unwrap();

        assert!(relocate_app_data(&root, "dsh-tauri", "dsh-ti").unwrap());
        assert!(!legacy.exists());
        assert_eq!(fs::read_to_string(current.join("logs/desktop.log")).unwrap(), "old log");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn merges_into_existing_new_directory_without_overwriting_newer_files() {
        let root = scratch("merge");
        let legacy = root.join("dsh-tauri");
        let current = root.join("dsh-ti");
        fs::create_dir_all(legacy.join("logs")).unwrap();
        fs::create_dir_all(legacy.join("dependencies")).unwrap();
        fs::create_dir_all(current.join("logs")).unwrap();
        fs::write(legacy.join("logs/desktop.log"), "legacy log").unwrap();
        fs::write(legacy.join("logs/desktop.old.log"), "legacy archive").unwrap();
        fs::write(legacy.join("dependencies/state.json"), "deps").unwrap();
        fs::write(legacy.join(".store.dat"), "legacy settings").unwrap();
        fs::write(current.join("logs/desktop.log"), "new log").unwrap();
        fs::write(current.join(".store.dat"), "new settings").unwrap();

        assert!(relocate_app_data(&root, "dsh-tauri", "dsh-ti").unwrap());
        assert_eq!(fs::read_to_string(current.join("logs/desktop.log")).unwrap(), "new log");
        assert_eq!(fs::read_to_string(current.join(".store.dat")).unwrap(), "new settings");
        assert_eq!(fs::read_to_string(current.join("logs/desktop.old.log")).unwrap(), "legacy archive");
        assert_eq!(fs::read_to_string(current.join("dependencies/state.json")).unwrap(), "deps");
        assert!(current.join("logs/desktop.log").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_to_overwrite_a_regular_file_at_the_new_location() {
        let root = scratch("file");
        let legacy = root.join("dsh-tauri");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join(".store.dat"), "settings").unwrap();
        fs::write(root.join("dsh-ti"), "keep").unwrap();

        assert!(relocate_app_data(&root, "dsh-tauri", "dsh-ti").is_err());
        assert_eq!(fs::read_to_string(root.join("dsh-ti")).unwrap(), "keep");
        assert_eq!(fs::read_to_string(legacy.join(".store.dat")).unwrap(), "settings");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rewrites_legacy_absolute_paths_in_store_and_dependency_mapping() {
        let root = scratch("paths");
        let legacy = root.join("dsh-tauri");
        let current = root.join("dsh-ti");
        fs::create_dir_all(legacy.join("dependencies")).unwrap();
        let stored = legacy.join("dependencies/dsh");
        fs::write(
            legacy.join(".store.dat"),
            format!(r#"{{"dependencies_root":"{}"}}"#, stored.display()),
        )
        .unwrap();
        fs::write(
            legacy.join("dependencies.json"),
            serde_json::json!({ "dsh": stored }).to_string(),
        )
        .unwrap();

        assert!(relocate_app_data(&root, "dsh-tauri", "dsh-ti").unwrap());
        rewrite_moved_paths(&current, &legacy, &current);

        let store = fs::read_to_string(current.join(".store.dat")).unwrap();
        let mapping = fs::read_to_string(current.join("dependencies.json")).unwrap();
        assert!(store.contains(&current.join("dependencies/dsh").to_string_lossy().to_string()));
        assert!(!store.contains("dsh-tauri"), "{store}");
        let parsed: serde_json::Value = serde_json::from_str(&mapping).unwrap();
        assert_eq!(parsed["dsh"], current.join("dependencies/dsh").to_string_lossy().as_ref());
        let _ = fs::remove_dir_all(&root);
    }
}
