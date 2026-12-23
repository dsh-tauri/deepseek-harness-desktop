//! profile 清单与 `node_modules` 入口文件操作：内置插件就绪判定、待重装包声明
//! 的精准移除（保留其它插件）、原子写回清单与失效入口清理。

use std::collections::HashSet;
#[cfg(windows)]
use std::os::windows::fs::FileTypeExt;
use std::path::{Path, PathBuf};

/// Windows `ERROR_UNTRUSTED_MOUNT_POINT`：RedirectionGuard 强制执行下读取未提权
/// 创建的 junction 一律得到该错误码；libuv 不认识它，Node 侧统一显示为 -4094/UNKNOWN。
#[cfg(windows)]
pub(super) const ERROR_UNTRUSTED_MOUNT_POINT: i32 = 448;

/// 读取入口 `package.json` 时的原始 OS 错误码（入口缺失时是 2/3 等普通错误码）。
#[cfg(windows)]
pub(super) fn internal_plugin_entry_manifest_os_error(entry: &Path) -> Option<i32> {
    std::fs::read(entry.join("package.json"))
        .err()
        .and_then(|error| error.raw_os_error())
}

pub(crate) fn internal_plugin_entry_is_ready(entry: &Path) -> bool {
    internal_plugin_entry_problem(entry).is_none()
}

/// 内置插件入口不就绪的具体原因（就绪时为 None）。
///
/// 判定语义与 internal_plugin_entry_is_ready 完全一致，只是把「哪一步不成立」拆开：
/// 清单读不出来（io 错误原样带出）、JSON 解析失败、顶层不是对象、声明的 main 不是
/// 字符串或其产物不在位。启动自愈每轮据此决定是否重装，日志必须能自证是「路径漂移」
/// 还是「入口不在位」，否则只剩三个布尔值无法定位（issue #1503）。
pub(super) fn internal_plugin_entry_problem(entry: &Path) -> Option<String> {
    let manifest_path = entry.join("package.json");
    let raw = match std::fs::read(&manifest_path) {
        Ok(raw) => raw,
        Err(error) => {
            return Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MANIFEST_UNREADABLE: {}: {error}",
                manifest_path.display()
            ));
        }
    };
    let manifest = match serde_json::from_slice::<serde_json::Value>(&raw) {
        Ok(manifest) => manifest,
        Err(error) => {
            return Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MANIFEST_INVALID: {}: {error}",
                manifest_path.display()
            ));
        }
    };
    if !manifest.is_object() {
        return Some(format!(
            "INTERNAL_PLUGIN_ENTRY_MANIFEST_NOT_OBJECT: {}",
            manifest_path.display()
        ));
    }
    match manifest.get("main") {
        None => None,
        Some(main) => match main.as_str() {
            None => Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MAIN_NOT_STRING: {}",
                manifest_path.display()
            )),
            Some(main) if entry.join(main).is_file() => None,
            Some(main) => Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MAIN_MISSING: {}",
                entry.join(main).display()
            )),
        },
    }
}

/// 清理 profile bundle 列表中的重复引用，保留首次出现的顺序。
///
/// 旧工作目录切换期间，重复执行安装/迁移可能把同一个 bundle 追加多次；
/// Cordis 会把每个引用都展开，最终报 duplicate loader entry。只修改 bundle
/// 列表，不删除任何依赖或用户插件。
pub(super) fn dedupe_profile_bundles(manifest: &mut serde_json::Value) -> bool {
    let Some(bundles) = manifest
        .get_mut("dsh")
        .and_then(|dsh| dsh.get_mut("profile"))
        .and_then(|profile| profile.get_mut("bundles"))
        .and_then(serde_json::Value::as_array_mut)
    else {
        return false;
    };

    let before = bundles.len();
    let mut seen = HashSet::new();
    bundles.retain(|bundle| {
        bundle
            .as_str()
            .is_none_or(|name| seen.insert(name.to_string()))
    });
    bundles.len() != before
}

/// 从 profile 自身的 patch 层移除已经由 bundle 提供的重复 loader entry。
///
/// 旧版本从另一个桌面目录启动时，可能把插件的 `cordis.patch.yml` 内容复制到
/// profile patch；当前 bundle 又会再次提供同一 id。只移除顶层 `insert` 中与
/// bundle id 相同的条目，保留 win-terminal-inspector 等用户插件。
pub(super) fn remove_duplicate_bundle_entries_from_patch(
    patch: &mut serde_yaml::Value,
    bundle_ids: &HashSet<&str>,
) -> bool {
    let mut modified = false;
    remove_duplicate_inserted_entries(patch, bundle_ids, &mut modified);
    modified
}

/// 递归清理 patch 中的 insert，兼容旧版本写入的 group 嵌套结构。
fn remove_duplicate_inserted_entries(
    value: &mut serde_yaml::Value,
    bundle_ids: &HashSet<&str>,
    modified: &mut bool,
) {
    match value {
        serde_yaml::Value::Sequence(items) => {
            for item in items {
                remove_duplicate_inserted_entries(item, bundle_ids, modified);
            }
        }
        serde_yaml::Value::Mapping(mapping) => {
            if let Some(insert) = mapping
                .get_mut(serde_yaml::Value::String("insert".to_string()))
                .and_then(serde_yaml::Value::as_sequence_mut)
            {
                let before = insert.len();
                insert.retain(|item| {
                    item.get("id")
                        .and_then(serde_yaml::Value::as_str)
                        .is_none_or(|id| !bundle_ids.contains(id))
                });
                *modified |= insert.len() != before;
            }
            for child in mapping.values_mut() {
                remove_duplicate_inserted_entries(child, bundle_ids, modified);
            }
        }
        _ => {}
    }
}

/// 从 profile 清单精准移除待重装 internal 包的依赖与 bundle 引用。
pub(super) fn remove_internal_plugins_from_manifest(
    manifest: &mut serde_json::Value,
    names: &HashSet<&str>,
) -> bool {
    let mut modified = false;
    if let Some(dependencies) = manifest
        .get_mut("dependencies")
        .and_then(serde_json::Value::as_object_mut)
    {
        for name in names {
            modified |= dependencies.remove(*name).is_some();
        }
    }
    modified | remove_internal_plugin_bundles(manifest, names)
}

pub(super) fn remove_internal_plugin_bundles(
    manifest: &mut serde_json::Value,
    names: &HashSet<&str>,
) -> bool {
    let mut modified = false;
    if let Some(bundles) = manifest
        .get_mut("dsh")
        .and_then(|dsh| dsh.get_mut("profile"))
        .and_then(|profile| profile.get_mut("bundles"))
        .and_then(serde_json::Value::as_array_mut)
    {
        let before = bundles.len();
        bundles.retain(|bundle| bundle.as_str().is_none_or(|name| !names.contains(name)));
        modified |= bundles.len() != before;
    }
    modified
}

pub(super) fn seed_connectors(manifest: &mut serde_json::Value) -> bool {
    const CONNECTORS: &str = "@deepseek-ai/dsh-client-ui-connectors";
    if manifest["dshTauriConnectorsInitialized"] == true {
        return false;
    }
    let Some(bundles) = manifest
        .pointer_mut("/dsh/profile/bundles")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return false;
    };
    if !bundles.iter().any(|name| name == "dsh-tauri-extension") {
        return false;
    }
    if !bundles.iter().any(|name| name == CONNECTORS) {
        bundles.push(CONNECTORS.into());
    }
    manifest["dshTauriConnectorsInitialized"] = true.into();
    true
}

/// 经同目录临时文件原子替换 profile 清单，失败时保留原文件。
pub(super) fn write_profile_manifest(
    path: &Path,
    manifest: &serde_json::Value,
) -> Result<(), String> {
    use std::io::Write;

    let rendered = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("INTERNAL_PLUGIN_MANIFEST_RENDER_FAILED: {e}"))?;
    let temp = path.with_extension(format!("json.internal.{}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(format!("{rendered}\n").as_bytes())?;
        file.sync_all()?;
        drop(file);
        replace_manifest_file(&temp, path)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("INTERNAL_PLUGIN_MANIFEST_WRITE_FAILED: {e}"));
    }
    log::info!("Profile manifest rewritten: {}", path.display());
    Ok(())
}

#[cfg(not(windows))]
fn replace_manifest_file(temp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(temp, path)
}

#[cfg(windows)]
fn replace_manifest_file(temp: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let temp_wide: Vec<u16> = temp.as_os_str().encode_wide().chain(Some(0)).collect();
    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let moved = unsafe {
        MoveFileExW(
            temp_wide.as_ptr(),
            path_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// 删除失效的插件入口，但绝不跟随符号链接 / junction 删除捆绑资源。
///
/// 正常目录只可能是 pnpm 留下的损坏产物，可以递归清理；Unix 符号链接与 Windows
/// junction 则只删除入口本身。入口不存在（包括已被并发清掉）视为幂等成功。
pub(super) fn remove_stale_plugin_entry(entry: &Path) -> std::io::Result<()> {
    let metadata = match std::fs::symlink_metadata(entry) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let file_type = metadata.file_type();
    #[cfg(windows)]
    if file_type.is_symlink_dir() {
        return std::fs::remove_dir(entry);
    }
    if file_type.is_symlink() {
        return std::fs::remove_file(entry);
    }
    if file_type.is_dir() {
        return std::fs::remove_dir_all(entry);
    }
    std::fs::remove_file(entry)
}

fn is_local_archive_spec(spec: &str) -> bool {
    let Some(raw) = spec.strip_prefix("file:") else {
        return false;
    };
    let lower = raw.trim().to_ascii_lowercase();
    [".tgz", ".tar.gz", ".tar", ".tbz2", ".txz", ".zip"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn resolve_local_dep_path(spec: &str, profile: &Path) -> Option<PathBuf> {
    let raw = spec
        .strip_prefix("link:")
        .or_else(|| spec.strip_prefix("file:"))?;
    let trimmed = raw.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR);
    let path = dunce::simplified(Path::new(&normalized)).to_path_buf();
    Some(if path.is_absolute() {
        path
    } else {
        profile.join(path)
    })
}

fn normalized_path_segments(path: &Path) -> Vec<String> {
    path.to_string_lossy()
        .replace('\\', "/")
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .map(|segment| segment.to_ascii_lowercase())
        .collect()
}

fn path_within_root(path: &Path, root: &Path) -> bool {
    let path_segments = normalized_path_segments(dunce::simplified(path));
    let root_segments = normalized_path_segments(dunce::simplified(root));
    !root_segments.is_empty()
        && path_segments.len() > root_segments.len()
        && path_segments.starts_with(&root_segments)
}

fn has_bundled_plugin_layout(path: &Path) -> bool {
    let segments = normalized_path_segments(dunce::simplified(path));
    if segments
        .iter()
        .any(|segment| matches!(segment.as_str(), "internal-plugins" | "preset-plugins"))
    {
        return true;
    }
    segments
        .windows(2)
        .any(|pair| pair[0] == "resources" && pair[1] == "node_modules")
}

/// 仅认桌面端托管过的本地目录链接，排除用户手动安装的本地压缩包与自定义目录（issue #1825）。
pub(super) fn is_local_link_dep(spec: &str) -> bool {
    spec.starts_with("link:") || (spec.starts_with("file:") && !is_local_archive_spec(spec))
}

pub(super) fn is_managed_internal_link_spec(
    spec: &str,
    profile: &Path,
    managed_roots: &[PathBuf],
) -> bool {
    if !is_local_link_dep(spec) {
        return false;
    }
    let Some(resolved) = resolve_local_dep_path(spec, profile) else {
        return false;
    };
    if resolved.is_file() {
        return false;
    }
    has_bundled_plugin_layout(&resolved)
        || managed_roots
            .iter()
            .any(|root| path_within_root(&resolved, root))
}

/// 仅收集「源自桌面端内置目录布局或托管根、目标目录已消失且 node_modules 入口不可读」的孤儿内置插件（issue #1825）。
pub(super) fn collect_dangling_local_link_deps(
    manifest: &serde_json::Value,
    keep: &HashSet<&str>,
    profile: &Path,
    managed_roots: &[PathBuf],
) -> Vec<String> {
    let Some(dependencies) = manifest
        .get("dependencies")
        .and_then(serde_json::Value::as_object)
    else {
        return Vec::new();
    };
    let mut dangling: Vec<String> = dependencies
        .iter()
        .filter(|(name, spec)| {
            !keep.contains(name.as_str())
                && spec.as_str().is_some_and(|spec| {
                    is_managed_internal_link_spec(spec, profile, managed_roots)
                        && !local_link_target_exists(spec, profile)
                })
                && !internal_plugin_entry_is_ready(&profile.join("node_modules").join(name))
        })
        .map(|(name, _)| name.clone())
        .collect();
    dangling.sort();
    dangling
}

/// 本地链接依赖的目标目录是否存在（相对值按 profile 目录解析，容忍 verbatim 前缀）。
pub(super) fn local_link_target_exists(spec: &str, profile: &Path) -> bool {
    if !spec.starts_with("link:") && !spec.starts_with("file:") {
        return true;
    }
    resolve_local_dep_path(spec, profile).is_some_and(|resolved| resolved.is_dir())
}

/// 判断 pnpm 写入 profile 的依赖值与期望的 `link:` 捆绑路径是否一致。
///
/// 容忍：`link:`/`file:` 前缀缺失或两者混写（历史遗留 `file:` 安装值）；Windows
/// 下路径大小写不敏感；尾部斜杠差异（pnpm 各版本落盘形式略有出入）。
pub(super) fn dep_matches_spec(actual: &str, expected: &str) -> bool {
    let norm = |spec: &str| {
        let stripped = spec
            .strip_prefix("link:")
            .or_else(|| spec.strip_prefix("file:"))
            .unwrap_or(spec);
        let normalized = stripped.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR);
        let path = Path::new(&normalized);
        let resolved = if path.is_absolute() {
            dunce::canonicalize(path).ok()
        } else {
            None
        };
        resolved
            .unwrap_or_else(|| dunce::simplified(path).to_path_buf())
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_string()
    };
    let actual = norm(actual);
    let expected = norm(expected);
    if cfg!(windows) {
        actual.eq_ignore_ascii_case(&expected)
    } else {
        actual == expected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_plugin_entry_requires_readable_manifest_and_declared_main() {
        let root = std::env::temp_dir().join(format!(
            "dsh-internal-entry-readiness-{}",
            std::process::id()
        ));
        let manifest = root.join("package.json");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        assert!(!internal_plugin_entry_is_ready(&root));

        std::fs::write(&manifest, br#"{"name":"dsh-tauri"}"#).unwrap();
        assert!(internal_plugin_entry_is_ready(&root));
        std::fs::write(&manifest, br#"{"exports":"./index.js"}"#).unwrap();
        assert!(internal_plugin_entry_is_ready(&root));

        std::fs::write(
            &manifest,
            br#"{"name":"dsh-tauri","main":"./dist/index.js"}"#,
        )
        .unwrap();
        assert!(!internal_plugin_entry_is_ready(&root));
        std::fs::create_dir_all(root.join("dist")).unwrap();
        std::fs::write(root.join("dist/index.js"), b"export function apply() {}").unwrap();
        assert!(internal_plugin_entry_is_ready(&root));
        std::fs::remove_file(root.join("dist/index.js")).unwrap();
        std::fs::create_dir(root.join("dist/index.js")).unwrap();
        assert!(!internal_plugin_entry_is_ready(&root));

        std::fs::write(&manifest, br#"{"name":"dsh-tauri""#).unwrap();
        assert!(!internal_plugin_entry_is_ready(&root));

        std::fs::write(&manifest, b"[]").unwrap();
        assert!(!internal_plugin_entry_is_ready(&root));

        std::fs::write(&manifest, [0xff, 0xfe, 0xfd]).unwrap();
        assert!(!internal_plugin_entry_is_ready(&root));

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn entry_problem_identifies_which_step_of_the_readiness_check_failed() {
        let root = tempfile::tempdir().unwrap();
        let entry = root.path().join("node_modules/dsh-tauri");
        let manifest = entry.join("package.json");

        let unreadable = internal_plugin_entry_problem(&entry).unwrap();
        assert!(
            unreadable.starts_with("INTERNAL_PLUGIN_ENTRY_MANIFEST_UNREADABLE: "),
            "{unreadable}"
        );
        assert!(
            unreadable.contains(&manifest.display().to_string()),
            "{unreadable}"
        );

        std::fs::create_dir_all(&entry).unwrap();
        std::fs::write(&manifest, br#"{"name":"dsh-tauri""#).unwrap();
        let invalid = internal_plugin_entry_problem(&entry).unwrap();
        assert!(
            invalid.starts_with("INTERNAL_PLUGIN_ENTRY_MANIFEST_INVALID: "),
            "{invalid}"
        );
        assert!(invalid.contains(&manifest.display().to_string()), "{invalid}");

        std::fs::write(&manifest, b"[]").unwrap();
        assert_eq!(
            internal_plugin_entry_problem(&entry),
            Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MANIFEST_NOT_OBJECT: {}",
                manifest.display()
            ))
        );

        std::fs::write(&manifest, br#"{"main":5}"#).unwrap();
        assert_eq!(
            internal_plugin_entry_problem(&entry),
            Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MAIN_NOT_STRING: {}",
                manifest.display()
            ))
        );

        std::fs::write(&manifest, br#"{"main":"./dist/index.js"}"#).unwrap();
        let declared = entry.join("./dist/index.js");
        assert_eq!(
            internal_plugin_entry_problem(&entry),
            Some(format!(
                "INTERNAL_PLUGIN_ENTRY_MAIN_MISSING: {}",
                declared.display()
            ))
        );

        std::fs::create_dir_all(entry.join("dist")).unwrap();
        std::fs::write(entry.join("dist/index.js"), b"export function apply() {}").unwrap();
        assert_eq!(internal_plugin_entry_problem(&entry), None);
        assert!(internal_plugin_entry_is_ready(&entry));

        std::fs::write(&manifest, br#"{"name":"dsh-tauri"}"#).unwrap();
        assert_eq!(internal_plugin_entry_problem(&entry), None);
    }

    #[test]
    fn duplicate_profile_bundles_are_removed_without_reordering() {
        let mut manifest = serde_json::json!({
            "dsh": { "profile": { "bundles": ["dsh-tauri", "dshmarket", "dsh-tauri", "dshmarket"] } }
        });

        assert!(dedupe_profile_bundles(&mut manifest));
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["dsh-tauri", "dshmarket"])
        );
        assert!(!dedupe_profile_bundles(&mut manifest));
    }

    #[test]
    fn connectors_default_is_applied_once_and_preserves_later_opt_out() {
        let initial = serde_json::json!({
            "dependencies": {"dsh-tauri-extension": "link:extension"},
            "dsh": {"profile": {"bundles": ["custom", "dsh-tauri-extension"]}}
        });
        let mut saved = initial.clone();
        assert!(seed_connectors(&mut saved));
        assert_eq!(saved["dependencies"], initial["dependencies"]);
        let enabled = serde_json::json!([
            "custom",
            "dsh-tauri-extension",
            "@deepseek-ai/dsh-client-ui-connectors"
        ]);
        assert_eq!(saved["dsh"]["profile"]["bundles"], enabled);
        saved["dsh"]["profile"]["bundles"] = initial["dsh"]["profile"]["bundles"].clone();
        assert!(!seed_connectors(&mut saved));
        assert_eq!(saved["dsh"], initial["dsh"]);
    }

    #[test]
    fn connectors_default_skips_unmanaged_profiles_and_existing_entries() {
        let mut manifest = serde_json::json!({"dsh": {"profile": {"bundles": ["custom"]}}});
        assert!(!seed_connectors(&mut manifest));
        let bundles = serde_json::json!([
            "@deepseek-ai/dsh-client-ui-connectors",
            "custom",
            "dsh-tauri-extension"
        ]);
        manifest["dsh"]["profile"]["bundles"] = bundles.clone();
        assert!(seed_connectors(&mut manifest));
        assert!(!seed_connectors(&mut manifest));
        assert_eq!(manifest["dsh"]["profile"]["bundles"], bundles);
    }

    #[test]
    fn stale_internal_manifest_entries_are_removed_without_touching_other_plugins() {
        let mut manifest = serde_json::json!({
            "private": true,
            "dependencies": {
                "dsh-tauri": "file:/Applications/Deepseek Harness Desktop.app/Contents/Resources/resources/preset-plugins/dsh-tauri",
                "dsh-tauri-ui": "link:/Applications/Deepseek Harness Desktop.app/Contents/Resources/resources/preset-plugins/dsh-tauri-ui",
                "dshmarket": "github:dsh-market/dshmarket"
            },
            "dsh": {
                "profile": {
                    "bundles": ["dsh-tauri", "dsh-tauri-ui", "dshmarket"]
                }
            }
        });
        let names = HashSet::from(["dsh-tauri", "dsh-tauri-ui"]);

        assert!(remove_internal_plugins_from_manifest(&mut manifest, &names));
        assert_eq!(
            manifest["dependencies"],
            serde_json::json!({ "dshmarket": "github:dsh-market/dshmarket" })
        );
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["dshmarket"])
        );
        assert!(!remove_internal_plugins_from_manifest(
            &mut manifest,
            &names
        ));
    }

    #[test]
    fn manifest_replacement_preserves_original_when_temp_write_fails() {
        let root = std::env::temp_dir().join(format!(
            "dsh-internal-manifest-write-failure-{}",
            std::process::id()
        ));
        let path = root.join("package.json");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("sentinel"), "original").unwrap();

        let error = write_profile_manifest(&path, &serde_json::json!({ "private": true }))
            .expect_err("directory destination must reject replacement");

        assert!(error.starts_with("INTERNAL_PLUGIN_MANIFEST_WRITE_FAILED:"));
        assert_eq!(
            std::fs::read_to_string(path.join("sentinel")).unwrap(),
            "original"
        );
        assert!(
            !root
                .join(format!("package.json.internal.{}.tmp", std::process::id()))
                .exists()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stale_plain_directory_is_removed() {
        let root = std::env::temp_dir().join(format!(
            "dsh-internal-stale-directory-{}",
            std::process::id()
        ));
        let entry = root.join("node_modules/dsh-tauri-ui");
        std::fs::create_dir_all(&entry).unwrap();
        std::fs::write(entry.join("partial"), "broken").unwrap();

        remove_stale_plugin_entry(&entry).unwrap();

        assert!(!entry.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn stale_symlink_is_removed_without_touching_target() {
        let root =
            std::env::temp_dir().join(format!("dsh-internal-stale-symlink-{}", std::process::id()));
        let target = root.join("old-app/dsh-tauri-ui");
        let entry = root.join("profile/node_modules/dsh-tauri-ui");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("package.json"), "{}").unwrap();
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &entry).unwrap();

        remove_stale_plugin_entry(&entry).unwrap();

        assert!(target.join("package.json").is_file());
        assert!(std::fs::symlink_metadata(&entry).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlink_is_removed_idempotently() {
        let root = std::env::temp_dir().join(format!(
            "dsh-internal-dangling-symlink-{}",
            std::process::id()
        ));
        let entry = root.join("profile/node_modules/dsh-tauri-ui");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(root.join("missing-app/dsh-tauri-ui"), &entry).unwrap();

        remove_stale_plugin_entry(&entry).unwrap();
        remove_stale_plugin_entry(&entry).unwrap();

        assert!(std::fs::symlink_metadata(&entry).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn local_link_dep_detects_only_directory_specs() {
        assert!(is_local_link_dep(
            "link:C:/Apps/dsh/resources/internal-plugins/dsh-tauri"
        ));
        assert!(is_local_link_dep("file:/Applications/.../dsh-tauri-ui"));
        assert!(!is_local_link_dep("file:/home/user/Downloads/dsh-ops-0.5.11.tgz"));
        assert!(!is_local_link_dep("file:/home/user/Downloads/penro-loop-1.1.0.tar.gz"));
        assert!(!is_local_link_dep("dsh-tauri@0.2.0"));
        assert!(!is_local_link_dep("github:dsh-market/dshmarket"));
        assert!(!is_local_link_dep("workspace:*"));
        assert!(!is_local_link_dep(""));
    }

    #[test]
    fn dangling_local_link_deps_only_collect_broken_managed_internal_plugins() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let alive = root.path().join("resources/node_modules/dsh-tauri-ui");
        let downloads = root.path().join("downloads");
        let dev_packages = root.path().join("workspace/packages");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::create_dir_all(&alive).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        let tarball = downloads.join("dsh-ops-0.5.11.tgz");
        std::fs::write(&tarball, b"fake tarball").unwrap();
        let ready_copy = profile.join("node_modules/dsh-tauri-ready-copy");
        std::fs::create_dir_all(&ready_copy).unwrap();
        std::fs::write(ready_copy.join("package.json"), br#"{"name":"dsh-tauri-ready-copy"}"#)
            .unwrap();

        let alive_spec = format!("link:{}", alive.to_string_lossy());
        let existing_tgz = format!("file:{}", tarball.to_string_lossy());
        let missing_tgz = format!("file:{}", downloads.join("penro-loop-1.1.0.tgz").to_string_lossy());
        let dev_removed = format!("link:{}", dev_packages.join("dsh-tauri-panel").to_string_lossy());

        let manifest = serde_json::json!({
            "dependencies": {
                "dsh-tauri-extension": "link:/usr/lib/DSH Tauri/resources/node_modules/dsh-tauri-extension",
                "dsh-tauri-legacy": "file:/Applications/DSH Tauri.app/Contents/Resources/resources/preset-plugins/dsh-tauri-legacy",
                "dsh-tauri-appimage": "link:/home/user/.local/share/dsh-tauri/internal-plugins/0.38.0/node_modules/dsh-tauri-appimage",
                "dsh-tauri-panel": dev_removed,
                "dsh-tauri-ready-copy": "link:/usr/lib/DSH Tauri/resources/node_modules/dsh-tauri-ready-copy",
                "dsh-tauri-ui": alive_spec,
                "dsh-tauri": "link:/usr/lib/DSH Tauri/resources/node_modules/dsh-tauri",
                "dsh-ops": existing_tgz,
                "penro-loop": missing_tgz,
                "user-local-dir": "link:/home/user/projects/user-local-dir",
                "user-file-dir": "file:/home/user/projects/user-file-dir",
                "dshmarket": "github:dsh-market/dshmarket",
                "dsh-better-sidebar": "1.0.0"
            }
        });
        let keep = HashSet::from(["dsh-tauri"]);

        let dangling = collect_dangling_local_link_deps(
            &manifest,
            &keep,
            &profile,
            std::slice::from_ref(&dev_packages),
        );

        assert_eq!(
            dangling,
            vec![
                "dsh-tauri-appimage".to_string(),
                "dsh-tauri-extension".to_string(),
                "dsh-tauri-legacy".to_string(),
                "dsh-tauri-panel".to_string(),
            ]
        );
    }

    #[test]
    fn dangling_local_link_deps_ignore_manifests_without_dependencies() {
        let profile = std::env::temp_dir();
        let manifest = serde_json::json!({ "name": "dsh-profile-web", "private": true });

        assert!(
            collect_dangling_local_link_deps(&manifest, &HashSet::new(), &profile, &[]).is_empty()
        );
    }

    #[test]
    fn dep_spec_matches_itself() {
        let expected = "link:C:/Apps/dsh/resources/internal-plugins/dsh-tauri";
        // 与自身一致
        assert!(dep_matches_spec(expected, expected));
        // 无 link:/file: 前缀（pnpm 某些场景直接落路径）
        assert!(dep_matches_spec(
            "C:/Apps/dsh/resources/internal-plugins/dsh-tauri",
            expected
        ));
        // 尾部斜杠差异
        assert!(dep_matches_spec(
            "link:C:/Apps/dsh/resources/internal-plugins/dsh-tauri/",
            expected
        ));
        // 反斜杠（Windows 原生形式）
        assert!(dep_matches_spec(
            "link:C:\\Apps\\dsh\\resources\\internal-plugins\\dsh-tauri",
            expected
        ));
        // 历史遗留 file: 形式（协议切换前已安装的值）
        assert!(dep_matches_spec(
            "file:C:/Apps/dsh/resources/internal-plugins/dsh-tauri",
            expected
        ));
    }

    #[test]
    fn dep_spec_does_not_reinstall_healthy_workspace_path_alias() {
        let root = std::env::temp_dir().join(format!(
            "dsh-dep-path-alias-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("src-tauri")).unwrap();
        std::fs::create_dir_all(root.join("packages/dsh-tauri")).unwrap();
        let actual =
            crate::service::plugin::preset::bundled_dep_spec(&root.join("packages/dsh-tauri"));
        let expected = crate::service::plugin::preset::bundled_dep_spec(
            &root.join("src-tauri/../packages/dsh-tauri"),
        );
        let matches = dep_matches_spec(&actual, &expected);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(
            matches,
            "healthy plugin must not reinstall: actual={actual}, expected={expected}"
        );
    }

    #[test]
    fn dep_spec_rejects_wrong_path_or_source() {
        let expected = "link:C:/Apps/dsh/resources/internal-plugins/dsh-tauri";
        // 仍指向 npm 版本（用户手动从 npm 安装，非捆绑 link: 源）
        assert!(!dep_matches_spec("dsh-tauri@0.2.0", expected));
        assert!(!dep_matches_spec("^0.2.0", expected));
        let cwd_spec =
            crate::service::plugin::preset::bundled_dep_spec(&std::env::current_dir().unwrap());
        assert!(!dep_matches_spec(".", &cwd_spec));
        // 指向其它位置（旧版本安装目录等）
        assert!(!dep_matches_spec("link:D:/elsewhere/dsh-tauri", expected));
        // 同名不同宿主盘符
        assert!(!dep_matches_spec(
            "link:D:/Apps/dsh/resources/internal-plugins/dsh-tauri",
            expected
        ));
    }

    #[cfg(windows)]
    #[test]
    fn dep_spec_case_insensitive_on_windows() {
        // Windows 文件系统大小写不敏感，路径比较须忽略大小写
        let expected = "link:C:/Apps/dsh/resources/internal-plugins/dsh-tauri";
        assert!(dep_matches_spec(
            "link:c:/apps/DSH/resources/internal-plugins/Dsh-Tauri",
            expected
        ));
        // 实值仍带 Windows 扩展长度前缀（`\\?\`，dunce::simplified 归一化）时，
        // 与归一化掉前缀的期望值仍视为同一路径（幂等，避免不必要的重装）
        assert!(dep_matches_spec(
            "link://?/C:/Apps/dsh/resources/internal-plugins/dsh-tauri",
            expected
        ));
    }
}
