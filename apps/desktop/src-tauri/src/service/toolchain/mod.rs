//! 工具链解析、接管边界与插件交接。
//!
//! 解析顺序：显式覆盖（当前任务/作用域，通过兼容检查）→ 用户真实桌面环境
//! （保留版本管理器当前软链，跳过 DSH 自己生成的目录）→ 用户先前选定 → 随包
//! 私有运行时兜底。解析结果以结构化环境变量交给插件/子进程，不通过 `.cmd`
//! 文本或 PATH 猜测入口。

use crate::config;
use crate::{
    AppHandle,
    config::ToolchainOverrideSetting,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

mod probe;
mod resolve;

pub use probe::SystemProbe;
pub use resolve::{
    ToolchainInputs, detect_user_pnpm_at_least, detect_user_toolchain, resolve_with_probe,
};

pub const MIN_PNPM_MAJOR: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolSource {
    Override,
    UserEnv,
    UserSelected,
    Bundled,
    #[default]
    Missing,
}

impl ToolSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolSource::Override => "override",
            ToolSource::UserEnv => "user_env",
            ToolSource::UserSelected => "user_selected",
            ToolSource::Bundled => "bundled",
            ToolSource::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeOutcome {
    pub version: Option<String>,
    pub compatible: bool,
    pub reason: Option<String>,
    pub stderr: Option<String>,
    #[serde(default)]
    pub electron: bool,
}

impl ProbeOutcome {
    pub fn ok(version: String) -> Self {
        Self {
            version: Some(version),
            compatible: true,
            reason: None,
            stderr: None,
            electron: false,
        }
    }

    pub fn failed(reason: impl Into<String>, stderr: Option<String>) -> Self {
        Self {
            version: None,
            compatible: false,
            reason: Some(reason.into()),
            stderr,
            electron: false,
        }
    }
}

pub trait ToolchainProbe {
    fn node(&self, path: &Path) -> ProbeOutcome;
    fn bundled_node(&self, path: &Path) -> ProbeOutcome {
        self.node(path)
    }
    fn npm(&self, node: Option<&Path>, cli: &Path) -> ProbeOutcome;
    fn pnpm(&self, node: Option<&Path>, entry: &Path, native: bool) -> ProbeOutcome;
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CandidateCheck {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInfo {
    pub tool: String,
    pub path: Option<String>,
    pub node_path: Option<String>,
    pub version: Option<String>,
    pub source: ToolSource,
    pub compatible: bool,
    pub reason: Option<String>,
    pub user_detected: bool,
    pub user_path: Option<String>,
    #[serde(default)]
    pub native: bool,
    pub takeover_enabled: bool,
    pub takeover_available: bool,
    pub takeover_disabled: bool,
    pub takeover_reason: Option<String>,
    pub candidates_checked: Vec<CandidateCheck>,
    pub stderr: Option<String>,
    pub last_effective_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainStatus {
    pub mode: String,
    pub package_manager: String,
    pub override_paths: ToolchainOverrideSetting,
    pub node: ToolInfo,
    pub npm: ToolInfo,
    pub pnpm: ToolInfo,
    pub node_path: Option<String>,
    pub npm_cli: Option<String>,
    pub pnpm_cli: Option<String>,
    pub compatible: bool,
    pub modified_local_commands: bool,
    pub bin_dir: String,
    pub cli_link_enabled: bool,
    pub path_registered: bool,
    pub managed_commands: Vec<String>,
    pub last_applied_at: Option<String>,
    pub migration_diffs: Vec<String>,
    pub diagnostics: BTreeMap<String, String>,
}

impl ToolchainStatus {
    /// 提取交给插件/子进程的结构化环境变量。
    pub fn structured_env(&self) -> HashMap<String, String> {
        let mut env = HashMap::new();
        if let Some(node) = &self.node_path {
            env.insert("DSH_TOOLCHAIN_NODE".to_string(), node.clone());
            env.insert("DSH_NODE_PATH".to_string(), node.clone());
        }
        if let Some(npm) = &self.npm_cli {
            env.insert("DSH_TOOLCHAIN_NPM_CLI".to_string(), npm.clone());
            env.insert("DSH_NPM_CLI".to_string(), npm.clone());
        }
        if let Some(pnpm) = &self.pnpm_cli {
            env.insert("DSH_TOOLCHAIN_PNPM_CLI".to_string(), pnpm.clone());
            env.insert("DSH_PNPM_CLI".to_string(), pnpm.clone());
            env.insert(
                "DSH_TOOLCHAIN_PNPM_NATIVE".to_string(),
                if self.pnpm.native { "1" } else { "0" }.to_string(),
            );
        }
        for (name, tool) in [
            ("NODE", &self.node),
            ("NPM", &self.npm),
            ("PNPM", &self.pnpm),
        ] {
            env.insert(
                format!("DSH_TOOLCHAIN_{name}_SOURCE"),
                tool.source.as_str().to_string(),
            );
            env.insert(
                format!("DSH_TOOLCHAIN_{name}_COMPATIBLE"),
                if tool.compatible { "1" } else { "0" }.to_string(),
            );
            if let Some(version) = &tool.version {
                env.insert(format!("DSH_TOOLCHAIN_{name}_VERSION"), version.clone());
            }
        }
        if let Ok(json) = serde_json::to_string(self) {
            env.insert("DSH_TOOLCHAIN".to_string(), json);
        }
        env
    }
}

fn normalize_abs(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let a = dunce::simplified(&normalize_abs(a)).to_string_lossy().to_string();
    let b = dunce::simplified(&normalize_abs(b)).to_string_lossy().to_string();
    if cfg!(windows) {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

fn cli_wrapper_dir(cli: &Path, tool: &str) -> Option<PathBuf> {
    let parent = cli.parent()?;
    let mut candidates = vec![parent.to_path_buf()];
    if let Some(prefix) = parent
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
    {
        candidates.push(prefix.to_path_buf());
    }
    let names: &[String] = &if cfg!(windows) {
        vec![format!("{tool}.cmd"), format!("{tool}.exe"), format!("{tool}.bat")]
    } else {
        vec![tool.to_string()]
    };
    candidates
        .into_iter()
        .find(|dir| names.iter().any(|name| dir.join(name).is_file()))
}

pub(crate) fn path_is_in_dir(path: &Path, dir: &Path) -> bool {
    let path = normalize_abs(path);
    let dir = normalize_abs(dir);
    if cfg!(windows) {
        let path_text = path.to_string_lossy().to_lowercase();
        let dir_text = dir
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase();
        path_text == dir_text || path_text.starts_with(&format!("{dir_text}\\"))
    } else {
        path.starts_with(&dir)
    }
}

pub(crate) fn skip_dir(path: &Path, bin_dir: &Path) -> bool {
    same_path(path, bin_dir) || path.as_os_str().is_empty()
}

pub(crate) fn user_path_dirs() -> Vec<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect()
}

fn merge_override(
    base: &ToolchainOverrideSetting,
    overlay: &ToolchainOverrideSetting,
    env: &ToolchainOverrideSetting,
) -> ToolchainOverrideSetting {
    ToolchainOverrideSetting {
        node: env
            .node
            .clone()
            .or_else(|| overlay.node.clone())
            .or_else(|| base.node.clone()),
        npm: env
            .npm
            .clone()
            .or_else(|| overlay.npm.clone())
            .or_else(|| base.npm.clone()),
        pnpm: env
            .pnpm
            .clone()
            .or_else(|| overlay.pnpm.clone())
            .or_else(|| base.pnpm.clone()),
    }
}

fn env_override(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn inputs_for<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    scope: Option<&str>,
) -> ToolchainInputs {
    let setting = config::get_store_dat_setting(app_handle);
    let bin_dir = crate::service::cli::get_bin_dir(app_handle);
    let default_override = setting
        .toolchain_overrides
        .get("default")
        .cloned()
        .unwrap_or_default();
    let scoped_override = scope
        .and_then(|scope| setting.toolchain_overrides.get(scope))
        .cloned()
        .unwrap_or_default();
    let env_overrides = ToolchainOverrideSetting {
        node: env_override("DSH_TOOLCHAIN_OVERRIDE_NODE"),
        npm: env_override("DSH_TOOLCHAIN_OVERRIDE_NPM"),
        pnpm: env_override("DSH_TOOLCHAIN_OVERRIDE_PNPM"),
    };
    let override_setting = merge_override(&default_override, &scoped_override, &env_overrides);
    let bundled_node = config::node_executable(app_handle)
        .ok()
        .filter(|path| path.is_file());
    let bundled_npm_cli = config::get_bundled_npm_cli_path(app_handle);
    let bundled_pnpm_cli = Some(config::get_pnpm_binary_path(app_handle))
        .filter(|path| path.is_file());
    ToolchainInputs {
        mode: config::normalize_toolchain_mode(&setting.toolchain_mode),
        package_manager: setting.package_manager_preference(),
        bin_dir,
        path_dirs: user_path_dirs(),
        home_dir: config::user_home_dir(),
        override_setting,
        selected: setting.toolchain_selected.clone(),
        takeover: setting.tool_takeover.clone(),
        bundled_node,
        bundled_npm_cli,
        bundled_pnpm_cli,
        bundled_node_version: {
            let version = config::get_active_node_version(app_handle);
            (!version.is_empty()).then_some(version)
        },
        bundled_npm_version: None,
        bundled_pnpm_version: None,
    }
}

/// 当前设置下解析出的 pnpm 工具信息（包管理器偏好提示与依赖自愈共用）。
pub(crate) fn resolved_pnpm<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> ToolInfo {
    resolve(app_handle, None).pnpm
}

/// 强制解析随包 pnpm 的兼容性（忽略用户 pnpm 优先级，用于核心安装回退校验）。
pub(crate) fn resolved_bundled_pnpm<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Option<(PathBuf, bool)> {
    let mut inputs = inputs_for(app_handle, None);
    inputs.mode = config::TOOLCHAIN_MODE_ALWAYS_BUNDLED.to_string();
    inputs.override_setting.pnpm = None;
    inputs.selected.pnpm = None;
    let pnpm = resolve_with_probe(&inputs, &SystemProbe).pnpm;
    let path = pnpm.path?;
    (pnpm.compatible && pnpm.source == ToolSource::Bundled && Path::new(&path).is_file())
        .then(|| (PathBuf::from(path), pnpm.native))
}

/// 扫描全部用户 pnpm 候选，返回第一个完整版本满足托管核心安装门槛的入口。
pub(crate) fn resolved_user_pnpm_for_core_install<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Option<(PathBuf, bool)> {
    let inputs = inputs_for(app_handle, None);
    let minimum = semver::Version::new(10, 26, 0);
    let (path, _version, native) = detect_user_pnpm_at_least(&inputs, &SystemProbe, &minimum)?;
    path.is_file().then_some((path, native))
}

/// 本机 PATH 上兼容的用户 Node 与伴随 npm CLI（都来自用户环境时才返回）。
pub fn local_user_toolchain<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
) -> Option<(PathBuf, PathBuf)> {
    let inputs = inputs_for(app_handle, None);
    let (node, npm) = detect_user_toolchain(&inputs, &SystemProbe);
    Some((node?.0, npm?.0))
}

/// 解析当前工具链并附带本机命令集成的所有权状态。
pub fn resolve<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    scope: Option<&str>,
) -> ToolchainStatus {
    let inputs = inputs_for(app_handle, scope);
    let probe = SystemProbe;
    let mut status = resolve_with_probe(&inputs, &probe);
    let cli_status = crate::service::cli::get_status(app_handle);
    let ownership = crate::service::cli::ownership_status(app_handle);
    status.modified_local_commands =
        ownership.modified || cli_status.shim_exists || cli_status.path_registered;
    status.bin_dir = cli_status.bin_dir;
    status.cli_link_enabled = cli_status.enabled;
    status.path_registered = cli_status.path_registered;
    status.managed_commands = ownership.managed_commands;
    status.last_applied_at = ownership.last_applied_at.clone();
    status.migration_diffs = ownership.diffs;
    for tool in [&mut status.node, &mut status.npm, &mut status.pnpm] {
        tool.last_effective_at = ownership.last_applied_at.clone();
    }
    status
}

/// 在给定子进程环境上叠加选定工具链与受控 PATH。
pub fn apply_to_env<R: tauri::Runtime>(
    app_handle: &AppHandle<R>,
    scope: Option<&str>,
    envs: &mut HashMap<String, String>,
) -> ToolchainStatus {
    let status = resolve(app_handle, scope);
    for (key, value) in status.structured_env() {
        envs.insert(key, value);
    }
    if let Some(node) = status.node.path.as_deref().map(Path::new) {
        let node_dir = node.parent().map(Path::to_path_buf);
        if let Some(node_dir) = node_dir {
            let mut paths = vec![node_dir];
            for (cli, tool) in [
                (status.npm_cli.as_deref(), "npm"),
                (status.pnpm_cli.as_deref(), "pnpm"),
            ] {
                if let Some(dir) = cli.map(Path::new).and_then(|cli| cli_wrapper_dir(cli, tool))
                    && !paths.iter().any(|existing| same_path(existing, &dir))
                {
                    paths.push(dir);
                }
            }
            let existing = envs
                .get("PATH")
                .map(PathBuf::from)
                .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
                .unwrap_or_else(|| std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect());
            for dir in existing {
                if !paths.iter().any(|existing| same_path(existing, &dir)) {
                    paths.push(dir);
                }
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                envs.insert("PATH".to_string(), joined.to_string_lossy().into_owned());
            }
        }
    }
    status
}

pub fn apply_override_selection(
    setting: &mut config::Setting,
    scope: Option<&str>,
    override_setting: &ToolchainOverrideSetting,
) {
    if let Some(scope) = scope {
        setting
            .toolchain_overrides
            .insert(scope.to_string(), override_setting.clone());
    } else if override_setting.node.is_some()
        || override_setting.npm.is_some()
        || override_setting.pnpm.is_some()
    {
        setting
            .toolchain_overrides
            .insert("default".to_string(), override_setting.clone());
    }
    let is_global = scope.is_none() || scope == Some("default");
    if is_global {
        if override_setting.node.is_some() {
            setting.toolchain_selected.node = override_setting.node.clone();
        }
        if override_setting.npm.is_some() {
            setting.toolchain_selected.npm = override_setting.npm.clone();
        }
        if override_setting.pnpm.is_some() {
            setting.toolchain_selected.pnpm = override_setting.pnpm.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::apply_override_selection;
    use crate::config::{Setting, ToolchainOverrideSetting};

    #[test]
    fn scoped_override_does_not_overwrite_global_selected_tools() {
        let mut setting = Setting::default();
        let scoped = ToolchainOverrideSetting {
            node: Some("D:\\profile-node\\node.exe".into()),
            npm: None,
            pnpm: None,
        };
        apply_override_selection(&mut setting, Some("profile-demo"), &scoped);
        assert_eq!(setting.toolchain_selected.node, None);
        assert!(setting.toolchain_overrides.contains_key("profile-demo"));

        let global = ToolchainOverrideSetting {
            node: None,
            npm: Some("D:\\global\\npm-cli.js".into()),
            pnpm: None,
        };
        apply_override_selection(&mut setting, Some("default"), &global);
        assert_eq!(setting.toolchain_selected.npm.as_deref(), Some("D:\\global\\npm-cli.js"));
        assert!(setting.toolchain_overrides.contains_key("default"));
    }
}
