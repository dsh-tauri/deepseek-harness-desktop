//! 依赖映射表：`<AppData>[/dev]/dependencies.json`。
//!
//! 桌面端不再假设 node/pnpm/dsh 一定装在固定的 AppData 路径下，而是把每个依赖
//! 的**安装根**记在映射表里：
//!
//! - 路径 → 使用该根（可为任意绝对路径，或 `resources/...` 令牌，见
//!   [`super::manifest::resolve_location_from`]）；
//! - `null` → 由系统环境满足，桌面端不托管该依赖；
//! - 键缺失 → 尚未探测，按清单的 `managedRoot` 默认托管根解析。
//!
//! 入口相对路径由清单 `dependencies.<key>.entry` 决定，因此「装在哪」与「入口形状」
//! 各有一处真值。将来做本地捆绑版只需把清单（或映射表）指向 `resources/*`，路径解析
//! 逻辑无需改动。写入单点收口到 [`record`]，且内容不变时不落盘。
//!
//! 「整个依赖根装在哪」另有两处来源：用户自定义的依赖根（store 的 `dependencies_root`，
//! issue #1285，见 [`crate::service::deps_root`]）优先，其次才是
//! `<AppData>/dependencies`。两者都只决定**托管根的默认位置**，不覆盖单键映射。

use crate::AppHandle;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Runtime;

use super::manifest;

/// 映射表文件名（debug 构建与其它依赖同处 `<base>/dev/` 之下）
pub const MAPPING_FILE: &str = "dependencies.json";

/// `dependencies` 目录名（默认依赖根 = `<AppData>[/dev]/dependencies`）
pub const DEPS_DIR_NAME: &str = "dependencies";

/// 逻辑依赖键
pub const DEP_NODE: &str = "node";
pub const DEP_NPM: &str = "npm";
pub const DEP_PNPM: &str = "pnpm";
pub const DEP_DSH: &str = "dsh";
pub const DEP_GIT: &str = "git";
/// Local 生效时 `dsh` 映射写 `null`，这里独立保留已安装的托管根供回退 App 时复用。
pub const DEP_DSH_MANAGED: &str = "dsh_managed";

/// 读-改-写映射表的进程内互斥：多处（安装、检测、核心切换）都会写同一文件
static MAPPING_LOCK: Mutex<()> = Mutex::new(());

/// 映射表内容：键 → 安装根（`null` = 系统环境）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DependencyMapping(pub BTreeMap<String, Option<String>>);

impl DependencyMapping {
    /// 单键映射：`Some(None)` = 系统环境，`Some(Some(path))` = 指定根，`None` = 未记录
    pub fn get(&self, key: &str) -> Option<Option<PathBuf>> {
        self.0
            .get(key)
            .map(|value| value.as_ref().map(PathBuf::from))
    }

    /// 记录单键（`None` = 系统环境）
    pub fn set(&mut self, key: &str, value: Option<PathBuf>) {
        self.0.insert(
            key.to_string(),
            value.map(|path| path.to_string_lossy().into_owned()),
        );
    }
}

/// 映射表文件路径
pub fn mapping_path<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    super::runtime::get_base_dir(app).join(MAPPING_FILE)
}

/// 解析缓存：映射表在解析热路径上被反复读取（每个 `get_*_install_path`），按
/// 「路径 + mtime」命中即复用；写盘后由 [`write_mapping`] 直接刷新缓存。
static CACHE: Mutex<Option<(PathBuf, u64, DependencyMapping)>> = Mutex::new(None);

fn cached(path: &Path, stamp: u64) -> Option<DependencyMapping> {
    let guard = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    guard
        .as_ref()
        .filter(|(cached_path, cached_stamp, _)| cached_path == path && *cached_stamp == stamp)
        .map(|(_, _, mapping)| mapping.clone())
}

fn store_cache(path: &Path, stamp: u64, mapping: &DependencyMapping) {
    let mut guard = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    *guard = Some((path.to_path_buf(), stamp, mapping.clone()));
}

/// 读取映射表；缺失/损坏时返回空表（解析失败只告警，绝不阻断启动）
pub fn read_mapping<R: Runtime>(app: &AppHandle<R>) -> DependencyMapping {
    read_mapping_cached(&mapping_path(app))
}

fn read_mapping_cached(path: &Path) -> DependencyMapping {
    let stamp = super::file_stamp(path);
    if let Some(mapping) = cached(path, stamp) {
        return mapping;
    }
    let mapping = read_mapping_at(path);
    store_cache(path, stamp, &mapping);
    mapping
}

pub(crate) fn read_mapping_at(path: &Path) -> DependencyMapping {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return DependencyMapping::default();
    };
    match serde_json::from_str(&raw) {
        Ok(mapping) => mapping,
        Err(error) => {
            log::warn!(
                "DEPENDENCY_MAPPING_INVALID: {}: {error}; falling back to manifest defaults",
                path.display()
            );
            DependencyMapping::default()
        }
    }
}

/// 落盘（原子替换：同目录临时文件 + rename）。内容未变化时不写盘。
pub fn write_mapping<R: Runtime>(
    app: &AppHandle<R>,
    mapping: &DependencyMapping,
) -> Result<(), String> {
    let path = mapping_path(app);
    let body = serde_json::to_string_pretty(mapping).map_err(|error| error.to_string())?;
    if std::fs::read_to_string(&path).is_ok_and(|current| current == body) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("DEPENDENCY_MAPPING_WRITE_FAILED: {error}"))?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, &body)
        .map_err(|error| format!("DEPENDENCY_MAPPING_WRITE_FAILED: {error}"))?;
    std::fs::rename(&temp, &path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("DEPENDENCY_MAPPING_WRITE_FAILED: {error}")
    })?;
    // 同一秒内的写入可能不改变 mtime 粒度，这里显式刷新缓存而不是依赖文件时间。
    store_cache(&path, super::file_stamp(&path), mapping);
    Ok(())
}

/// 把落在 `from` 之下的映射值整体搬到 `to` 之下（依赖根迁移用）。
///
/// 迁移会把旧根改名，留在映射表里的旧路径随即失效，`active_root_from` 的存在性检查
/// 会把它回落到清单默认根——用户选的核心就悄悄换了。这里按相对位置重写绝对路径，
/// 返回被改动的键，供失败时恢复。
fn relocate_in(
    mapping: &DependencyMapping,
    from: &Path,
    to: &Path,
) -> (DependencyMapping, Vec<String>) {
    let mut next = mapping.clone();
    let mut changed = Vec::new();
    for (key, value) in &mapping.0 {
        let Some(raw) = value else { continue };
        let Ok(rest) = Path::new(raw).strip_prefix(from) else {
            continue;
        };
        next.set(key, Some(to.join(rest)));
        changed.push(key.clone());
    }
    (next, changed)
}

pub fn relocate_mapping<R: Runtime>(
    app: &AppHandle<R>,
    from: &Path,
    to: &Path,
) -> Result<Vec<String>, String> {
    let _guard = MAPPING_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let (next, changed) = relocate_in(&read_mapping(app), from, to);
    if changed.is_empty() {
        return Ok(changed);
    }
    write_mapping(app, &next)?;
    Ok(changed)
}

/// 恢复 [`relocate_mapping`] 之前的映射值（迁移失败回滚用）。
pub fn restore_mapping<R: Runtime>(
    app: &AppHandle<R>,
    entries: &[(String, Option<PathBuf>)],
) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    let _guard = MAPPING_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut next = read_mapping(app);
    for (key, value) in entries {
        next.set(key, value.clone());
    }
    write_mapping(app, &next)
}

/// 写入单个依赖的安装根并返回错误，供调用方把活动根切换与映射落盘作为一次提交。
pub fn try_record<R: Runtime>(
    app: &AppHandle<R>,
    key: &str,
    value: Option<PathBuf>,
) -> Result<(), String> {
    let _guard = MAPPING_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = read_mapping(app);
    let mut next = current.clone();
    next.set(key, value);
    if next.0 == current.0 {
        return Ok(());
    }
    write_mapping(app, &next)?;
    log::info!(
        "dependency mapping updated: {key} = {}",
        next.0
            .get(key)
            .and_then(|value| value.clone())
            .unwrap_or_else(|| "<system>".to_string())
    );
    Ok(())
}

/// 记录单个依赖的安装根（`None` = 系统环境）。
///
/// 写入失败只告警——解析链路在下次启动时按清单默认根兜底，
/// 不该因为一次落盘失败阻断安装/启动。需要感知失败的活动核心切换使用 [`try_record`]。
pub fn record<R: Runtime>(app: &AppHandle<R>, key: &str, value: Option<PathBuf>) {
    if let Err(error) = try_record(app, key, value) {
        log::warn!("DEPENDENCY_MAPPING_RECORD_FAILED: {key}: {error}");
    }
}

/// 记录 dsh 由系统（本地）核心满足，同时保留可用的托管核心根供本地核心失效后回退。
pub fn record_dsh_system<R: Runtime>(app: &AppHandle<R>) {
    let managed = active_root(app, DEP_DSH);
    let has_managed_entry = super::core_entry_exists(&binary_path_at(app, &managed, DEP_DSH));
    let _guard = MAPPING_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = read_mapping(app);
    let mut next = current.clone();
    next.set(DEP_DSH, None);
    if has_managed_entry {
        next.set(DEP_DSH_MANAGED, Some(managed));
    }
    if next.0 == current.0 {
        return;
    }
    if let Err(error) = write_mapping(app, &next) {
        log::warn!("DEPENDENCY_MAPPING_RECORD_FAILED: {DEP_DSH}: {error}");
    }
}

/// 移除不再使用的依赖映射键（例如已废弃的独立 Node 运行时）。
pub fn remove<R: Runtime>(app: &AppHandle<R>, key: &str) {
    let _guard = MAPPING_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let current = read_mapping(app);
    if !current.0.contains_key(key) {
        return;
    }
    let mut next = current;
    next.0.remove(key);
    if let Err(error) = write_mapping(app, &next) {
        log::warn!("DEPENDENCY_MAPPING_REMOVE_FAILED: {key}: {error}");
    }
}

/// 依赖根（`dependencies` 的父级，issue #1285）：用户自定义的绝对路径优先，否则
/// `<AppData>[/dev]`。
///
/// 这是「整个依赖根装在哪」的唯一真值：默认托管根 `dependencies/<key>`、核心槽位
/// `dependencies/<tag>` 与迁移时的搬家用它拼，任何写死 `get_base_dir().join("dependencies")`
/// 的地方都会在用户搬过依赖根之后指向一个空目录。
pub fn deps_root<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    let base = super::runtime::get_base_dir(app);
    let recorded = super::setting::get_store_dat_setting(app).dependencies_root;
    deps_root_from(&base, recorded.as_deref())
}

/// [`deps_root`] 的纯函数版本（单测与解析链路共用）。
pub(crate) fn deps_root_from(base: &Path, recorded: Option<&str>) -> PathBuf {
    recorded
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| base.join(DEPS_DIR_NAME))
}

/// npm 渠道安装的核心目录根：与 asar 核心的 `dependencies` 并列存放，互不覆盖。
pub fn npm_deps_root<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    npm_deps_root_from(&deps_root(app))
}

pub(crate) fn npm_deps_root_from(deps: &Path) -> PathBuf {
    let name = deps
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(DEPS_DIR_NAME);
    deps.with_file_name(format!("{name}.npm"))
}

/// 未自定义时依赖根所在的位置（面板展示「默认在哪里」）。
pub fn default_deps_root<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    super::runtime::get_base_dir(app).join(DEPS_DIR_NAME)
}

/// 清单声明的默认托管根（映射未记录或为系统时使用）
pub fn managed_root<R: Runtime>(app: &AppHandle<R>, key: &str) -> PathBuf {
    let base = super::runtime::get_base_dir(app);
    let deps = deps_root(app);
    let resources = manifest::resource_root(app);
    manifest::with_manifest(app, |manifest| {
        managed_root_from(&base, &deps, resources.as_deref(), Some(manifest), key)
    })
    .unwrap_or_else(|| managed_root_from(&base, &deps, resources.as_deref(), None, key))
}

pub(crate) fn managed_root_from(
    base: &Path,
    deps: &Path,
    resources: Option<&Path>,
    manifest: Option<&manifest::Manifest>,
    key: &str,
) -> PathBuf {
    match manifest
        .and_then(|manifest| manifest.dependencies.get(key))
        .and_then(|spec| spec.managed_root.as_deref())
    {
        // 清单的 `$AppData/dependencies/<key>` 以 AppData 为基准书写：用户把依赖根
        // 搬到别处后必须整体换成新的父级，否则 `managedRoot` 会把安装写回系统盘。
        Some(raw) => relocate_managed_root(
            &manifest::resolve_location_from(base, resources, raw),
            base,
            deps,
        ),
        None => relocate_managed_root(&base.join(default_managed_root(key)), base, deps),
    }
}

/// 把按清单解析出的托管根换到当前依赖根之下。
///
/// 清单写的是 `$AppData/dependencies/dsh`（相对 AppData 的默认布局），只有落在
/// **默认**依赖根之内的托管根才跟着搬；`$Resources/dsh` 这类随包路径与用户手工写过
/// 的其它位置保持原样。
fn relocate_managed_root(resolved: &Path, base: &Path, deps: &Path) -> PathBuf {
    let default_root = base.join(DEPS_DIR_NAME);
    let Ok(rest) = dunce::simplified(resolved).strip_prefix(dunce::simplified(&default_root)) else {
        return resolved.to_path_buf();
    };
    if rest.as_os_str().is_empty() {
        return deps.to_path_buf();
    }
    deps.join(rest)
}

/// 当前生效的依赖根：映射指定的根优先，否则回落清单默认托管根
///
/// 映射表里的值同样按 [`manifest::resolve_location_from`] 解析：绝对路径原样使用（任意
/// 位置），`$AppData/...` / `$Resources/...` 指向数据目录 / 安装包资源根。因此本地
/// 捆绑 / 切换内核只需在映射表里写 `"dsh": "$Resources/dsh"` 或任意绝对路径，不必
/// 改动清单或重装。
///
/// 清单把 `dependencies.<key>.overridable` 声明为 false 时，映射表记录的位置一律
/// 被忽略（本地捆绑版内核固定随包，不允许被运行时改写）。
///
/// 记录的位置**已不存在**时同样按「未记录」处理：离线包（随包资源）升级、用户手工
/// 删除下载的核心目录都会留下悬空记录，继续采信会让就绪判定把可用资源判成缺失，
/// 进而转去联网下载。此时回落到清单托管根——普通安装的托管根与记录值本就同路，
/// 悬空回落不影响既有行为。
pub fn active_root<R: Runtime>(app: &AppHandle<R>, key: &str) -> PathBuf {
    let base = super::runtime::get_base_dir(app);
    let deps = deps_root(app);
    let resources = manifest::resource_root(app);
    let mapping = read_mapping(app);
    let (overridable, mapped) = manifest::with_manifest(app, |manifest| {
        (
            is_overridable(Some(manifest), key),
            mapped_root_from(
                &base,
                resources.as_deref(),
                Some(manifest),
                &mapping,
                key,
            ),
        )
    })
    .unwrap_or_else(|| {
        (
            true,
            mapped_root_from(&base, resources.as_deref(), None, &mapping, key),
        )
    });
    if let Some(root) = mapped {
        return root;
    }
    if key == DEP_DSH
        && overridable
        && let Some(slot) = recorded_dsh_slot(app, &deps)
    {
        return slot;
    }
    manifest::with_manifest(app, |manifest| {
        managed_root_from(&base, &deps, resources.as_deref(), Some(manifest), key)
    })
    .unwrap_or_else(|| managed_root_from(&base, &deps, resources.as_deref(), None, key))
}

pub(crate) fn active_root_from(
    base: &Path,
    deps: &Path,
    resources: Option<&Path>,
    manifest: Option<&manifest::Manifest>,
    mapping: &DependencyMapping,
    key: &str,
) -> PathBuf {
    mapped_root_from(base, resources, manifest, mapping, key)
        .unwrap_or_else(|| managed_root_from(base, deps, resources, manifest, key))
}

fn is_overridable(manifest: Option<&manifest::Manifest>, key: &str) -> bool {
    manifest
        .and_then(|manifest| manifest.dependencies.get(key))
        .is_none_or(|spec| spec.overridable)
}

fn mapped_root_from(
    base: &Path,
    resources: Option<&Path>,
    manifest: Option<&manifest::Manifest>,
    mapping: &DependencyMapping,
    key: &str,
) -> Option<PathBuf> {
    if !is_overridable(manifest, key) {
        return None;
    }
    if let Some(Some(recorded)) = mapping.get(key) {
        let resolved =
            manifest::resolve_location_from(base, resources, &recorded.to_string_lossy());
        if resolved.exists() {
            return Some(resolved);
        }
    }
    if key == DEP_DSH
        && let Some(Some(recorded)) = mapping.get(DEP_DSH_MANAGED)
    {
        let resolved =
            manifest::resolve_location_from(base, resources, &recorded.to_string_lossy());
        let entry = entry_relative_from(manifest, key);
        if resolved.exists()
            && super::core_entry_exists(&binary_path_in(&resolved, &entry, key))
            && preserved_root_supported(manifest, &resolved)
        {
            return Some(resolved);
        }
    }
    None
}

fn preserved_root_supported(manifest: Option<&manifest::Manifest>, root: &Path) -> bool {
    let version = super::dsh_version_at(&super::manifest_in(root))
        .and_then(|value| super::setting::normalize_core_version(&value));
    let baseline = manifest
        .map(|manifest| manifest.engines.dsh.minimum.trim())
        .filter(|minimum| !minimum.is_empty());
    crate::service::core::core_supports_bundled_plugins(
        version.as_deref().unwrap_or_default(),
        baseline,
    )
}

fn recorded_dsh_slot<R: Runtime>(app: &AppHandle<R>, deps: &Path) -> Option<PathBuf> {
    let setting = super::setting::get_store_dat_setting(app);
    let baseline = manifest::minimum_dsh_version(app);
    if setting.core_asar {
        let tag = setting.dsh_pkg_tag.as_deref()?;
        crate::service::fs_guard::validate_id(tag).ok()?;
        let slot = deps.join(tag);
        let version = super::dsh_version_at(&super::manifest_in(&slot))
            .and_then(|value| super::setting::normalize_core_version(&value))
            .or_else(|| super::setting::normalize_core_version(tag));
        let supported = crate::service::core::core_supports_bundled_plugins(
            version.as_deref().unwrap_or_default(),
            baseline.as_deref(),
        );
        return (super::core_archive_in(&slot).is_some()
            && super::core_entry_exists(&binary_path_at(app, &slot, DEP_DSH))
            && supported)
            .then_some(slot);
    }
    let version = setting
        .dsh_core_version
        .as_deref()
        .and_then(super::setting::normalize_core_version)?;
    let slot = npm_deps_root_from(deps).join(&version);
    let manifest_version = super::dsh_version_at(&super::manifest_in(&slot))
        .and_then(|value| super::setting::normalize_core_version(&value));
    let supported =
        crate::service::core::core_supports_bundled_plugins(&version, baseline.as_deref());
    (manifest_version.as_deref() == Some(version.as_str())
        && super::core_archive_in(&slot).is_none()
        && super::core_entry_exists(&binary_path_at(app, &slot, DEP_DSH))
        && supported)
        .then_some(slot)
}

/// 随包资源构建的随包核心根（`$Resources/dsh`）；非随包构建为 None。
///
/// 这类安装的运行时全部随安装包分发（见 `.github/actions/prepare-bundle-resources`），
/// 运行期下载在离线机器上必然失败：启动就绪判定据此放宽「补不上的依赖」，核心面板据此
/// 把随包内核作为「本地」项置顶。
///
/// 判定按**清单托管根**而不是当前生效根：随包核心始终是安装目录里那一份，与该依赖
/// 当前是否被映射到别处的槽位无关。
pub fn bundled_core_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    let root = manifest::resource_root(app)?;
    let managed = managed_root(app, DEP_DSH);
    // 资源根自身不算：只有把核心托管到 `$Resources/<name>` 才是随包构建。
    (managed != root && managed.starts_with(&root)).then_some(managed)
}

/// 入口相对路径（相对依赖根）：清单 `dependencies.<key>.entry`，未声明时用内置默认
pub fn entry_relative<R: Runtime>(app: &AppHandle<R>, key: &str) -> PathBuf {
    manifest::with_manifest(app, |manifest| entry_relative_from(Some(manifest), key))
        .unwrap_or_else(|| entry_relative_from(None, key))
}

pub(crate) fn entry_relative_from(manifest: Option<&manifest::Manifest>, key: &str) -> PathBuf {
    let declared = manifest
        .and_then(|manifest| manifest.dependencies.get(key))
        .and_then(|spec| spec.entry.resolve());
    split_entry(declared.unwrap_or_else(|| default_entry(key)))
}

pub fn binary_path<R: Runtime>(app: &AppHandle<R>, key: &str) -> PathBuf {
    binary_path_at(app, &active_root(app, key), key)
}

/// 指定依赖根下的入口：dsh 的入口形状由**磁盘**决定——托管根里有核心归档就进归档，
/// 否则按普通目录核心解析。设置（core_asar）只决定下载哪种资产，切换中途或设置与磁盘
/// 不一致时仍应启动得了盘上那份。
pub fn binary_path_at<R: Runtime>(app: &AppHandle<R>, root: &Path, key: &str) -> PathBuf {
    binary_path_in(root, &entry_relative(app, key), key)
}

fn binary_path_in(root: &Path, entry: &Path, key: &str) -> PathBuf {
    if key == DEP_DSH
        && let Some(archive) = super::runtime::core_archive_in(root)
    {
        return archive.join(entry);
    }
    root.join(entry)
}

/// 入口路径 → 相对路径（统一分隔符；`/` 与 `\` 都接受）
fn split_entry(raw: &str) -> PathBuf {
    raw.split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect()
}

fn default_managed_root(key: &str) -> &'static str {
    match key {
        DEP_NODE => "dependencies/node",
        DEP_NPM => "dependencies/npm",
        DEP_PNPM => "dependencies/pnpm",
        DEP_DSH => "dependencies/dsh",
        DEP_GIT => "dependencies/git",
        _ => "dependencies",
    }
}

fn default_entry(key: &str) -> &'static str {
    match key {
        DEP_NODE => {
            if cfg!(windows) {
                "node.exe"
            } else {
                "bin/node"
            }
        }
        DEP_NPM => "bin/npm-cli.js",
        DEP_PNPM => "bin/pnpm.cjs",
        DEP_DSH => "node_modules/@deepseek-ai/dsh/lib/bin.js",
        DEP_GIT => {
            if cfg!(windows) {
                "cmd/git.exe"
            } else {
                "bin/git"
            }
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dsh-deps-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    fn write_core_archive(root: &Path, version: &str) {
        let package =
            format!(r#"{{"name":"@deepseek-ai/dsh","version":"{version}"}}"#).into_bytes();
        let json = serde_json::to_vec(&serde_json::json!({"files": {
            "package.json": {"size": package.len(), "offset": "0"},
            "node_modules": {"files": {"@deepseek-ai": {"files": {"dsh": {"files": {
                "package.json": {"size": package.len(), "offset": "0"},
                "lib": {"files": {"bin.js": {"size": 1, "offset": package.len().to_string()}}}
            }}}}}}
        }}))
        .unwrap();
        let payload = 4 + json.len() + (4 - json.len() % 4) % 4;
        let header = payload + 4;
        let mut bytes = Vec::new();
        for word in [4u32, header as u32, payload as u32, json.len() as u32] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&json);
        bytes.resize(8 + header, 0);
        bytes.extend_from_slice(&package);
        bytes.push(b'1');
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(
            root.join(super::super::runtime::dsh_core_asar_filename()),
            bytes,
        )
        .unwrap();
    }

    fn raised_baseline() -> String {
        let floor = manifest::minimum_dsh_version_bundled().unwrap();
        let parsed = semver::Version::parse(&floor).unwrap();
        format!("{}.{}.{}", parsed.major, parsed.minor, parsed.patch + 1)
    }

    #[test]
    fn mapping_round_trips_system_and_path_roots() {
        let dir = temp_path("mapping");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(MAPPING_FILE);

        let mut mapping = DependencyMapping::default();
        mapping.set(DEP_DSH, Some(PathBuf::from("C:/app/dependencies/dsh")));
        mapping.set(DEP_PNPM, None);
        std::fs::write(&file, serde_json::to_string_pretty(&mapping).unwrap()).unwrap();

        let read = read_mapping_at(&file);
        assert_eq!(
            read.get(DEP_DSH),
            Some(Some(PathBuf::from("C:/app/dependencies/dsh")))
        );
        assert_eq!(read.get(DEP_PNPM), Some(None));
        assert!(read.get(DEP_DSH).is_some_and(|value| value.is_some()));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_mapping_falls_back_to_empty_table() {
        let dir = temp_path("invalid");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(MAPPING_FILE);
        std::fs::write(&file, "{ not json").unwrap();
        assert!(read_mapping_at(&file).0.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn root_resolution_preserves_mapping_and_manifest_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("data");
        let resources = dir.path().join("resources");
        std::fs::create_dir_all(resources.join("mapped")).unwrap();
        let mut manifest = manifest::parse(
            r#"{"dependencies":{"dsh":{"managedRoot":"$AppData/default-core","overridable":true,"entry":"lib\\bin.js"}}}"#,
        )
        .unwrap();
        let mut mapping = DependencyMapping::default();
        // 依赖根固定为 AppData 默认布局：本用例验的是映射/清单的优先级，
        // 自定义依赖根另有 relocate 用例。
        let deps = deps_root_from(&base, None);
        let resolve = |manifest: Option<&manifest::Manifest>, mapping: &DependencyMapping| {
            active_root_from(&base, &deps, Some(&resources), manifest, mapping, DEP_DSH)
        };
        assert_eq!(
            resolve(Some(&manifest), &mapping),
            base.join("default-core")
        );
        mapping.set(DEP_DSH, None);
        assert_eq!(
            resolve(Some(&manifest), &mapping),
            base.join("default-core")
        );
        mapping.set(DEP_DSH, Some("$Resources/missing".into()));
        assert_eq!(
            resolve(Some(&manifest), &mapping),
            base.join("default-core")
        );
        mapping.set(DEP_DSH, Some("$Resources/mapped".into()));
        assert_eq!(resolve(Some(&manifest), &mapping), resources.join("mapped"));
        manifest.dependencies.get_mut(DEP_DSH).unwrap().overridable = false;
        assert_eq!(
            resolve(Some(&manifest), &mapping),
            base.join("default-core")
        );
        assert_eq!(resolve(None, &mapping), resources.join("mapped"));
        mapping.set(DEP_DSH, Some("$AppData/missing".into()));
        assert_eq!(resolve(None, &mapping), base.join("dependencies/dsh"));
        assert_eq!(
            managed_root_from(&base, &deps, None, Some(&manifest), DEP_DSH),
            base.join("default-core")
        );
        assert_eq!(
            entry_relative_from(Some(&manifest), DEP_DSH),
            PathBuf::from("lib").join("bin.js")
        );
        assert_eq!(
            entry_relative_from(None, DEP_PNPM),
            PathBuf::from("bin").join("pnpm.cjs")
        );
    }

    #[test]
    fn preserved_dsh_root_is_used_when_mapping_is_system_or_missing() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("data");
        let deps = deps_root_from(&base, None);
        let default = deps.join("dsh");
        let preserved = deps.join("dsh-preserved");
        let floor = manifest::minimum_dsh_version_bundled().unwrap();
        write_core_archive(&preserved, &floor);
        let mut mapping = DependencyMapping::default();
        mapping.set(DEP_DSH, None);
        mapping.set(DEP_DSH_MANAGED, Some(preserved.clone()));
        assert_eq!(
            active_root_from(&base, &deps, None, None, &mapping, DEP_DSH),
            preserved
        );
        let explicit = deps.join("explicit");
        std::fs::create_dir_all(&explicit).unwrap();
        mapping.set(DEP_DSH, Some(explicit.clone()));
        assert_eq!(
            active_root_from(&base, &deps, None, None, &mapping, DEP_DSH),
            explicit
        );
        let mut invalid = DependencyMapping::default();
        invalid.set(DEP_DSH_MANAGED, Some(deps.join("missing")));
        assert_eq!(
            active_root_from(&base, &deps, None, None, &invalid, DEP_DSH),
            default
        );
        let empty = deps.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        invalid.set(DEP_DSH_MANAGED, Some(empty));
        assert_eq!(
            active_root_from(&base, &deps, None, None, &invalid, DEP_DSH),
            default
        );
        let manifest =
            manifest::parse(r#"{"dependencies":{"dsh":{"overridable":false}}}"#).unwrap();
        mapping.set(DEP_DSH, None);
        assert_eq!(
            active_root_from(&base, &deps, None, Some(&manifest), &mapping, DEP_DSH),
            default
        );
    }

    #[test]
    fn incompatible_preserved_dsh_root_falls_back_to_bundled_core() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("data");
        let deps = deps_root_from(&base, None);
        let resources = dir.path().join("resources");
        let bundled = resources.join("dsh");
        let floor = manifest::minimum_dsh_version_bundled().unwrap();
        let baseline = raised_baseline();
        let manifest = manifest::parse(&format!(
            r#"{{"engines":{{"dsh":{{"minimum":"{baseline}"}}}}, "dependencies":{{"dsh":{{"managedRoot":"$Resources/dsh","overridable":true}}}}}}"#
        ))
        .unwrap();
        write_core_archive(&bundled, &baseline);
        let preserved = deps.join("dsh-preserved");
        write_core_archive(&preserved, &floor);
        let mut mapping = DependencyMapping::default();
        mapping.set(DEP_DSH, None);
        mapping.set(DEP_DSH_MANAGED, Some(preserved.clone()));
        assert_eq!(
            active_root_from(
                &base,
                &deps,
                Some(&resources),
                Some(&manifest),
                &mapping,
                DEP_DSH
            ),
            bundled
        );

        write_core_archive(&preserved, &baseline);
        assert_eq!(
            active_root_from(
                &base,
                &deps,
                Some(&resources),
                Some(&manifest),
                &mapping,
                DEP_DSH
            ),
            preserved
        );

        let unversioned = deps.join("dsh-unversioned");
        let package = unversioned.join("node_modules/@deepseek-ai/dsh");
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(package.join("lib/bin.js"), "managed").unwrap();
        mapping.set(DEP_DSH_MANAGED, Some(unversioned));
        assert_eq!(
            active_root_from(
                &base,
                &deps,
                Some(&resources),
                Some(&manifest),
                &mapping,
                DEP_DSH
            ),
            bundled
        );
    }

    #[test]
    fn custom_deps_root_relocates_the_default_managed_roots() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("data");
        let custom = dir.path().join("other-disk/dependencies");
        let resources = dir.path().join("resources");
        std::fs::create_dir_all(resources.join("dsh")).unwrap();
        let manifest = manifest::parse(
            r#"{"dependencies":{
                "dsh":{"managedRoot":"$AppData/dependencies/dsh","overridable":true,"entry":"lib\\bin.js"},
                "git":{"managedRoot":"$Resources/dsh","overridable":true,"entry":"cmd/git.exe"}
            }}"#,
        )
        .unwrap();
        let deps = deps_root_from(&base, Some(&custom.to_string_lossy()));

        // 清单里按 AppData 书写的托管根整体挪到自定义依赖根之下……
        assert_eq!(
            managed_root_from(&base, &deps, None, Some(&manifest), DEP_DSH),
            custom.join("dsh")
        );
        // ……随包资源路径与依赖根无关，保持原样
        assert_eq!(
            managed_root_from(&base, &deps, Some(&resources), Some(&manifest), DEP_GIT),
            resources.join("dsh")
        );
        // 清单没有 managedRoot 时同样落在自定义依赖根里
        assert_eq!(
            managed_root_from(&base, &deps, None, None, DEP_PNPM),
            custom.join("pnpm")
        );
        // 未自定义时行为与迁移前逐字一致
        let default = deps_root_from(&base, None);
        assert_eq!(default, base.join(DEPS_DIR_NAME));
        assert_eq!(
            managed_root_from(&base, &default, None, Some(&manifest), DEP_DSH),
            base.join("dependencies/dsh")
        );
    }

    #[test]
    fn deps_root_ignores_a_relative_or_empty_record() {
        let base = Path::new("/appdata");
        assert_eq!(deps_root_from(base, None), base.join(DEPS_DIR_NAME));
        assert_eq!(deps_root_from(base, Some("")), base.join(DEPS_DIR_NAME));
        assert_eq!(deps_root_from(base, Some("   ")), base.join(DEPS_DIR_NAME));
        assert_eq!(
            deps_root_from(base, Some("relative/deps")),
            base.join(DEPS_DIR_NAME)
        );
        let absolute = if cfg!(windows) {
            "D:/DSH/dependencies"
        } else {
            "/mnt/dsh/dependencies"
        };
        assert_eq!(
            deps_root_from(base, Some(absolute)),
            Path::new(absolute).to_path_buf()
        );
        // 空白记录已被 normalize_dependencies_root 清成 None；这里再兜一次首尾空白
        assert_eq!(
            deps_root_from(base, Some("  D:/DSH/dependencies  ")),
            base.join(DEPS_DIR_NAME)
        );
    }

    #[test]
    fn dsh_entry_follows_the_artifact_on_disk() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("dsh");
        std::fs::create_dir_all(&dir).unwrap();
        let entry = Path::new("node_modules/@deepseek-ai/dsh/lib/bin.js");
        assert_eq!(binary_path_in(&dir, entry, DEP_DSH), dir.join(entry));

        let archive = dir.join(super::super::runtime::dsh_core_asar_filename());
        std::fs::write(&archive, b"asar").unwrap();
        assert_eq!(binary_path_in(&dir, entry, DEP_DSH), archive.join(entry));
        assert_eq!(binary_path_in(&dir, entry, DEP_PNPM), dir.join(entry));
    }

    #[test]
    fn relocate_rewrites_only_the_entries_under_the_old_root() {
        let mut mapping = DependencyMapping::default();
        mapping.set(DEP_DSH, Some(PathBuf::from("/data/dependencies/dsh")));
        mapping.set(DEP_PNPM, Some(PathBuf::from("/opt/pnpm")));
        mapping.set("system", None);
        let (next, changed) = relocate_in(&mapping, Path::new("/data/dependencies"), Path::new("/big/deps"));
        assert_eq!(changed, vec![DEP_DSH.to_string()]);
        assert_eq!(next.get(DEP_DSH), Some(Some(PathBuf::from("/big/deps/dsh"))));
        assert_eq!(next.get(DEP_PNPM), Some(Some(PathBuf::from("/opt/pnpm"))));
        assert_eq!(next.get("system"), Some(None));
    }

    #[test]
    fn relocate_leaves_the_mapping_alone_when_nothing_is_under_the_old_root() {
        let mut mapping = DependencyMapping::default();
        mapping.set(DEP_DSH, Some(PathBuf::from("/opt/dsh")));
        let (next, changed) = relocate_in(&mapping, Path::new("/data/dependencies"), Path::new("/big/deps"));
        assert!(changed.is_empty());
        assert_eq!(next.0, mapping.0);
    }

    #[test]
    fn entry_split_accepts_both_separators() {
        assert_eq!(
            split_entry("bin/pnpm.cjs"),
            PathBuf::from("bin").join("pnpm.cjs")
        );
        assert_eq!(
            split_entry(r"node_modules\@deepseek-ai\dsh\lib\bin.js"),
            PathBuf::from("node_modules")
                .join("@deepseek-ai")
                .join("dsh")
                .join("lib")
                .join("bin.js")
        );
        assert_eq!(split_entry("node.exe"), PathBuf::from("node.exe"));
    }

    #[test]
    fn default_roots_and_entries_match_the_manifest_spec() {
        assert_eq!(default_managed_root(DEP_NODE), "dependencies/node");
        assert_eq!(
            default_entry(DEP_NODE),
            if cfg!(windows) { "node.exe" } else { "bin/node" }
        );
        assert_eq!(default_managed_root(DEP_NPM), "dependencies/npm");
        assert_eq!(default_entry(DEP_NPM), "bin/npm-cli.js");
        assert_eq!(default_managed_root(DEP_PNPM), "dependencies/pnpm");
        assert_eq!(default_managed_root(DEP_DSH), "dependencies/dsh");
        assert_eq!(default_entry(DEP_PNPM), "bin/pnpm.cjs");
        assert_eq!(
            default_entry(DEP_DSH),
            "node_modules/@deepseek-ai/dsh/lib/bin.js"
        );
        assert_eq!(
            default_entry(DEP_GIT),
            if cfg!(windows) {
                "cmd/git.exe"
            } else {
                "bin/git"
            }
        );
    }

    #[test]
    fn npm_deps_root_sits_beside_the_asar_dependencies_root() {
        assert_eq!(
            super::npm_deps_root_from(Path::new("/data/dsh/dependencies")),
            Path::new("/data/dsh/dependencies.npm")
        );
        assert_eq!(
            super::npm_deps_root_from(Path::new("/data/dsh/custom")),
            Path::new("/data/dsh/custom.npm")
        );
    }

}
