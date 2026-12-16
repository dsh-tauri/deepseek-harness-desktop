use crate::config;
use crate::service::fs_guard;
use crate::AppHandle;
use base64::Engine;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub mod migrate;
pub(crate) mod mutation;

/// 桌面端默认档案（内置，不可删除，首装默认选中）
pub const DEFAULT_PROFILE: &str = "desktop";

pub const DESKTOP_PROFILE: &str = DEFAULT_PROFILE;

/// 固定隐藏档案：承载 Remote 设备新窗口的独立 Harness 进程。
pub const REMOTE_WINDOW_PROFILE: &str = ".remote-window";

pub fn is_remote_window_profile(id: &str) -> bool {
    id == REMOTE_WINDOW_PROFILE
}

/// dsh 自身的默认档案（上游模板，桌面端不特殊对待）
pub const WEB_PROFILE: &str = "web";

pub(crate) fn carrier_node_args(desktop_host: bool) -> [std::ffi::OsString; 2] {
    let source = base64::engine::general_purpose::STANDARD.encode(include_str!("carrier.mjs"));
    [
        "--input-type=module".into(),
        format!(
            "--eval=import('data:text/javascript;base64,{source}').then(m=>m.main({desktop_host}))"
        )
        .into(),
    ]
}

/// 新建档案的初始 bundles：web 模板（`@deepseek-ai/dsh-base` +
/// `@deepseek-ai/dsh-web-app`，与 dsh-app-boot `PROFILE_TEMPLATES.web` 一致）。
/// 桌面端内嵌的是 dsh web 应用，新档案不带 `dsh-web-app` 将无法渲染任何界面。
const WEB_PROFILE_BUNDLES: [&str; 2] = ["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app"];

/// 桌面端默认追加的官方可选 bundle：官方工作树（`create_worktree` 工具 +
/// `ctx.worktrees` 运行时）与官方插件市场（`pluginMarket` 服务 + 插件页发现标签）。
/// 上游把它们列为 optional bundle，默认不装配，需要档案显式登记才生效；桌面端
/// 在这里统一补上，行为等同于用户自己在插件页把它们打开。
const DESKTOP_DEFAULT_BUNDLES: [&str; 2] = [
    "@deepseek-ai/dsh-experimental-tool-worktree",
    "@deepseek-ai/dsh-experimental-plugin-market-bundle",
];

/// 每个档案只播种一次桌面默认 bundle 的标记文件。播种完成后，用户在插件页
/// 关闭官方默认 bundle（或删除市场配置）必须保持关闭，不能在启动、升级或
/// 重复准备档案时自动补回。
const PROFILE_DEFAULTS_MARKER: &str = ".default-bundles-seeded";
const PROFILE_DEFAULTS_MARKER_CONTENT: &str = "1\n";

/// 插件市场服务行（官方 market bundle 的 `cordis.patch.yml` 插入项）。
const PLUGIN_MARKET_ENTRY_ID: &str = "plugin-market";

/// 桌面端默认的社区插件目录源。
const DEFAULT_PLUGIN_MARKET_INDEX: &str =
    "https://cdn.jsdelivr.net/npm/dsh-plugin-catalog/index.json";

/// CLI 侧其它 surface 的 bundle（dsh-app-boot `PROFILE_TEMPLATES` 中除 web 外的
/// 模板）。它们与 web 层存在同名 insert 行（如 `code-runtime`），把 web 层叠加到
/// 这类档案上会让 loader 抛 `duplicate loader entry` 硬崩溃，因此核心 bundle 层
/// 自愈必须避开它们（见 [`ensure_profile_core_bundles`]）。
const NON_WEB_SURFACE_BUNDLES: [&str; 4] = [
    "@deepseek-ai/dsh-headless",
    "@deepseek-ai/dsh-acp-app",
    "@deepseek-ai/dsh-sdk-app",
    "@deepseek-ai/dsh-sdk-minimal",
];

/// dsh `initProfile` 生成的空 patch 层（与官方一致）
const PROFILE_PATCH_TEMPLATE: &str = "# Your patch layer for this dsh profile, applied after every bundle layer:\n# a top-level YAML array of loader patch entries (id-targeted config\n# overrides, disables, and insert lists; `!!js` expressions allowed).\n[]\n";

/// dsh `initProfile` 生成的 pnpm 设置（与官方一致）
const PROFILE_PNPM_WORKSPACE: &str =
    "packages:\n  - .\n\nnodeLinker: hoisted\nautoInstallPeers: false\n\n# The desktop runtime intentionally reviews this fresh transitive release.\nminimumReleaseAgeExclude:\n  - zod@4.4.3\n";

/// 档案行（序列化 camelCase 给前端）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// 档案 id（目录名，npm 包名语义）
    pub id: String,
    /// 展示名（manifest.name 去 `dsh-profile-` 前缀，缺失回落 id）
    pub name: String,
    /// 是否 dsh 默认档案（web）
    pub default: bool,
    /// 是否桌面端内置档案（Desktop，可重置不可删除）
    pub builtin: bool,
    /// 是否当前使用中的档案
    pub active: bool,
}

/// 指定档案的目录（`$DSH_HOME/profiles/<id>`）
pub fn profile_dir_of<R: tauri::Runtime>(app_handle: &AppHandle<R>, id: &str) -> PathBuf {
    config::get_dsh_data_path(app_handle)
        .join("profiles")
        .join(id)
}

/// pnpm 11 的最小发布时间策略会在 registry 元数据短暂不可用时把已审查的
/// lockfile 条目误判为违规。zod 是当前 Harness runtime closure 中的已审查条目，
/// 仅豁免 lockfile 使用的精确版本，避免关闭整个 supply-chain policy。
const PROFILE_MINIMUM_RELEASE_AGE_EXCLUDES: [&str; 1] = ["zod@4.4.3"];

/// 解析 `pnpm-workspace.yaml` 文本，并把「多文档」形态归一化成单个映射文档。
///
/// pnpm（js-yaml `load`）与 serde_yaml 都只接受**单文档** YAML：pnpm 报
/// `expected a single document in the stream, but found more`，serde_yaml 报
/// `deserializing from YAML containing more than one document is not supported`。
/// 手工编辑或工具拼接留下的 `---` 分隔符会让 `dsh plugin` 与档案策略注入同时失败，
/// 而失败阶段是「Plugin installation」，报错又不含路径，很难定位到是哪个文件
/// （issue #526）。
///
/// 多文档在这里没有额外语义（也没有可合并的键冲突规则），因此按顺序合并成一个映射
/// 文档（后者覆盖前者同名键），并标记「需要回写」让调用方把归一化结果落盘——这样
/// 文件会自愈成 pnpm 也能读的单文档。非映射文档（list/scalar）无法安全合并，保留
/// 原始解析错误交给调用方诊断。
pub(crate) fn parse_workspace_document(content: &str) -> Result<(Value, bool), String> {
    match serde_yaml::from_str::<Value>(content) {
        Ok(value) => Ok((value, false)),
        Err(single_err) => {
            // 单文档解析失败：区分「多文档」（可自愈）与「真语法错误」（保持报错）。
            let mut documents = Vec::new();
            for document in serde_yaml::Deserializer::from_str(content) {
                match Value::deserialize(document) {
                    Ok(value) => documents.push(value),
                    // 任一份文档本身不合法 → 原始错误更准确，不带病归一化。
                    Err(_) => return Err(single_err.to_string()),
                }
            }
            if documents.len() < 2 {
                return Err(single_err.to_string());
            }
            let mut merged = Mapping::new();
            for document in documents {
                // 非映射文档无法安全合并：原始解析错误更准确，交调用方诊断。
                let Some(mapping) = document.as_mapping() else {
                    return Err(single_err.to_string());
                };
                for (key, value) in mapping {
                    merged.insert(key.clone(), value.clone());
                }
            }
            Ok((Value::Mapping(merged), true))
        }
    }
}

/// 保证档案具备桌面端预设所需的发布时长策略豁免（见 [`PROFILE_MINIMUM_RELEASE_AGE_EXCLUDES`]）。
pub(crate) fn ensure_profile_pnpm_policy(app_handle: &AppHandle) -> Result<(), String> {
    let entries: Vec<String> = PROFILE_MINIMUM_RELEASE_AGE_EXCLUDES
        .iter()
        .map(|package| (*package).to_string())
        .collect();
    release_age_excludes_at(
        &profile_dir_of(app_handle, &active_profile(app_handle)),
        &entries,
    )
}

/// 档案的 `minimumReleaseAgeExclude` 里是否已经有这个精确 `包名@版本`。
///
/// 用来区分「升级没落地」的两种成因：已经授权过这个版本还是不动，说明瓶颈不是发布时长
/// 策略（而是档案把来源钉死），界面就不该再提供「授权」这个没用的动作。档案缺失或读不出
/// 来时返回 false（宁可多给一次授权机会，也不替用户判定成钉死）。
pub(crate) fn profile_release_age_excluded(app_handle: &AppHandle, entry: &str) -> bool {
    let path = profile_dir_of(app_handle, &active_profile(app_handle)).join("pnpm-workspace.yaml");
    let Ok(content) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok((document, _)) = parse_workspace_document(&content) else {
        return false;
    };
    let Some(sequence) = document
        .as_mapping()
        .and_then(|mapping| mapping.get(Value::String("minimumReleaseAgeExclude".to_string())))
        .and_then(|value| value.as_sequence())
    else {
        return false;
    };
    release_age_excluded(sequence, entry)
}

fn release_age_package(entry: &str) -> Option<(&str, &str)> {
    static NAME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(?:@[a-zA-Z0-9._-]+/)?[a-zA-Z0-9._-]+$").unwrap()
    });
    let (name, versions) = entry.rsplit_once('@')?;
    (NAME.is_match(name) && versions.split("||").all(|part| !part.trim().is_empty()))
        .then_some((name, versions))
}

fn release_age_excluded(sequence: &[Value], entry: &str) -> bool {
    let Some((name, version)) = release_age_package(entry) else {
        return false;
    };
    sequence.iter().filter_map(Value::as_str).any(|item| {
        release_age_package(item).is_some_and(|(package, versions)| {
            package == name && versions.split("||").any(|part| part.trim() == version)
        })
    })
}

fn normalize_release_age_excludes(sequence: &[Value]) -> Vec<Value> {
    let mut result = Vec::with_capacity(sequence.len());
    let mut packages = std::collections::HashMap::<String, usize>::new();
    for item in sequence {
        let Some((name, versions)) = item.as_str().and_then(release_age_package) else {
            if !result.contains(item) {
                result.push(item.clone());
            }
            continue;
        };
        let index = *packages.entry(name.to_string()).or_insert_with(|| {
            result.push(Value::String(format!("{name}@")));
            result.len() - 1
        });
        let value = result[index].as_str().unwrap();
        let mut merged: Vec<&str> = value[name.len() + 1..]
            .split("||")
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        for version in versions.split("||").map(str::trim) {
            if !merged.contains(&version) {
                merged.push(version);
            }
        }
        result[index] = Value::String(format!("{name}@{}", merged.join(" || ")));
    }
    result
}

pub(crate) fn allow_profile_release_age(
    app_handle: &AppHandle,
    entries: &[String],
    expected_profile: Option<&str>,
) -> Result<(), String> {
    if entries.is_empty() {
        return Err("PROFILE_RELEASE_AGE_EMPTY: no release-age exemption to record".to_string());
    }
    let profile = active_profile(app_handle);
    if expected_profile.is_some_and(|expected| expected != profile) {
        return Err(
            "PROFILE_RELEASE_AGE_CHANGED: active profile changed before authorization".to_string(),
        );
    }
    release_age_excludes_at(&profile_dir_of(app_handle, &profile), entries)
}

/// 把 `entries` 并入**指定档案目录** `pnpm-workspace.yaml` 的 `minimumReleaseAgeExclude`
/// （按需落盘）。
///
/// 收目录而不是 `AppHandle`：调用方可能持有「操作开始时捕获」的档案路径，半途用户切了
/// 当前档案时，写入不能被改道到新档案（档案迁移即如此）。
pub(crate) fn release_age_excludes_at(dir: &Path, entries: &[String]) -> Result<(), String> {
    let path = dir.join("pnpm-workspace.yaml");
    let existing = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            PROFILE_PNPM_WORKSPACE.to_string()
        }
        Err(error) => return Err(format!("PROFILE_WORKSPACE_READ: {error}")),
    };
    // 错误里带上文件路径：issue #526 的报错只有解析错误文本，用户无从知道要修哪个文件。
    let (mut document, normalized) = parse_workspace_document(&existing)
        .map_err(|e| format!("PROFILE_WORKSPACE_INVALID_YAML: {}: {e}", path.display()))?;
    if normalized {
        log::warn!(
            "PROFILE_WORKSPACE_MULTI_DOCUMENT: normalized {} to a single YAML document",
            path.display()
        );
    }
    let mapping = document.as_mapping_mut().ok_or_else(|| {
        "PROFILE_WORKSPACE_NOT_MAP: pnpm-workspace.yaml must be a mapping".to_string()
    })?;
    let key = Value::String("minimumReleaseAgeExclude".to_string());
    let excludes = mapping
        .entry(key)
        .or_insert_with(|| Value::Sequence(Vec::new()));
    let sequence = excludes.as_sequence_mut().ok_or_else(|| {
        "PROFILE_WORKSPACE_POLICY_INVALID: minimumReleaseAgeExclude must be a sequence".to_string()
    })?;
    let mut combined = sequence.clone();
    combined.extend(entries.iter().cloned().map(Value::String));
    let merged = normalize_release_age_excludes(&combined);
    let changed = normalized || *sequence != merged;
    *sequence = merged;
    if changed {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("PROFILE_WORKSPACE_MKDIR: {e}"))?;
        }
        let rendered = serde_yaml::to_string(&document)
            .map_err(|e| format!("PROFILE_WORKSPACE_RENDER: {e}"))?;
        fs::write(&path, rendered).map_err(|e| format!("PROFILE_WORKSPACE_WRITE: {e}"))?;
        log::info!(
            "Ensured profile pnpm release-age policy: {}",
            path.display()
        );
    }
    Ok(())
}

/// 当前使用的档案 id。
///
pub fn active_profile<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> String {
    if let Some(profile) = crate::service::workflow::instances::current_profile() {
        return profile;
    }
    let stored = config::get_store_dat_setting(app_handle).active_profile;
    if !stored.is_empty()
        && stored != DEFAULT_PROFILE
        && stored != REMOTE_WINDOW_PROFILE
        && profile_dir_of(app_handle, &stored).is_dir()
    {
        stored
    } else {
        DEFAULT_PROFILE.to_string()
    }
}

/// 读取档案 manifest 的展示名：`dsh-profile-<id>` → `<id>`（首字母大写）。
fn manifest_display_name(dir: &Path, id: &str) -> String {
    let raw = fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|content| serde_json::from_str::<serde_json::Value>(&content).ok())
        .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(String::from))
        .unwrap_or_default();
    let stripped = raw
        .strip_prefix("dsh-profile-")
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| raw);
    let fallback = id.to_string();
    let name = if stripped.is_empty() {
        fallback
    } else {
        stripped
    };
    // 首字母大写，与既有「Web」展示风格一致
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => name,
    }
}

/// 档案列表（含 active/default 标记）。
pub fn list<R: tauri::Runtime>(app_handle: &AppHandle<R>) -> Vec<Profile> {
    let active = active_profile(app_handle);
    let profiles_root = config::get_dsh_data_path(app_handle).join("profiles");
    let mut out: Vec<Profile> = Vec::new();
    if let Ok(entries) = fs::read_dir(&profiles_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(id) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // 跳过隐藏/系统目录（如 node_modules 回退链接区、.dsh 内部目录）
            if id.starts_with('.') || id == "node_modules" {
                continue;
            }
            out.push(Profile {
                id: id.to_string(),
                name: manifest_display_name(&path, id),
                default: id == WEB_PROFILE,
                builtin: id == DEFAULT_PROFILE,
                active: id == active,
            });
        }
    }
    if !out.iter().any(|p| p.id == DEFAULT_PROFILE) {
        out.push(Profile {
            id: DEFAULT_PROFILE.to_string(),
            name: "Desktop".to_string(),
            default: false,
            builtin: true,
            active: active == DEFAULT_PROFILE,
        });
    }
    // 稳定排序：默认档案在前，其余按 id 字典序
    out.sort_by_key(|p| (!p.default, p.id.clone()));
    out
}

/// 把展示名规范为档案 id：小写、非字母数字转 `-`（连续分隔符合并）、去首尾 `-`。
fn normalize_profile_id(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending_sep = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            if pending_sep && !out.is_empty() {
                out.push('-');
            }
            pending_sep = false;
            out.push(c);
        } else if c == ' ' || c == '-' || c == '_' {
            pending_sep = true;
        }
        // 其余字符（中文/符号）丢弃
    }
    out.trim_matches('-').to_string()
}

/// 新建档案：初始化 `$DSH_HOME/profiles/<id>`（manifest + patch + pnpm 设置）。
pub fn create(app_handle: &AppHandle, name: &str) -> Result<Profile, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("PROFILE_EMPTY_NAME: profile name is empty".to_string());
    }
    let id = normalize_profile_id(trimmed);
    if id.is_empty() {
        return Err("PROFILE_INVALID_NAME: profile name has no usable characters".to_string());
    }
    if id.len() > 64 {
        return Err("PROFILE_NAME_TOO_LONG: profile id exceeds 64 characters".to_string());
    }
    if id == DEFAULT_PROFILE {
        return Err("PROFILE_RESERVED: this name is reserved".to_string());
    }
    let dir = profile_dir_of(app_handle, &id);
    if dir.is_dir() {
        return Err(format!("PROFILE_EXISTS: profile {id} already exists"));
    }
    if let Err(error) = init_profile_dir(&dir, &id) {
        // 初始化中途失败会留下半成品目录，此后同名档案永远撞上 `PROFILE_EXISTS`：用户
        // 反复看到的只有「创建档案失败」，真实原因再也复现不出来。目录是本函数刚刚
        // 创建的（上面已确认不存在），因此整体回滚，让重试与首次尝试完全等价。
        if let Err(cleanup) = fs::remove_dir_all(&dir) {
            log::warn!("failed to roll back the half-initialized profile {id}: {cleanup}");
        }
        return Err(error);
    }
    Ok(Profile {
        id,
        name: trimmed.to_string(),
        default: false,
        builtin: false,
        active: false,
    })
}

/// 校验档案可切换并返回它在列表中的镜像，但不写入下次启动档案。
pub fn select<R: tauri::Runtime>(app_handle: &AppHandle<R>, id: &str) -> Result<Profile, String> {
    ensure_selectable(app_handle, id)?;
    list(app_handle)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "PROFILE_NOT_FOUND: profile disappeared after switch".to_string())
}

/// 切换当前使用中的档案（持久化到桌面端 store，即下次启动的主窗口档案）。
pub fn set_active<R: tauri::Runtime>(app_handle: &AppHandle<R>, id: &str) -> Result<Profile, String> {
    ensure_selectable(app_handle, id)?;
    config::update_store_dat_setting(app_handle, |setting| {
        setting.active_profile = id.to_string();
    });
    select(app_handle, id)
}

// 路径安全：拒绝 `..`、绝对路径、分隔符（防御式——id 理论上来自
// normalize 产物，但 CLI/配置可能把任意字符串塞进设置），并用
// fs_guard::join_safe 组装档案根目录下的目标路径。
fn ensure_selectable<R: tauri::Runtime>(app_handle: &AppHandle<R>, id: &str) -> Result<(), String> {
    if is_remote_window_profile(id) {
        return Err("PROFILE_RESERVED: the Remote device window profile is internal".to_string());
    }
    let profiles_root = config::get_dsh_data_path(app_handle).join("profiles");
    let dir = fs_guard::join_safe(&profiles_root, id)?;
    if id != DEFAULT_PROFILE && !dir.is_dir() {
        return Err(format!("PROFILE_NOT_FOUND: profile {id} does not exist"));
    }
    Ok(())
}

/// 确保引导档案目录存在且含核心 web bundle 层（以 `profiles_root` 注入，便于单测）。
///
/// 幂等且绝不覆盖：目录已存在（含 CLI 侧手动创建的同名档案）时复用其依赖、
/// 插件与补丁层，只补齐缺失的档案文件与核心 bundle 条目。**不能只判断目录是否
/// 存在**：`dsh plugin add` 对无 `package.json` 的目录会按 `DEFAULT_PROFILE_BUNDLES`
/// （仅 dsh-base）初始化，若把这种半初始化目录当作「已就绪」，缺失的
/// `@deepseek-ai/dsh-web-app` 会让桌面端此后每次启动都失败（issue #452）。
fn ensure_desktop_profile_with_root(profiles_root: &Path) -> Result<(), String> {
    init_profile_dir(&profiles_root.join(DESKTOP_PROFILE), DESKTOP_PROFILE)
}

/// 确保默认档案目录存在（幂等）。首次安装时 store 里的 `active_profile` 默认值
/// 就是 `desktop`（见 config::default_active_profile），因此这里只需按官方模板
/// 把目录建出来，无需任何改写用户选择的迁移动作。
pub fn ensure_desktop_profile(app_handle: &AppHandle) {
    let profiles_root = config::get_dsh_data_path(app_handle).join("profiles");
    if let Err(e) = ensure_desktop_profile_with_root(&profiles_root) {
        log::warn!("Desktop profile init failed: {e}");
    }
}

/// 删除档案（默认档案与使用中的档案不可删除）。
pub fn remove(app_handle: &AppHandle, id: &str) -> Result<(), String> {
    if is_remote_window_profile(id) {
        return Err("PROFILE_RESERVED_NOT_REMOVABLE: the Remote device window profile is internal".to_string());
    }
    if id == DEFAULT_PROFILE {
        return Err(
            "PROFILE_DEFAULT_NOT_REMOVABLE: the default profile cannot be removed".to_string(),
        );
    }
    if id == active_profile(app_handle) || crate::service::workflow::instances::is_attached(id) {
        return Err(
            "PROFILE_ACTIVE_NOT_REMOVABLE: the active profile cannot be removed".to_string(),
        );
    }
    // 路径安全：ID 字符集白名单 + 目标必须位于 profiles 根目录内（防 `..` 穿越）
    let profiles_root = config::get_dsh_data_path(app_handle).join("profiles");
    let dir = fs_guard::safe_remove_target(&profiles_root, id)?;
    if !dir.is_dir() {
        return Err(format!("PROFILE_NOT_FOUND: profile {id} does not exist"));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("PROFILE_REMOVE_FAILED: {e}"))
}

/// 重置档案：清空档案目录后按官方模板重新初始化。
///
/// 只重建 `$DSH_HOME/profiles/<id>`：会话数据存放在 `$DSH_HOME/sessions`（档案
/// 目录之外），因此重置不影响任何会话。档案内的插件、补丁与设置随目录一并清除，
/// 随后由 [`init_profile_dir`] 写回 web 模板清单 —— 即回到「刚新建」的状态。
pub fn reset(app_handle: &AppHandle, id: &str) -> Result<(), String> {
    if is_remote_window_profile(id) {
        return Err("PROFILE_RESERVED_NOT_RESETTABLE: the Remote device window profile is internal".to_string());
    }
    let profiles_root = config::get_dsh_data_path(app_handle).join("profiles");
    reset_with_root(&profiles_root, id)
}

/// [`reset`] 的根目录显式版本（便于单测注入临时目录，与 [`clone_with_root`] 同形）。
pub fn reset_with_root(profiles_root: &Path, id: &str) -> Result<(), String> {
    // 目录缺失（全新安装/被外部清理）时无需删除，直接按模板初始化出干净档案。
    if fs_guard::join_safe(profiles_root, id)?.is_dir() {
        let dir = fs_guard::safe_remove_target(profiles_root, id)?;
        fs::remove_dir_all(&dir).map_err(|e| format!("PROFILE_RESET_FAILED: {e}"))?;
    }
    init_profile_dir(&profiles_root.join(id), id)
}

/// 克隆档案：全量复制源档案目录，自动递增命名（web → web-1 → web-2）。
///
/// 以 `profiles_root` 为根，便于单测注入临时目录；调用方（`bridge::clone_profile`）
/// 自行从 `AppHandle` 解析 `$DSH_HOME/profiles`，并把密集的目录树复制放进
/// `spawn_blocking`，避免阻塞 Tauri 异步运行时。
///
/// - `source_id` 经 `fs_guard::validate_id` 校验，拒绝路径穿越；
/// - `name` 为 `None` 时按 source_id 自动递增；`Some` 时规范化并校验冲突；
/// - 复制后清除搬入的 pnpm 元数据（`.modules.yaml`），并重写 manifest name 为
///   `dsh-profile-<new-id>`。
pub fn clone_with_root(
    profiles_root: &Path,
    source_id: &str,
    name: Option<&str>,
) -> Result<Profile, String> {
    fs_guard::validate_id(source_id)?;
    if is_remote_window_profile(source_id) {
        return Err("PROFILE_RESERVED_SOURCE: the Remote device window profile cannot be cloned".to_string());
    }
    let src_dir = fs_guard::join_safe(profiles_root, source_id)?;
    if !src_dir.is_dir() {
        return Err(format!(
            "PROFILE_NOT_FOUND: profile {source_id} does not exist"
        ));
    }

    let new_id = match name {
        Some(n) => {
            let trimmed = n.trim();
            if trimmed.is_empty() {
                return Err("PROFILE_EMPTY_NAME: profile name is empty".to_string());
            }
            let id = normalize_profile_id(trimmed);
            if id.is_empty() {
                return Err(
                    "PROFILE_INVALID_NAME: profile name has no usable characters".to_string(),
                );
            }
            if id.len() > 64 {
                return Err("PROFILE_NAME_TOO_LONG: profile id exceeds 64 characters".to_string());
            }
            if id == DEFAULT_PROFILE {
                return Err("PROFILE_RESERVED: this name is reserved".to_string());
            }
            let target = profiles_root.join(&id);
            if target.is_dir() {
                return Err(format!("PROFILE_EXISTS: profile {id} already exists"));
            }
            id
        }
        None => next_profile_id(profiles_root, source_id)?,
    };

    let dst_dir = profiles_root.join(&new_id);
    copy_dir_tree(&src_dir, &dst_dir)?;
    crate::service::migrate::purge_carried_pnpm_metadata(&dst_dir);
    rewrite_manifest_name(&dst_dir, &new_id)?;

    Ok(Profile {
        id: new_id.clone(),
        name: manifest_display_name(&dst_dir, &new_id),
        default: false,
        builtin: false,
        active: false,
    })
}

fn profile_source_signature(dir: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    for name in [
        "package.json",
        "pnpm-lock.yaml",
        "node_modules/ds-harness-remote/package.json",
    ] {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        let path = dir.join(name);
        match fs::read(&path) {
            Ok(bytes) => hasher.update(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => hasher.update(b"missing"),
            Err(error) => return Err(format!("PROFILE_SOURCE_READ: {}: {error}", path.display())),
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn remote_profile_current(dst: &Path, source_id: &str, signature: &str) -> bool {
    let Ok(raw) = fs::read_to_string(dst.join(".remote-source.json")) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    value.get("source").and_then(serde_json::Value::as_str) == Some(source_id)
        && value.get("signature").and_then(serde_json::Value::as_str) == Some(signature)
        && dst.join("package.json").is_file()
}

fn remote_window_patch(source_patch: &str, remote_config: &serde_json::Value) -> Result<String, String> {
    let object = remote_config
        .as_object()
        .ok_or_else(|| "REMOTE_WINDOW_CONFIG_INVALID: Remote plugin config is not an object".to_string())?;
    let mut config = object.clone();
    config.insert("hostControl".into(), serde_json::json!({ "enabled": false }));
    let entry = serde_json::json!([{
        "id": "ds-harness-remote",
        "name": "ds-harness-remote",
        "config": serde_json::Value::Object(config),
    }]);
    let yaml = serde_yaml::to_string(&entry).map_err(|e| format!("REMOTE_WINDOW_PATCH_RENDER: {e}"))?;
    let meaningful = source_patch
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && *line != "---")
        .collect::<Vec<_>>();
    let parsed_empty = matches!(
        serde_yaml::from_str::<serde_yaml::Value>(source_patch),
        Ok(serde_yaml::Value::Sequence(ref items)) if items.is_empty()
    ) || matches!(
        serde_yaml::from_str::<serde_yaml::Value>(source_patch),
        Ok(serde_yaml::Value::Null)
    );
    let mut out = if parsed_empty || meaningful.is_empty() || matches!(meaningful.as_slice(), ["[]"]) {
        String::new()
    } else {
        let mut base = source_patch.to_string();
        if !base.ends_with('\n') {
            base.push('\n');
        }
        base
    };
    out.push_str(&yaml);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

pub(crate) fn ensure_remote_window_profile_at(
    profiles_root: &Path,
    source_id: &str,
    remote_config: &serde_json::Value,
) -> Result<(), String> {
    fs_guard::validate_id(source_id)?;
    if is_remote_window_profile(source_id) {
        return Err("REMOTE_WINDOW_SOURCE_INVALID: cannot clone the Remote device window profile".to_string());
    }
    let src_dir = fs_guard::join_safe(profiles_root, source_id)?;
    if !src_dir.is_dir() {
        return Err(format!("PROFILE_NOT_FOUND: profile {source_id} does not exist"));
    }
    let dst_dir = profiles_root.join(REMOTE_WINDOW_PROFILE);
    let signature = profile_source_signature(&src_dir)?;
    if !remote_profile_current(&dst_dir, source_id, &signature) {
        if dst_dir.exists() {
            let target = fs_guard::safe_remove_target(profiles_root, REMOTE_WINDOW_PROFILE)?;
            fs::remove_dir_all(&target).map_err(|e| format!("REMOTE_WINDOW_PROFILE_CLEANUP: {e}"))?;
        }
        copy_dir_tree(&src_dir, &dst_dir)?;
        crate::service::migrate::purge_carried_pnpm_metadata(&dst_dir);
        rewrite_manifest_name(&dst_dir, "remote-window")?;
        let marker = serde_json::json!({ "source": source_id, "signature": signature });
        let marker_raw = serde_json::to_string_pretty(&marker)
            .map_err(|e| format!("REMOTE_WINDOW_MARKER_RENDER: {e}"))?;
        fs::write(dst_dir.join(".remote-source.json"), marker_raw)
            .map_err(|e| format!("REMOTE_WINDOW_MARKER_WRITE: {e}"))?;
    }
    let source_patch = fs::read_to_string(src_dir.join("cordis.patch.yml")).unwrap_or_default();
    let patch = remote_window_patch(&source_patch, remote_config)?;
    fs::write(dst_dir.join("cordis.patch.yml"), patch)
        .map_err(|e| format!("REMOTE_WINDOW_PATCH_WRITE: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod remote_window_tests {
    use super::*;

    fn config() -> serde_json::Value {
        serde_json::json!({
            "enabled": true,
            "role": "host",
            "serverUrl": "https://server.example",
            "hostControl": { "enabled": true },
            "codex": { "enabled": true, "binary": "codex" },
            "acp": { "enabled": true, "backends": [] }
        })
    }

    #[test]
    fn remote_window_patch_appends_host_control_override_and_preserves_existing_entries() {
        let patch = remote_window_patch("# empty\n[]\n", &config()).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&patch).unwrap();
        let rows = parsed.as_sequence().unwrap();
        assert_eq!(rows.len(), 1);
        let row = rows[0].as_mapping().unwrap();
        assert_eq!(row["id"].as_str(), Some("ds-harness-remote"));
        assert_eq!(row["config"]["hostControl"]["enabled"], serde_yaml::Value::Bool(false));
        assert_eq!(row["config"]["serverUrl"].as_str(), Some("https://server.example"));

        let inline = remote_window_patch("# empty\n[] # inline comment\n", &config()).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&inline).unwrap();
        assert_eq!(parsed.as_sequence().unwrap().len(), 1);

        let existing = "- id: other\n  config:\n    keep: true\n";
        let patch = remote_window_patch(existing, &config()).unwrap();
        let parsed: serde_yaml::Value = serde_yaml::from_str(&patch).unwrap();
        let rows = parsed.as_sequence().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"].as_str(), Some("other"));
        assert_eq!(rows[0]["config"]["keep"], serde_yaml::Value::Bool(true));
        assert_eq!(rows[1]["id"].as_str(), Some("ds-harness-remote"));
    }

    #[test]
    fn remote_window_profile_clones_source_and_refreshes_when_source_changes() {
        let root = std::env::temp_dir().join(format!("dsh-remote-window-profile-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let profiles_root = root.join("profiles");
        let source = profiles_root.join("desktop");
        fs::create_dir_all(source.join("node_modules/ds-harness-remote")).unwrap();
        fs::write(
            source.join("package.json"),
            r#"{"name":"dsh-profile-desktop","private":true}"#,
        )
        .unwrap();
        fs::write(source.join("cordis.patch.yml"), "[]\n").unwrap();
        fs::write(
            source.join("node_modules/ds-harness-remote/package.json"),
            r#"{"name":"ds-harness-remote","version":"1.0.0"}"#,
        )
        .unwrap();

        ensure_remote_window_profile_at(&profiles_root, "desktop", &config()).unwrap();
        let dst = profiles_root.join(REMOTE_WINDOW_PROFILE);
        assert!(dst.join("package.json").is_file());
        assert!(dst.join(".remote-source.json").is_file());
        let manifest = fs::read_to_string(dst.join("package.json")).unwrap();
        assert!(manifest.contains("dsh-profile-remote-window"));
        let patch = fs::read_to_string(dst.join("cordis.patch.yml")).unwrap();
        assert!(patch.contains("ds-harness-remote"));
        assert!(patch.contains("hostControl"));

        fs::write(
            source.join("package.json"),
            r#"{"name":"dsh-profile-desktop","private":true,"dependencies":{"new":"1"}}"#,
        )
        .unwrap();
        fs::write(source.join("node_modules/new.txt"), "copied\n").unwrap();
        ensure_remote_window_profile_at(&profiles_root, "desktop", &config()).unwrap();
        assert!(dst.join("node_modules/new.txt").is_file());
        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dst.join("package.json")).unwrap()).unwrap();
        assert_eq!(manifest["dependencies"]["new"], "1");

        assert!(ensure_remote_window_profile_at(
            &profiles_root,
            REMOTE_WINDOW_PROFILE,
            &config()
        )
        .is_err());
        let _ = fs::remove_dir_all(&root);
    }
}

/// 解析下一个未占用的自动递增 id（base → base-1 → base-2 …，上限 1000）。
fn next_profile_id(profiles_root: &Path, base: &str) -> Result<String, String> {
    let mut n = 1;
    loop {
        if n > 1000 {
            return Err("PROFILE_CLONE_EXHAUSTED: too many clones".to_string());
        }
        let candidate = format!("{base}-{n}");
        if !profiles_root.join(&candidate).is_dir() {
            return Ok(candidate);
        }
        n += 1;
    }
}

/// 递归复制目录树到全新目标（跳过 profile 根下隐藏目录，保留 `.npmrc`）。
///
/// 顶层目录串行创建后，同级条目用 rayon `par_iter` 并行处理：目录递归、文件
/// `fs::copy` 并发执行，大幅加速大档案（含 node_modules）的克隆。
fn copy_dir_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("COPY_MKDIR: {e}"))?;
    let read_dir = fs::read_dir(src).map_err(|e| format!("COPY_READ: {e}"))?;
    let entries: Vec<_> = read_dir
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("COPY_ENTRY: {e}"))?;
    entries
        .par_iter()
        .try_for_each(|entry| -> Result<(), String> {
            let name = entry.file_name();
            // 仅跳过运行时产物（不随克隆迁移）
            if let Some(s) = name.to_str()
                && (crate::config::HARNESS_PID_MARKER_NAMES.contains(&s) || s == ".backups")
            {
                return Ok(());
            }
            let src_path = entry.path();
            let dst_path = dst.join(&name);
            let ty = entry.file_type().map_err(|e| format!("COPY_TYPE: {e}"))?;
            if ty.is_symlink() {
                // 保留符号链接原样（如 node_modules/.bin 下的可执行链接）
                let target =
                    std::fs::read_link(&src_path).map_err(|e| format!("COPY_LINK_READ: {e}"))?;
                copy_symlink(&src_path, &target, &dst_path)?;
            } else if ty.is_dir() {
                copy_dir_tree(&src_path, &dst_path)?;
            } else if ty.is_file() {
                fs::copy(&src_path, &dst_path).map_err(|e| format!("COPY_FILE: {e}"))?;
            }
            Ok(())
        })?;
    Ok(())
}

/// 在目标位置重建一条符号链接（指向原链接相同的目标）。
#[cfg(unix)]
fn copy_symlink(_src: &Path, target: &Path, dst: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, dst).map_err(|e| format!("COPY_LINK_CREATE: {e}"))
}

/// 在目标位置重建符号链接；无 symlink 权限时用目录联接或复制目标文件兜底。
#[cfg(windows)]
fn copy_symlink(src: &Path, target: &Path, dst: &Path) -> Result<(), String> {
    let resolved = if target.is_absolute() {
        target.to_path_buf()
    } else {
        src.parent().unwrap_or_else(|| Path::new("")).join(target)
    };
    if resolved.is_dir() {
        if std::os::windows::fs::symlink_dir(&resolved, dst).is_ok() {
            return Ok(());
        }
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dst)
            .arg(&resolved)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if matches!(status, Ok(status) if status.success()) {
            return Ok(());
        }
        log::warn!(
            "copy_symlink junction failed for {} -> {}",
            dst.display(),
            resolved.display()
        );
        return Ok(());
    }
    if resolved.is_file() {
        if std::os::windows::fs::symlink_file(&resolved, dst).is_ok() {
            return Ok(());
        }
        if fs::copy(&resolved, dst).is_ok() {
            return Ok(());
        }
    }
    let _ = std::os::windows::fs::symlink_dir(&resolved, dst)
        .or_else(|_| std::os::windows::fs::symlink_file(&resolved, dst))
        .map_err(|e| log::warn!("copy_symlink failed for {}: {e}", dst.display()));
    Ok(())
}

/// 重写克隆/改名档案 manifest 的 `name` 字段为 `dsh-profile-<new-id>`。
///
/// 走 [`rewrite_manifest_name_atomic`] 的「同目录临时文件 + rename」原子替换：
/// 直接 `fs::write` 会先截断原文件，写入中途崩溃/断电就留下一份空的或截断的
/// `package.json`，而截断的清单不在自愈范围内（可能承载用户数据，只报错不重建），
/// 等于把可恢复状态变成永久不可恢复。
fn rewrite_manifest_name(dir: &Path, new_id: &str) -> Result<(), String> {
    let path = dir.join("package.json");
    let content = fs::read_to_string(&path).map_err(|e| format!("MANIFEST_READ: {e}"))?;
    let mut manifest: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| format!("MANIFEST_PARSE: {e}"))?;
    if let Some(obj) = manifest.as_object_mut() {
        obj.insert(
            "name".to_string(),
            serde_json::Value::String(format!("dsh-profile-{new_id}")),
        );
    }
    rewrite_manifest_name_atomic(&path, &manifest)
}

/// 同目录临时文件 + rename 原子替换写入档案清单（调用方决定错误码前缀）。
fn rewrite_manifest_name_atomic(path: &Path, manifest: &serde_json::Value) -> Result<(), String> {
    let content =
        serde_json::to_string_pretty(manifest).map_err(|e| format!("MANIFEST_RENDER: {e}"))?;
    atomic_write(path, &format!("{content}\n"), "MANIFEST_WRITE")
}

/// 初始化档案目录：与官方 `dsh-app-boot::initProfile` 的产物一致
/// 官方 `initProfile` 形态的档案清单（web 模板 bundles + 桌面端默认官方 bundle）。
fn web_profile_manifest(id: &str) -> serde_json::Value {
    let bundles: Vec<&str> = WEB_PROFILE_BUNDLES
        .iter()
        .chain(DESKTOP_DEFAULT_BUNDLES.iter())
        .copied()
        .collect();
    serde_json::json!({
        "name": format!("dsh-profile-{id}"),
        "private": true,
        "dependencies": {},
        "dsh": { "profile": { "bundles": bundles } }
    })
}

fn plugin_market_entry_yaml() -> String {
    format!(
        "- id: {PLUGIN_MARKET_ENTRY_ID}\n  config:\n    indexes:\n      - {DEFAULT_PLUGIN_MARKET_INDEX}\n"
    )
}

/// 首次播种时向档案补丁层追加默认插件市场配置；已有 `plugin-market` 条目
/// （用户改过源或停用）时保持原样，避免与设置页的写入互相覆盖。
fn ensure_profile_market_index(dir: &Path) -> Result<bool, String> {
    let patch_path = dir.join("cordis.patch.yml");
    let entry_yaml = plugin_market_entry_yaml();
    let content = match fs::read_to_string(&patch_path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let header = PROFILE_PATCH_TEMPLATE.strip_suffix("[]\n").unwrap_or("");
            atomic_write(&patch_path, &format!("{header}{entry_yaml}"), "PROFILE_PATCH_WRITE")?;
            log::info!(
                "Profile patch seeded with the default plugin market index: {}",
                patch_path.display()
            );
            return Ok(true);
        }
        Err(error) => {
            return Err(format!(
                "PROFILE_PATCH_READ_FAILED: {}: {error}",
                patch_path.display()
            ))
        }
    };
    let document = if content.trim().is_empty() {
        Value::Sequence(Vec::new())
    } else {
        let parsed = crate::service::plugin::parse_patch_layer(&content)
            .map_err(|e| format!("PROFILE_PATCH_PARSE_FAILED: {e}"))?;
        match parsed {
            Value::Sequence(_) => parsed,
            Value::Null => Value::Sequence(Vec::new()),
            _ => {
                return Err(
                    "PROFILE_PATCH_NOT_ARRAY: cordis.patch.yml must be a top-level array"
                        .to_string(),
                )
            }
        }
    };
    let Value::Sequence(entries) = &document else {
        unreachable!();
    };
    if entries
        .iter()
        .any(|entry| entry.get("id").and_then(Value::as_str) == Some(PLUGIN_MARKET_ENTRY_ID))
    {
        return Ok(false);
    }
    let rendered = if entries.is_empty() {
        let kept: Vec<&str> = content
            .lines()
            .filter(|line| {
                let trimmed = line.trim();
                trimmed != "[]"
                    && !trimmed
                        .strip_prefix("[]")
                        .is_some_and(|rest| rest.trim_start().starts_with('#'))
            })
            .collect();
        let mut out = kept.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&entry_yaml);
        out
    } else {
        let block = content
            .lines()
            .find(|line| {
                let trimmed = line.trim();
                !trimmed.is_empty() && !trimmed.starts_with('#')
            })
            .is_some_and(|line| line.trim_start().starts_with('-'));
        if block {
            let mut out = content.clone();
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&entry_yaml);
            out
        } else {
            let mut next = entries.clone();
            let entry: Value = serde_yaml::from_str(&entry_yaml)
                .map_err(|e| format!("PROFILE_PATCH_RENDER_FAILED: {e}"))?;
            if let Value::Sequence(mut rows) = entry {
                next.append(&mut rows);
            }
            crate::service::plugin::render_patch_layer(&Value::Sequence(next))
                .map_err(|e| format!("PROFILE_PATCH_RENDER_FAILED: {e}"))?
        }
    };
    atomic_write(&patch_path, &rendered, "PROFILE_PATCH_WRITE")?;
    log::info!(
        "Profile patch seeded with the default plugin market index: {}",
        patch_path.display()
    );
    Ok(true)
}

fn defaults_seeded(dir: &Path) -> bool {
    dir.join(PROFILE_DEFAULTS_MARKER).is_file()
}

fn mark_defaults_seeded(dir: &Path) -> Result<bool, String> {
    if defaults_seeded(dir) {
        return Ok(false);
    }
    fs::create_dir_all(dir).map_err(|e| format!("PROFILE_DEFAULTS_MARKER_MKDIR: {e}"))?;
    atomic_write(
        &dir.join(PROFILE_DEFAULTS_MARKER),
        PROFILE_DEFAULTS_MARKER_CONTENT,
        "PROFILE_DEFAULTS_MARKER_WRITE",
    )?;
    Ok(true)
}

/// 补齐 web 核心层，并在首次迁移时播种桌面端默认官方 bundle 及默认插件市场
/// 目录源；禁用与内置调度冲突的历史官方实验 bundle，不卸载依赖。
/// 默认 bundle 和市场源只播种一次：之后的启动、升级或重复准备只保留用户当前
/// 选择，用户关闭官方默认 bundle 后不会被自动恢复。
/// 非 web 档案保持原样；损坏清单报错，不静默重建。返回是否修改了档案文件。
fn ensure_profile_core_bundles(dir: &Path, id: &str) -> Result<bool, String> {
    let manifest_path = dir.join("package.json");
    let mut manifest: serde_json::Value = match fs::read_to_string(&manifest_path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| {
            format!(
                "PROFILE_MANIFEST_PARSE_FAILED: {}: {e}",
                manifest_path.display()
            )
        })?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).map_err(|e| format!("PROFILE_MKDIR: {e}"))?;
            let manifest = web_profile_manifest(id);
            write_profile_manifest_file(&manifest_path, &manifest)?;
            log::info!(
                "Profile manifest created with the official web template: {}",
                manifest_path.display()
            );
            ensure_profile_market_index(dir)?;
            mark_defaults_seeded(dir)?;
            return Ok(true);
        }
        Err(error) => {
            return Err(format!(
                "PROFILE_MANIFEST_READ_FAILED: {}: {error}",
                manifest_path.display()
            ))
        }
    };

    let existing = manifest
        .pointer("/dsh/profile/bundles")
        .and_then(serde_json::Value::as_array);
    let current: Vec<String> = existing
        .map(|bundles| {
            bundles
                .iter()
                .filter_map(|bundle| bundle.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Some(foreign) = current
        .iter()
        .find(|bundle| NON_WEB_SURFACE_BUNDLES.contains(&bundle.as_str()))
    {
        log::warn!(
            "PROFILE_CORE_BUNDLES_SKIPPED: profile {id} is a non-web dsh surface ({foreign}); \
             leaving {} untouched (the web layer would duplicate loader entries)",
            manifest_path.display()
        );
        return Ok(false);
    }

    let seeded = defaults_seeded(dir);
    // 历史实验调度若排在桌面调度后，禁用覆写会落空；直接关闭组合包，不改核心加载器。
    // 首次迁移把默认官方 bundle 播种到核心层之后；之后只保留用户当前的列表，
    // 用户移除或关闭的默认 bundle 不再补回。
    let mut desired: Vec<String> = WEB_PROFILE_BUNDLES
        .iter()
        .map(|bundle| (*bundle).to_string())
        .collect();
    if !seeded {
        desired.extend(DESKTOP_DEFAULT_BUNDLES.iter().map(|bundle| (*bundle).to_string()));
    }
    desired.extend(
        current
            .iter()
            .filter(|bundle| {
                !WEB_PROFILE_BUNDLES.contains(&bundle.as_str())
                    && (seeded || !DESKTOP_DEFAULT_BUNDLES.contains(&bundle.as_str()))
                    && bundle.as_str() != "@deepseek-ai/dsh-experimental-schedule-bundle"
            })
            .cloned(),
    );
    if existing.is_some() && current == desired {
        if seeded {
            return Ok(false);
        }
        ensure_profile_market_index(dir)?;
        return mark_defaults_seeded(dir);
    }

    let root = manifest
        .as_object_mut()
        .ok_or_else(|| format!("PROFILE_MANIFEST_NOT_OBJECT: {}", manifest_path.display()))?;
    let dsh = root
        .entry("dsh".to_string())
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            format!(
                "PROFILE_MANIFEST_DSH_NOT_OBJECT: {}",
                manifest_path.display()
            )
        })?;
    let profile = dsh
        .entry("profile".to_string())
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| {
            format!(
                "PROFILE_MANIFEST_PROFILE_NOT_OBJECT: {}",
                manifest_path.display()
            )
        })?;
    profile.insert("bundles".to_string(), serde_json::json!(desired));
    write_profile_manifest_file(&manifest_path, &manifest)?;
    log::warn!(
        "PROFILE_CORE_BUNDLES_RESTORED: profile {id} web bundles normalized from {:?} to {:?} in {}",
        current,
        desired,
        manifest_path.display()
    );
    if !seeded {
        ensure_profile_market_index(dir)?;
        mark_defaults_seeded(dir)?;
    }
    Ok(true)
}

/// 写回档案清单（pretty JSON + 尾换行，与 dsh `initProfile` 产物形态一致）。
///
/// 同目录临时文件 + rename 原子替换（与 `service::plugin::internal` 的清单写回同
/// 一策略）：写入中途崩溃/断电不会留下截断的 `package.json`——不可解析的清单不在
/// 自愈范围内（可能承载用户数据，只报错不重建），截断即等于把可恢复状态变成
/// 永久不可恢复。
fn write_profile_manifest_file(path: &Path, manifest: &serde_json::Value) -> Result<(), String> {
    let content = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("PROFILE_MANIFEST_RENDER: {e}"))?;
    atomic_write(path, &format!("{content}\n"), "PROFILE_MANIFEST_WRITE")
}

/// 同目录临时文件 + rename 的原子替换写入：写临时文件失败或 rename 失败都清理
/// 临时文件并返回 `<code>: <原因>`。写入中途崩溃/断电不会留下截断的目标文件。
fn atomic_write(path: &Path, content: &str, code: &str) -> Result<(), String> {
    let temp = path.with_extension(format!("json.profile.{}.tmp", std::process::id()));
    if let Err(e) = fs::write(&temp, content) {
        let _ = fs::remove_file(&temp);
        return Err(format!("{code}: {e}"));
    }
    if let Err(e) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(format!("{code}: {e}"));
    }
    Ok(())
}

/// spawn dsh 之前调用：确保当前档案带上桌面端内嵌 web UI 依赖的核心 bundle 层。
///
/// 返回是否发生了补齐。`web` 等官方模板档案缺失时交由 dsh 按模板初始化（这里
/// 不抢先建目录）；档案已存在但缺核心层（issue #452 的「只有 dsh-base + 插件」
/// 形态：宿主不提供 webServer/connection，内置插件恒为 pending，服务必然启动
/// 失败）时补齐并写回，令本轮启动即可恢复。
pub fn ensure_active_profile_core_bundles(app_handle: &AppHandle) -> Result<bool, String> {
    prepare_at(
        &config::get_dsh_data_path(app_handle),
        &active_profile(app_handle),
    )
}

pub(crate) fn prepare_at(data_home: &Path, id: &str) -> Result<bool, String> {
    let dir = fs_guard::join_safe(&data_home.join("profiles"), id)?;
    if !dir.is_dir() {
        return Ok(false);
    }
    ensure_profile_core_bundles(&dir, id)
}

/// 初始化档案目录：与官方 `dsh-app-boot::initProfile` 的产物一致
/// （web 模板 bundles；已有文件绝不覆盖，重跑为 no-op），并补齐既有清单缺失的
/// 核心 web bundle 层（见 [`ensure_profile_core_bundles`]）。
fn init_profile_dir(dir: &Path, id: &str) -> Result<(), String> {
    // 建目录 + 真实写入探测：目录已存在但属主不是当前用户时（issue #466，典型：
    // 此前用 sudo 运行过 dsh），std 的 `create_dir_all` 会直接返回 Ok，直到后面
    // 写清单才以裸 EACCES 失败——`PROFILE_MKDIR: Permission denied` 报的就是这条
    // 路径。用 perm 的探测把「不可写 + 属主 + chown 命令」在最早一步给出。
    crate::service::perm::ensure_dir_writable(dir, "PROFILE_MKDIR")?;

    ensure_profile_core_bundles(dir, id)?;

    let patch_path = dir.join("cordis.patch.yml");
    if !patch_path.exists() {
        fs::write(&patch_path, PROFILE_PATCH_TEMPLATE)
            .map_err(|e| format!("PROFILE_PATCH_WRITE: {e}"))?;
    }

    let workspace_path = dir.join("pnpm-workspace.yaml");
    if !workspace_path.exists() {
        fs::write(&workspace_path, PROFILE_PNPM_WORKSPACE)
            .map_err(|e| format!("PROFILE_WORKSPACE_WRITE: {e}"))?;
    }

    // pnpm 无 TTY 环境重装/更新会触发交互确认（ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY），
    // 与 ensure_profile_npmrc 一致地预写 .npmrc（幂等，绝不覆盖已有配置）。
    let npmrc_path = dir.join(".npmrc");
    let npmrc_existing = fs::read_to_string(&npmrc_path).unwrap_or_default();
    if !npmrc_existing
        .lines()
        .any(|l| l.trim() == "confirmModulesPurge=false")
    {
        let mut content = npmrc_existing;
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str("confirmModulesPurge=false\n");
        fs::write(&npmrc_path, content).map_err(|e| format!("PROFILE_NPMRC_WRITE: {e}"))?;
    }

    Ok(())
}

#[cfg(test)]
mod clone_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// 在 profiles 根目录下构造一个最小源档案目录，返回其路径。
    fn scaffold_source(root: &Path, id: &str) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"dsh-profile-{id}","private":true}}"#),
        )
        .unwrap();
        std::fs::write(dir.join("cordis.patch.yml"), "# patch\n[]\n").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/deep.txt"), "nested content").unwrap();
        dir
    }

    #[test]
    fn clone_produces_independent_copy_with_incremented_name() {
        let tmp = std::env::temp_dir().join(format!("dsh-clone-ok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");
        let source = scaffold_source(&root, "web");
        std::fs::write(source.join(".harness.pid"), "12345").unwrap();
        std::fs::write(source.join(".harness-nightly.pid"), "23456").unwrap();

        let profile = clone_with_root(&root, "web", None).unwrap();
        assert_eq!(profile.id, "web-1");
        assert!(!profile.default);
        assert!(!profile.active);

        let dst = root.join("web-1");
        assert!(dst.is_dir(), "cloned dir must exist");
        assert!(dst.join("package.json").is_file());
        assert!(dst.join("cordis.patch.yml").is_file());
        assert!(dst.join("sub/deep.txt").is_file());
        assert!(!dst.join(".harness.pid").exists());
        assert!(!dst.join(".harness-nightly.pid").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn clone_skips_taken_names() {
        let tmp = std::env::temp_dir().join(format!("dsh-clone-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");
        scaffold_source(&root, "web");
        std::fs::create_dir_all(root.join("web-1")).unwrap();
        std::fs::write(
            root.join("web-1/package.json"),
            r#"{"name":"dsh-profile-web-1"}"#,
        )
        .unwrap();

        let profile = clone_with_root(&root, "web", None).unwrap();
        assert_eq!(profile.id, "web-2");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn clone_rewrites_manifest_name() {
        let tmp = std::env::temp_dir().join(format!("dsh-clone-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");
        scaffold_source(&root, "web");

        let profile = clone_with_root(&root, "web", None).unwrap();
        let dst = root.join(&profile.id);
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["name"], format!("dsh-profile-{}", profile.id));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn clone_rejects_traversal_id() {
        let tmp = std::env::temp_dir().join(format!("dsh-clone-traversal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");
        scaffold_source(&root, "web");

        let err = clone_with_root(&root, "..", None).unwrap_err();
        assert!(
            err.contains("INVALID_ID") || err.contains("INVALID"),
            "expected traversal rejection, got: {err}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn clone_of_missing_source_returns_not_found() {
        let tmp = std::env::temp_dir().join(format!("dsh-clone-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");

        let err = clone_with_root(&root, "nonexistent", None).unwrap_err();
        assert!(
            err.contains("PROFILE_NOT_FOUND"),
            "expected PROFILE_NOT_FOUND, got: {err}"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn clone_purges_carried_pnpm_metadata() {
        let tmp = std::env::temp_dir().join(format!("dsh-clone-pnpm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");
        scaffold_source(&root, "web");
        let nm = root.join("web/node_modules");
        std::fs::create_dir_all(&nm).unwrap();
        std::fs::write(
            nm.join(".modules.yaml"),
            "lockfileVersion: '9.0'\nstoreDir: /old/store\n",
        )
        .unwrap();

        let profile = clone_with_root(&root, "web", None).unwrap();
        let dst_nm = root.join(&profile.id).join("node_modules");
        assert!(dst_nm.is_dir(), "node_modules should be copied");
        assert!(
            !dst_nm.join(".modules.yaml").exists(),
            "carried .modules.yaml must be purged"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_at_rereads_the_explicit_profile_without_creating_missing_directories() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("profiles/beta");
        assert!(!prepare_at(home.path(), "beta").unwrap());
        assert!(!dir.exists());
        assert!(prepare_at(home.path(), "../beta")
            .unwrap_err()
            .starts_with("INVALID_ID:"));

        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("package.json");
        fs::write(
            &path,
            r#"{"dependencies":{"user-plugin":"1.0.0"},"dsh":{"profile":{"bundles":["user-plugin"]}}}"#,
        )
        .unwrap();
        let patch = dir.join("cordis.patch.yml");
        fs::write(&patch, "# user patch\n[] # inline comment\n").unwrap();
        assert!(prepare_at(home.path(), "beta").unwrap());
        let repaired = fs::read_to_string(&path).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&repaired).unwrap();
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-tool-worktree",
                "@deepseek-ai/dsh-experimental-plugin-market-bundle",
                "user-plugin"
            ])
        );
        assert_eq!(manifest["dependencies"]["user-plugin"], "1.0.0");
        assert!(!prepare_at(home.path(), "beta").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), repaired);

        fs::write(&path, "{ broken").unwrap();
        assert!(prepare_at(home.path(), "beta")
            .unwrap_err()
            .starts_with("PROFILE_MANIFEST_PARSE_FAILED:"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");
        assert_eq!(
            fs::read_to_string(patch).unwrap(),
            format!(
                "# user patch\n- id: plugin-market\n  config:\n    indexes:\n      - {DEFAULT_PLUGIN_MARKET_INDEX}\n"
            )
        );
    }

    #[test]
    fn normalize_id_lowercases_and_joins() {
        assert_eq!(normalize_profile_id("My Work Space"), "my-work-space");
        assert_eq!(normalize_profile_id("  dev--stage  "), "dev-stage");
        assert_eq!(normalize_profile_id("中文档案"), "");
        assert_eq!(normalize_profile_id("a_b-c"), "a-b-c");
    }

    #[test]
    fn parse_workspace_document_accepts_a_single_document() {
        let (value, normalized) =
            parse_workspace_document("packages:\n  - .\nnodeLinker: hoisted\n").unwrap();
        assert!(!normalized);
        assert_eq!(
            value.get("nodeLinker").and_then(Value::as_str),
            Some("hoisted")
        );
    }

    /// issue #526：手工/工具拼接出的 `---` 多文档文件必须被归一化成单文档，
    /// 否则 pnpm 与 serde_yaml 都读不了，插件安装在启动阶段直接失败。
    #[test]
    fn parse_workspace_document_merges_multiple_documents() {
        let multi = "packages:\n  - .\nnodeLinker: hoisted\n---\nautoInstallPeers: false\n";
        let (value, normalized) = parse_workspace_document(multi).unwrap();

        assert!(normalized, "多文档必须标记为需要回写，否则 pnpm 仍读不了");
        let mapping = value.as_mapping().unwrap();
        assert_eq!(mapping.len(), 3, "{mapping:?}");
        assert_eq!(
            value
                .get("packages")
                .and_then(Value::as_sequence)
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(
            value.get("autoInstallPeers").and_then(Value::as_bool),
            Some(false)
        );
    }

    /// 后者覆盖前者：多文档合并按 YAML「后写覆盖」直觉。
    #[test]
    fn parse_workspace_document_later_document_wins() {
        let (value, normalized) =
            parse_workspace_document("nodeLinker: hoisted\n---\nnodeLinker: isolated\n").unwrap();
        assert!(normalized);
        assert_eq!(
            value.get("nodeLinker").and_then(Value::as_str),
            Some("isolated")
        );
    }

    /// 非映射文档（序列/标量）无法安全合并，保留原始解析错误。
    #[test]
    fn parse_workspace_document_rejects_non_mapping_documents() {
        assert!(parse_workspace_document("a: 1\n---\n- not\n- a\n- map\n").is_err());
    }

    /// 真正的语法错误（issue #49 的重复映射键）不能被当成「多文档」而带病归一化。
    #[test]
    fn parse_workspace_document_keeps_real_syntax_errors() {
        let duplicate = "allowBuilds:\n  node-pty: true\n  node-pty: true\n";
        assert!(parse_workspace_document(duplicate).is_err());
    }

    #[test]
    fn release_age_excludes_merge_every_exact_package_without_expanding_ranges() {
        let dir = std::env::temp_dir().join(format!("dsh-policy-merge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("pnpm-workspace.yaml");
        std::fs::write(&path, "packages:\n  - .\nnodeLinker: hoisted\nminimumReleaseAgeExclude:\n  - foo@^1.0.0\n  - '@scope/pkg@2.0.0'\n  - foo@1.2.3\n  - foo@1.2.3 || 1.3.0\n  - '@scope/pkg@2.1.0'\n  - '@scope/*@3.0.0'\n  - '@scope/other@3.1.0'\n  - zod@4.4.3\n").unwrap();
        release_age_excludes_at(&dir, &["zod@4.4.3".to_string()]).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        let document: Value = serde_yaml::from_str(&first).unwrap();
        let entries: Vec<&str> = document["minimumReleaseAgeExclude"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|entry| entry.as_str().unwrap())
            .collect();
        assert_eq!(
            entries,
            vec![
                "foo@^1.0.0 || 1.2.3 || 1.3.0",
                "@scope/pkg@2.0.0 || 2.1.0",
                "@scope/*@3.0.0",
                "@scope/other@3.1.0",
                "zod@4.4.3"
            ]
        );
        assert_eq!(document["nodeLinker"].as_str(), Some("hoisted"));
        release_age_excludes_at(
            &dir,
            &["foo@1.4.0".to_string(), "@scope/pkg@2.1.0".to_string()],
        )
        .unwrap();
        let merged = std::fs::read_to_string(&path).unwrap();
        let document: Value = serde_yaml::from_str(&merged).unwrap();
        assert_eq!(
            document["minimumReleaseAgeExclude"][0].as_str(),
            Some("foo@^1.0.0 || 1.2.3 || 1.3.0 || 1.4.0")
        );
        release_age_excludes_at(&dir, &["zod@4.4.3".to_string(), "foo@1.4.0".to_string()]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), merged);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn release_age_excluded_reads_exact_or_branches_not_ranges_or_other_packages() {
        let sequence: Value = serde_yaml::from_str(
            "- foo@^1.0.0 || 1.2.3 || 1.3.0\n- '@scope/pkg@2.0.0 || 2.1.0'\n- '@scope/*@3.0.0'\n",
        )
        .unwrap();
        let sequence = sequence.as_sequence().unwrap();
        for entry in [
            "foo@1.2.3",
            "foo@1.3.0",
            "@scope/pkg@2.0.0",
            "@scope/pkg@2.1.0",
        ] {
            assert!(release_age_excluded(sequence, entry), "{entry}");
        }
        for entry in [
            "foo@1.1.0",
            "foo@1.2.30",
            "foo@1.4.0",
            "@scope/other@2.1.0",
            "@scope/other@3.0.0",
        ] {
            assert!(!release_age_excluded(sequence, entry), "{entry}");
        }
    }

    #[test]
    fn display_name_strips_manifest_prefix() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // 无 manifest → 回落 id
        assert_eq!(manifest_display_name(&dir, "beta"), "Beta");
        // manifest 带 dsh-profile- 前缀 → 剥离后首字母大写
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"dsh-profile-beta","private":true}"#,
        )
        .unwrap();
        assert_eq!(manifest_display_name(&dir, "beta"), "Beta");
        // 非标准 name → 原样
        std::fs::write(dir.join("package.json"), r#"{"name":"my-profile"}"#).unwrap();
        assert_eq!(manifest_display_name(&dir, "beta"), "My-profile");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn init_profile_dir_scaffolds_official_shape() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        init_profile_dir(&dir, "beta").unwrap();

        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["name"], "dsh-profile-beta");
        assert_eq!(manifest["dependencies"], serde_json::json!({}));
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app", "@deepseek-ai/dsh-experimental-tool-worktree", "@deepseek-ai/dsh-experimental-plugin-market-bundle"])
        );
        assert!(dir.join("cordis.patch.yml").is_file());
        let patch = std::fs::read_to_string(dir.join("cordis.patch.yml")).unwrap();
        assert!(patch.contains(PLUGIN_MARKET_ENTRY_ID));
        assert!(patch.contains(DEFAULT_PLUGIN_MARKET_INDEX));
        assert!(dir.join("pnpm-workspace.yaml").is_file());
        let npmrc = std::fs::read_to_string(dir.join(".npmrc")).unwrap();
        assert!(npmrc.contains("confirmModulesPurge=false"));

        // 幂等：再次初始化不报错、不重复写 .npmrc
        init_profile_dir(&dir, "beta").unwrap();
        let npmrc2 = std::fs::read_to_string(dir.join(".npmrc")).unwrap();
        assert_eq!(npmrc, npmrc2);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn desktop_bootstrap_creates_official_shape_once() {
        let tmp = std::env::temp_dir().join(format!("dsh-profile-tauri-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");

        ensure_desktop_profile_with_root(&root).unwrap();
        assert_eq!(DESKTOP_PROFILE, "desktop");
        let dir = root.join(DESKTOP_PROFILE);
        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["name"], "dsh-profile-desktop");
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app", "@deepseek-ai/dsh-experimental-tool-worktree", "@deepseek-ai/dsh-experimental-plugin-market-bundle"])
        );
        assert!(dir.join("cordis.patch.yml").is_file());
        assert!(dir.join("pnpm-workspace.yaml").is_file());
        let npmrc = std::fs::read_to_string(dir.join(".npmrc")).unwrap();
        assert!(npmrc.contains("confirmModulesPurge=false"));

        // 幂等：目录已存在时直接复用，绝不覆盖或自动恢复用户改动
        std::fs::write(dir.join("cordis.patch.yml"), "# user edit\n[]\n").unwrap();
        ensure_desktop_profile_with_root(&root).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("cordis.patch.yml")).unwrap(),
            "# user edit\n[]\n"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn market_source_is_seeded_once_and_preserves_user_patch_entries() {
        let dir = tempfile::tempdir().unwrap();
        let manifest_path = dir.path().join("package.json");
        std::fs::write(
            &manifest_path,
            serde_json::to_string(&web_profile_manifest("tauri")).unwrap(),
        )
        .unwrap();
        let patch_path = dir.path().join("cordis.patch.yml");
        let original = "# user edits\n- id: ui-theme\n  config:\n    preference: dark\n";
        std::fs::write(&patch_path, original).unwrap();

        assert!(ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
        let seeded = std::fs::read_to_string(&patch_path).unwrap();
        assert!(seeded.starts_with(original));
        let parsed = crate::service::plugin::parse_patch_layer(&seeded).unwrap();
        let entries = parsed.as_sequence().unwrap();
        assert_eq!(entries.len(), 2);
        let market = entries
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(PLUGIN_MARKET_ENTRY_ID))
            .unwrap();
        assert_eq!(
            market
                .get("config")
                .and_then(|config| config.get("indexes"))
                .and_then(Value::as_sequence),
            Some(&vec![Value::String(DEFAULT_PLUGIN_MARKET_INDEX.to_string())])
        );

        assert!(!ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
        assert_eq!(std::fs::read_to_string(&patch_path).unwrap(), seeded);
    }

    #[test]
    fn market_source_respects_existing_plugin_market_entry() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            serde_json::to_string(&web_profile_manifest("tauri")).unwrap(),
        )
        .unwrap();
        let patch_path = dir.path().join("cordis.patch.yml");
        let original = "- id: plugin-market\n  config:\n    indexes:\n      - https://example.com/custom.json\n";
        std::fs::write(&patch_path, original).unwrap();

        assert!(ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
        assert_eq!(std::fs::read_to_string(&patch_path).unwrap(), original);
        assert!(!ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
        assert_eq!(std::fs::read_to_string(&patch_path).unwrap(), original);
    }

    #[test]
    fn market_source_leaves_broken_patch_untouched() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            serde_json::to_string(&web_profile_manifest("tauri")).unwrap(),
        )
        .unwrap();
        let patch_path = dir.path().join("cordis.patch.yml");
        let original = "not: [valid";
        std::fs::write(&patch_path, original).unwrap();

        let error = ensure_profile_core_bundles(dir.path(), "tauri").unwrap_err();
        assert!(error.starts_with("PROFILE_PATCH_PARSE_FAILED:"));
        assert_eq!(std::fs::read_to_string(&patch_path).unwrap(), original);
    }

    #[test]
    fn manifest_name_rewrite_is_atomic_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"dsh-profile-tauri","private":true,"dsh":{"profile":{"bundles":["@deepseek-ai/dsh-base","@deepseek-ai/dsh-web-app"]}}}"#,
        )
        .unwrap();

        rewrite_manifest_name(&dir, DESKTOP_PROFILE).unwrap();

        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["name"], "dsh-profile-desktop");
        // 其余字段逐字节保留（其它插件/补丁条目不受影响）
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app"])
        );
        let temps: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert!(temps.is_empty(), "temp files must be cleaned: {temps:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #452 回归：`dsh plugin add` 会把缺 `package.json` 的目录按
    /// `DEFAULT_PROFILE_BUNDLES`（只有 dsh-base）初始化，留下「缺 web 层」的档案；
    /// 引导必须把核心层补回列表最前，且不动用户/内置插件条目与其它字段。
    #[test]
    fn core_bundles_restored_before_plugin_entries_without_touching_other_fields() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-core-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "name": "dsh-profile-tauri",
            "private": true,
            "dependencies": { "dsh-tauri-archive": "link:C:/app/resources/node_modules/dsh-tauri-archive" },
            "dsh": { "profile": { "bundles": ["@deepseek-ai/dsh-base", "dsh-tauri-archive", "dsh-better-sidebar"] } }
        });
        std::fs::write(
            dir.join("package.json"),
            format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap()),
        )
        .unwrap();

        assert!(ensure_profile_core_bundles(&dir, "tauri").unwrap());

        let repaired: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap())
                .unwrap();
        // 核心层回到最前（顺序 = 补丁层应用顺序：base 先、web-app 后），用户插件保序
        assert_eq!(
            repaired["dsh"]["profile"]["bundles"],
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-tool-worktree",
                "@deepseek-ai/dsh-experimental-plugin-market-bundle",
                "dsh-tauri-archive",
                "dsh-better-sidebar"
            ])
        );
        // 依赖声明、名称等其它字段原样保留
        assert_eq!(repaired["name"], "dsh-profile-tauri");
        assert_eq!(
            repaired["dependencies"]["dsh-tauri-archive"],
            "link:C:/app/resources/node_modules/dsh-tauri-archive"
        );

        // 幂等：已含核心层的档案不再写盘（内容逐字节不变）
        let before = std::fs::read_to_string(dir.join("package.json")).unwrap();
        assert!(!ensure_profile_core_bundles(&dir, "tauri").unwrap());
        assert_eq!(
            std::fs::read_to_string(dir.join("package.json")).unwrap(),
            before
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn core_bundles_disable_legacy_official_schedule_without_removing_dependencies() {
        for bundles in [
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-tool-worktree",
                "dsh-tauri-archive",
                "user-plugin",
                "@deepseek-ai/dsh-experimental-schedule-bundle"
            ]),
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-schedule-bundle",
                "dsh-tauri-archive",
                "user-plugin",
                "@deepseek-ai/dsh-experimental-schedule-bundle"
            ]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("package.json");
            let mut expected = serde_json::json!({
                "name": "dsh-profile-tauri",
                "private": true,
                "dependencies": {
                    "@deepseek-ai/dsh-experimental-schedule-bundle": "0.2.0-rc.2",
                    "user-plugin": "1.0.0"
                },
                "dsh": { "profile": { "bundles": bundles, "custom": "keep" } }
            });
            std::fs::write(&path, serde_json::to_string(&expected).unwrap()).unwrap();
            expected["dsh"]["profile"]["bundles"] = serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-tool-worktree",
                "@deepseek-ai/dsh-experimental-plugin-market-bundle",
                "dsh-tauri-archive",
                "user-plugin"
            ]);

            assert!(ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
            let repaired = std::fs::read_to_string(&path).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&repaired).unwrap(),
                expected
            );
            assert!(!ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), repaired);
        }
    }

    #[test]
    fn official_default_bundles_are_seeded_once_and_respect_user_removal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.json");
        let original = serde_json::json!({
            "name": "dsh-profile-tauri",
            "private": true,
            "dependencies": {},
            "dsh": { "profile": { "bundles": [
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "user-plugin"
            ] } }
        });
        std::fs::write(&path, serde_json::to_string(&original).unwrap()).unwrap();

        assert!(ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
        let seeded: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            seeded["dsh"]["profile"]["bundles"],
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-tool-worktree",
                "@deepseek-ai/dsh-experimental-plugin-market-bundle",
                "user-plugin"
            ])
        );
        assert!(dir.path().join(PROFILE_DEFAULTS_MARKER).is_file());

        // 用户在官方插件页关闭默认 bundle，并移除默认市场配置
        let mut disabled = seeded.clone();
        disabled["dsh"]["profile"]["bundles"] = serde_json::json!([
            "@deepseek-ai/dsh-base",
            "@deepseek-ai/dsh-web-app",
            "user-plugin"
        ]);
        let disabled_raw = format!("{}\n", serde_json::to_string_pretty(&disabled).unwrap());
        std::fs::write(&path, &disabled_raw).unwrap();
        let patch_path = dir.path().join("cordis.patch.yml");
        let user_patch = "# user edit\n[]\n";
        std::fs::write(&patch_path, user_patch).unwrap();

        assert!(!ensure_profile_core_bundles(dir.path(), "tauri").unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), disabled_raw);
        assert_eq!(std::fs::read_to_string(&patch_path).unwrap(), user_patch);
    }

    /// 非 web 表面（CLI 的 headless/acp/sdk 档案）不参与 web 层补齐：web 层与其
    /// 存在同名 insert（`code-runtime`），叠加会 duplicate loader entry 硬崩溃。
    #[test]
    fn core_bundles_repair_skips_non_web_surfaces() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-surface-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let raw = r#"{"name":"dsh-profile-headless","private":true,"dependencies":{},"dsh":{"profile":{"bundles":["@deepseek-ai/dsh-base","@deepseek-ai/dsh-headless","@deepseek-ai/dsh-experimental-schedule-bundle"]}}}"#;
        std::fs::write(dir.join("package.json"), raw).unwrap();

        assert!(!ensure_profile_core_bundles(&dir, "headless").unwrap());
        assert_eq!(
            std::fs::read_to_string(dir.join("package.json")).unwrap(),
            raw,
            "non-web surface profile must stay untouched"
        );
        assert!(
            !dir.join("cordis.patch.yml").exists(),
            "non-web surface profile must not receive the plugin market source"
        );
        assert!(!dir.join(PROFILE_DEFAULTS_MARKER).exists());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 目录存在但清单缺失（初始化中断 / 外部 mkdir / 被清理）→ 补写官方 web 模板清单。
    #[test]
    fn core_bundles_seeded_when_manifest_is_missing() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!dir.join("package.json").exists());

        assert!(ensure_profile_core_bundles(&dir, "tauri").unwrap());

        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["name"], "dsh-profile-tauri");
        assert_eq!(manifest["private"], true);
        assert_eq!(manifest["dependencies"], serde_json::json!({}));
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app", "@deepseek-ai/dsh-experimental-tool-worktree", "@deepseek-ai/dsh-experimental-plugin-market-bundle"])
        );
        let patch = std::fs::read_to_string(dir.join("cordis.patch.yml")).unwrap();
        assert!(patch.contains(PLUGIN_MARKET_ENTRY_ID));
        assert!(patch.contains(DEFAULT_PLUGIN_MARKET_INDEX));

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 清单可损坏但可能承载用户数据：解析失败时只报错，绝不静默重建/改写。
    #[test]
    fn core_bundles_repair_refuses_to_clobber_corrupt_manifest() {
        let dir = std::env::temp_dir().join(format!("dsh-profile-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for raw in [
            "{ not json",
            "[]",
            r#"{"dsh":"x"}"#,
            r#"{"dsh":{"profile":"y"}}"#,
        ] {
            std::fs::write(dir.join("package.json"), raw).unwrap();
            assert!(
                ensure_profile_core_bundles(&dir, "tauri").is_err(),
                "corrupt manifest {raw:?} must be reported, not rewritten"
            );
            assert_eq!(
                std::fs::read_to_string(dir.join("package.json")).unwrap(),
                raw,
                "corrupt manifest {raw:?} must stay untouched"
            );
        }

        std::fs::remove_dir_all(&dir).ok();
    }

    /// 首装引导必须修复「目录已存在但缺 web 层」的半初始化档案（issue #452 形态）。
    #[test]
    fn desktop_bootstrap_repairs_partially_initialized_profile() {
        let tmp = std::env::temp_dir().join(format!("dsh-profile-partial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let root = tmp.join("profiles");
        let dir = root.join(DESKTOP_PROFILE);
        std::fs::create_dir_all(&dir).unwrap();
        // `dsh plugin add` 的初始化产物：只有 dsh-base + 插件，没有任何 web 层
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"dsh-profile-tauri","private":true,"dependencies":{"dsh-tauri":"link:C:/app/resources/node_modules/dsh-tauri"},"dsh":{"profile":{"bundles":["@deepseek-ai/dsh-base","dsh-tauri"]}}}"#,
        )
        .unwrap();

        ensure_desktop_profile_with_root(&root).unwrap();

        let manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).unwrap())
                .unwrap();
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!([
                "@deepseek-ai/dsh-base",
                "@deepseek-ai/dsh-web-app",
                "@deepseek-ai/dsh-experimental-tool-worktree",
                "@deepseek-ai/dsh-experimental-plugin-market-bundle",
                "dsh-tauri"
            ])
        );
        // 档案的其余文件同样补齐（半初始化目录 → 完整档案）
        assert!(dir.join("cordis.patch.yml").is_file());
        assert!(dir.join("pnpm-workspace.yaml").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reset_wipes_profile_data_but_keeps_sessions() {
        let tmp = std::env::temp_dir().join(format!("dsh-profile-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let profiles_root = tmp.join("profiles");
        let sessions = tmp.join("sessions");

        // 档案：模板初始化后再塞入用户数据（插件依赖）
        init_profile_dir(&profiles_root.join("web"), "web").unwrap();
        std::fs::write(
            profiles_root.join("web").join("package.json"),
            r#"{"name":"dsh-profile-web","dependencies":{"some-plugin":"1.2.3"}}"#,
        )
        .unwrap();
        // 会话位于档案目录之外，重置不得触碰
        std::fs::create_dir_all(sessions.join("_no-cwd")).unwrap();
        std::fs::write(sessions.join("_no-cwd").join("s1.json"), "{}").unwrap();

        reset_with_root(&profiles_root, "web").unwrap();

        // 用户数据被清空，清单回到模板形态（dependencies 为空）
        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(profiles_root.join("web").join("package.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["name"], "dsh-profile-web");
        assert_eq!(manifest["dependencies"], serde_json::json!({}));
        assert_eq!(
            manifest["dsh"]["profile"]["bundles"],
            serde_json::json!(["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app", "@deepseek-ai/dsh-experimental-tool-worktree", "@deepseek-ai/dsh-experimental-plugin-market-bundle"])
        );
        // 会话数据完整保留
        assert!(sessions.join("_no-cwd").join("s1.json").is_file());

        // 目录不存在时也能初始化出干净档案（全新安装/被外部清理）
        reset_with_root(&profiles_root, "fresh").unwrap();
        assert!(profiles_root.join("fresh").join("package.json").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 路径穿越回归：`..`、`.`、绝对路径、含分隔符的 id 一律在 remove 前被拦截，
    /// 绝不进入 `remove_dir_all`（防 `remove_profile("..")` 删到 $DSH_HOME 本级）。
    #[test]
    fn remove_rejects_path_traversal_ids() {
        for bad in ["..", ".", "../x", "/etc", "a/b", "..\\x", "a\\b"] {
            assert!(
                fs_guard::validate_id(bad).is_err(),
                "id {bad:?} 必须被字符集白名单拦截"
            );
        }
        for good in ["web", "my-profile", "dsh-1.2.3"] {
            assert!(fs_guard::validate_id(good).is_ok(), "id {good:?} 应合法");
        }
        // safe_remove_target 对不存在目标拒绝（不触发删除）
        let tmp = std::env::temp_dir().join(format!("dsh-profile-guard-{}", std::process::id()));
        let root = tmp.join("profiles");
        std::fs::create_dir_all(&root).unwrap();
        let res = std::panic::catch_unwind(|| {
            std::fs::create_dir_all(root.join("web")).unwrap();
            let ok = crate::service::fs_guard::safe_remove_target(&root, "web");
            assert!(ok.is_ok(), "存在的合法目录应通过守卫: {ok:?}");
            let bad = crate::service::fs_guard::safe_remove_target(&root, "..");
            assert!(bad.is_err(), "`..` 必须被拒绝");
        });
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(res.is_ok(), "test panicked: {res:?}");
    }
}
