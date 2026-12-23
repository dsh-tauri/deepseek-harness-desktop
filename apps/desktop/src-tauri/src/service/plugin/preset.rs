//! 插件清单：读取随安装包分发的 `resources/manifest.jsonc` 的 `plugins` 节
//! （`preset` 社区预设、`built-in` 内置插件、`depercated` 弃用名单分开维护）；
//! 运行时合并为统一结构供安装、展示与自愈逻辑使用。
//! 清单缺失/损坏时报错并回落为空清单，不阻断启动。

use crate::AppHandle;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::Manager;

use crate::config;
use crate::config::manifest::{Manifest, PluginDescription, PluginEntry, PluginVersion};

/// 插件静态信息，对应清单中的条目
#[derive(Debug, Clone)]
pub struct PreinstallPluginInfo {
    /// 前端主键 / 仓库跳转查找键
    pub id: String,
    /// 传给 `dsh plugin add` 的依赖形式（npm 包名或 git 依赖形式）
    pub spec: String,
    /// 版本区间声明：字符串形式或（插件版本区间 ↔ 核心版本区间）配对矩阵
    pub version: Option<PluginVersion>,
    /// 内置插件：条目来自发布清单，或 debug 下仓库根 `packages/*` 中带有
    /// 有效 `dsh` 对象的 workspace 包。内置插件固定从本地捆绑目录安装，启动时
    /// 强制核对「已安装 + 路径指向当前捆绑目录」，因此不出现在首次引导清单里。
    pub internal: bool,
    /// 安装进 profile 后实际出现在 `dependencies`/`bundles` 里的包名。
    /// 默认与 `id` 相同；scoped 包或 id 与包名不同时显式指定。
    pub package: Option<String>,
    pub name: String,
    pub description: PluginDescription,
    pub repo_url: String,
    /// 绿色「推荐」chip，默认勾选
    pub recommended: bool,
    /// 黄色「修复」chip，默认勾选（Windows 极简模式修复项）
    pub fix: bool,
    /// 预设新增标记
    pub new: bool,
    /// 无 chip 但默认勾选（不标「推荐」，首次引导仍直接勾上）
    pub default_checked: bool,
    /// 显式声明首次引导不默认勾选：仍可标「推荐」chip，但不预选（如 dsh-im）
    pub default_unchecked: bool,
    /// 仅 Windows 平台列出
    pub win_only: bool,
}

impl PreinstallPluginInfo {
    /// 当前核心是否已超出该预设声明的全部核心版本区间。
    ///
    /// 任一侧版本缺失或无法解析时按兼容处理：清单字段是发布侧提示，解析失败
    /// 不应把插件在界面上误标为「不支持当前核心」。
    pub(crate) fn unsupported_on(&self, core_version: Option<&str>) -> bool {
        self.version
            .as_ref()
            .is_some_and(|version| version.unsupported_on(core_version))
    }
}

/// 清单条目 → 统一插件信息：`checked` 是唯一真值，按前端预选语义派生出
/// 「默认勾选」与「显式不预选」两个标记。
fn plugin_info(entry: PluginEntry, internal: bool) -> PreinstallPluginInfo {
    let checked = entry.checked;
    PreinstallPluginInfo {
        id: entry.id,
        spec: entry.spec,
        version: entry.version,
        internal,
        package: entry.package,
        name: entry.name,
        description: entry.description,
        repo_url: entry.repo,
        recommended: entry.recommended,
        fix: entry.fix,
        new: entry.new,
        default_checked: checked && !entry.recommended,
        default_unchecked: !checked,
        win_only: entry.win_only,
    }
}

/// debug workspace 插件 package.json 中用于生成内置元数据的字段。
#[cfg(debug_assertions)]
#[derive(Clone, Deserialize, Default)]
struct DevPluginPackageJson {
    #[serde(default)]
    name: Option<String>,
    /// `private: true` 的包（bundler、工具包与演示占位插件）不参与内置插件发现
    #[serde(default)]
    private: bool,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    repository: Option<serde_json::Value>,
    #[serde(default)]
    dsh: Option<serde_json::Value>,
}

#[cfg(debug_assertions)]
struct DevPluginCandidate {
    info: PreinstallPluginInfo,
    directory: PathBuf,
}

#[cfg(debug_assertions)]
pub(super) fn dev_plugins_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("packages")
}

#[cfg(debug_assertions)]
fn dev_repo_url(manifest: &DevPluginPackageJson) -> String {
    let repository = manifest.repository.as_ref().and_then(|repository| {
        repository
            .as_str()
            .or_else(|| repository.get("url").and_then(serde_json::Value::as_str))
    });
    repository
        .or(manifest.homepage.as_deref())
        .map(super::watch::normalize_repo_url)
        .unwrap_or_default()
}

/// 扫描指定 workspace 根目录下的开发插件。
///
/// 只有 package.json 可解析、非私有（无 `private: true`）、name 非空且 `dsh` 是
/// 对象的目录才是内置插件；扫描失败只跳过当前目录，不阻断桌面端启动。目录名不
/// 参与插件身份判定，因此 package.name 与目录名不一致时仍使用真实 npm 包名作为
/// id、依赖键和 node_modules 路径。`private: true` 的包（bundler、工具包与演示
/// 占位插件）不是可发布的内置插件，即使含 `dsh` 也一并忽略。
#[cfg(debug_assertions)]
fn discover_dev_internal_plugins_at(root: &Path) -> Vec<DevPluginCandidate> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            entry
                .file_type()
                .ok()
                .filter(|file_type| file_type.is_dir())
                .map(|_| entry)
        })
        .collect();
    entries.sort_by_key(|entry| entry.file_name());

    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter_map(|entry| {
            let directory = entry.path();
            let manifest_path = directory.join("package.json");
            let raw = std::fs::read_to_string(&manifest_path).ok()?;
            let manifest = match serde_json::from_str::<DevPluginPackageJson>(&raw) {
                Ok(manifest) => manifest,
                Err(error) => {
                    log::warn!(
                        "DEV_INTERNAL_PLUGIN_MANIFEST_INVALID: {}: {error}",
                        manifest_path.display()
                    );
                    return None;
                }
            };
            if manifest.private {
                return None;
            }
            if !manifest
                .dsh
                .as_ref()
                .is_some_and(serde_json::Value::is_object)
            {
                return None;
            }
            // 先借出 repository/homepage 计算 repo_url，再消费 name / description：
            // 三者都来自同一 manifest，顺序错开会在部分移动后再借用。
            let repo_url = dev_repo_url(&manifest);
            let name = manifest.name.filter(|name| !name.trim().is_empty())?;
            if !seen.insert(name.clone()) {
                log::warn!("DEV_INTERNAL_PLUGIN_DUPLICATE: {name}");
                return None;
            }
            let info = PreinstallPluginInfo {
                id: name.clone(),
                spec: name.clone(),
                internal: true,
                package: Some(name.clone()),
                name: name.clone(),
                description: manifest.description.unwrap_or_default().into(),
                repo_url,
                recommended: false,
                fix: false,
                new: false,
                default_checked: false,
                default_unchecked: false,
                version: None,
                win_only: false,
            };
            Some(DevPluginCandidate { info, directory })
        })
        .collect()
}

#[cfg(debug_assertions)]
fn discover_dev_internal_plugins() -> Vec<DevPluginCandidate> {
    discover_dev_internal_plugins_at(&dev_plugins_root())
}

/// 按 id 定位仓库根 `packages/<name>` 下的开发插件源码目录（debug 专用）。
///
/// 返回整个扫描结果再按 id 匹配：发现的候选已由 package.json 校验过，因此命中即
/// 目录有效。重扫描是磁盘开销，但仅 debug 构建、且目录数很少，安全。
#[cfg(debug_assertions)]
fn dev_plugin_dir(id: &str) -> Option<PathBuf> {
    discover_dev_internal_plugins()
        .into_iter()
        .find(|candidate| candidate.info.id == id)
        .map(|candidate| candidate.directory)
}

/// 把仓库根 `packages/*` 发现的内置插件合并进清单的 `plugins.built-in` 静态条目。
///
/// 同名 dev 候选覆盖静态条目（开发时以仓库源码为准，安装目标指到 `packages/`）；
/// 未在静态清单中出现的 dev 插件会被追加，保证 debug 观察到的内置插件集合
/// 以仓库源码为准，与 release（只认随包分发的静态清单）共用同一套安装/自愈逻辑。
#[cfg(debug_assertions)]
fn merge_dev_internal_plugins(internal: Vec<PreinstallPluginInfo>) -> Vec<PreinstallPluginInfo> {
    merge_dev_internal_plugins_at(&dev_plugins_root(), internal)
}

/// [`merge_dev_internal_plugins`] 的根目录参数化版本，便于单测注入临时扫描根。
#[cfg(debug_assertions)]
fn merge_dev_internal_plugins_at(
    root: &Path,
    mut internal: Vec<PreinstallPluginInfo>,
) -> Vec<PreinstallPluginInfo> {
    let mut by_id: std::collections::HashMap<String, DevPluginCandidate> =
        discover_dev_internal_plugins_at(root)
            .into_iter()
            .map(|candidate| (candidate.info.id.clone(), candidate))
            .collect();
    for plugin in internal.iter_mut() {
        if let Some(candidate) = by_id.remove(&plugin.id) {
            // 版本区间是发布侧对核心的计划（清单声明），dev 候选不带该字段，覆盖时沿用静态条目。
            let version = plugin.version.take();
            *plugin = candidate.info;
            plugin.version = version;
        }
    }
    internal.extend(by_id.into_values().map(|candidate| candidate.info));
    internal
}

/// 旧版内置插件资源目录名。作为查找回退保留（已装旧布局插件的自愈仍能命中），
/// 同时由 [`remove_legacy_bundled_plugins`] 在启动时清理升级残留的整目录副本。
const BUNDLED_PLUGINS_DIR: &str = "internal-plugins";
/// 旧版预装插件资源目录名，仅用于启动迁移清理
const LEGACY_BUNDLED_PLUGINS_DIR: &str = "preset-plugins";

/// 在资源根目录下定位某内置插件：pnpm deploy 将包放在 `node_modules/<name>`，
/// 旧版 `internal-plugins/<id>` 布局仅作为兼容回退。
fn find_bundled_in_root(root: &std::path::Path, id: &str) -> Option<PathBuf> {
    let probe = |base: &std::path::Path| {
        let resources = base.join("resources");
        let deployed = resources.join("node_modules").join(id);
        if deployed.join("package.json").exists() {
            return Some(deployed);
        }
        let legacy = resources.join(BUNDLED_PLUGINS_DIR).join(id);
        if legacy.join("package.json").exists() {
            return Some(legacy);
        }
        let flat_legacy = base.join(BUNDLED_PLUGINS_DIR).join(id);
        flat_legacy
            .join("package.json")
            .exists()
            .then_some(flat_legacy)
    };
    probe(root).or_else(|| {
        let deployed = root.join("node_modules").join(id);
        deployed.join("package.json").exists().then_some(deployed)
    })
}

/// 定位内置插件捆绑目录：debug 优先命中仓库根 `packages/*` 源码目录；
/// release/兜底按 `resources/node_modules/<name>`（构建期 `pnpm deploy` 产物）查找，
/// 旧版 `resources/internal-plugins/<id>` 仅作兼容回退。
///
/// 用于安装（`install.rs` 生成 `link:` 依赖）与启动自愈（`internal.rs` 核对路径）。
///
/// **开发覆盖（仅 debug 构建）**：仓库根 `packages/*` 中非私有且含 `dsh` 对象的
/// 包自动成为内置插件，本函数对 id 命中即返回其源码目录 `packages/<dir>`——pnpm
/// `link:` 依赖是目录联接（junction），改源码 + 重启服务即热更新，无需提交子插件
/// git、无需构建期打包；仓库里不存在该 id 时回落随包目录，让开发与发布共用一套
/// 兜底逻辑。
pub(crate) fn bundled_plugin_dir(app_handle: &AppHandle, id: &str) -> Option<PathBuf> {
    let resources = app_handle.path().resource_dir().ok();
    if let Some(stable_root) = appimage_bundled_root(app_handle)
        && let Some(dir) = stable_bundled_dir(resources.as_deref(), &stable_root, id)
    {
        return Some(dir);
    }
    bundled_plugin_dir_from(resources.as_deref(), id)
}

/// AppImage 内置插件稳定副本根：`<app_data>/internal-plugins/<版本>`。
///
/// 只有 AppImage 需要：镜像每次启动都挂载到新的临时目录，随包资源路径随之变化
/// （issue #1411），直接拿它当 `link:` 目标会让启动自愈每次都判定路径失效、
/// 把全部内置插件重装一遍。其余安装方式的资源目录跨启动稳定，行为保持不变。
pub(crate) fn appimage_bundled_root(app_handle: &AppHandle) -> Option<PathBuf> {
    appimage_bundled_root_at(&config::get_base_dir(app_handle))
}

/// [`appimage_bundled_root`] 的数据目录版本：启动进程链路只持有数据目录，
/// 复用同一份门禁判定，不必再拿 AppHandle。
pub(crate) fn appimage_bundled_root_at(base: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    let running = crate::service::update::version::running_appimage().is_some();
    #[cfg(not(target_os = "linux"))]
    let running = false;
    appimage_bundled_root_from(running, base)
}

fn appimage_bundled_root_from(is_appimage: bool, base: &Path) -> Option<PathBuf> {
    is_appimage.then(|| {
        base.join(BUNDLED_PLUGINS_DIR)
            .join(env!("CARGO_PKG_VERSION"))
    })
}

/// 稳定副本命中即返回；副本缺失时先整棵复制随包部署树，再探测。
///
/// 复制失败只告警并返回 `None`：调用方回落到随包的挂载目录，本次启动照常可用，
/// 下次启动会再试一次，绝不阻断启动。
fn stable_bundled_dir(resources: Option<&Path>, stable_root: &Path, id: &str) -> Option<PathBuf> {
    if let Some(dir) = stable_bundled_plugin_dir(stable_root, id) {
        return Some(dir);
    }
    let source = bundled_node_modules_root(resources)?;
    if let Err(error) = ensure_stable_bundled_root(stable_root, &source) {
        log::warn!("{error}");
        return None;
    }
    stable_bundled_plugin_dir(stable_root, id)
}

/// 随包部署树根：`<resource_dir>/resources/node_modules`（打包布局）优先，
/// 其次扁平布局 `<resource_dir>/node_modules`。
fn bundled_node_modules_root(resources: Option<&Path>) -> Option<PathBuf> {
    let root = resources?;
    [
        root.join("resources").join("node_modules"),
        root.join("node_modules"),
    ]
    .into_iter()
    .find(|dir| dir.is_dir())
}

/// 稳定副本内某内置插件的目录：`<stable_root>/node_modules/<id>`。
///
/// 副本里必须保留 `node_modules` 这一层：插件目录的裸 import 依赖同级包解析
/// （构建期 `pnpm deploy` 的 hoisted 布局），换一层目录名就解析不到依赖。
fn stable_bundled_plugin_dir(stable_root: &Path, id: &str) -> Option<PathBuf> {
    let dir = stable_root.join("node_modules").join(id);
    dir.join("package.json").is_file().then_some(dir)
}

/// 稳定副本的复制与 rename 必须独占：插件安装目标解析与启动自愈可能在同一进程内
/// 并发进入，共用同一个 `<root>.tmp-<pid>` 会互相删掉对方正在写的目录。
static STABLE_COPY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 确保 `stable_root` 下有一份可用的随包部署树副本（`source` 即部署树的
/// `node_modules`）。
///
/// 先复制到 `<root>.tmp-<pid>` 再整体 rename：进程中途退出只会留下临时目录，
/// 不会被判定为就绪副本；rename 前若已存在不完整的同名目录则先清掉，避免半成品
/// 永久挡住重建。
pub(crate) fn ensure_stable_bundled_root(stable_root: &Path, source: &Path) -> Result<(), String> {
    let _guard = STABLE_COPY_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if stable_root_ready(stable_root) {
        return Ok(());
    }
    let Some(name) = stable_root.file_name() else {
        return Err(format!(
            "INTERNAL_PLUGINS_STABLE_COPY_FAILED: invalid stable root {}",
            stable_root.display()
        ));
    };
    let Some(parent) = stable_root.parent() else {
        return Err(format!(
            "INTERNAL_PLUGINS_STABLE_COPY_FAILED: invalid stable root {}",
            stable_root.display()
        ));
    };
    let staging = parent.join(format!(
        "{}.tmp-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    std::fs::create_dir_all(parent).map_err(|error| {
        format!(
            "INTERNAL_PLUGINS_STABLE_COPY_FAILED: {}: {error}",
            parent.display()
        )
    })?;
    std::fs::remove_dir_all(&staging).ok();
    let outcome = (|| {
        if stable_root.exists() {
            std::fs::remove_dir_all(stable_root)?;
        }
        copy_dir_all(source, &staging.join("node_modules"))?;
        std::fs::rename(&staging, stable_root)
    })();
    if let Err(error) = outcome {
        std::fs::remove_dir_all(&staging).ok();
        return Err(format!(
            "INTERNAL_PLUGINS_STABLE_COPY_FAILED: {} -> {}: {error}",
            source.display(),
            stable_root.display()
        ));
    }
    log::info!(
        "Stable bundled plugins copied: {} -> {}",
        source.display(),
        stable_root.display()
    );
    Ok(())
}

/// 副本是否就绪：复制只在 `<root>.tmp-<pid>` 完成后整体 rename，所以 `node_modules`
/// 存在即代表上一次复制已完整落盘。
fn stable_root_ready(stable_root: &Path) -> bool {
    stable_root.join("node_modules").is_dir()
}

fn copy_dir_all(source: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if std::fs::metadata(&from)?.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

pub(crate) fn bundled_plugin_dir_from(resources: Option<&Path>, id: &str) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    {
        if let Some(dir) = dev_plugin_dir(id) {
            return Some(dir);
        }
        let installed = dev_plugins_root().with_file_name("node_modules").join(id);
        if installed.join("package.json").is_file() {
            return Some(installed);
        }
    }
    if let Some(candidate) = resources.and_then(|root| find_bundled_in_root(root, id)) {
        return Some(candidate);
    }
    let resources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
    let deployed = resources.join("node_modules").join(id);
    if deployed.join("package.json").exists() {
        return Some(deployed);
    }
    let legacy = resources.join(BUNDLED_PLUGINS_DIR).join(id);
    legacy.join("package.json").exists().then_some(legacy)
}

/// 内置插件 `package.json` 中本模块使用的字段。
#[derive(Deserialize)]
struct PluginPackageJson {
    #[serde(default)]
    description: String,
}

/// 内置插件描述的唯一真值：插件捆绑目录下 `package.json` 的 `description`。
///
/// 描述属于插件自身元数据，与发布到 npm 的那份 `package.json` 同源；清单
/// `plugins.built-in` 只登记「随包分发哪些插件」，不再重复登记描述，避免同一句话
/// 在两处各存一份、升级时互相漂移。debug 的 dev 发现与 release 的随包清单最终都落到
/// 同一个 `package.json`，两种构建因此得到同值。读取失败（目录缺失、JSON 损坏、
/// 描述为空）返回 `None`，调用方沿用清单登记的空描述——不阻断启动。
fn bundled_plugin_description(resources: Option<&Path>, id: &str) -> Option<String> {
    let dir = bundled_plugin_dir_from(resources, id)?;
    let raw = std::fs::read_to_string(dir.join("package.json")).ok()?;
    package_json_description(&raw)
}

/// [`bundled_plugin_description`] 的纯函数部分：从 `package.json` 原文取描述。
fn package_json_description(raw: &str) -> Option<String> {
    let manifest = serde_json::from_str::<PluginPackageJson>(raw).ok()?;
    let description = manifest.description.trim();
    (!description.is_empty()).then(|| description.to_string())
}

/// 删除旧版随包资源目录 `resources/preset-plugins` 与 `resources/internal-plugins`，
/// 避免升级安装保留不再使用/已迁至 `resources/node_modules/<name>` 的内置插件副本；
/// 同时清掉数据目录下非当前版本、且已超过保留期的稳定副本根（见
/// [`appimage_bundled_root`] 与 [`stale_stable_bundled_roots`]）。
/// 仅处理随包资源根与数据目录，绝不删除源码 checkout；逐个尝试所有布局后再汇总
/// 错误，避免一个被占用的旧目录阻碍其余目录清理。
pub(crate) fn remove_legacy_bundled_plugins(app_handle: &AppHandle) -> Result<(), String> {
    let mut candidates = stale_stable_bundled_roots(
        &config::get_base_dir(app_handle).join(BUNDLED_PLUGINS_DIR),
        env!("CARGO_PKG_VERSION"),
        STABLE_ROOT_GRACE,
    );
    if let Ok(root) = app_handle.path().resource_dir() {
        candidates.extend([
            root.join(LEGACY_BUNDLED_PLUGINS_DIR),
            root.join("resources").join(LEGACY_BUNDLED_PLUGINS_DIR),
            root.join(BUNDLED_PLUGINS_DIR),
            root.join("resources").join(BUNDLED_PLUGINS_DIR),
        ]);
    }
    // resource_dir() 在不同平台可能返回安装根或 resources 根；若 root 本身即
    // resources，则上面的 `root/resources` 会误拼一个不存在的嵌套资源根，这里
    // 只删真正存在且含旧布局的目录（remove_legacy_candidates 本身也会跳过
    // 不存在的目录）。
    remove_legacy_candidates(candidates, |path| std::fs::remove_dir_all(path))
}

/// 刚被写过的稳定副本目录保留期。跨版本清理要求目录「确定过期」：用户升级后
/// 旧版本进程可能仍在运行，它的 `link:` 目标就在自己版本的副本里，删掉会当场失效。
const STABLE_ROOT_GRACE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// 稳定副本根下不属于当前版本的目录（升级残留与中断的 `.tmp-<pid>` 半成品）。
///
/// 只有超过 `grace` 未被动过的目录才算残骸：另一个版本的进程可能正在写自己的副本。
/// 修改时间读不到时按「仍在使用」处理，宁可少删。
fn stale_stable_bundled_roots(
    plugins_root: &Path,
    current_version: &str,
    grace: std::time::Duration,
) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(plugins_root) else {
        return Vec::new();
    };
    let now = std::time::SystemTime::now();
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter(|path| {
            path.file_name()
                .is_none_or(|name| name.to_string_lossy() != current_version)
        })
        .filter(|path| !touched_recently(path, now, grace))
        .collect()
}

fn touched_recently(path: &Path, now: std::time::SystemTime, grace: std::time::Duration) -> bool {
    let Ok(modified) = std::fs::metadata(path).and_then(|meta| meta.modified()) else {
        return true;
    };
    now.duration_since(modified)
        .ok()
        .is_none_or(|age| age < grace)
}

/// 对候选旧目录执行最佳努力清理；删除动作参数化是为了验证单项失败后仍继续处理。
fn remove_legacy_candidates(
    mut candidates: Vec<PathBuf>,
    mut remove: impl FnMut(&std::path::Path) -> std::io::Result<()>,
) -> Result<(), String> {
    candidates.sort();
    candidates.dedup();
    let mut failures = Vec::new();

    for path in candidates {
        if !path.is_dir() {
            continue;
        }
        match remove(&path) {
            Ok(()) => {
                log::info!(
                    "removed legacy bundled plugins directory: {}",
                    path.display()
                );
            }
            Err(e) => failures.push(format!(
                "LEGACY_PRESET_PLUGINS_REMOVE_FAILED: {}: {e}",
                path.display()
            )),
        }
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

/// 内置插件的安装依赖形式：`link:<绝对路径>`（正斜杠、去尾部斜杠）。
///
/// 用 `link:` 而非 `file:`：pnpm 会把 `file:D:/...`（Windows 盘符冒号）当相对
/// 路径拼到 cwd 下（报 `scandir <cwd>\D:\... ENOENT`），而 `link:` 正确按绝对
/// 路径解析并建立目录联接（junction，改源码重启服务即热更新）。pnpm 按传入
/// 形式把 `link:` 依赖写入 profile 的 package.json；安装（`install.rs`）与启动
/// 自愈（`internal.rs`）共用这一规范形比对路径是否正确。
///
/// 生成前用 `dunce::simplified` 归一化 Windows 扩展长度路径前缀（`\\?\`
/// verbatim）：`resource_dir()` 在部分 Windows 环境返回 verbatim 形式，直接
/// 拼进 `link:` 会得到 `link://?/G:/...`，pnpm 会把 `//?/G:/...` 当作相对路径
/// 解析并生成 `..\?\G:\...` 的坏联接（内置插件重装死循环的根因），因此此处
/// 统一转成常规绝对路径。dunce 在非 Windows 平台是 no-op，跨平台安全。
pub(crate) fn bundled_dep_spec(dir: &std::path::Path) -> String {
    let normalized = dunce::simplified(dir).to_string_lossy().replace('\\', "/");
    format!("link:{}", normalized.trim_end_matches('/'))
}

/// 读取 `plugins.preset` / `plugins.built-in` 并合并；内部属性由清单节归属决定，
/// 不依赖条目字段。
///
/// **开发覆盖（仅 debug 构建）**：仓库根 `packages/*` 中非私有且含 `dsh` 对象的
/// workspace 包会按 id 覆盖静态内置清单条目，未登记的新插件一并追加，因此开发时
/// 观察到的内置插件集合以仓库源码为准，与 release（只认随包清单）逻辑一致。
pub(crate) fn load_presets(app_handle: &AppHandle) -> Vec<PreinstallPluginInfo> {
    let Some(manifest) = config::manifest::read(app_handle) else {
        return Vec::new();
    };
    presets_from_manifest(&manifest, app_handle.path().resource_dir().ok().as_deref())
}

pub(crate) fn presets_from_manifest(
    manifest: &Manifest,
    resources: Option<&Path>,
) -> Vec<PreinstallPluginInfo> {
    let mut plugins: Vec<PreinstallPluginInfo> = manifest
        .plugins
        .preset
        .iter()
        .cloned()
        .map(|entry| plugin_info(entry, false))
        .collect();
    let internal: Vec<PreinstallPluginInfo> = manifest
        .plugins
        .built_in
        .iter()
        .cloned()
        .map(|entry| plugin_info(entry, true))
        .collect();
    #[cfg(debug_assertions)]
    let internal = merge_dev_internal_plugins(internal);
    plugins.extend(internal.into_iter().map(|mut plugin| {
        if let Some(description) = bundled_plugin_description(resources, &plugin.id) {
            plugin.description = description.into();
        }
        plugin
    }));
    plugins
}

/// 读取弃用插件名单（`resources/manifest.jsonc` 的 `plugins.depercated`），返回
/// 已登记的预设插件 id 集合。
pub(crate) fn load_deprecated_ids(app_handle: &AppHandle) -> HashSet<String> {
    config::manifest::read(app_handle)
        .map(|manifest| manifest.plugins.deprecated.into_iter().collect())
        .unwrap_or_default()
}

/// 预装清单中某 id 对应的仓库地址
pub fn repo_url_of(app_handle: &AppHandle, id: &str) -> Option<String> {
    load_presets(app_handle)
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| p.repo_url)
}

/// FNV-1a 64 位哈希（无外部依赖，跨平台稳定）
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

/// 当前 `plugins` 节的内容指纹（十六进制 FNV-1a）。
///
/// 指纹只覆盖插件节：清单同时承载引擎版本、宠物与依赖映射规范，改宠物不应把用户
/// 重新拉回首次引导。清单缺失/不可读返回 None。
pub(crate) fn current_preset_hash(app_handle: &AppHandle) -> Option<String> {
    let manifest = config::manifest::read(app_handle)?;
    let canonical = serde_json::to_string(&manifest.plugins).ok()?;
    Some(format!("{:016x}", fnv1a(canonical.as_bytes())))
}

/// 是否需要进入预装插件引导：
/// - 引导从未完成（首启/中途退出）→ 需要
/// - 老用户升级无指纹基线（文件在）→ 弹一次建立基线
/// - 有基线且内容已变更 → 需要
/// - 文件缺失视为无变化，避免每次启动都弹空引导
pub(crate) fn preinstall_pending(app_handle: &AppHandle) -> bool {
    let setting = config::get_store_dat_setting(app_handle);
    if !setting.preinstall_done {
        return true;
    }
    match (
        setting.preset_hash.as_deref(),
        current_preset_hash(app_handle),
    ) {
        (None, Some(_)) => true,
        (Some(prev), Some(cur)) => prev != cur,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::manifest::{PluginVersion, VersionPair};

    /// 解析内联清单文本并投影到统一插件信息（`preset` 或 `built-in` 节）。
    fn plugin_infos_from(raw: &str, internal: bool) -> Vec<PreinstallPluginInfo> {
        let manifest = crate::config::manifest::parse(raw).expect("manifest should parse");
        let entries = if internal {
            manifest.plugins.built_in
        } else {
            manifest.plugins.preset
        };
        entries
            .into_iter()
            .map(|entry| plugin_info(entry, internal))
            .collect()
    }

    fn matrix(pairs: &[(&str, &str)]) -> PluginVersion {
        PluginVersion::Matrix(
            pairs
                .iter()
                .map(|(version, dsh)| VersionPair {
                    version: (*version).to_string(),
                    dsh: (*dsh).to_string(),
                })
                .collect(),
        )
    }

    #[test]
    fn plugin_version_deserializes_as_optional_metadata_without_changing_spec() {
        for (field, expected) in [
            ("", None),
            (r#", "version": null"#, None),
            (
                r#", "version": "latest""#,
                Some(PluginVersion::Declared("latest".into())),
            ),
            (
                r#", "version": "1.2.3""#,
                Some(PluginVersion::Declared("1.2.3".into())),
            ),
            (
                r#", "version": [{"version": "^0.19.1", "dsh": "^0.1.5-rc.1"}]"#,
                Some(matrix(&[("^0.19.1", "^0.1.5-rc.1")])),
            ),
        ] {
            let raw = format!(
                r#"{{"plugins":{{"preset":[{{"id":"dshmarket","spec":"dshmarket","name":"Market","description":"","repo":"u"{field}}}]}}}}"#
            );
            let plugins = plugin_infos_from(&raw, false);
            assert_eq!(plugins.len(), 1);
            assert_eq!(plugins[0].version, expected);
            assert_eq!(plugins[0].spec, "dshmarket");
        }
    }

    #[test]
    fn plugin_localized_description_and_new_flag_are_projected() {
        let raw = r#"{"plugins":{"preset":[{"id":"x","spec":"y","name":"X","description":{"en":"English","cn":"中文"},"new":true,"repo":"u"}]}}"#;
        let plugins = plugin_infos_from(raw, false);
        assert_eq!(plugins[0].description.fallback_text(), "English");
        assert_eq!(plugins[0].description.localized().en, "English");
        assert_eq!(plugins[0].description.localized().cn, "中文");
        assert!(plugins[0].new);
    }

    #[test]
    fn plugin_legacy_string_description_defaults_new_flag_to_false() {
        let raw = r#"{"plugins":{"preset":[{"id":"x","spec":"y","name":"X","description":"Legacy","repo":"u"}]}}"#;
        let plugins = plugin_infos_from(raw, false);
        assert_eq!(plugins[0].description.localized().en, "Legacy");
        assert_eq!(plugins[0].description.localized().cn, "");
        assert!(!plugins[0].new);
    }

    /// 回归：Windows 安装包（NSIS/MSI）与开发产物把资源按 `resources/**` 前缀落盘到
    /// `{resource_dir}/resources/` 子目录，而扁平布局（资源直接放 exe 同级）同样合法；
    /// 两种布局下的清单都必须能被读取解析（定位顺序见 `config::manifest::resource_root`）。
    #[test]
    fn manifest_reads_in_both_flat_and_nested_resource_layouts() {
        let dir = std::env::temp_dir().join(format!("dsh-manifest-layout-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let nested = dir.join("resources");
        std::fs::create_dir_all(&nested).expect("create temp resources dir");
        let body = r#"{"plugins":{"preset":[{"id":"x","spec":"y","name":"X","description":"","repo":"u"}]}}"#;

        std::fs::write(nested.join(crate::config::manifest::MANIFEST_FILE), body)
            .expect("write nested manifest");
        assert_eq!(
            crate::config::manifest::read_at(&nested.join(crate::config::manifest::MANIFEST_FILE))
                .expect("nested layout manifest should parse")
                .plugins
                .preset
                .len(),
            1
        );

        std::fs::write(dir.join(crate::config::manifest::MANIFEST_FILE), body)
            .expect("write flat manifest");
        assert_eq!(
            crate::config::manifest::read_at(&dir.join(crate::config::manifest::MANIFEST_FILE))
                .expect("flat layout manifest should parse")
                .plugins
                .preset
                .len(),
            1
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deprecated_ids_parse_into_set() {
        // 弃用名单解析为 id 集合；重复 id 去重
        let ids: HashSet<String> = crate::config::manifest::parse(
            r#"{"plugins":{"depercated":["dsh-a","dsh-b","dsh-a"]}}"#,
        )
        .expect("deprecated manifest should parse")
        .plugins
        .deprecated
        .into_iter()
        .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains("dsh-a"));
        assert!(ids.contains("dsh-b"));
    }

    #[test]
    fn deprecated_ids_reject_non_string_entries() {
        // 非法条目（非字符串 / 非数组）整体解析失败，调用方回落为空集合
        assert!(crate::config::manifest::parse(r#"{"plugins":{"depercated":[42]}}"#).is_err());
        assert!(
            crate::config::manifest::parse(r#"{"plugins":{"depercated":{"id":"dsh-x"}}}"#).is_err()
        );
    }

    #[test]
    fn manifest_source_overrides_internal_field() {
        // 条目里的 `internal` 字段不参与判定：内部属性只由所在清单节决定
        let raw = r#"{"plugins":{
            "preset":[{"id":"x","spec":"y","internal":true,"name":"X","description":"","repo":"u"}],
            "built-in":[{"id":"x","spec":"y","internal":false,"name":"X","description":"","repo":"u"}]
        }}"#;
        let preset = plugin_infos_from(raw, false);
        assert!(!preset[0].internal);
        let internal = plugin_infos_from(raw, true);
        assert!(internal[0].internal);
    }

    #[test]
    fn legacy_cleanup_continues_after_failure_and_aggregates_errors() {
        let root = std::env::temp_dir().join(format!("dsh-legacy-cleanup-{}", std::process::id()));
        let first = root.join("a");
        let second = root.join("b");
        std::fs::create_dir_all(&first).expect("create first legacy dir");
        std::fs::create_dir_all(&second).expect("create second legacy dir");
        let mut attempted = Vec::new();

        let error = remove_legacy_candidates(vec![first.clone(), second.clone()], |path| {
            attempted.push(path.to_path_buf());
            if path == first {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "locked",
                ))
            } else {
                std::fs::remove_dir_all(path)
            }
        })
        .expect_err("one failed cleanup should be reported");

        assert_eq!(attempted, vec![first.clone(), second.clone()]);
        assert!(error.contains("LEGACY_PRESET_PLUGINS_REMOVE_FAILED"));
        assert!(error.contains(&first.display().to_string()));
        assert!(error.contains("locked"));
        assert!(first.is_dir());
        assert!(!second.exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bundled_dir_discovers_nested_layout() {
        // 兼容布局：{root}/resources/internal-plugins/<id>（旧版捆绑目录）仍应命中
        let dir = std::env::temp_dir().join(format!("dsh-bundled-nested-{}", std::process::id()));
        let nested = dir
            .join("resources")
            .join(BUNDLED_PLUGINS_DIR)
            .join("dsh-tauri");
        std::fs::create_dir_all(&nested).expect("create temp nested bundled dir");
        std::fs::write(nested.join("package.json"), "{}").expect("write bundle manifest");

        let found =
            find_bundled_in_root(&dir, "dsh-tauri").expect("nested bundled dir should be found");
        assert_eq!(found, nested);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bundled_dir_discovers_flat_layout() {
        let dir = std::env::temp_dir().join(format!("dsh-bundled-flat-{}", std::process::id()));
        let flat = dir.join(BUNDLED_PLUGINS_DIR).join("dsh-tauri");
        std::fs::create_dir_all(&flat).expect("create temp flat bundled dir");
        std::fs::write(flat.join("package.json"), "{}").expect("write bundle manifest");

        let found =
            find_bundled_in_root(&dir, "dsh-tauri").expect("flat bundled dir should be found");
        assert_eq!(found, flat);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bundled_dir_requires_package_json() {
        // 无 package.json 的目录不是有效产物（build:plugins 未执行）
        let dir = std::env::temp_dir().join(format!("dsh-bundled-empty-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(BUNDLED_PLUGINS_DIR).join("dsh-tauri"))
            .expect("create empty dir");
        assert!(find_bundled_in_root(&dir, "dsh-tauri").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bundled_dep_spec_normalizes_windows_separators() {
        assert_eq!(
            bundled_dep_spec(std::path::Path::new(
                "C:\\Apps\\dsh\\resources\\internal-plugins\\dsh-tauri"
            )),
            "link:C:/Apps/dsh/resources/internal-plugins/dsh-tauri"
        );
        // 尾部斜杠去除（Windows 盘符 C:\ 不会出现，路径恒为子目录）
        assert_eq!(
            bundled_dep_spec(std::path::Path::new("/opt/dsh/plugins/x/")),
            "link:/opt/dsh/plugins/x"
        );
    }

    #[cfg(windows)]
    #[test]
    fn bundled_dep_spec_strips_verbatim_prefix() {
        // 回归：Windows 扩展长度路径前缀（`\\?\`）不该进入 link: spec。
        // `resource_dir()` 返回 verbatim 路径时，未剥离会导致 pnpm 把
        // `//?/G:/...` 当相对路径解析、生成 `..\?\G:\...` 的坏联接而安装失败。
        // （dunce::simplified 在 Windows 上把 `\\?\` 归一回常规绝对路径）
        let dir = std::path::Path::new(
            r"\\?\G:\Deepseek Harness Desktop\resources\internal-plugins\dsh-tauri",
        );
        assert_eq!(
            bundled_dep_spec(dir),
            "link:G:/Deepseek Harness Desktop/resources/internal-plugins/dsh-tauri"
        );
    }

    #[test]
    fn fnv1a_matches_known_vectors() {
        // FNV-1a 64-bit 标准测试向量
        assert_eq!(fnv1a(b""), 0xcbf29ce484222325);
        assert_eq!(fnv1a(b"a"), 0xaf63dc4c8601ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x85944171f73967e8);
    }

    #[test]
    fn same_content_same_hash_appended_comma_changes_hash() {
        let a = r#"[{"id":"x","spec":"y","name":"X","description":"","repoUrl":"u"}]"#;
        let b = r#"[{"id":"x","spec":"y","name":"X","description":"","repoUrl":"u"},]"#;
        assert_eq!(fnv1a(a.as_bytes()), fnv1a(a.as_bytes()));
        assert_ne!(fnv1a(a.as_bytes()), fnv1a(b.as_bytes()));
    }

    #[test]
    fn pending_decision_matrix() {
        // 未完成引导 → 一定需要
        assert!(preinstall_pending_for_test(false, None, Some("h1")));
        assert!(preinstall_pending_for_test(false, Some("h1"), Some("h1")));
        // 老用户升级：无基线且文件在 → 弹一次建立基线
        assert!(preinstall_pending_for_test(true, None, Some("h1")));
        // 基线一致 → 不弹
        assert!(!preinstall_pending_for_test(true, Some("h1"), Some("h1")));
        // 内容变更 → 弹
        assert!(preinstall_pending_for_test(true, Some("h1"), Some("h2")));
        // 文件缺失：视为无变化不弹（有基线或老用户都不弹）
        assert!(!preinstall_pending_for_test(true, Some("h1"), None));
        assert!(!preinstall_pending_for_test(true, None, None));
    }

    /// 纯函数版 pending 判定（便于单测，不依赖 AppHandle）
    fn preinstall_pending_for_test(
        preinstall_done: bool,
        recorded: Option<&str>,
        current: Option<&str>,
    ) -> bool {
        if !preinstall_done {
            return true;
        }
        match (recorded, current) {
            (None, Some(_)) => true,
            (Some(prev), Some(cur)) => prev != cur,
            _ => false,
        }
    }

    /// 写入一个带 `dsh` 对象的开发包 manifest。
    #[cfg(debug_assertions)]
    fn write_dev_manifest(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).expect("create dev package dir");
        let manifest = serde_json::json!({
            "name": name,
            "description": "desc",
            "dsh": {"client": {"inject": ["x"]}},
        });
        std::fs::write(
            dir.join("package.json"),
            serde_json::to_string(&manifest).expect("serialize dev manifest"),
        )
        .expect("write dev manifest");
    }

    #[cfg(debug_assertions)]
    fn temp_dev_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("dsh-dev-{label}-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).expect("create temp dev root");
        root
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_repo_url_keeps_repository_precedence_and_homepage_fallback() {
        for (json, expected) in [
            (
                r#"{"repository":" git+git://example/repo.git ","homepage":"https://fallback"}"#,
                "https://example/repo",
            ),
            (
                r#"{"repository":{"url":"git://example/object.git"}}"#,
                "https://example/object",
            ),
            (
                r#"{"repository":{"url":42},"homepage":"git+https://example/home.git"}"#,
                "https://example/home",
            ),
            (r#"{"repository":"","homepage":"https://fallback"}"#, ""),
            (r#"{}"#, ""),
        ] {
            let manifest = serde_json::from_str(json).unwrap();
            assert_eq!(dev_repo_url(&manifest), expected, "{json}");
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_empty_root_returns_none() {
        let root = temp_dev_root("empty");
        assert!(discover_dev_internal_plugins_at(&root).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_skips_invalid_manifest() {
        let root = temp_dev_root("invalid");
        let dir = root.join("bad");
        std::fs::create_dir_all(&dir).expect("create dir");
        std::fs::write(dir.join("package.json"), "{ not json").expect("write bad manifest");
        assert!(discover_dev_internal_plugins_at(&root).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_skips_when_missing_or_invalid_dsh_value() {
        let root = temp_dev_root("dsh");
        // 无 dsh 字段
        std::fs::create_dir_all(root.join("no-dsh")).expect("create dir");
        std::fs::write(
            root.join("no-dsh").join("package.json"),
            r#"{"name":"no-dsh","description":"x"}"#,
        )
        .expect("write manifest");
        // dsh 非对象：字符串 / 数组 / null
        for (name, dsh) in [
            ("str-dsh", r#""x""#),
            ("arr-dsh", "[]"),
            ("null-dsh", "null"),
        ] {
            std::fs::create_dir_all(root.join(name)).expect("create dir");
            std::fs::write(
                root.join(name).join("package.json"),
                format!(r#"{{"name":"{name}","dsh":{dsh}}}"#),
            )
            .expect("write manifest");
        }
        assert!(discover_dev_internal_plugins_at(&root).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_skips_private_manifest() {
        let root = temp_dev_root("private");
        // private: true 的包（bundler / 工具包 / 演示占位插件）即使含 dsh 也忽略
        std::fs::create_dir_all(root.join("placeholder")).expect("create dir");
        std::fs::write(
            root.join("placeholder").join("package.json"),
            r#"{"name":"placeholder","private":true,"dsh":{"client":{"inject":["x"]}}}"#,
        )
        .expect("write manifest");
        assert!(discover_dev_internal_plugins_at(&root).is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_discovers_real_package_name_regardless_of_dirname() {
        let root = temp_dev_root("name");
        // 目录名与真实 npm 包名不同：id/依赖键以 package.name 为准
        write_dev_manifest(&root.join("some-dir"), "@scope/dsh-plugin");
        let found = discover_dev_internal_plugins_at(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].info.id, "@scope/dsh-plugin");
        assert_eq!(found[0].info.spec, "@scope/dsh-plugin");
        assert_eq!(found[0].info.package.as_deref(), Some("@scope/dsh-plugin"));
        assert!(found[0].info.internal);
        assert!(found[0].directory.ends_with("some-dir"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_dedups_by_package_name() {
        let root = temp_dev_root("dedup");
        // 两个目录声明同名包：后者被跳过（DEV_INTERNAL_PLUGIN_DUPLICATE）
        write_dev_manifest(&root.join("a"), "dsh-tauri");
        write_dev_manifest(&root.join("b"), "dsh-tauri");
        let found = discover_dev_internal_plugins_at(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].info.id, "dsh-tauri");
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_sorts_by_directory_name() {
        let root = temp_dev_root("sort");
        write_dev_manifest(&root.join("b-plugin"), "b");
        write_dev_manifest(&root.join("a-plugin"), "a");
        let found = discover_dev_internal_plugins_at(&root);
        let ids: Vec<&str> = found.iter().map(|c| c.info.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b"]);
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_sets_repo_url_from_repository_object() {
        let root = temp_dev_root("repo");
        let dir = root.join("repo-plugin");
        std::fs::create_dir_all(&dir).expect("create dir");
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"repo-plugin","repository":{"url":"git+https://github.com/x/repo.git"},"dsh":{"client":{"inject":["x"]}}}"#,
        )
        .expect("write manifest");
        let found = discover_dev_internal_plugins_at(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].info.repo_url, "https://github.com/x/repo");
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_discovery_merge_overrides_static_entry_and_appends_new() {
        let root = temp_dev_root("merge");
        // 静态清单：dsh-tauri（待被 dev 覆盖） + 缺失 dev 的 keep-static
        // dev 候选：dsh-tauri（覆盖） + brand-new（追加）
        write_dev_manifest(&root.join("dsh-tauri"), "dsh-tauri");
        write_dev_manifest(&root.join("brand-new"), "brand-new");
        let static_internal = vec![
            PreinstallPluginInfo {
                id: "dsh-tauri".into(),
                spec: "dsh-tauri".into(),
                internal: true,
                package: Some("dsh-tauri".into()),
                name: "dsh-tauri".into(),
                description: "static desc".into(),
                repo_url: "static".into(),
                recommended: false,
                fix: false,
                new: false,
                default_checked: false,
                default_unchecked: false,
                version: None,
                win_only: false,
            },
            PreinstallPluginInfo {
                id: "keep-static".into(),
                spec: "keep-static".into(),
                internal: true,
                package: Some("keep-static".into()),
                name: "keep-static".into(),
                description: String::new().into(),
                repo_url: String::new(),
                recommended: false,
                fix: false,
                new: false,
                default_checked: false,
                default_unchecked: false,
                version: None,
                win_only: false,
            },
        ];
        // 把 dev 扫描根临时指向临时目录，借助 discover 函数合并
        let merged = merge_dev_internal_plugins_at(&root, static_internal);
        let ids: std::collections::HashSet<&str> = merged.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids.len(), 3);
        let dsh = merged.iter().find(|p| p.id == "dsh-tauri").unwrap();
        assert_eq!(dsh.description, "desc".into()); // dev 覆盖静态
        assert!(merged.iter().any(|p| p.id == "brand-new")); // 追加上去
        assert!(merged.iter().any(|p| p.id == "keep-static")); // 静态未覆盖项保留
        std::fs::remove_dir_all(&root).ok();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn dev_merge_carries_static_version_declaration() {
        let root = temp_dev_root("merge-cap");
        write_dev_manifest(
            &root.join("dsh-tauri-experimental"),
            "dsh-tauri-experimental",
        );
        let declared = matrix(&[("^1.2.3", "^0.1.7-alpha.0")]);
        let static_internal = vec![PreinstallPluginInfo {
            id: "dsh-tauri-experimental".into(),
            spec: "dsh-tauri-experimental".into(),
            internal: true,
            package: Some("dsh-tauri-experimental".into()),
            name: "DSH Tauri Experimental".into(),
            description: String::new().into(),
            repo_url: String::new(),
            recommended: false,
            fix: false,
            new: false,
            default_checked: false,
            default_unchecked: false,
            version: Some(declared.clone()),
            win_only: false,
        }];

        let merged = merge_dev_internal_plugins_at(&root, static_internal);
        let renamed = merged
            .iter()
            .find(|p| p.id == "dsh-tauri-experimental")
            .expect("merged entry must exist");
        assert_eq!(renamed.version.as_ref(), Some(&declared));
        assert_eq!(renamed.spec, "dsh-tauri-experimental");
        assert_eq!(renamed.description, "desc".into());
        assert!(!renamed.unsupported_on(Some("0.1.7-alpha.0")));
        assert!(renamed.unsupported_on(Some("0.2.0")));
        // dev 覆盖语义不变：条目仍来自仓库源码
        assert!(renamed.internal);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn package_json_description_is_the_description_source() {
        assert_eq!(
            package_json_description(r#"{"description":"  hello  "}"#).as_deref(),
            Some("hello")
        );
        assert_eq!(package_json_description(r#"{"description":"   "}"#), None);
        assert_eq!(package_json_description(r#"{"name":"x"}"#), None);
        assert_eq!(package_json_description("not json"), None);
    }

    fn write_bundled_package(root: &Path, id: &str, version: &str) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).expect("create bundled package dir");
        std::fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"{id}","version":"{version}"}}"#),
        )
        .expect("write bundled package.json");
        dir
    }

    #[test]
    fn stable_copy_keeps_plugins_usable_after_the_bundle_disappears() {
        let temp = tempfile::tempdir().unwrap();
        let resources = temp.path().join("resource_dir");
        let source = resources.join("resources").join("node_modules");
        write_bundled_package(&source, "dsh-a", "1.0.0");
        write_bundled_package(&source, "dsh-b", "1.0.0");
        let stable_root = temp
            .path()
            .join("app-data/internal-plugins")
            .join(env!("CARGO_PKG_VERSION"));

        let first = stable_bundled_dir(Some(&resources), &stable_root, "dsh-a");
        assert_eq!(first, Some(stable_root.join("node_modules").join("dsh-a")));
        std::fs::remove_dir_all(&resources).expect("remove mounted resources");

        assert_eq!(
            stable_bundled_plugin_dir(&stable_root, "dsh-a"),
            Some(stable_root.join("node_modules").join("dsh-a"))
        );
        assert_eq!(
            stable_bundled_plugin_dir(&stable_root, "dsh-b"),
            Some(stable_root.join("node_modules").join("dsh-b"))
        );
        assert!(
            std::fs::read_to_string(stable_root.join("node_modules/dsh-a/package.json"))
                .expect("read copied package.json")
                .contains("dsh-a")
        );
        let leftovers: Vec<String> = std::fs::read_dir(stable_root.parent().unwrap())
            .expect("list stable plugins root")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec![env!("CARGO_PKG_VERSION").to_string()]);
        assert_eq!(stable_bundled_plugin_dir(&stable_root, "dsh-missing"), None);
    }

    #[test]
    fn ensure_stable_bundled_root_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("node_modules");
        write_bundled_package(&source, "dsh-a", "1.0.0");
        let stable_root = temp.path().join("stable/0.31.0");

        ensure_stable_bundled_root(&stable_root, &source).expect("first copy should succeed");
        let marker = stable_root.join("node_modules/dsh-a/marker.txt");
        std::fs::write(&marker, "kept").expect("write marker");

        ensure_stable_bundled_root(&stable_root, &source).expect("second copy should succeed");
        assert_eq!(
            std::fs::read_to_string(&marker).ok().as_deref(),
            Some("kept")
        );
    }

    #[test]
    fn ensure_stable_bundled_root_recopies_for_a_new_version_directory() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("node_modules");
        write_bundled_package(&source, "dsh-a", "1.0.0");
        let old_root = temp.path().join("stable/0.30.0");
        ensure_stable_bundled_root(&old_root, &source).expect("copy old version");

        std::fs::write(
            source.join("dsh-a/package.json"),
            r#"{"name":"dsh-a","version":"2.0.0"}"#,
        )
        .expect("rewrite bundled package.json");
        let new_root = temp.path().join("stable/0.31.0");
        assert_eq!(
            stable_bundled_dir(Some(temp.path()), &new_root, "dsh-a"),
            Some(new_root.join("node_modules").join("dsh-a"))
        );

        let read = |root: &Path| {
            std::fs::read_to_string(root.join("node_modules/dsh-a/package.json"))
                .expect("read stable package.json")
        };
        assert!(read(&new_root).contains("2.0.0"));
        assert!(read(&old_root).contains("1.0.0"));
    }

    #[test]
    fn appimage_stable_root_is_gated_by_the_appimage_runtime() {
        let base = Path::new("dsh-app-data");
        assert_eq!(appimage_bundled_root_from(false, base), None);
        assert_eq!(
            appimage_bundled_root_from(true, base),
            Some(
                base.join(BUNDLED_PLUGINS_DIR)
                    .join(env!("CARGO_PKG_VERSION"))
            )
        );
    }

    #[test]
    fn stale_stable_bundled_roots_exclude_current_version_and_files() {
        let temp = tempfile::tempdir().unwrap();
        let plugins_root = temp.path().join(BUNDLED_PLUGINS_DIR);
        for name in ["0.30.0", "0.31.0", "0.31.0.tmp-42"] {
            std::fs::create_dir_all(plugins_root.join(name)).expect("create version dir");
        }
        std::fs::write(plugins_root.join("notes.txt"), "keep").expect("write stray file");

        let mut stale: Vec<String> =
            stale_stable_bundled_roots(&plugins_root, "0.31.0", std::time::Duration::ZERO)
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .collect();
        stale.sort();
        assert_eq!(
            stale,
            vec!["0.30.0".to_string(), "0.31.0.tmp-42".to_string()]
        );
        assert!(
            stale_stable_bundled_roots(
                &temp.path().join("absent"),
                "0.31.0",
                std::time::Duration::ZERO
            )
            .is_empty()
        );
    }

    #[test]
    fn stale_stable_bundled_roots_keep_copies_touched_within_the_grace_period() {
        let temp = tempfile::tempdir().unwrap();
        let plugins_root = temp.path().join(BUNDLED_PLUGINS_DIR);
        for name in ["0.30.0", "0.30.0.tmp-42"] {
            std::fs::create_dir_all(plugins_root.join(name)).expect("create version dir");
        }

        assert!(
            stale_stable_bundled_roots(
                &plugins_root,
                "0.31.0",
                std::time::Duration::from_secs(24 * 60 * 60)
            )
            .is_empty()
        );
    }

    #[test]
    fn stale_stable_bundled_roots_cleanup_continues_after_one_failure() {
        let temp = tempfile::tempdir().unwrap();
        let plugins_root = temp.path().join(BUNDLED_PLUGINS_DIR);
        for name in ["0.29.0", "0.30.0", "0.31.0"] {
            std::fs::create_dir_all(plugins_root.join(name)).expect("create version dir");
        }
        let candidates =
            stale_stable_bundled_roots(&plugins_root, "0.31.0", std::time::Duration::ZERO);
        let locked = plugins_root.join("0.29.0");
        let mut attempted = Vec::new();

        let error = remove_legacy_candidates(candidates, |path| {
            attempted.push(path.to_path_buf());
            if path == locked {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "locked",
                ))
            } else {
                std::fs::remove_dir_all(path)
            }
        })
        .expect_err("one failed cleanup should be reported");

        assert_eq!(attempted.len(), 2);
        assert!(error.contains("LEGACY_PRESET_PLUGINS_REMOVE_FAILED"));
        assert!(error.contains(&locked.display().to_string()));
        assert!(locked.is_dir());
        assert!(!plugins_root.join("0.30.0").exists());
        assert!(plugins_root.join("0.31.0").is_dir());
    }
}
