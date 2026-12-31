//! 启动自愈：清理指向已失效旧位置的 pnpm 安装元数据。
//!
//! 桌面端历史上做过两次数据目录搬迁（AppData `data/dsh` → 官方 `$DSH_HOME`，
//! 以及应用标识符缩短后的 app-data 目录改名）。两次搬迁都会把 `node_modules`
//! 一并带入，而 pnpm 的 `.modules.yaml` 记录的是**旧位置的绝对路径**
//! （storeDir / virtualStoreDir），搬入后必然失配，任何 pnpm 操作都会在
//! checkCompatibility 阶段抛 `ERR_PNPM_UNEXPECTED_VIRTUAL_STORE`（见 issue #103）。
//!
//! 搬迁逻辑本身已删除：当前版本不再支持那两代旧数据位置，直接从当前
//! `$DSH_HOME` 起步。但用旧版本完成过搬迁的用户，其 `profiles/*/node_modules`
//! 里仍留着失效元数据，因此保留本模块兜底——启动时扫描 `profiles/*`，只删除
//! 满足「绝对路径 + 不在当前 `$DSH_HOME` 下 + 磁盘上已不存在」的
//! `.modules.yaml`，不触碰任何会话/档案数据。幂等、best-effort，仅告警不阻断启动。

use std::fs;
use std::path::Path;
use std::time::Duration;

/// 已移除的单插件快照目录名（issue #1615 之后仅剩清理职责）。
const RETIRED_PLUGIN_SNAPSHOT_DIR: &str = ".plugin-backups";

/// 清除 `root` 下携带过来的 pnpm 安装元数据（`node_modules/.modules.yaml`）。
///
/// 该文件是纯元数据，记录的绝对路径来自旧位置；删除后 pnpm 跳过兼容性校验，
/// 下次 `install`/`add` 自动以新位置重建（物理链接随整树搬移仍有效）——比整体
/// 删除 `node_modules`（会破坏已安装状态展示、触发全量重链）更轻。
///
/// 递归遍历目录：只处理名为 `node_modules` 的目录（查其下 `.modules.yaml`，不
/// 深入 node_modules 内部的海量子目录）。best-effort，删除失败仅告警。
pub(crate) fn purge_carried_pnpm_metadata(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let path = entry.path();
        if entry.file_name() == "node_modules" {
            let modules_yaml = path.join(".modules.yaml");
            if modules_yaml.is_file() {
                match fs::remove_file(&modules_yaml) {
                    Ok(()) => log::info!(
                        "purged carried pnpm modules metadata: {}",
                        modules_yaml.display()
                    ),
                    Err(e) => log::warn!("purge {} failed: {e}", modules_yaml.display()),
                }
            }
            // 不再深入 node_modules（子目录海量，且其中没有需要处理的元数据）
        } else {
            purge_carried_pnpm_metadata(&path);
        }
    }
}

/// 启动自愈：删除历史遗留的独立 Node 运行时目录（`$AppData/runtime`）。
///
/// dsh 与 pnpm 已改为以随包 Electron 的 Node 模式运行，该目录不再被任何路径
/// 使用；但旧安装可能残留一整套 node 发行版（debug 构建下含 corepack/npm 与
/// `node_modules`），既占空间，也会让「打开运行环境目录」指向一个已废弃的运行时。
///
/// 同时把映射表里的 `node` 记录一并清掉：映射值会让解析链把该槽位当作「已 pin」，
/// 目录删掉后记录悬空反而更容易误导后续诊断。幂等、best-effort，仅告警不阻断启动。
pub fn remove_legacy_node_runtime(app_handle: &crate::AppHandle) -> Result<(), String> {
    let legacy = crate::config::legacy_node_root(app_handle);
    let mut failures = Vec::new();
    if legacy.is_dir() {
        match fs::remove_dir_all(&legacy) {
            Ok(()) => log::info!("removed legacy node runtime: {}", legacy.display()),
            // Windows 上仍有句柄未释放时保留目录，下次启动再试。
            Err(error) => failures.push(format!("{}: {error}", legacy.display())),
        }
    }
    // 独立 Node 运行时已改为 Electron Node 模式；清理 alpha.1 遗留的默认
    // `dependencies/node` 目录及对应旧映射。
    let legacy_dependency = crate::config::dependencies::deps_root(app_handle).join("node");
    if legacy_dependency.is_dir() {
        match fs::remove_dir_all(&legacy_dependency) {
            Ok(()) => log::info!(
                "removed retired node dependency: {}",
                legacy_dependency.display()
            ),
            Err(error) => failures.push(format!("{}: {error}", legacy_dependency.display())),
        }
    }
    crate::config::dependencies::remove(
        app_handle,
        crate::config::dependencies::DEP_NODE,
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("LEGACY_NODE_CLEANUP_FAILED: {}", failures.join("; ")))
    }
}

/// 启动自愈：清理指向旧位置的 pnpm 安装元数据，兜底已用旧版完成搬迁的用户。
///
/// 每次启动扫描当前 `$DSH_HOME/profiles/*`：当记录的 `virtualStoreDir` /
/// `storeDir` 是「绝对路径、不在当前 `$DSH_HOME` 之下、且磁盘上已不存在」
/// （指向已被搬迁删除的旧树）时，删除该 `.modules.yaml`，下次 pnpm 操作即恢复
/// （相对路径与正常绝对路径不受影响）。幂等、best-effort，仅告警不阻断启动。
pub fn heal_stale_pnpm_metadata(dsh_home: &Path) -> Result<(), String> {
    let profiles = dsh_home.join("profiles");
    let Ok(entries) = fs::read_dir(&profiles) else {
        return Ok(()); // 全新安装 / 无 profiles 目录 → 无可修对象
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            purge_if_stale_modules_metadata(&entry.path().join("node_modules"), dsh_home);
        }
    }
    Ok(())
}

/// 单个 profile 的 node_modules：`.modules.yaml` 记录的绝对路径同时满足
/// 「不在当前 DSH_HOME 下」且「磁盘上已不存在」→ 判定为指向旧树的失效元数据，
/// 删除该模块文件让 pnpm 重建。
fn purge_if_stale_modules_metadata(node_modules: &Path, dsh_home: &Path) {
    let modules_yaml = node_modules.join(".modules.yaml");
    if !modules_yaml.is_file() {
        return;
    }
    let Ok(content) = fs::read_to_string(&modules_yaml) else {
        return;
    };
    let Ok(doc): Result<serde_yaml::Value, _> = serde_yaml::from_str(&content) else {
        return;
    };
    let stale = doc.as_mapping().is_some_and(|mapping| {
        ["virtualStoreDir", "storeDir"].iter().any(|key| {
            mapping
                .get(serde_yaml::Value::String((*key).into()))
                .and_then(serde_yaml::Value::as_str)
                .is_some_and(|value| {
                    let p = Path::new(value);
                    p.is_absolute() && !p.starts_with(dsh_home) && !p.exists()
                })
        })
    });
    if stale {
        match fs::remove_file(&modules_yaml) {
            Ok(()) => log::info!(
                "purged stale pnpm modules metadata (old DSH_HOME paths): {}",
                modules_yaml.display()
            ),
            Err(e) => log::warn!("purge {} failed: {e}", modules_yaml.display()),
        }
    }
}

/// 启动自愈：删除已废弃的单插件快照目录（`$DSH_HOME/.plugin-backups`）。
///
/// 单插件快照功能已整体移除（issue #1615）：目录不再有任何读写方，但老用户的
/// 归档会一直占着磁盘。整目录删一次即可，幂等、best-effort，只记日志不弹窗。
pub fn remove_plugin_snapshots(dsh_home: &Path) -> Result<(), String> {
    let dir = dsh_home.join(RETIRED_PLUGIN_SNAPSHOT_DIR);
    if !dir.is_dir() {
        return Ok(());
    }
    fs::remove_dir_all(&dir).map_err(|error| {
        format!(
            "PLUGIN_SNAPSHOT_CLEANUP_FAILED: {}: {error}",
            dir.display()
        )
    })?;
    log::info!("removed retired plugin snapshot dir: {}", dir.display());
    Ok(())
}

/// 启动自愈：清理随包部署树里嵌套的旧版插件副本（如旧 `dsh-taiwind`）。
///
/// Windows 就地升级只覆盖同路径文件，不删除新包已移除的旧文件；`node_modules`
/// 里残留的嵌套副本会按声明包目录优先于顶层同名插件被解析，旧版本与当前核心
/// 不兼容时样式引擎无法激活，设置页因此失去样式。仅移除与顶层随包插件同名的
/// 嵌套副本，不动普通依赖；幂等、best-effort，只记日志不阻断启动。
pub fn heal_shadowed_bundled_plugins(app_handle: &crate::AppHandle) -> Result<(), String> {
    let Some(resource_root) = crate::config::manifest::resource_root(app_handle) else {
        return Ok(());
    };
    let node_modules = resource_root.join("node_modules");
    if !node_modules.is_dir() {
        return Ok(());
    }
    let removed = remove_shadowed_plugin_copies_in(&node_modules);
    if removed > 0 {
        log::info!(
            "removed {removed} stale nested bundled plugin copies from {}",
            node_modules.display()
        );
    }
    Ok(())
}

fn remove_shadowed_plugin_copies_in(root: &Path) -> usize {
    let mut plugins = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if name.starts_with('@') {
            collect_scoped_bundled_plugins(&path, &mut plugins);
        } else if let Some((package_name, true)) = bundled_plugin_manifest(&path) {
            plugins.push(package_name);
        }
    }
    if plugins.is_empty() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if name.starts_with('@') {
            if let Ok(scoped) = fs::read_dir(&path) {
                for scoped_entry in scoped.flatten() {
                    if scoped_entry
                        .file_type()
                        .map(|kind| kind.is_dir())
                        .unwrap_or(false)
                    {
                        removed += remove_nested_plugin_copies(&scoped_entry.path(), &plugins);
                    }
                }
            }
        } else {
            removed += remove_nested_plugin_copies(&path, &plugins);
        }
    }
    removed
}

fn collect_scoped_bundled_plugins(dir: &Path, plugins: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry
            .file_type()
            .map(|kind| kind.is_dir())
            .unwrap_or(false)
        {
            continue;
        }
        if let Some((name, true)) = bundled_plugin_manifest(&entry.path()) {
            plugins.push(name);
        }
    }
}

fn bundled_plugin_manifest(dir: &Path) -> Option<(String, bool)> {
    let content = fs::read_to_string(dir.join("package.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&content).ok()?;
    let name = value.get("name")?.as_str()?.to_owned();
    let is_bundle = value
        .get("dsh")
        .and_then(|dsh| dsh.get("bundle"))
        .is_some();
    Some((name, is_bundle))
}

fn remove_nested_plugin_copies(package_dir: &Path, plugins: &[String]) -> usize {
    let node_modules = package_dir.join("node_modules");
    if !node_modules.is_dir() {
        return 0;
    }
    remove_plugin_copies_from_dir(&node_modules, plugins)
}

fn remove_plugin_copies_from_dir(node_modules: &Path, plugins: &[String]) -> usize {
    let Ok(entries) = fs::read_dir(node_modules) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if name.starts_with('@') {
            removed += remove_plugin_copies_from_dir(&path, plugins);
            continue;
        }
        let manifest_name = fs::read_to_string(path.join("package.json"))
            .ok()
            .and_then(|content| serde_json::from_str::<serde_json::Value>(&content).ok())
            .and_then(|value| {
                value
                    .get("name")
                    .and_then(|name| name.as_str())
                    .map(|name| name.to_owned())
            });
        if manifest_name
            .as_deref()
            .is_some_and(|name| plugins.iter().any(|plugin| plugin.as_str() == name))
        {
            match fs::remove_dir_all(&path) {
                Ok(()) => {
                    log::info!("removed shadowed bundled plugin copy: {}", path.display());
                    removed += 1;
                    continue;
                }
                Err(error) => log::warn!(
                    "failed to remove shadowed bundled plugin copy {}: {error}",
                    path.display()
                ),
            }
        }
        removed += remove_nested_plugin_copies(&path, plugins);
    }
    removed
}

/// 启动自愈：把依赖根下存量核心的旧平台名归档改名成 `core.asar`（issue #1683）。
///
/// 历史落盘名 `deepseek-harness-pkg-<平台>.asar` 拼出的入口路径在 Windows 上已逼近
/// 260 字符上限。扫描激活槽、历史槽位与退役目录，逐个改名；`core_archive_in` 同时认
/// 旧名，因此归档被残留进程占用而改名失败时保留旧名也能正常启动，下次启动再试。
/// 幂等、best-effort，仅告警不阻断启动。
pub fn rename_legacy_core_archives(app_handle: &crate::AppHandle) -> Result<(), String> {
    rename_legacy_core_archives_in(&crate::config::dependencies::deps_root(app_handle))
}

fn rename_legacy_core_archives_in(deps: &Path) -> Result<(), String> {
    let Ok(legacy_name) = crate::config::legacy_core_asar_filename() else {
        return Ok(());
    };
    let entries = match fs::read_dir(deps) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "CORE_ARCHIVE_MIGRATION_SCAN_FAILED: {}: {error}",
                deps.display()
            ));
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != "dsh"
            && !name.starts_with("dsh-")
            && !name.starts_with("src-")
            && !name.starts_with(".retired-")
        {
            continue;
        }
        let legacy = path.join(&legacy_name);
        let current = path.join(crate::config::CORE_ASAR_FILENAME);
        if current.is_file() || !legacy.is_file() {
            continue;
        }
        match rename_core_archive_with_retry(&legacy, &current) {
            Ok(()) => log::info!(
                "renamed core archive: {} -> {}",
                legacy.display(),
                current.display()
            ),
            // 改名失败时旧名仍是有效入口（core_archive_in 认旧名），下次启动再试
            Err(error) => log::warn!(
                "core archive rename deferred, keeping {} usable: {error}",
                legacy.display()
            ),
        }
    }
    Ok(())
}

fn rename_core_archive_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    const ATTEMPTS: u32 = 3;
    const RETRY_DELAY: Duration = Duration::from_millis(200);
    for attempt in 1..=ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if attempt == ATTEMPTS => return Err(error),
            Err(_) => std::thread::sleep(RETRY_DELAY),
        }
    }
    unreachable!("rename retry loop always returns")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// 构造一个带内容与 mtime 的临时目录树，返回 (root, 清理守卫)。
    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("dsh-migrate-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    // ------------------------------------------------------------------
    // 启动自愈：存量核心归档改名 core.asar（issue #1683）
    // ------------------------------------------------------------------

    #[test]
    fn renames_legacy_core_archives_in_every_managed_slot() {
        let root = temp_dir("core-archive-migration");
        let legacy = crate::config::legacy_core_asar_filename().unwrap();
        let slots = [
            "dsh",
            "dsh-0.2.2-rc.5-44422722515",
            "src-0.2.2-rc.5",
            ".retired-dsh-0.1.0-1",
        ];
        for slot in slots {
            let dir = root.join(slot);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(&legacy), b"asar").unwrap();
        }
        // 无关目录与已经改好名的槽位都不动
        let unrelated = root.join("pnpm");
        fs::create_dir_all(&unrelated).unwrap();
        fs::write(unrelated.join(&legacy), b"pnpm").unwrap();
        let migrated = root.join("dsh-0.2.3-1");
        fs::create_dir_all(&migrated).unwrap();
        fs::write(migrated.join(crate::config::CORE_ASAR_FILENAME), b"current").unwrap();

        rename_legacy_core_archives_in(&root).unwrap();
        // 幂等：再跑一次不报错，也不重复处理
        rename_legacy_core_archives_in(&root).unwrap();

        for slot in slots {
            let dir = root.join(slot);
            assert!(dir.join(crate::config::CORE_ASAR_FILENAME).is_file(), "{slot}");
            assert!(!dir.join(&legacy).exists(), "{slot}");
        }
        assert!(unrelated.join(&legacy).is_file());
        assert!(migrated.join(crate::config::CORE_ASAR_FILENAME).is_file());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn core_archive_migration_tolerates_a_missing_dependencies_root() {
        let root = temp_dir("core-archive-missing");
        let absent = root.join("absent");
        rename_legacy_core_archives_in(&absent).unwrap();
        assert!(!absent.exists());
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_stuck_rename_keeps_the_legacy_archive_usable() {
        let root = temp_dir("core-archive-stuck");
        let dir = root.join("dsh");
        fs::create_dir_all(&dir).unwrap();
        let legacy = crate::config::legacy_core_asar_filename().unwrap();
        fs::write(dir.join(&legacy), b"asar").unwrap();
        // 目标位置被一个目录占住（等价于改名被占用/拒绝）：迁移必须留在旧名，
        // 解析链路仍认旧名，核心不会被判成未安装。
        fs::create_dir_all(dir.join(crate::config::CORE_ASAR_FILENAME)).unwrap();

        rename_legacy_core_archives_in(&root).unwrap();

        assert!(dir.join(&legacy).is_file());
        assert_eq!(
            crate::config::core_archive_in(&dir),
            Some(dir.join(&legacy))
        );
        fs::remove_dir_all(root).ok();
    }

    // ------------------------------------------------------------------
    // 启动自愈：清理指向旧位置的 pnpm 元数据（老搬迁残留，issue #103）
    // ------------------------------------------------------------------

    #[test]
    fn heal_purges_stale_absolute_virtual_store_paths() {
        let home = temp_dir("heal-home");
        let node_modules = home.join("profiles/web/node_modules");
        // 模拟旧搬迁后的状态：`.modules.yaml` 记录的旧绝对路径已不存在
        // （指向已被搬迁删除的旧树；用 temp 下不存在的路径构造，
        //  保证在任何平台（Windows/Unix）都是绝对路径且磁盘上不存在）。
        let legacy_home = temp_dir("heal-legacy-home");
        let legacy_vsd = legacy_home.join("profiles/web/node_modules/.pnpm");
        write(
            &node_modules.join(".modules.yaml"),
            &format!(
                "lockfileVersion: '9.0'\nstoreDir: {}\nvirtualStoreDir: {}\n",
                legacy_home.join("pnpm/store/v10").display(),
                legacy_vsd.display()
            ),
        );
        // 真实虚拟商店目录在当前 home 下存在（物理链接有效，仅元数据失效）
        fs::create_dir_all(home.join("profiles/web/node_modules/.pnpm")).unwrap();

        heal_stale_pnpm_metadata(&home).unwrap();

        assert!(
            !node_modules.join(".modules.yaml").exists(),
            "stale pnpm metadata pointing at removed old DSH_HOME must be purged"
        );
    }

    #[test]
    fn heal_keeps_consistent_or_relative_modules_metadata() {
        let home = temp_dir("heal-keep");
        let node_modules = home.join("profiles/web/node_modules");
        fs::create_dir_all(&node_modules).unwrap();
        // 正常状态：virtualStoreDir 相对、storeDir 指向仍存在的 store → 保留
        let store = temp_dir("heal-keep-store");
        write(
            &node_modules.join(".modules.yaml"),
            &format!(
                "lockfileVersion: '9.0'\nstoreDir: {}\nvirtualStoreDir: node_modules/.pnpm\n",
                store.display()
            ),
        );

        heal_stale_pnpm_metadata(&home).unwrap();
        assert!(
            node_modules.join(".modules.yaml").is_file(),
            "valid modules metadata must be kept"
        );
    }

    #[test]
    fn heal_keeps_absolute_paths_living_under_current_home() {
        let home = temp_dir("heal-under-home");
        let node_modules = home.join("profiles/web/node_modules");
        let vsd = home.join("profiles/web/node_modules/.pnpm");
        fs::create_dir_all(&vsd).unwrap();
        write(
            &node_modules.join(".modules.yaml"),
            &format!("lockfileVersion: '9.0'\nvirtualStoreDir: {}\n", vsd.display()),
        );

        heal_stale_pnpm_metadata(&home).unwrap();
        assert!(
            node_modules.join(".modules.yaml").is_file(),
            "absolute path under current DSH_HOME is consistent, must be kept"
        );
    }

    #[test]
    fn heal_missing_profiles_dir_is_noop() {
        let home = temp_dir("heal-empty");
        heal_stale_pnpm_metadata(&home).unwrap();
        // 无 profiles 目录 → 无异常、不产生任何文件
        assert!(!home.join("profiles").exists());
    }

    // ------------------------------------------------------------------
    // 启动自愈：删除已移除的单插件快照目录（issue #1615）
    // ------------------------------------------------------------------

    #[test]
    fn removes_retired_plugin_snapshot_dir() {
        let home = temp_dir("snapshot-cleanup");
        let dir = home.join(".plugin-backups");
        write(&dir.join("dsh-market.tgz"), "snapshot");

        remove_plugin_snapshots(&home).unwrap();

        assert!(!dir.exists(), "retired plugin snapshot dir must be removed");
        // 幂等：目录已不存在时再跑一次不报错
        remove_plugin_snapshots(&home).unwrap();
    }

    #[test]
    fn heal_removes_shadowed_bundled_plugin_copies_only() {
        let root = temp_dir("shadowed-plugins");
        let modules = root.join("node_modules");
        write(
            &modules.join("dsh-taiwind/package.json"),
            r#"{"name":"dsh-taiwind","dsh":{"bundle":{"patch":"./cordis.patch.yml"}}}"#,
        );
        write(&modules.join("dsh-taiwind/index.js"), "export const current = true");
        write(
            &modules.join("dsh-unified-provider/package.json"),
            r#"{"name":"dsh-unified-provider"}"#,
        );
        write(
            &modules.join("dsh-unified-provider/node_modules/dsh-taiwind/package.json"),
            r#"{"name":"dsh-taiwind"}"#,
        );
        write(
            &modules.join("dsh-unified-provider/node_modules/dsh-taiwind/index.js"),
            "export const stale = true",
        );
        write(
            &modules.join("dsh-unified-provider/node_modules/local-helper/package.json"),
            r#"{"name":"local-helper"}"#,
        );
        write(
            &modules.join("dsh-unified-provider/node_modules/local-helper/index.js"),
            "export const keep = true",
        );

        assert_eq!(remove_shadowed_plugin_copies_in(&modules), 1);
        assert!(modules.join("dsh-taiwind/index.js").is_file());
        assert!(!modules.join("dsh-unified-provider/node_modules/dsh-taiwind").exists());
        assert!(modules.join("dsh-unified-provider/node_modules/local-helper/index.js").is_file());
        assert_eq!(remove_shadowed_plugin_copies_in(&modules), 0);
        fs::remove_dir_all(root).ok();
    }
}
