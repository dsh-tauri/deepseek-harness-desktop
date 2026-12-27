//! 工具链解析的纯逻辑核心：注入路径与探测结果，便于覆盖选择顺序与边界测试。

use super::{
    CandidateCheck, ProbeOutcome, ToolInfo, ToolSource, ToolchainProbe, ToolchainStatus,
    path_is_in_dir, skip_dir,
};
use crate::config::{PackageManagerPreference, ToolTakeoverSetting, ToolchainOverrideSetting};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const MODE_ALWAYS_BUNDLED: &str = "always_bundled";
const MODE_DSH_ONLY_BUNDLED: &str = "dsh_only_bundled";

#[derive(Debug, Clone)]
pub struct ToolchainInputs {
    pub mode: String,
    pub package_manager: PackageManagerPreference,
    pub bin_dir: PathBuf,
    pub path_dirs: Vec<PathBuf>,
    pub home_dir: Option<PathBuf>,
    pub override_setting: ToolchainOverrideSetting,
    pub selected: ToolchainOverrideSetting,
    pub takeover: ToolTakeoverSetting,
    pub bundled_node: Option<PathBuf>,
    pub bundled_npm_cli: Option<PathBuf>,
    pub bundled_pnpm_cli: Option<PathBuf>,
    pub bundled_node_version: Option<String>,
    pub bundled_npm_version: Option<String>,
    pub bundled_pnpm_version: Option<String>,
}

fn push_candidate(
    list: &mut Vec<CandidateCheck>,
    path: &Path,
    outcome: &ProbeOutcome,
) {
    let reason = if outcome.compatible {
        format!(
            "compatible {}",
            outcome.version.as_deref().unwrap_or("(unknown)")
        )
    } else {
        outcome
            .reason
            .clone()
            .unwrap_or_else(|| "incompatible".to_string())
    };
    list.push(CandidateCheck {
        path: path.to_string_lossy().into_owned(),
        reason,
    });
}

fn node_file_name() -> &'static str {
    if cfg!(windows) {
        "node.exe"
    } else {
        "node"
    }
}

fn is_wrapper_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "cmd" | "bat" | "ps1"))
}

fn detect_user_node(
    inputs: &ToolchainInputs,
    probe: &dyn ToolchainProbe,
    candidates: &mut Vec<CandidateCheck>,
) -> (Option<(PathBuf, String)>, Option<PathBuf>) {
    let mut present: Option<PathBuf> = None;
    for dir in &inputs.path_dirs {
        if skip_dir(dir, &inputs.bin_dir) {
            continue;
        }
        let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.clone());
        let candidate = dir.join(node_file_name());
        if !candidate.is_file() {
            continue;
        }
        if crate::service::cli::is_generated_shim(&candidate) {
            candidates.push(CandidateCheck {
                path: candidate.to_string_lossy().into_owned(),
                reason: "generated DSH shim skipped".to_string(),
            });
            continue;
        }
        let outcome = probe.node(&candidate);
        if !outcome.electron && present.is_none() {
            present = Some(candidate.clone());
        }
        push_candidate(candidates, &candidate, &outcome);
        if outcome.compatible {
            present = Some(candidate.clone());
            return (
                Some((candidate, outcome.version.unwrap_or_default())),
                present,
            );
        }
    }
    (None, present)
}

fn npm_candidates_for_dir(dir: &Path) -> Vec<PathBuf> {
    vec![
        dir.join("node_modules").join("npm").join("bin").join("npm-cli.js"),
        dir.join("lib").join("node_modules").join("npm").join("bin").join("npm-cli.js"),
        dir.join("..").join("lib").join("node_modules").join("npm").join("bin").join("npm-cli.js"),
        dir.join("..").join("node_modules").join("npm").join("bin").join("npm-cli.js"),
    ]
}

fn detect_user_npm(
    inputs: &ToolchainInputs,
    probe: &dyn ToolchainProbe,
    user_node: Option<&Path>,
    probe_node: Option<&Path>,
    candidates: &mut Vec<CandidateCheck>,
) -> (Option<(PathBuf, String)>, Option<PathBuf>) {
    let mut present: Option<PathBuf> = None;
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(node) = user_node
        && let Some(parent) = node.parent()
    {
        dirs.push(parent.to_path_buf());
    }
    for dir in &inputs.path_dirs {
        if skip_dir(dir, &inputs.bin_dir) {
            continue;
        }
        dirs.push(std::path::absolute(dir).unwrap_or_else(|_| dir.clone()));
    }
    let mut seen = HashSet::new();
    for dir in dirs {
        let mut saw_wrapper = false;
        for name in ["npm.cmd", "npm.exe", "npm.bat", "npm"] {
            if dir.join(name).is_file() {
                saw_wrapper = true;
                break;
            }
        }
        for candidate in npm_candidates_for_dir(&dir) {
            let key = candidate.to_string_lossy().to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            if !candidate.is_file() || crate::service::cli::is_generated_shim(&candidate) {
                continue;
            }
            let outcome = probe.npm(probe_node, &candidate);
            push_candidate(candidates, &candidate, &outcome);
            if outcome.version.is_some() && present.is_none() {
                present = Some(candidate.clone());
            }
            if outcome.compatible {
                present = Some(candidate.clone());
                return (
                    Some((candidate, outcome.version.unwrap_or_default())),
                    present,
                );
            }
        }
        if saw_wrapper {
            candidates.push(CandidateCheck {
                path: dir.join("npm").to_string_lossy().into_owned(),
                reason: "wrapper has no resolvable npm-cli.js (existence is not enough)".to_string(),
            });
        }
    }
    (None, present)
}

fn windows_extra_dirs(dirs: &mut Vec<PathBuf>) {
    if !cfg!(windows) {
        return;
    }
    let mut append = |dir: PathBuf| {
        if dir.is_absolute() && !dirs.iter().any(|existing| existing == &dir) {
            dirs.push(dir);
        }
    };
    if let Some(appdata) = std::env::var_os("APPDATA") {
        append(PathBuf::from(appdata).join("npm"));
    }
    for variable in ["PNPM_HOME", "NPM_CONFIG_PREFIX", "npm_config_prefix"] {
        if let Some(value) = std::env::var_os(variable) {
            append(PathBuf::from(value));
        }
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        append(PathBuf::from(local_app_data).join("pnpm"));
    }
}

fn unix_mise_dirs(dirs: &mut Vec<PathBuf>, home: Option<&Path>) {
    if cfg!(windows) {
        return;
    }
    let mise_data = std::env::var_os("MISE_DATA_DIR").map(PathBuf::from);
    let xdg_data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let candidates = [
        mise_data.map(|path| path.join("shims")),
        xdg_data.map(|path| path.join("mise/shims")),
        home.map(|path| path.join(".local/share/mise/shims")),
    ];
    for candidate in candidates.into_iter().flatten() {
        if candidate.is_absolute() && !dirs.iter().any(|existing| existing == &candidate) {
            dirs.push(candidate);
        }
    }
}

fn pnpm_candidates_for_dir(dir: &Path) -> Vec<(PathBuf, bool)> {
    let mut candidates = vec![
        (
            dir.join("node_modules").join("pnpm").join("bin").join("pnpm.cjs"),
            false,
        ),
        (
            dir.join("..").join("lib").join("node_modules").join("pnpm").join("bin").join("pnpm.cjs"),
            false,
        ),
        (
            dir.join("..").join("node_modules").join("pnpm").join("bin").join("pnpm.cjs"),
            false,
        ),
        (dir.join("pnpm.cjs"), false),
        (dir.join("bin").join("pnpm.cjs"), false),
    ];
    if cfg!(windows) {
        candidates.push((dir.join("pnpm.exe"), true));
    } else {
        candidates.push((dir.join("pnpm"), true));
    }
    candidates
}

fn detect_user_pnpm(
    inputs: &ToolchainInputs,
    probe: &dyn ToolchainProbe,
    probe_node: Option<&Path>,
    candidates: &mut Vec<CandidateCheck>,
) -> (Option<(PathBuf, String, bool)>, Option<PathBuf>) {
    let mut present: Option<PathBuf> = None;
    let mut dirs = Vec::new();
    for dir in &inputs.path_dirs {
        if skip_dir(dir, &inputs.bin_dir) {
            continue;
        }
        dirs.push(std::path::absolute(dir).unwrap_or_else(|_| dir.clone()));
    }
    windows_extra_dirs(&mut dirs);
    unix_mise_dirs(&mut dirs, inputs.home_dir.as_deref());

    let mut seen = HashSet::new();
    for dir in dirs {
        if path_is_in_dir(&dir, &inputs.bin_dir) {
            continue;
        }
        let mut saw_wrapper = false;
        if cfg!(windows) {
            saw_wrapper = dir.join("pnpm.cmd").is_file() || dir.join("pnpm.bat").is_file();
        }
        for (candidate, native) in pnpm_candidates_for_dir(&dir) {
            let key = candidate.to_string_lossy().to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            if !candidate.is_file() || crate::service::cli::is_generated_shim(&candidate) {
                continue;
            }
            if !native && is_wrapper_extension(&candidate) {
                continue;
            }
            let outcome = probe.pnpm(probe_node, &candidate, native);
            push_candidate(candidates, &candidate, &outcome);
            if outcome.version.is_some() && present.is_none() {
                present = Some(candidate.clone());
            }
            if outcome.compatible {
                present = Some(candidate.clone());
                return (
                    Some((candidate, outcome.version.unwrap_or_default(), native)),
                    present,
                );
            }
        }
        if saw_wrapper {
            candidates.push(CandidateCheck {
                path: dir.join("pnpm.cmd").to_string_lossy().into_owned(),
                reason: "wrapper has no resolvable pnpm entry (existence is not enough)"
                    .to_string(),
            });
        }
    }
    (None, present)
}

struct ProbeFailure {
    reason: String,
    stderr: Option<String>,
}

fn probe_override_node(
    path: &Path,
    probe: &dyn ToolchainProbe,
    candidates: &mut Vec<CandidateCheck>,
) -> Result<(PathBuf, String), ProbeFailure> {
    if !path.is_file() {
        return Err(ProbeFailure {
            reason: format!("override node not found: {}", path.display()),
            stderr: None,
        });
    }
    let outcome = probe.node(path);
    push_candidate(candidates, path, &outcome);
    if outcome.compatible {
        Ok((
            path.to_path_buf(),
            outcome.version.unwrap_or_default(),
        ))
    } else {
        Err(ProbeFailure {
            reason: outcome
                .reason
                .unwrap_or_else(|| "incompatible override node".to_string()),
            stderr: outcome.stderr,
        })
    }
}

fn probe_override_npm(
    path: &Path,
    node: Option<&Path>,
    probe: &dyn ToolchainProbe,
    candidates: &mut Vec<CandidateCheck>,
) -> Result<(PathBuf, String), ProbeFailure> {
    if is_wrapper_extension(path) {
        return Err(ProbeFailure {
            reason: "override npm must be the npm CLI entry, not a .cmd wrapper".to_string(),
            stderr: None,
        });
    }
    if !path.is_file() {
        return Err(ProbeFailure {
            reason: format!("override npm cli not found: {}", path.display()),
            stderr: None,
        });
    }
    let outcome = probe.npm(node, path);
    push_candidate(candidates, path, &outcome);
    if outcome.compatible {
        Ok((path.to_path_buf(), outcome.version.unwrap_or_default()))
    } else {
        Err(ProbeFailure {
            reason: outcome
                .reason
                .unwrap_or_else(|| "incompatible override npm".to_string()),
            stderr: outcome.stderr,
        })
    }
}

fn probe_override_pnpm(
    path: &Path,
    node: Option<&Path>,
    probe: &dyn ToolchainProbe,
    candidates: &mut Vec<CandidateCheck>,
) -> Result<(PathBuf, String, bool), ProbeFailure> {
    if is_wrapper_extension(path) {
        return Err(ProbeFailure {
            reason: "override pnpm must be the pnpm CLI entry, not a .cmd wrapper".to_string(),
            stderr: None,
        });
    }
    if !path.is_file() {
        return Err(ProbeFailure {
            reason: format!("override pnpm entry not found: {}", path.display()),
            stderr: None,
        });
    }
    let native = !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "cjs" | "js" | "mjs"));
    let outcome = probe.pnpm(node, path, native);
    push_candidate(candidates, path, &outcome);
    if outcome.compatible {
        Ok((path.to_path_buf(), outcome.version.unwrap_or_default(), native))
    } else {
        Err(ProbeFailure {
            reason: outcome
                .reason
                .unwrap_or_else(|| "incompatible override pnpm".to_string()),
            stderr: outcome.stderr,
        })
    }
}

fn bundled_mode(mode: &str) -> bool {
    matches!(mode, MODE_ALWAYS_BUNDLED | MODE_DSH_ONLY_BUNDLED)
}

/// 只探测真实用户 PATH：不读取覆盖/选定/模式，返回兼容的用户 Node 与伴随 npm CLI。
pub fn detect_user_toolchain(
    inputs: &ToolchainInputs,
    probe: &dyn ToolchainProbe,
) -> (
    Option<(PathBuf, String)>,
    Option<(PathBuf, String)>,
) {
    let mut node_candidates = Vec::new();
    let (user_node, _) = detect_user_node(inputs, probe, &mut node_candidates);
    let mut npm_candidates = Vec::new();
    let (user_npm, _) = detect_user_npm(
        inputs,
        probe,
        user_node.as_ref().map(|(path, _)| path.as_path()),
        user_node
            .as_ref()
            .map(|(path, _)| path.as_path())
            .or(inputs.bundled_node.as_deref()),
        &mut npm_candidates,
    );
    (user_node, user_npm)
}

struct MinimumPnpmProbe<'a> {
    inner: &'a dyn ToolchainProbe,
    minimum: semver::Version,
}

impl ToolchainProbe for MinimumPnpmProbe<'_> {
    fn node(&self, path: &Path) -> ProbeOutcome {
        self.inner.node(path)
    }

    fn bundled_node(&self, path: &Path) -> ProbeOutcome {
        self.inner.bundled_node(path)
    }

    fn npm(&self, node: Option<&Path>, cli: &Path) -> ProbeOutcome {
        self.inner.npm(node, cli)
    }

    fn pnpm(&self, node: Option<&Path>, entry: &Path, native: bool) -> ProbeOutcome {
        let outcome = self.inner.pnpm(node, entry, native);
        let acceptable = outcome
            .version
            .as_deref()
            .and_then(|version| semver::Version::parse(version).ok())
            .is_some_and(|version| version >= self.minimum);
        if outcome.compatible && !acceptable {
            return ProbeOutcome {
                version: outcome.version,
                compatible: false,
                reason: Some(format!(
                    "pnpm version is below required {}",
                    self.minimum
                )),
                stderr: outcome.stderr,
                electron: outcome.electron,
            };
        }
        outcome
    }
}

/// 扫描用户 pnpm 候选，跳过低于 `minimum` 或无法解析版本的候选，返回第一个满足完整版本门槛的候选。
pub fn detect_user_pnpm_at_least(
    inputs: &ToolchainInputs,
    probe: &dyn ToolchainProbe,
    minimum: &semver::Version,
) -> Option<(PathBuf, String, bool)> {
    let wrapped = MinimumPnpmProbe {
        inner: probe,
        minimum: minimum.clone(),
    };
    let probe_node = inputs
        .bundled_node
        .as_deref()
        .or_else(|| inputs.selected.node.as_deref().map(Path::new));
    let mut candidates = Vec::new();
    let (pnpm, _) = detect_user_pnpm(inputs, &wrapped, probe_node, &mut candidates);
    pnpm
}

fn takeover_flags(
    user_detected: bool,
    preferred: bool,
) -> (bool, bool, bool, Option<String>) {
    if user_detected {
        (false, false, true, Some("system_takeover".to_string()))
    } else {
        (preferred, true, false, None)
    }
}

pub fn resolve_with_probe(
    inputs: &ToolchainInputs,
    probe: &dyn ToolchainProbe,
) -> ToolchainStatus {
    let mut node_candidates = Vec::new();
    let (user_node, user_node_present) = detect_user_node(inputs, probe, &mut node_candidates);

    let node_probe_bundled = inputs.bundled_node.as_deref();
    let node_probe_fallback = user_node
        .as_ref()
        .map(|(path, _)| path.as_path())
        .or(node_probe_bundled);
    let mut npm_candidates = Vec::new();
    let (user_npm, user_npm_present) = detect_user_npm(
        inputs,
        probe,
        user_node.as_ref().map(|(path, _)| path.as_path()),
        node_probe_fallback,
        &mut npm_candidates,
    );
    let mut pnpm_candidates = Vec::new();
    let (user_pnpm, user_pnpm_present) = detect_user_pnpm(
        inputs,
        probe,
        node_probe_fallback,
        &mut pnpm_candidates,
    );

    // --- Node 最终解析 ---
    let mut node_failure_reason = None;
    let mut node_stderr = None;
    let mut node: Option<(PathBuf, String, ToolSource)> = None;
    if let Some(override_path) = inputs.override_setting.node.as_deref().map(Path::new) {
        match probe_override_node(override_path, probe, &mut node_candidates) {
            Ok((path, version)) => node = Some((path, version, ToolSource::Override)),
            Err(failure) => {
                node_failure_reason = Some(failure.reason);
                node_stderr = failure.stderr;
            }
        }
    }
    if node.is_none() && bundled_mode(&inputs.mode) {
        if let Some(bundled) = inputs.bundled_node.as_deref() {
            let outcome = probe.bundled_node(bundled);
            push_candidate(&mut node_candidates, bundled, &outcome);
            if outcome.compatible {
                node = Some((
                    bundled.to_path_buf(),
                    outcome
                        .version
                        .or_else(|| inputs.bundled_node_version.clone())
                        .unwrap_or_default(),
                    ToolSource::Bundled,
                ));
            } else if node_failure_reason.is_none() {
                node_failure_reason = outcome.reason;
                node_stderr = outcome.stderr;
            }
        }
    }
    if node.is_none()
        && let Some((path, version)) = &user_node
    {
        node = Some((path.clone(), version.clone(), ToolSource::UserEnv));
    }
    if node.is_none()
        && let Some(selected) = inputs.selected.node.as_deref().map(Path::new)
    {
        match probe_override_node(selected, probe, &mut node_candidates) {
            Ok((path, version)) => node = Some((path, version, ToolSource::UserSelected)),
            Err(failure) => {
                if node_failure_reason.is_none() {
                    node_failure_reason = Some(failure.reason);
                    node_stderr = failure.stderr;
                }
            }
        }
    }
    if node.is_none()
        && let Some(bundled) = inputs.bundled_node.as_deref()
    {
        let outcome = probe.bundled_node(bundled);
        push_candidate(&mut node_candidates, bundled, &outcome);
        if outcome.compatible {
            node = Some((
                bundled.to_path_buf(),
                outcome
                    .version
                    .or_else(|| inputs.bundled_node_version.clone())
                    .unwrap_or_default(),
                ToolSource::Bundled,
            ));
        } else if node_failure_reason.is_none() {
            node_failure_reason = outcome.reason;
            node_stderr = outcome.stderr;
        }
    }

    let selected_node_path = node.as_ref().map(|(path, _, _)| path.as_path());
    let probe_node_for_cli = selected_node_path
        .or_else(|| user_node.as_ref().map(|(path, _)| path.as_path()))
        .or(node_probe_bundled);

    // --- npm 最终解析 ---
    let mut npm_failure_reason = None;
    let mut npm_stderr = None;
    let mut npm: Option<(PathBuf, String, ToolSource)> = None;
    if let Some(override_path) = inputs.override_setting.npm.as_deref().map(Path::new) {
        match probe_override_npm(override_path, probe_node_for_cli, probe, &mut npm_candidates) {
            Ok((path, version)) => npm = Some((path, version, ToolSource::Override)),
            Err(failure) => {
                npm_failure_reason = Some(failure.reason);
                npm_stderr = failure.stderr;
            }
        }
    }
    if npm.is_none() && bundled_mode(&inputs.mode) {
        if let Some(bundled) = inputs.bundled_npm_cli.as_deref() {
            let outcome = probe.npm(probe_node_for_cli, bundled);
            push_candidate(&mut npm_candidates, bundled, &outcome);
            if outcome.compatible {
                npm = Some((
                    bundled.to_path_buf(),
                    outcome
                        .version
                        .or_else(|| inputs.bundled_npm_version.clone())
                        .unwrap_or_default(),
                    ToolSource::Bundled,
                ));
            } else if npm_failure_reason.is_none() {
                npm_failure_reason = outcome.reason;
                npm_stderr = outcome.stderr;
            }
        }
    }
    if npm.is_none()
        && let Some((path, version)) = &user_npm
    {
        npm = Some((path.clone(), version.clone(), ToolSource::UserEnv));
    }
    if npm.is_none()
        && let Some(selected) = inputs.selected.npm.as_deref().map(Path::new)
    {
        match probe_override_npm(selected, probe_node_for_cli, probe, &mut npm_candidates) {
            Ok((path, version)) => npm = Some((path, version, ToolSource::UserSelected)),
            Err(failure) => {
                if npm_failure_reason.is_none() {
                    npm_failure_reason = Some(failure.reason);
                    npm_stderr = failure.stderr;
                }
            }
        }
    }
    if npm.is_none()
        && let Some(bundled) = inputs.bundled_npm_cli.as_deref()
    {
        let outcome = probe.npm(probe_node_for_cli, bundled);
        push_candidate(&mut npm_candidates, bundled, &outcome);
        if outcome.compatible {
            npm = Some((
                bundled.to_path_buf(),
                outcome
                    .version
                    .or_else(|| inputs.bundled_npm_version.clone())
                    .unwrap_or_default(),
                ToolSource::Bundled,
            ));
        } else if npm_failure_reason.is_none() {
            npm_failure_reason = outcome.reason;
            npm_stderr = outcome.stderr;
        }
    }

    // --- pnpm 最终解析 ---
    let mut pnpm_failure_reason = None;
    let mut pnpm_stderr = None;
    let mut pnpm: Option<(PathBuf, String, ToolSource, bool)> = None;
    if let Some(override_path) = inputs.override_setting.pnpm.as_deref().map(Path::new) {
        match probe_override_pnpm(override_path, probe_node_for_cli, probe, &mut pnpm_candidates) {
            Ok((path, version, native)) => {
                pnpm = Some((path, version, ToolSource::Override, native))
            }
            Err(failure) => {
                pnpm_failure_reason = Some(failure.reason);
                pnpm_stderr = failure.stderr;
            }
        }
    }
    if pnpm.is_none() && bundled_mode(&inputs.mode) {
        if let Some(bundled) = inputs.bundled_pnpm_cli.as_deref() {
            let outcome = probe.pnpm(probe_node_for_cli, bundled, false);
            push_candidate(&mut pnpm_candidates, bundled, &outcome);
            if outcome.compatible {
                pnpm = Some((
                    bundled.to_path_buf(),
                    outcome
                        .version
                        .or_else(|| inputs.bundled_pnpm_version.clone())
                        .unwrap_or_default(),
                    ToolSource::Bundled,
                    false,
                ));
            } else if pnpm_failure_reason.is_none() {
                pnpm_failure_reason = outcome.reason;
                pnpm_stderr = outcome.stderr;
            }
        }
    }
    if pnpm.is_none()
        && let Some((path, version, native)) = &user_pnpm
    {
        pnpm = Some((path.clone(), version.clone(), ToolSource::UserEnv, *native));
    }
    if pnpm.is_none()
        && let Some(selected) = inputs.selected.pnpm.as_deref().map(Path::new)
    {
        match probe_override_pnpm(selected, probe_node_for_cli, probe, &mut pnpm_candidates) {
            Ok((path, version, native)) => {
                pnpm = Some((path, version, ToolSource::UserSelected, native))
            }
            Err(failure) => {
                if pnpm_failure_reason.is_none() {
                    pnpm_failure_reason = Some(failure.reason);
                    pnpm_stderr = failure.stderr;
                }
            }
        }
    }
    if pnpm.is_none()
        && let Some(bundled) = inputs.bundled_pnpm_cli.as_deref()
    {
        let outcome = probe.pnpm(probe_node_for_cli, bundled, false);
        push_candidate(&mut pnpm_candidates, bundled, &outcome);
        if outcome.compatible {
            pnpm = Some((
                bundled.to_path_buf(),
                outcome
                    .version
                    .or_else(|| inputs.bundled_pnpm_version.clone())
                    .unwrap_or_default(),
                ToolSource::Bundled,
                false,
            ));
        } else if pnpm_failure_reason.is_none() {
            pnpm_failure_reason = outcome.reason;
            pnpm_stderr = outcome.stderr;
        }
    }

    let node_info = make_tool_info(
        "node",
        node.as_ref()
            .map(|(path, version, source)| (path.as_path(), version.as_str(), *source)),
        selected_node_path.map(|path| path.to_path_buf()),
        inputs.override_setting.node.is_some(),
        user_node_present,
        inputs.takeover.node,
        node_candidates,
        node_failure_reason,
        node_stderr,
    );
    let npm_info = make_tool_info(
        "npm",
        npm.as_ref()
            .map(|(path, version, source)| (path.as_path(), version.as_str(), *source)),
        selected_node_path.map(|path| path.to_path_buf()),
        inputs.override_setting.npm.is_some(),
        user_npm_present,
        inputs.takeover.npm,
        npm_candidates,
        npm_failure_reason,
        npm_stderr,
    );
    let mut pnpm_info = make_tool_info(
        "pnpm",
        pnpm.as_ref()
            .map(|(path, version, source, _)| (path.as_path(), version.as_str(), *source)),
        selected_node_path.map(|path| path.to_path_buf()),
        inputs.override_setting.pnpm.is_some(),
        user_pnpm_present,
        inputs.takeover.pnpm,
        pnpm_candidates,
        pnpm_failure_reason,
        pnpm_stderr,
    );
    pnpm_info.native = pnpm.as_ref().is_some_and(|(_, _, _, native)| *native);

    let node_path = node_info.path.clone();
    let npm_cli = npm_info.path.clone();
    let pnpm_cli = pnpm_info.path.clone();
    let compatible = node_info.compatible && npm_info.compatible && pnpm_info.compatible;

    let mut diagnostics = BTreeMap::new();
    diagnostics.insert("mode".to_string(), inputs.mode.clone());
    diagnostics.insert(
        "node_source".to_string(),
        node_info.source.as_str().to_string(),
    );
    diagnostics.insert(
        "npm_source".to_string(),
        npm_info.source.as_str().to_string(),
    );
    diagnostics.insert(
        "pnpm_source".to_string(),
        pnpm_info.source.as_str().to_string(),
    );
    diagnostics.insert(
        "package_manager".to_string(),
        inputs.package_manager.as_str().to_string(),
    );
    if inputs.package_manager.prefers_pnpm() {
        let pnpm_preference = match pnpm_info.source {
            ToolSource::Bundled => {
                if bundled_mode(&inputs.mode) {
                    "bundled_policy"
                } else if pnpm_info.user_detected {
                    "bundled_fallback_incompatible"
                } else {
                    "bundled_fallback_missing"
                }
            }
            ToolSource::Missing => "missing",
            _ => "user",
        };
        diagnostics.insert(
            "pnpm_preference".to_string(),
            pnpm_preference.to_string(),
        );
    }

    ToolchainStatus {
        mode: inputs.mode.clone(),
        package_manager: inputs.package_manager.as_str().to_string(),
        override_paths: inputs.override_setting.clone(),
        node: node_info,
        npm: npm_info,
        pnpm: pnpm_info,
        node_path,
        npm_cli,
        pnpm_cli,
        compatible,
        modified_local_commands: false,
        bin_dir: inputs.bin_dir.to_string_lossy().into_owned(),
        cli_link_enabled: false,
        path_registered: false,
        managed_commands: Vec::new(),
        last_applied_at: None,
        migration_diffs: Vec::new(),
        diagnostics,
    }
}

fn make_tool_info(
    tool: &str,
    resolved: Option<(&Path, &str, ToolSource)>,
    node_path: Option<PathBuf>,
    _has_override: bool,
    user_path: Option<PathBuf>,
    takeover_pref: bool,
    candidates: Vec<CandidateCheck>,
    failure_reason: Option<String>,
    stderr: Option<String>,
) -> ToolInfo {
    let (path, version, source) = match resolved {
        Some((path, version, source)) => (
            Some(path.to_string_lossy().into_owned()),
            Some(version.to_string()),
            source,
        ),
        None => (None, None, ToolSource::Missing),
    };
    let user_detected = user_path.is_some();
    let (takeover_enabled, takeover_available, takeover_disabled, takeover_reason) =
        takeover_flags(user_detected, takeover_pref);
    let compatible = source != ToolSource::Missing;
    ToolInfo {
        tool: tool.to_string(),
        path,
        node_path: node_path.map(|path| path.to_string_lossy().into_owned()),
        version,
        source,
        compatible,
        reason: if compatible {
            None
        } else {
            failure_reason.or_else(|| Some("no compatible runtime found".to_string()))
        },
        user_detected,
        user_path: user_path.map(|path| path.to_string_lossy().into_owned()),
        native: false,
        takeover_enabled,
        takeover_available,
        takeover_disabled,
        takeover_reason,
        candidates_checked: candidates,
        stderr,
        last_effective_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ToolTakeoverSetting, ToolchainOverrideSetting};
    use crate::service::toolchain::{ProbeOutcome, ToolchainProbe};
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeProbe {
        node: HashMap<String, ProbeOutcome>,
        npm: HashMap<String, ProbeOutcome>,
        pnpm: HashMap<String, ProbeOutcome>,
        npm_calls: Mutex<usize>,
        pnpm_calls: Mutex<usize>,
    }

    fn norm(path: &Path) -> String {
        let text = std::path::absolute(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/");
        if cfg!(windows) {
            text.to_ascii_lowercase()
        } else {
            text
        }
    }

    impl FakeProbe {
        fn node_ok(mut self, path: &Path, version: &str) -> Self {
            self.node.insert(norm(path), ProbeOutcome::ok(version.to_string()));
            self
        }

        fn node_outcome(mut self, path: &Path, outcome: ProbeOutcome) -> Self {
            self.node.insert(norm(path), outcome);
            self
        }

        fn npm_ok(mut self, path: &Path, version: &str) -> Self {
            self.npm.insert(norm(path), ProbeOutcome::ok(version.to_string()));
            self
        }

        fn pnpm_ok(mut self, path: &Path, version: &str) -> Self {
            self.pnpm.insert(norm(path), ProbeOutcome::ok(version.to_string()));
            self
        }
    }

    impl ToolchainProbe for FakeProbe {
        fn node(&self, path: &Path) -> ProbeOutcome {
            self.node
                .get(&norm(path))
                .cloned()
                .unwrap_or_else(|| ProbeOutcome::failed("not configured", None))
        }

        fn npm(&self, _node: Option<&Path>, cli: &Path) -> ProbeOutcome {
            *self.npm_calls.lock().unwrap() += 1;
            self.npm
                .get(&norm(cli))
                .cloned()
                .unwrap_or_else(|| ProbeOutcome::failed("npm probe failed", None))
        }

        fn pnpm(&self, _node: Option<&Path>, entry: &Path, _native: bool) -> ProbeOutcome {
            *self.pnpm_calls.lock().unwrap() += 1;
            self.pnpm
                .get(&norm(entry))
                .cloned()
                .unwrap_or_else(|| ProbeOutcome::failed("pnpm probe failed", None))
        }
    }

    fn touch(root: &Path, rel: &str) -> PathBuf {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, b"stub").unwrap();
        path
    }

    fn touch_node(root: &Path, dir: &str) -> PathBuf {
        touch(root, &format!("{dir}/{}", node_file_name()))
    }

    fn base_inputs(root: &Path) -> ToolchainInputs {
        ToolchainInputs {
            mode: "auto".to_string(),
            package_manager: PackageManagerPreference::Auto,
            bin_dir: root.join("dsh-bin"),
            path_dirs: vec![root.join("user-bin")],
            home_dir: Some(root.join("home")),
            override_setting: ToolchainOverrideSetting::default(),
            selected: ToolchainOverrideSetting::default(),
            takeover: ToolTakeoverSetting::default(),
            bundled_node: None,
            bundled_npm_cli: None,
            bundled_pnpm_cli: None,
            bundled_node_version: Some("22.22.0".to_string()),
            bundled_npm_version: None,
            bundled_pnpm_version: None,
        }
    }

    #[test]
    fn selection_order_prefers_override_then_user_then_selected_then_bundled() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let override_node = touch_node(root, "override");
        let user_node = touch_node(root, "user-bin");
        let selected_node = touch_node(root, "selected");
        let bundled_node = touch_node(root, "bundled");
        let bundled_npm = touch(root, "bundled/node_modules/npm/bin/npm-cli.js");
        let bundled_pnpm = touch(root, "bundled-pnpm/bin/pnpm.cjs");
        let probe = FakeProbe::default()
            .node_ok(&override_node, "22.20.0")
            .node_ok(&user_node, "24.1.0")
            .node_ok(&selected_node, "22.21.0")
            .node_ok(&bundled_node, "22.22.0")
            .npm_ok(&bundled_npm, "10.9.4")
            .pnpm_ok(&bundled_pnpm, "11.7.0");
        let mut inputs = base_inputs(root);
        inputs.bundled_node = Some(bundled_node.clone());
        inputs.bundled_npm_cli = Some(bundled_npm.clone());
        inputs.bundled_pnpm_cli = Some(bundled_pnpm.clone());
        inputs.selected.node = Some(selected_node.to_string_lossy().into_owned());
        inputs.override_setting.node = Some(override_node.to_string_lossy().into_owned());

        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::Override);
        assert_eq!(status.node.path.as_deref().map(Path::new), Some(override_node.as_path()));

        inputs.override_setting.node = None;
        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::UserEnv);
        assert_eq!(status.node.path.as_deref().map(Path::new), Some(user_node.as_path()));

        inputs.path_dirs = vec![root.join("missing-bin")];
        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::UserSelected);
        assert_eq!(
            status.node.path.as_deref().map(Path::new),
            Some(selected_node.as_path())
        );

        inputs.selected.node = None;
        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::Bundled);
        assert_eq!(
            status.node.path.as_deref().map(Path::new),
            Some(bundled_node.as_path())
        );
        assert_eq!(status.npm.source, ToolSource::Bundled);
        assert_eq!(status.pnpm.source, ToolSource::Bundled);
    }

    #[test]
    fn detects_compatible_user_node_and_accompanying_npm() {
        let root = tempfile::tempdir().unwrap();
        let node = touch_node(root.path(), "user-bin");
        let npm = touch(root.path(), "user-bin/node_modules/npm/bin/npm-cli.js");
        let inputs = base_inputs(root.path());
        let probe = FakeProbe::default()
            .node_ok(&node, "24.24.0")
            .npm_ok(&npm, "11.8.0");
        let (found_node, found_npm) = detect_user_toolchain(&inputs, &probe);
        assert_eq!(found_node.map(|(path, _)| path), Some(node.clone()));
        assert_eq!(found_npm.map(|(path, _)| path), Some(npm));

        let no_npm = FakeProbe::default().node_ok(&node, "24.24.0");
        let (found_node, found_npm) = detect_user_toolchain(&inputs, &no_npm);
        assert_eq!(found_node.map(|(path, _)| path), Some(node));
        assert!(found_npm.is_none());
    }

    #[test]
    fn always_bundled_mode_uses_bundled_runtime_even_when_user_env_exists() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let bundled_node = touch_node(root, "bundled");
        let bundled_npm = touch(root, "bundled/node_modules/npm/bin/npm-cli.js");
        let bundled_pnpm = touch(root, "bundled-pnpm/bin/pnpm.cjs");
        let probe = FakeProbe::default()
            .node_ok(&user_node, "24.1.0")
            .node_ok(&bundled_node, "22.22.0")
            .npm_ok(&bundled_npm, "10.9.4")
            .pnpm_ok(&bundled_pnpm, "11.7.0");
        let mut inputs = base_inputs(root);
        inputs.mode = "always_bundled".to_string();
        inputs.bundled_node = Some(bundled_node.clone());
        inputs.bundled_npm_cli = Some(bundled_npm.clone());
        inputs.bundled_pnpm_cli = Some(bundled_pnpm.clone());

        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::Bundled);
        assert_eq!(status.node.path.as_deref().map(Path::new), Some(bundled_node.as_path()));
        assert_eq!(status.npm.source, ToolSource::Bundled);
        // 用户安装仍被识别，环境页继续显示系统接管并禁用开关。
        assert!(status.node.user_detected);
        assert!(status.node.takeover_disabled);
        assert!(!status.node.takeover_enabled);
    }

    #[test]
    fn incompatible_user_node_falls_back_to_bundled_and_keeps_details() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let bundled_node = touch_node(root, "bundled");
        let bundled_npm = touch(root, "bundled/node_modules/npm/bin/npm-cli.js");
        let probe = FakeProbe::default()
            .node_outcome(
                &user_node,
                ProbeOutcome {
                    version: Some("18.20.0".to_string()),
                    compatible: false,
                    reason: Some("unsupported Node.js version 18.20.0".to_string()),
                    stderr: Some("raw node stderr".to_string()),
                    electron: false,
                },
            )
            .node_ok(&bundled_node, "22.22.0")
            .npm_ok(&bundled_npm, "10.9.4");
        let mut inputs = base_inputs(root);
        inputs.bundled_node = Some(bundled_node);
        inputs.bundled_npm_cli = Some(bundled_npm);

        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::Bundled);
        assert!(status.node.user_detected);
        assert!(!status.node.takeover_enabled);
        assert!(status.node.takeover_disabled);
        assert!(status.node.candidates_checked.iter().any(|candidate| {
            candidate.path.contains("user-bin") && candidate.reason.contains("18.20.0")
        }));
    }

    #[test]
    fn compatible_user_tool_disables_takeover_switch_and_reports_system_takeover() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let user_npm = touch(root, "user-bin/node_modules/npm/bin/npm-cli.js");
        let probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .npm_ok(&user_npm, "11.21.3");
        let inputs = base_inputs(root);

        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.node.source, ToolSource::UserEnv);
        assert_eq!(status.npm.source, ToolSource::UserEnv);
        assert_eq!(status.npm.path.as_deref().map(Path::new), Some(user_npm.as_path()));
        assert!(status.node.user_detected);
        assert!(status.npm.user_detected);
        assert!(!status.node.takeover_enabled);
        assert!(status.node.takeover_disabled);
        assert_eq!(status.node.takeover_reason.as_deref(), Some("system_takeover"));
        assert!(!status.npm.takeover_enabled);
        assert!(status.npm.takeover_disabled);
    }

    #[test]
    fn npm_cmd_wrapper_without_cli_entry_is_not_accepted_as_user_install() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let _npm_wrapper = touch(root, "user-bin/npm.cmd");
        let probe = FakeProbe::default().node_ok(&user_node, "24.24.0");
        let inputs = base_inputs(root);

        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.npm.source, ToolSource::Missing);
        assert!(!status.npm.user_detected);
        assert!(*probe.npm_calls.lock().unwrap() == 0);
        assert!(status.npm.candidates_checked.iter().any(|candidate| {
            candidate.reason.contains("existence is not enough")
        }));
    }

    #[test]
    fn dsh_generated_directory_is_skipped_during_user_detection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let shim_node = touch_node(root, "dsh-bin");
        let probe = FakeProbe::default().node_ok(&shim_node, "24.24.0");
        let mut inputs = base_inputs(root);
        inputs.path_dirs = vec![root.join("dsh-bin")];

        let status = resolve_with_probe(&inputs, &probe);
        assert!(!status.node.user_detected);
        assert_eq!(status.node.source, ToolSource::Missing);
    }

    #[test]
    fn user_pnpm_resolves_global_cli_layout_and_rejects_outdated_major() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let pnpm_cli = touch(root, "user-bin/node_modules/pnpm/bin/pnpm.cjs");
        let probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .pnpm_ok(&pnpm_cli, "11.7.0");
        let inputs = base_inputs(root);
        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.pnpm.source, ToolSource::UserEnv);
        assert_eq!(status.pnpm.path.as_deref().map(Path::new), Some(pnpm_cli.as_path()));
        assert!(status.pnpm.user_detected);
        assert!(status.pnpm.takeover_disabled);

        let outdated_entry = touch(root, "other/pnpm.cjs");
        let mut outdated_probe = FakeProbe::default().node_ok(&user_node, "24.24.0");
        outdated_probe.pnpm.insert(
            norm(&outdated_entry),
            ProbeOutcome {
                version: Some("9.15.0".to_string()),
                compatible: false,
                reason: Some("pnpm 9.15.0 is below the required major 10".to_string()),
                stderr: None,
                electron: false,
            },
        );
        let mut inputs = base_inputs(root);
        inputs.path_dirs = vec![root.join("other")];
        let status = resolve_with_probe(&inputs, &outdated_probe);
        assert_eq!(status.pnpm.source, ToolSource::Missing);
        assert!(status.pnpm.user_detected);
        assert!(status.pnpm.takeover_disabled);
    }

    #[test]
    fn structured_env_contains_matching_paths_versions_sources_and_compatibility() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let user_npm = touch(root, "user-bin/node_modules/npm/bin/npm-cli.js");
        let probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .npm_ok(&user_npm, "11.21.3");
        let inputs = base_inputs(root);
        let status = resolve_with_probe(&inputs, &probe);
        let env = status.structured_env();
        assert_eq!(
            env.get("DSH_TOOLCHAIN_NODE").map(Path::new),
            Some(user_node.as_path())
        );
        assert_eq!(
            env.get("DSH_NPM_CLI").map(Path::new),
            Some(user_npm.as_path())
        );
        assert_eq!(env.get("DSH_TOOLCHAIN_NODE_SOURCE").map(String::as_str), Some("user_env"));
        assert_eq!(env.get("DSH_TOOLCHAIN_NODE_VERSION").map(String::as_str), Some("24.24.0"));
        assert_eq!(env.get("DSH_TOOLCHAIN_NODE_COMPATIBLE").map(String::as_str), Some("1"));
        let json: serde_json::Value = serde_json::from_str(env.get("DSH_TOOLCHAIN").unwrap()).unwrap();
        assert_eq!(json["npm"]["version"], "11.21.3");
    }

    #[test]
    fn pnpm_preference_reports_user_bundled_fallback_and_missing_states() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let user_pnpm = touch(root, "user-bin/node_modules/pnpm/bin/pnpm.cjs");
        let bundled_node = touch_node(root, "bundled");
        let bundled_npm = touch(root, "bundled/node_modules/npm/bin/npm-cli.js");
        let bundled_pnpm = touch(root, "bundled-pnpm/bin/pnpm.cjs");

        let mut inputs = base_inputs(root);
        inputs.package_manager = PackageManagerPreference::Pnpm;
        inputs.bundled_node = Some(bundled_node.clone());
        inputs.bundled_npm_cli = Some(bundled_npm.clone());
        inputs.bundled_pnpm_cli = Some(bundled_pnpm.clone());

        let compatible_probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .node_ok(&bundled_node, "22.22.0")
            .npm_ok(&bundled_npm, "10.9.4")
            .pnpm_ok(&user_pnpm, "11.7.0")
            .pnpm_ok(&bundled_pnpm, "11.7.0");
        let status = resolve_with_probe(&inputs, &compatible_probe);
        assert_eq!(status.package_manager, "pnpm");
        assert_eq!(status.pnpm.source, ToolSource::UserEnv);
        assert_eq!(
            status.diagnostics.get("package_manager").map(String::as_str),
            Some("pnpm")
        );
        assert_eq!(
            status.diagnostics.get("pnpm_preference").map(String::as_str),
            Some("user")
        );

        let outdated_probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .node_ok(&bundled_node, "22.22.0")
            .npm_ok(&bundled_npm, "10.9.4")
            .pnpm_ok(&bundled_pnpm, "11.7.0");
        let mut outdated_probe = outdated_probe;
        outdated_probe.pnpm.insert(
            norm(&user_pnpm),
            ProbeOutcome {
                version: Some("9.15.0".to_string()),
                compatible: false,
                reason: Some("pnpm 9.15.0 is below the required major 10".to_string()),
                stderr: None,
                electron: false,
            },
        );
        let status = resolve_with_probe(&inputs, &outdated_probe);
        assert_eq!(status.pnpm.source, ToolSource::Bundled);
        assert_eq!(
            status.diagnostics.get("pnpm_preference").map(String::as_str),
            Some("bundled_fallback_incompatible")
        );

        inputs.bundled_pnpm_cli = None;
        inputs.path_dirs = vec![root.join("missing-bin")];
        inputs.selected.pnpm = None;
        inputs.override_setting.pnpm = None;
        inputs.mode = "auto".to_string();
        let status = resolve_with_probe(&inputs, &outdated_probe);
        assert!(!status.pnpm.compatible);
        assert_eq!(
            status.diagnostics.get("pnpm_preference").map(String::as_str),
            Some("missing")
        );
    }

    #[test]
    fn pnpm_preference_reports_bundled_policy_when_mode_forces_bundled_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let user_pnpm = touch(root, "user-bin/node_modules/pnpm/bin/pnpm.cjs");
        let bundled_node = touch_node(root, "bundled");
        let bundled_npm = touch(root, "bundled/node_modules/npm/bin/npm-cli.js");
        let bundled_pnpm = touch(root, "bundled-pnpm/bin/pnpm.cjs");
        let probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .node_ok(&bundled_node, "22.22.0")
            .npm_ok(&bundled_npm, "10.9.4")
            .pnpm_ok(&user_pnpm, "11.7.0")
            .pnpm_ok(&bundled_pnpm, "11.7.0");
        let mut inputs = base_inputs(root);
        inputs.mode = "always_bundled".to_string();
        inputs.package_manager = PackageManagerPreference::Pnpm;
        inputs.bundled_node = Some(bundled_node);
        inputs.bundled_npm_cli = Some(bundled_npm);
        inputs.bundled_pnpm_cli = Some(bundled_pnpm);

        let status = resolve_with_probe(&inputs, &probe);
        assert_eq!(status.pnpm.source, ToolSource::Bundled);
        assert_eq!(
            status.diagnostics.get("pnpm_preference").map(String::as_str),
            Some("bundled_policy")
        );
    }

    #[test]
    fn pnpm_candidate_scan_skips_older_versions_for_minimum_core_version() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user_node = touch_node(root, "user-bin");
        let old_pnpm = touch(root, "first/node_modules/pnpm/bin/pnpm.cjs");
        let new_pnpm = touch(root, "second/node_modules/pnpm/bin/pnpm.cjs");
        let mut inputs = base_inputs(root);
        inputs.path_dirs = vec![root.join("first"), root.join("second")];
        let probe = FakeProbe::default()
            .node_ok(&user_node, "24.24.0")
            .pnpm_ok(&old_pnpm, "10.25.9")
            .pnpm_ok(&new_pnpm, "10.26.0");
        let minimum = semver::Version::new(10, 26, 0);
        let (path, version, _native) = detect_user_pnpm_at_least(&inputs, &probe, &minimum)
            .expect("newer pnpm candidate must be selected");
        assert_eq!(path, new_pnpm);
        assert_eq!(version, "10.26.0");
        let too_high = semver::Version::new(11, 0, 0);
        assert!(detect_user_pnpm_at_least(&inputs, &probe, &too_high).is_none());
    }
}
