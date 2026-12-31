//! 本地核心发现：探测用户通过 CLI（npm/pnpm 全局安装）自行安装的 dsh。
//!
//! 只基于文件系统与 PATH 探测，不派生子进程。核心来源判定见
//! [`crate::service::core`] 模块头的说明。

use crate::service::cli;
use crate::{AppHandle, config};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
#[cfg(unix)]
use tauri::Manager;
use tauri::Runtime;

/// 解析出的本地核心信息
pub(super) struct LocalCore {
    /// 包目录（`node_modules/@deepseek-ai/dsh`）
    pub(super) package_dir: PathBuf,
    pub(super) version: String,
    /// `lib/bin.js` 入口
    pub(super) bin: PathBuf,
    pub(super) uses_pnpm: bool,
}

/// 用户 dsh 可执行文件：扫描 PATH 及常见安装目录，仅跳过本应用生成的 shim；
/// 其余未带生成标记的同名 `dsh`（含 bin 目录下用户自行安装的）视为用户本地安装。
///
/// 与 pnpm shim 的"用户优先"策略一致，只排除我们自己生成的 shim，而非整个 bin
/// 目录——用户可能恰好把 npm/pnpm 全局 dsh 装进 `~/.local/bin`（Unix XDG 约定，
/// 与本应用 shim 目录相同），若整目录跳过会误判为"无本地 dsh"（issue #54）。
fn user_dsh_bin_candidates<R: Runtime>(app_handle: &AppHandle<R>) -> Vec<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &["dsh.cmd", "dsh.exe", "dsh.bat"]
    } else {
        &["dsh"]
    };
    let mut found = Vec::new();

    // 0. 用户显式指定路径（`DSH_CLI_PATH`，发现优先级最高）
    if let Some(cli_path) = std::env::var_os("DSH_CLI_PATH") {
        let p = PathBuf::from(cli_path);
        let matches = p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| candidates.contains(&n))
            .unwrap_or(false);
        if matches && p.is_file() {
            found.push(p);
        }
    }

    let path_dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| !dir.as_os_str().is_empty())
            .collect();

    // Unix 上从 Finder/launchd 启动时 PATH 可能不完整，补充 `~/.local/bin`
    // （XDG 约定下用户安装 CLI 的常见位置，且与本应用 shim 目录相同）；
    // macOS 额外补充 Homebrew 常见安装目录。
    #[cfg(unix)]
    let dirs: Vec<PathBuf> = {
        let mut dirs = path_dirs;
        if let Ok(home) = app_handle.path().home_dir() {
            dirs.push(home.join(".local").join("bin"));
            append_unix_dsh_dirs(&mut dirs, &home);
        }
        #[cfg(target_os = "macos")]
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        dirs
    };

    // Windows：GUI 进程不读取交互式 shell 配置，fnm（及部分 nvm 衍生）通过
    // shell 初始化把 node 安装目录（含 npm 全局 bin）注入继承 PATH —— 桌面端
    // 补不到这份环境，导致 fnm 全局安装的 `dsh` 漏检（issue #229）。因此在
    // 继承 PATH 之后补充 npm / fnm 的标准用户目录，与 pnpm 探测策略一致。
    #[cfg(windows)]
    let dirs = {
        let _ = &app_handle;
        let mut dirs = path_dirs;
        append_windows_dsh_dirs(&mut dirs);
        dirs
    };

    for dir in &dirs {
        for name in candidates {
            let candidate = dir.join(name);
            if candidate.is_file() && !cli::is_generated_shim(&candidate) {
                found.push(candidate);
            }
        }
    }
    found
}

pub(super) fn find_user_dsh_bin<R: Runtime>(app_handle: &AppHandle<R>) -> Option<PathBuf> {
    user_dsh_bin_candidates(app_handle).into_iter().next()
}

/// 在给定目录列表中查找用户 dsh（跳过本应用生成的 shim）。
#[cfg(test)]
fn scan_dirs_for_user_dsh(dirs: &[PathBuf], candidates: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        for name in candidates {
            let candidate = dir.join(name);
            // 仅跳过本应用生成的 shim（内容含生成标记）；用户手动安装的 dsh 命中
            if candidate.is_file() && !cli::is_generated_shim(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Unix GUI 进程的 PATH 可能早于用户安装（且 nvm/volta/asdf/fnm 等版本管理器
/// 只把 node 目录注入 shell 内 PATH，桌面菜单/自启的 GUI 进程看不到），补充这些
/// 工具的标准用户目录。
///
/// 覆盖的布局（issue #302 只修了 Windows，Unix 侧漏检，见 issue #229 / #443）：
/// - nvm：`~/.nvm/versions/node/<version>/bin`；
/// - volta：`~/.volta/bin`；
/// - asdf：`~/.asdf/shims`；
/// - fnm：`$XDG_DATA_HOME/fnm/node-versions/<version>/installation/bin`，
///   XDG 未设置时按平台回退 Linux `~/.local/share/fnm`、macOS
///   `~/Library/Application Support/fnm`（见 fnm README 的 `FNM_DIR` 默认值）。
///
/// 只补充能确定存在的绝对目录，且按顺序去重。继承 PATH 仍优先。
#[cfg(unix)]
fn append_unix_dsh_dirs(dirs: &mut Vec<PathBuf>, home: &Path) {
    let mut append = |dir: PathBuf| {
        if dir.is_absolute() && dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };

    append(home.join(".volta").join("bin"));
    append(home.join(".asdf").join("shims"));

    append_version_dirs(
        &mut append,
        &home.join(".nvm").join("versions").join("node"),
    );

    let xdg = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let pnpm_home = std::env::var_os("PNPM_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    append_pnpm_bin_dirs(&mut append, home, pnpm_home.as_deref(), xdg.as_deref());
    for root in fnm_version_roots(home, xdg.as_deref()) {
        append_version_dirs(&mut append, &root);
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn append_pnpm_bin_dirs(
    append: &mut impl FnMut(PathBuf),
    home: &Path,
    pnpm_home: Option<&Path>,
    xdg_data_home: Option<&Path>,
) {
    if let Some(pnpm_home) = pnpm_home {
        append(pnpm_home.join("bin"));
        append(pnpm_home.to_path_buf());
    }
    if let Some(xdg) = xdg_data_home {
        append(xdg.join("pnpm").join("bin"));
        append(xdg.join("pnpm"));
    }
    append(home.join(".local").join("share").join("pnpm").join("bin"));
    append(home.join(".local").join("share").join("pnpm"));
    append(home.join("Library").join("pnpm").join("bin"));
    append(home.join("Library").join("pnpm"));
}

/// fnm 的 `node-versions` 根目录候选（按优先级）：`$XDG_DATA_HOME/fnm`，以及
/// 平台默认目录。多列一个不存在的根无害（`append_version_dirs` 会静默跳过），
/// 因此不做平台条件编译，避免漏掉 XDG 已设置但位于非默认位置的情况。
#[cfg(unix)]
fn fnm_version_roots(home: &Path, xdg_data_home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(xdg) = xdg_data_home {
        roots.push(xdg.join("fnm").join("node-versions"));
    }
    roots.push(
        home.join(".local")
            .join("share")
            .join("fnm")
            .join("node-versions"),
    );
    roots.push(
        home.join("Library")
            .join("Application Support")
            .join("fnm")
            .join("node-versions"),
    );
    roots
}

/// 遍历 `<root>/<version>/` 形态的版本目录，把各版本下的 `bin` 目录追加进去。
///
/// 按语义化版本**降序**（较新版本先被扫描到，多版本并存时优先命中新装的 dsh）；
/// 版本名无法解析时排在其后，仍保证不漏检。目录缺失或不可读时静默跳过——
/// 探测失败不应阻断启动。
#[cfg(unix)]
fn append_version_dirs(append: &mut impl FnMut(PathBuf), root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    versions.sort_by_key(|dir| std::cmp::Reverse(version_key(dir)));
    for version in versions {
        // nvm：`<version>/bin`；fnm：`<version>/installation/bin` 与 `<version>/bin`
        append(version.join("bin"));
        append(version.join("installation").join("bin"));
    }
}

/// 版本目录名的排序键：解析为 `(semver, 原名)`，解析失败时 semver 视为最小，
/// 从而排在所有可解析版本之后（`Option<Version>` 的 `Ord` 已满足该语义）。
fn version_key(dir: &Path) -> (Option<semver::Version>, String) {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let parsed = semver::Version::parse(name.trim_start_matches('v')).ok();
    (parsed, name)
}

/// Windows GUI 进程的 PATH 可能早于用户安装（且 fnm 等版本管理器只把 node 目录
/// 注入 shell 内 PATH，GUI 进程看不到），补充这些工具的标准用户目录。
///
/// 覆盖两类常见布局：
/// - npm 全局：`%APPDATA%\npm`（`dsh.cmd` 与 `node_modules\@deepseek-ai\dsh` 同级）；
/// - fnm 全局：`%LOCALAPPDATA%\fnm\node-versions\<version>\installation`
///   （`node_modules\.bin\dsh.cmd` shim，包目录位于 `node_modules\@deepseek-ai\dsh`，
///   见 issue #229；`~/.fnm` 在 Windows 上极少使用，本函数只在 LOCALAPPDATA 下探测）。
///
/// 只补充能确定存在的绝对目录，且按顺序去重。继承 PATH 仍优先。
#[cfg(windows)]
fn append_windows_dsh_dirs(dirs: &mut Vec<PathBuf>) {
    let mut append = |dir: PathBuf| {
        if dir.is_absolute() && dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };

    if let Some(appdata) = std::env::var_os("APPDATA") {
        // npm 全局 bin 目录（标准 npm 布局：shim 与 node_modules 同级）
        append(PathBuf::from(appdata).join("npm"));
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        append(PathBuf::from(&local_app_data).join("pnpm"));
        let fnm_versions = PathBuf::from(&local_app_data)
            .join("fnm")
            .join("node-versions");
        if let Ok(entries) = std::fs::read_dir(&fnm_versions) {
            for entry in entries.flatten() {
                // 版本目录下 `installation` 是 node 实际安装根；npm 全局包位于其
                // `node_modules\@deepseek-ai\dsh`，shim 在 `node_modules\.bin\dsh.cmd`
                //（fnm 也可能放到 `installation\bin`，一并补充）。
                let installation = entry.path().join("installation");
                if installation.is_dir() {
                    append(installation.join("node_modules").join(".bin"));
                    append(installation.join("bin"));
                    append(installation);
                }
            }
        }
    }
    for variable in ["PNPM_HOME", "NPM_CONFIG_PREFIX", "npm_config_prefix"] {
        if let Some(value) = std::env::var_os(variable) {
            let root = PathBuf::from(value);
            append(root.join("bin"));
            append(root);
        }
    }
}

/// 在给定前缀下探测 `node_modules/@deepseek-ai/dsh` 包目录。
fn probe_package_dir(prefix: &Path) -> Option<PathBuf> {
    let p = prefix.join("node_modules").join("@deepseek-ai").join("dsh");
    p.join("package.json").is_file().then_some(p)
}

fn probe_pnpm_globals(prefix: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(prefix.join("global")) else {
        return Vec::new();
    };
    let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    versions.sort_by_key(|dir| std::cmp::Reverse(version_key(dir)));
    let mut found = Vec::new();
    for version in versions {
        if let Some(dir) = probe_package_dir(&version) {
            found.push(dir);
        }
        let Ok(entries) = std::fs::read_dir(&version) else {
            continue;
        };
        let mut children: Vec<(bool, PathBuf)> = entries
            .flatten()
            .map(|entry| {
                let path = entry.path();
                let real_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                (!real_dir, path)
            })
            .collect();
        children.sort();
        for (_, child) in children {
            if let Some(dir) = probe_package_dir(&child) {
                found.push(dir);
            }
        }
    }
    found
}

fn probe_pnpm_global(prefix: &Path) -> Option<PathBuf> {
    probe_pnpm_globals(prefix).into_iter().next()
}

/// 由 dsh 可执行文件路径推导候选"安装前缀"（npm/pnpm 全局安装根目录）：
/// - bin 目录本身（node_modules 与 bin 同级）；
/// - bin 目录的父目录（标准 npm 全局布局：`<prefix>/bin/dsh`，包目录位于
///   `<prefix>/lib/node_modules` 或 `<prefix>/node_modules`）；
/// - `node_modules/.bin` 的父目录（fnm/pnpm 全局布局：shim 位于
///   `<prefix>/node_modules/.bin/dsh`，包目录位于 `<prefix>/node_modules/@deepseek-ai/dsh`）。
fn prefix_candidates(bin: &Path) -> Vec<PathBuf> {
    let Some(bin_dir) = bin.parent() else {
        return Vec::new();
    };
    let mut prefixes = vec![bin_dir.to_path_buf()];
    let dir_name = bin_dir.file_name().and_then(|n| n.to_str());
    // 仅当 bin 目录名为 `bin` 时才把父目录作为前缀候选，避免无关目录被误判
    if dir_name == Some("bin")
        && let Some(parent) = bin_dir.parent()
    {
        prefixes.push(parent.to_path_buf());
    }
    // fnm/pnpm 全局布局：shim 位于 `<prefix>/node_modules/.bin`，包目录位于
    // `<prefix>/node_modules/@deepseek-ai/dsh`，故前缀候选取 `.bin` 的祖父目录
    // （即 `node_modules` 的父目录 `<prefix>`）。
    if dir_name == Some(".bin")
        && bin_dir
            .parent()
            .and_then(|n| n.file_name())
            .and_then(|n| n.to_str())
            == Some("node_modules")
        && let Some(prefix) = bin_dir.parent().and_then(Path::parent)
    {
        prefixes.push(prefix.to_path_buf());
    }
    prefixes
}

fn package_dirs_for_bin(bin: &Path, uses_pnpm: bool) -> Vec<PathBuf> {
    let prefixes = prefix_candidates(bin);
    if uses_pnpm {
        return prefixes
            .iter()
            .flat_map(|prefix| probe_pnpm_globals(prefix))
            .collect();
    }
    prefixes
        .iter()
        .filter_map(|prefix| {
            probe_package_dir(prefix).or_else(|| probe_package_dir(&prefix.join("lib")))
        })
        .collect()
}

/// 由 dsh bin 路径推导包目录（纯文件系统探测，便于测试）。
fn package_dir_from_bin(bin: &Path) -> Option<PathBuf> {
    package_dirs_for_bin(bin, false)
        .into_iter()
        .chain(package_dirs_for_bin(bin, true))
        .next()
}

const NATIVE_ENTRY_PACKAGES: &[&str] =
    &["node-addon-require-builtin", "node-addon-internal-loader"];
const NATIVE_PLATFORM_PREFIXES: &[&str] =
    &["node-addon-require-builtin-", "node-addon-internal-loader-"];

fn resolved_package_dir(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn package_wrapper_node_modules(package_dir: &Path) -> Option<PathBuf> {
    let parent = package_dir.parent()?;
    if parent.file_name()? == "node_modules" {
        return Some(parent.to_path_buf());
    }
    let scope = parent.file_name()?.to_str()?;
    let grandparent = parent.parent()?;
    (scope.starts_with('@') && grandparent.file_name()? == "node_modules")
        .then(|| grandparent.to_path_buf())
}

fn package_dir_in(node_modules: &Path, name: &str) -> Option<PathBuf> {
    let package = node_modules.join(name);
    package.join("package.json").is_file().then_some(package)
}

fn native_platform_package_names(node_modules: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(node_modules) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let is_platform = NATIVE_PLATFORM_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix));
            (is_platform && entry.path().join("package.json").is_file()).then_some(name)
        })
        .collect();
    names.sort();
    names
}

fn cjs_resolves_from(package_dir: &Path, name: &str) -> bool {
    package_dir.ancestors().any(|ancestor| {
        let modules =
            if ancestor.file_name().and_then(|value| value.to_str()) == Some("node_modules") {
                ancestor.to_path_buf()
            } else {
                ancestor.join("node_modules")
            };
        modules.join(name).join("package.json").is_file()
    })
}

fn native_platform_suffix() -> Option<String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        "arm" => "arm",
        _ => return None,
    };
    match std::env::consts::OS {
        "linux" => Some(format!(
            "linux-{arch}-{}",
            if cfg!(target_env = "musl") {
                "musl"
            } else {
                "gnu"
            }
        )),
        "macos" => Some(format!("darwin-{arch}")),
        "windows" => Some(format!("win32-{arch}-msvc")),
        _ => None,
    }
}

#[cfg(test)]
fn write_test_native_entries(wrapper: &Path) {
    for name in [
        "node-addon-require-builtin",
        "node-addon-native-custom-loader",
    ] {
        let dir = wrapper.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"{name}","version":"0.1.10"}}"#),
        )
        .unwrap();
    }
}

#[cfg(test)]
pub(crate) fn write_test_native_binding_in(wrapper: &Path, platform_suffix: &str) {
    write_test_native_entries(wrapper);
    let platform = format!("node-addon-require-builtin-{platform_suffix}");
    let dir = wrapper.join(&platform);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("package.json"),
        format!(r#"{{"name":"{platform}","version":"0.1.10"}}"#),
    )
    .unwrap();
}

#[cfg(test)]
pub(crate) fn write_test_native_binding(package_dir: &Path) {
    let Some(suffix) = native_platform_suffix() else {
        return;
    };
    let Some(wrapper) = package_wrapper_node_modules(package_dir) else {
        return;
    };
    write_test_native_binding_in(&wrapper, &suffix);
}

fn native_binding_discovery(core_dir: &Path) -> (Option<PathBuf>, Vec<PathBuf>) {
    let core_dir = resolved_package_dir(core_dir);
    let Some(core_modules) = package_wrapper_node_modules(&core_dir) else {
        return (None, Vec::new());
    };

    let mut packages = Vec::new();
    for name in NATIVE_ENTRY_PACKAGES {
        if let Some(package) = package_dir_in(&core_modules, name) {
            packages.push(resolved_package_dir(&package));
        }
    }
    if let Some(package) = package_dir_in(&core_modules, "@deepseek-ai/cordis-plugin-loader") {
        packages.push(resolved_package_dir(&package));
    }

    let mut wrappers = Vec::new();
    let mut seen = packages.clone();
    let mut index = 0;
    while index < packages.len() {
        let package = packages[index].clone();
        index += 1;
        let Some(wrapper) = package_wrapper_node_modules(&package) else {
            continue;
        };
        if !wrappers.contains(&wrapper) {
            wrappers.push(wrapper.clone());
        }
        for name in NATIVE_ENTRY_PACKAGES {
            let Some(entry) = package_dir_in(&wrapper, name) else {
                continue;
            };
            let entry = resolved_package_dir(&entry);
            if !seen.contains(&entry) {
                seen.push(entry.clone());
                packages.push(entry);
            }
        }
    }
    if !wrappers.contains(&core_modules) {
        wrappers.push(core_modules);
    }

    let loader = wrappers
        .iter()
        .find_map(|wrapper| package_dir_in(wrapper, "node-addon-native-custom-loader"))
        .map(|package| resolved_package_dir(&package));
    (loader, wrappers)
}

/// pnpm 隔离布局下平台原生包所在 `node_modules` 目录。
///
/// pnpm 把平台包放在 `node-addon-require-builtin`（或其 peer 承载层）的虚拟
/// store 目录，而 loader 按自身真实路径解析时逐级向上找不到平台包（issue #1867）。
/// 只有常规 Node 解析确实找不到平台包时才返回对应目录；npm 平铺布局不受影响。
pub(crate) fn local_core_native_node_paths(core_dir: &Path) -> Vec<PathBuf> {
    let (loader, wrappers) = native_binding_discovery(core_dir);
    let Some(loader) = loader else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for wrapper in wrappers {
        let names = native_platform_package_names(&wrapper);
        if names.is_empty() {
            continue;
        }
        if names.iter().any(|name| !cjs_resolves_from(&loader, name)) && !paths.contains(&wrapper) {
            paths.push(wrapper);
        }
    }
    paths
}

fn node_path_resolves(package: &str, node_path: Option<&OsStr>, base_dir: &Path) -> bool {
    let Some(node_path) = node_path else {
        return false;
    };
    std::env::split_paths(node_path).any(|entry| {
        if entry.as_os_str().is_empty() {
            return false;
        }
        let dir = if entry.is_absolute() {
            entry
        } else {
            base_dir.join(entry)
        };
        dir.join(package).join("package.json").is_file()
    })
}

fn local_build_binding_available(
    package_dirs: &[PathBuf],
    platform_suffix: &str,
    disabled: bool,
    backend: &str,
) -> bool {
    // nodeabi 目录带运行时 process.versions.modules，静态探测无法确认 Electron 实际 ABI，
    // 保守只认与 ABI 无关的 napi-v9，实际导出与 ABI 仍由 loader 校验。
    if disabled || !matches!(backend, "" | "auto" | "napi") {
        return false;
    }
    package_dirs.iter().any(|package_dir| {
        package_dir
            .join("build")
            .join("napi")
            .join(format!("napi-v9-{platform_suffix}"))
            .join("require_builtin.node")
            .is_file()
    })
}

fn native_binding_check(
    core_dir: &Path,
    platform_suffix: Option<&str>,
    node_path: Option<&OsStr>,
) -> Result<(), String> {
    let optional_allowed =
        !std::env::var("NARB_DISABLE_OPTIONAL_PACKAGE").is_ok_and(|value| value == "1");
    let local_build_disabled =
        std::env::var("NARB_DISABLE_LOCAL_BUILD").is_ok_and(|value| value == "1");
    let backend = std::env::var("NARB_BACKEND").unwrap_or_default();
    native_binding_check_with_policy(
        core_dir,
        platform_suffix,
        node_path,
        optional_allowed,
        local_build_disabled,
        &backend,
    )
}

fn native_binding_check_with_policy(
    core_dir: &Path,
    platform_suffix: Option<&str>,
    node_path: Option<&OsStr>,
    optional_allowed: bool,
    local_build_disabled: bool,
    backend: &str,
) -> Result<(), String> {
    let (loader, wrappers) = native_binding_discovery(core_dir);
    let mut required_entries = Vec::new();
    for entry in NATIVE_ENTRY_PACKAGES {
        if wrappers
            .iter()
            .any(|wrapper| package_dir_in(wrapper, entry).is_some())
        {
            required_entries.push(*entry);
        }
    }
    if required_entries.is_empty() {
        return Ok(());
    }
    let Some(loader) = loader else {
        return Err(format!(
            "CORE_LOCAL_NATIVE_BINDING_LOADER_MISSING: native loader package node-addon-native-custom-loader is missing (required by {})",
            required_entries.join(", ")
        ));
    };
    let Some(suffix) = platform_suffix else {
        return Ok(());
    };
    let mut missing = Vec::new();
    for entry in required_entries {
        let package = format!("{entry}-{suffix}");
        let in_wrapper = wrappers
            .iter()
            .any(|wrapper| package_dir_in(wrapper, &package).is_some());
        let entry_dirs: Vec<PathBuf> = wrappers
            .iter()
            .filter_map(|wrapper| package_dir_in(wrapper, entry))
            .map(|package| resolved_package_dir(&package))
            .collect();
        let optional_available = optional_allowed
            && (in_wrapper
                || cjs_resolves_from(&loader, &package)
                || node_path_resolves(&package, node_path, core_dir));
        let local_build =
            local_build_binding_available(&entry_dirs, suffix, local_build_disabled, backend);
        if !optional_available && !local_build {
            missing.push(package);
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "CORE_LOCAL_NATIVE_BINDING_MISSING: native binding package missing for this platform: {}",
            missing.join(", ")
        ))
    }
}

/// 读取包目录 package.json 的 version 字段
fn read_package_version(dir: &Path) -> Option<String> {
    let content = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&content).ok()?;
    v.get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_start_matches('v').to_string())
}

fn local_core_at(package_dir: PathBuf, uses_pnpm: bool) -> Option<LocalCore> {
    let version = read_package_version(&package_dir)?;
    let bin = package_dir.join("lib").join("bin.js");
    if !bin.is_file() {
        return None;
    }
    if uses_pnpm {
        let suffix = native_platform_suffix();
        let node_path = std::env::var_os("NODE_PATH");
        if let Err(reason) =
            native_binding_check(&package_dir, suffix.as_deref(), node_path.as_deref())
        {
            static WARNED: OnceLock<()> = OnceLock::new();
            if WARNED.set(()).is_ok() {
                log::warn!(
                    "CORE_LOCAL_NATIVE_BINDING_UNAVAILABLE: local core {version} at {} is ignored: {reason}; reinstall it with `pnpm add -g @deepseek-ai/dsh@{version}` (do not skip optional dependencies) or switch to a managed core",
                    package_dir.display(),
                );
            }
            return None;
        }
    }
    Some(LocalCore {
        package_dir,
        version,
        bin,
        uses_pnpm,
    })
}

fn selected_local_core(bins: &[PathBuf], preference: &str) -> Option<LocalCore> {
    if preference == config::PACKAGE_MANAGER_AUTO {
        let bin = bins.first()?;
        let package_dir = package_dir_from_bin(bin)?;
        return local_core_at(package_dir, local_core_uses_pnpm_bin(bin));
    }
    let managers = if preference == config::PACKAGE_MANAGER_PNPM {
        [true, false]
    } else {
        [false, true]
    };
    for uses_pnpm in managers {
        for bin in bins {
            for package_dir in package_dirs_for_bin(bin, uses_pnpm) {
                if let Some(core) = local_core_at(package_dir, uses_pnpm) {
                    return Some(core);
                }
            }
        }
    }
    None
}

/// 本地核心：包目录 + 版本 + bin.js 入口。任一环节缺失视为不存在。
pub(super) fn local_core<R: Runtime>(app_handle: &AppHandle<R>) -> Option<LocalCore> {
    selected_local_core(
        &user_dsh_bin_candidates(app_handle),
        &config::package_manager_preference(app_handle),
    )
}

/// 本地核心的包目录（「打开目录」入口用）；未检测到本地核心时返回 None。
pub fn local_core_package_dir(app_handle: &AppHandle) -> Option<PathBuf> {
    local_core(app_handle).map(|c| c.package_dir)
}

/// 本地核心是否由 pnpm 全局布局管理（决定更新走 pnpm 还是 npm）。
fn local_core_uses_pnpm<R: Runtime>(app_handle: &AppHandle<R>) -> bool {
    local_core(app_handle).is_some_and(|core| core.uses_pnpm)
}

fn local_core_uses_pnpm_bin(bin: &Path) -> bool {
    let prefixes = prefix_candidates(bin);
    // npm 布局命中（node_modules 包存在）→ npm 管理
    let npm_layout = prefixes
        .iter()
        .any(|p| probe_package_dir(p).is_some() || probe_package_dir(&p.join("lib")).is_some());
    let pnpm_layout = prefixes
        .iter()
        .any(|p| probe_pnpm_global(p).is_some());
    !npm_layout && pnpm_layout
}

fn latest_version_query_args(uses_pnpm: bool) -> &'static [&'static str] {
    if uses_pnpm {
        &["view", "@deepseek-ai/dsh@latest", "version", "--json"]
    } else {
        &[
            "view",
            "@deepseek-ai/dsh@latest",
            "version",
            "--json",
            "--prefer-online",
        ]
    }
}

pub async fn update_local_core<R: Runtime>(app_handle: AppHandle<R>) -> Result<String, String> {
    let _transition_guard = crate::service::workflow::acquire_core_transition().await?;
    crate::service::workflow::instances::require_exclusive_profile()?;
    let Some(core) = local_core(&app_handle) else {
        return Err("CORE_LOCAL_NOT_FOUND: no local core to update".to_string());
    };
    if super::source::active_source(&app_handle) != super::source::CoreSource::App {
        return Err(
            "CORE_LOCAL_UPDATE_REQUIRES_APP: switch to a supported managed core before updating the local core"
                .to_string(),
        );
    }
    let managed_version = crate::config::get_dsh_version(&app_handle)
        .as_deref()
        .and_then(|version| semver::Version::parse(version).ok());
    let minimum = crate::config::manifest::minimum_dsh_version(&app_handle)
        .as_deref()
        .and_then(|version| semver::Version::parse(version).ok());
    if !crate::config::core_entry_exists(&crate::config::get_dsh_binary_path(&app_handle))
        || !managed_version
            .zip(minimum)
            .is_some_and(|(version, minimum)| version >= minimum)
    {
        return Err(
            "CORE_LOCAL_UPDATE_REQUIRES_APP: a supported managed core must be installed before updating the local core"
                .to_string(),
        );
    }
    crate::config::update_store_dat_setting(&app_handle, |setting| {
        setting.active_core = Some(super::source::CoreSource::App.as_str().to_string());
    });
    log::info!("Updating local dsh core at {}", core.package_dir.display());

    let uses_pnpm = local_core_uses_pnpm(&app_handle);
    let (pm, action) = if uses_pnpm {
        ("pnpm", "add")
    } else {
        ("npm", "install")
    };

    // GUI 进程下 npm/pnpm 均以控制台程序方式派生子进程，Windows 上需隐藏窗口
    let program = if cfg!(windows) {
        format!("{pm}.cmd")
    } else {
        pm.to_string()
    };
    let installed = core.version.clone();
    let current = semver::Version::parse(&installed).ok();
    let (target_version, status, stdout, stderr) =
        tauri::async_runtime::spawn_blocking(move || {
            let mut query = std::process::Command::new(&program);
            query.args(latest_version_query_args(uses_pnpm));
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                query.creation_flags(0x0800_0000);
            }
            let output = query
                .output()
                .map_err(|e| format!("CORE_UPDATE_TARGET_FAILED: {e}"))?;
            if !output.status.success() {
                return Err(format!(
                    "CORE_UPDATE_TARGET_FAILED: {}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)
                .map_err(|e| format!("CORE_UPDATE_TARGET_INVALID: {e}"))?;
            let target_version = match &metadata {
                serde_json::Value::String(version) => Some(version.as_str()),
                serde_json::Value::Array(versions) if versions.len() == 1 => versions[0].as_str(),
                _ => None,
            }
            .ok_or_else(|| "CORE_UPDATE_TARGET_INVALID: expected one version".to_string())?
            .to_string();
            let target = semver::Version::parse(&target_version)
                .map_err(|e| format!("CORE_UPDATE_TARGET_INVALID: {e}"))?;
            // 包管理器的 `latest` 与 pkg 仓库的最新稳定版不是同一个东西：本地装的
            // 预发布版（或手动指定的更高版本）完全可能高于 npm 的 latest，照着装就是
            // 一次静默降级。宁可拒绝，让用户自己在包管理器里挑版本。
            if current
                .as_ref()
                .is_some_and(|current| target < *current)
            {
                return Err(format!(
                    "CORE_UPDATE_TARGET_OLDER: {pm} would install {target_version}, older than the installed {installed}"
                ));
            }
            let package = format!("@deepseek-ai/dsh@{target_version}");
            log::info!("Updating local dsh core via `{pm} {action} -g {package}`");
            let mut cmd = std::process::Command::new(&program);
            cmd.args([action, "-g", &package]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            match cmd.output() {
                Ok(out) => Ok((target_version, out.status.success(), out.stdout, out.stderr)),
                Err(e) => Err(format!("CORE_UPDATE_FAILED: spawn failed: {e}")),
            }
        })
        .await
        .map_err(|e| format!("CORE_UPDATE_JOIN: {e}"))??;

    let tail = |bytes: Vec<u8>| -> String {
        String::from_utf8_lossy(&bytes)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    };

    if !status {
        let output = tail(stdout.into_iter().chain(stderr).collect());
        return Err(format!("CORE_UPDATE_FAILED: {output}"));
    }

    let version = local_core(&app_handle).map(|c| c.version);
    if version.as_deref() != Some(target_version.as_str()) {
        return Err(format!(
            "CORE_UPDATE_VERSION_MISMATCH: expected {target_version}, detected {} at {}",
            version.as_deref().unwrap_or("unknown"),
            core.package_dir.display(),
        ));
    }
    Ok(target_version)
}

#[cfg(test)]
#[path = "local_update_tests.rs"]
mod local_update_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_package_version_parses_manifest() {
        let dir = std::env::temp_dir().join(format!("dsh-core-ver-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.1.0-rc.8"}"#,
        )
        .unwrap();
        assert_eq!(read_package_version(&dir).as_deref(), Some("0.1.0-rc.8"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 独立临时目录，避免测试间互相干扰
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dsh-core-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// 构造一个"用户 dsh"可执行文件（不含生成标记）
    fn write_foreign_dsh(dir: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join("dsh");
        std::fs::write(&p, "#!/bin/sh\necho user dsh\n").unwrap();
        p
    }

    /// 构造一个"本应用生成的 shim"（含生成标记）
    fn write_our_shim(dir: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join("dsh");
        std::fs::write(
            &p,
            "# DeepSeek Harness Desktop - dsh command shim (generated)\n",
        )
        .unwrap();
        p
    }

    /// issue #54：本应用 shim 目录（Unix `~/.local/bin`）下用户自行安装的 dsh
    /// 必须被识别——旧逻辑整目录跳过，导致本机 dsh 漏检。
    #[test]
    fn scan_dir_finds_foreign_dsh_inside_shim_dir() {
        let dir = temp_dir("foreign-in-shim");
        let dsh = write_foreign_dsh(&dir);
        assert_eq!(
            scan_dirs_for_user_dsh(std::slice::from_ref(&dir), &["dsh"]),
            Some(dsh)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 本应用生成的 shim 不应被误判为用户本地 dsh。
    #[test]
    fn scan_dir_skips_our_own_shim() {
        let shim_dir = temp_dir("our-shim");
        let bin_dir = temp_dir("foreign-bin");
        let ours = write_our_shim(&shim_dir);
        let theirs = write_foreign_dsh(&bin_dir);
        // 只扫 shim 目录 → 跳过本应用 shim，无命中
        assert_eq!(
            scan_dirs_for_user_dsh(std::slice::from_ref(&shim_dir), &["dsh"]),
            None
        );
        // 同时扫两个目录 → 命中用户 dsh（不是本应用 shim）
        assert_eq!(
            scan_dirs_for_user_dsh(&[shim_dir.clone(), bin_dir.clone()], &["dsh"]),
            Some(theirs)
        );
        let _ = ours;
        let _ = std::fs::remove_dir_all(&shim_dir);
        let _ = std::fs::remove_dir_all(&bin_dir);
    }

    /// `is_generated_shim`：按内容区分本应用 shim 与用户同名文件。
    #[test]
    fn is_generated_shim_detects_marker() {
        let dir = temp_dir("marker");
        let ours = write_our_shim(&dir.join("ours"));
        let theirs = write_foreign_dsh(&dir.join("theirs"));
        assert!(cli::is_generated_shim(&ours));
        assert!(!cli::is_generated_shim(&theirs));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// bin 位于 `<prefix>/bin` 的标准 npm 全局布局 → 父目录也应作为候选前缀。
    #[test]
    fn prefix_candidates_include_bin_parent() {
        let root = temp_dir("prefix-candidates");
        let bin = root.join("bin").join("dsh");
        let candidates = prefix_candidates(&bin);
        assert_eq!(candidates, vec![root.join("bin"), root.clone()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 标准 npm 全局布局：`<prefix>/bin/dsh` + `<prefix>/lib/node_modules/@deepseek-ai/dsh`。
    #[test]
    fn package_dir_from_bin_resolves_npm_lib_layout() {
        let root = temp_dir("npm-lib");
        let pkg = root
            .join("lib")
            .join("node_modules")
            .join("@deepseek-ai")
            .join("dsh");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.1.0-rc.8"}"#,
        )
        .unwrap();
        std::fs::write(pkg.join("bin.js"), "").unwrap();
        let bin = root.join("bin").join("dsh");
        // npm 布局命中 `~/.local` 前缀下的 `<prefix>/lib/node_modules/...`
        assert_eq!(
            package_dir_from_bin(&bin),
            Some(
                root.join("lib")
                    .join("node_modules")
                    .join("@deepseek-ai")
                    .join("dsh")
            )
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Windows npm 扁平布局：`<prefix>/dsh.cmd` + `<prefix>/node_modules/@deepseek-ai/dsh`。
    #[test]
    fn package_dir_from_bin_resolves_npm_flat_layout() {
        let root = temp_dir("npm-flat");
        let pkg = root.join("node_modules").join("@deepseek-ai").join("dsh");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.1.0-rc.8"}"#,
        )
        .unwrap();
        let bin = root.join("dsh.cmd");
        assert_eq!(
            package_dir_from_bin(&bin),
            Some(root.join("node_modules").join("@deepseek-ai").join("dsh"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// fnm 全局布局：shim 位于 `<prefix>/node_modules/.bin/dsh.cmd`，包目录位于
    /// `<prefix>/node_modules/@deepseek-ai/dsh`（issue #229）。包目录解析必须能从
    /// `.bin` shim 上溯到安装前缀。
    #[test]
    fn package_dir_from_bin_resolves_fnm_node_modules_bin_layout() {
        let root = temp_dir("fnm-bin-layout");
        let pkg = root.join("node_modules").join("@deepseek-ai").join("dsh");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.1.0-rc.8"}"#,
        )
        .unwrap();
        let bin = root.join("node_modules").join(".bin").join("dsh.cmd");
        assert_eq!(
            package_dir_from_bin(&bin),
            Some(root.join("node_modules").join("@deepseek-ai").join("dsh"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `prefix_candidates` 必须把 `node_modules/.bin` 的祖父目录（安装前缀）纳入候选，
    /// 否则 fnm 全局 shim 无法定位包目录。
    #[test]
    fn prefix_candidates_include_grandparent_of_node_modules_bin() {
        let root = temp_dir("fnm-prefix-candidates");
        let bin = root.join("node_modules").join(".bin").join("dsh.cmd");
        let candidates = prefix_candidates(&bin);
        assert!(candidates.contains(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// issue #229 / #443：nvm 全局安装的 `dsh` 必须被发现——GUI 进程拿不到
    /// nvm 注入的 PATH，旧逻辑只补 `~/.local/bin`，导致 Unix 侧漏检。
    /// 多版本并存时较新的版本目录必须先于较旧的被扫描到。
    #[cfg(unix)]
    #[test]
    fn append_unix_dirs_finds_nvm_version_bins_newest_first() {
        let home = temp_dir("unix-nvm");
        let older = home.join(".nvm/versions/node/v22.19.0/bin");
        let newer = home.join(".nvm/versions/node/v24.19.0/bin");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(&newer).unwrap();

        let mut dirs: Vec<PathBuf> = Vec::new();
        append_unix_dsh_dirs(&mut dirs, &home);

        let newer_pos = dirs.iter().position(|d| d == &newer);
        let older_pos = dirs.iter().position(|d| d == &older);
        assert!(newer_pos.is_some(), "较新版本 bin 未纳入: {dirs:?}");
        assert!(older_pos.is_some(), "较旧版本 bin 未纳入: {dirs:?}");
        assert!(newer_pos < older_pos, "较新版本应先于较旧版本: {dirs:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// volta / asdf 的标准目录同样纳入；不存在的目录不得被追加（避免无谓 stat）。
    #[cfg(unix)]
    #[test]
    fn append_unix_dirs_covers_volta_asdf_and_skips_missing() {
        let home = temp_dir("unix-managers");
        let volta = home.join(".volta/bin");
        let asdf = home.join(".asdf/shims");
        std::fs::create_dir_all(&volta).unwrap();
        std::fs::create_dir_all(&asdf).unwrap();

        let mut dirs: Vec<PathBuf> = Vec::new();
        append_unix_dsh_dirs(&mut dirs, &home);

        assert!(dirs.contains(&volta), "volta bin 未纳入: {dirs:?}");
        assert!(dirs.contains(&asdf), "asdf shims 未纳入: {dirs:?}");
        assert!(
            !dirs.iter().any(|d| d.ends_with("node-versions")),
            "不应追加不存在的根目录"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    /// fnm（Unix 布局）的 `<version>/installation/bin` 也要能定位到。
    #[cfg(unix)]
    #[test]
    fn append_unix_dirs_finds_fnm_installation_bin() {
        let home = temp_dir("unix-fnm");
        let installation = home.join(".local/share/fnm/node-versions/v24.19.0/installation/bin");
        std::fs::create_dir_all(&installation).unwrap();

        let mut dirs: Vec<PathBuf> = Vec::new();
        append_unix_dsh_dirs(&mut dirs, &home);

        assert!(
            dirs.contains(&installation),
            "fnm installation bin 未纳入: {dirs:?}"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    /// fnm 在 macOS 的默认根是 `~/Library/Application Support/fnm`（而非 Linux 的
    /// `~/.local/share/fnm`），必须一并覆盖，否则 macOS 上 fnm 装的 dsh 仍漏检。
    #[cfg(unix)]
    #[test]
    fn append_unix_dirs_finds_fnm_macos_installation_bin() {
        let home = temp_dir("unix-fnm-macos");
        let installation =
            home.join("Library/Application Support/fnm/node-versions/v24.19.0/installation/bin");
        std::fs::create_dir_all(&installation).unwrap();

        let mut dirs: Vec<PathBuf> = Vec::new();
        append_unix_dsh_dirs(&mut dirs, &home);

        assert!(
            dirs.contains(&installation),
            "macOS fnm installation bin 未纳入: {dirs:?}"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    /// fnm 尊重 `$XDG_DATA_HOME`；该变量指向自定义根时也要能定位到。
    #[cfg(unix)]
    #[test]
    fn fnm_version_roots_includes_xdg_data_home() {
        let home = temp_dir("unix-fnm-xdg");
        let xdg = temp_dir("unix-fnm-xdg-root");
        let roots = fnm_version_roots(&home, Some(&xdg));
        assert!(
            roots.contains(&xdg.join("fnm").join("node-versions")),
            "XDG 根未纳入候选: {roots:?}"
        );
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&xdg);
    }

    /// 版本排序必须按语义而非字符串：`v9.0.0` 字符串序在 `v24.0.0` 之前，但语义上
    /// 更旧，必须排在后面——否则多版本并存时会优先命中旧版本的 dsh。
    #[cfg(unix)]
    #[test]
    fn append_version_dirs_orders_semantically_not_lexically() {
        let home = temp_dir("unix-semver-order");
        let newer = home.join(".nvm/versions/node/v24.0.0/bin");
        let older = home.join(".nvm/versions/node/v9.0.0/bin");
        std::fs::create_dir_all(&newer).unwrap();
        std::fs::create_dir_all(&older).unwrap();

        let mut dirs: Vec<PathBuf> = Vec::new();
        append_unix_dsh_dirs(&mut dirs, &home);

        let newer_pos = dirs.iter().position(|d| d == &newer).unwrap();
        let older_pos = dirs.iter().position(|d| d == &older).unwrap();
        assert!(newer_pos < older_pos, "v24 应排在 v9 之前: {dirs:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn package_dir_from_bin_resolves_pnpm_isolated_layout() {
        let root = temp_dir("pnpm-isolated");
        let pkg = root.join(
            "global/v11/366a1d-18f20063dec3b9c2-0/node_modules/@deepseek-ai/dsh",
        );
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.3.1"}"#,
        )
        .unwrap();
        let bin = root.join("bin").join("dsh");
        assert!(local_core_uses_pnpm_bin(&bin));
        assert_eq!(package_dir_from_bin(&bin), Some(pkg));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn package_dir_from_bin_resolves_pnpm_isolated_symlink_entry() {
        use std::os::unix::fs::symlink;
        let root = temp_dir("pnpm-isolated-symlink");
        let target = root.join("store/366a1d-18f20063dec3b9c2-0");
        let pkg = target.join("node_modules/@deepseek-ai/dsh");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.3.1"}"#,
        )
        .unwrap();
        let alias = root.join("global/v11/b5347fd16c");
        std::fs::create_dir_all(alias.parent().unwrap()).unwrap();
        symlink(&target, &alias).unwrap();
        let bin = root.join("bin").join("dsh");
        assert_eq!(
            package_dir_from_bin(&bin),
            Some(alias.join("node_modules/@deepseek-ai/dsh"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn append_pnpm_bin_dirs_covers_pnpm_home_and_default_layouts() {
        let home = temp_dir("unix-pnpm-home");
        let default_bin = home.join(".local/share/pnpm/bin");
        let custom_home = temp_dir("unix-pnpm-custom");
        let custom_bin = custom_home.join("bin");
        std::fs::create_dir_all(&default_bin).unwrap();
        std::fs::create_dir_all(&custom_bin).unwrap();
        let mut dirs = Vec::new();
        {
            let mut append = |dir: PathBuf| {
                if dir.is_absolute() && dir.is_dir() && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            };
            append_pnpm_bin_dirs(&mut append, &home, Some(&custom_home), None);
        }
        assert_eq!(dirs.first(), Some(&custom_bin));
        assert!(dirs.contains(&default_bin));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&custom_home);
    }

    #[test]
    fn latest_version_query_args_omits_npm_only_flag_for_pnpm() {
        assert_eq!(
            latest_version_query_args(true),
            &["view", "@deepseek-ai/dsh@latest", "version", "--json"]
        );
        assert_eq!(
            latest_version_query_args(false),
            &[
                "view",
                "@deepseek-ai/dsh@latest",
                "version",
                "--json",
                "--prefer-online",
            ]
        );
    }

    fn write_package(package_dir: &Path, complete: bool) {
        std::fs::create_dir_all(package_dir).unwrap();
        std::fs::write(
            package_dir.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.3.1"}"#,
        )
        .unwrap();
        if complete {
            std::fs::create_dir_all(package_dir.join("lib")).unwrap();
            std::fs::write(package_dir.join("lib").join("bin.js"), "").unwrap();
            write_test_native_binding(package_dir);
        }
    }

    fn local_package(prefix: &Path, uses_pnpm: bool, complete: bool) -> PathBuf {
        let package_dir = if uses_pnpm {
            prefix.join("global/v11/abc/node_modules/@deepseek-ai/dsh")
        } else {
            prefix.join("node_modules/@deepseek-ai/dsh")
        };
        write_package(&package_dir, complete);
        package_dir
    }

    #[test]
    fn explicit_package_manager_orders_candidates_but_auto_keeps_first_bin() {
        let root = temp_dir("manager-order");
        let npm_prefix = root.join("npm");
        let pnpm_prefix = root.join("pnpm");
        let npm_dir = local_package(&npm_prefix, false, true);
        let pnpm_dir = local_package(&pnpm_prefix, true, true);
        let npm_bin = npm_prefix.join("dsh.cmd");
        let pnpm_bin = pnpm_prefix.join("bin").join("dsh");
        let auto = selected_local_core(
            &[npm_bin.clone(), pnpm_bin.clone()],
            config::PACKAGE_MANAGER_AUTO,
        )
        .unwrap();
        assert_eq!(auto.package_dir, npm_dir);
        assert!(!auto.uses_pnpm);
        let auto = selected_local_core(
            &[pnpm_bin.clone(), npm_bin.clone()],
            config::PACKAGE_MANAGER_AUTO,
        )
        .unwrap();
        assert_eq!(auto.package_dir, pnpm_dir);
        assert!(auto.uses_pnpm);
        let npm = selected_local_core(
            &[pnpm_bin.clone(), npm_bin.clone()],
            config::PACKAGE_MANAGER_NPM,
        )
        .unwrap();
        assert_eq!(npm.package_dir, npm_dir);
        assert!(!npm.uses_pnpm);
        let pnpm = selected_local_core(&[npm_bin, pnpm_bin], config::PACKAGE_MANAGER_PNPM).unwrap();
        assert_eq!(pnpm.package_dir, pnpm_dir);
        assert!(pnpm.uses_pnpm);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn explicit_package_manager_falls_back_to_installed_layout() {
        let root = temp_dir("manager-fallback");
        let npm_prefix = root.join("npm");
        let pnpm_prefix = root.join("pnpm");
        let npm_dir = local_package(&npm_prefix, false, true);
        let pnpm_dir = local_package(&pnpm_prefix, true, true);
        let npm = selected_local_core(&[pnpm_prefix.join("bin/dsh")], config::PACKAGE_MANAGER_NPM)
            .unwrap();
        assert_eq!(npm.package_dir, pnpm_dir);
        assert!(npm.uses_pnpm);
        let pnpm = selected_local_core(&[npm_prefix.join("dsh.cmd")], config::PACKAGE_MANAGER_PNPM)
            .unwrap();
        assert_eq!(pnpm.package_dir, npm_dir);
        assert!(!pnpm.uses_pnpm);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn explicit_package_manager_skips_incomplete_cores() {
        let root = temp_dir("manager-incomplete");
        let npm_prefix = root.join("npm");
        let pnpm_prefix = root.join("pnpm");
        local_package(&npm_prefix, false, false);
        let pnpm_dir = local_package(&pnpm_prefix, true, true);
        let bins = [npm_prefix.join("dsh.cmd"), pnpm_prefix.join("bin/dsh")];
        assert!(selected_local_core(&bins, config::PACKAGE_MANAGER_AUTO).is_none());
        let pnpm = selected_local_core(&bins, config::PACKAGE_MANAGER_NPM).unwrap();
        assert_eq!(pnpm.package_dir, pnpm_dir);
        assert!(pnpm.uses_pnpm);

        let incomplete = pnpm_prefix.join("global/v11/aaa/node_modules/@deepseek-ai/dsh");
        write_package(&incomplete, false);
        let core =
            selected_local_core(&[pnpm_prefix.join("bin/dsh")], config::PACKAGE_MANAGER_PNPM)
                .unwrap();
        assert!(core.uses_pnpm);
        assert_eq!(core.version, "0.3.1");
        assert_eq!(core.package_dir, pnpm_dir);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn create_dir_link(target: &Path, link: &Path) {
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let status = std::process::Command::new("cmd")
                .arg("/C")
                .raw_arg(format!(
                    "mklink /J \"{}\" \"{}\"",
                    link.display(),
                    target.display()
                ))
                .creation_flags(0x0800_0000)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed: {}", link.display());
        }
    }

    fn write_native_package(dir: &Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            format!(r#"{{"name":"{name}","version":"0.1.10"}}"#),
        )
        .unwrap();
        if name == "node-addon-native-custom-loader" {
            std::fs::write(
                dir.join("package.json"),
                r#"{"name":"node-addon-native-custom-loader","version":"0.1.10","main":"lib/index.js"}"#,
            )
            .unwrap();
            std::fs::create_dir_all(dir.join("lib")).unwrap();
            std::fs::write(
                dir.join("lib").join("index.js"),
                "module.exports = require('node-addon-require-builtin-linux-x64-gnu')\n",
            )
            .unwrap();
        } else if name.starts_with("node-addon-require-builtin-") {
            std::fs::write(
                dir.join("index.js"),
                "module.exports = { binding: 'linux-x64-gnu' }\n",
            )
            .unwrap();
        } else if name == "@deepseek-ai/dsh" {
            std::fs::create_dir_all(dir.join("lib")).unwrap();
            std::fs::write(dir.join("lib").join("bin.js"), "// dsh\n").unwrap();
        }
    }

    fn make_links_package(store: &Path, name: &str, version: &str, hash: &str) -> PathBuf {
        let wrapper = store
            .join("@")
            .join(name)
            .join(version)
            .join(hash)
            .join("node_modules");
        write_native_package(&wrapper.join(name), name);
        wrapper
    }

    fn link_slot_package(root: &Path, dsh_package: &Path) -> PathBuf {
        let slot_package = root
            .join("global")
            .join("v11")
            .join("slot")
            .join("node_modules")
            .join("@deepseek-ai")
            .join("dsh");
        create_dir_link(dsh_package, &slot_package);
        slot_package
    }

    fn write_links_core(
        store: &Path,
        platform_suffix: &str,
        with_platform: bool,
    ) -> (PathBuf, PathBuf) {
        let platform_name = format!("node-addon-require-builtin-{platform_suffix}");
        let loader_wrapper = make_links_package(
            store,
            "node-addon-native-custom-loader",
            "0.1.10",
            "hash-loader",
        );
        std::fs::write(
            loader_wrapper
                .join("node-addon-native-custom-loader")
                .join("lib")
                .join("index.js"),
            format!("module.exports = require('{platform_name}')\n"),
        )
        .unwrap();
        let platform_wrapper = make_links_package(store, &platform_name, "0.1.10", "hash-platform");
        let rb_wrapper =
            make_links_package(store, "node-addon-require-builtin", "0.1.10", "hash-rb");
        create_dir_link(
            &loader_wrapper.join("node-addon-native-custom-loader"),
            &rb_wrapper.join("node-addon-native-custom-loader"),
        );
        if with_platform {
            create_dir_link(
                &platform_wrapper.join(&platform_name),
                &rb_wrapper.join(&platform_name),
            );
        }
        let dsh_wrapper = store
            .join("@deepseek-ai")
            .join("dsh")
            .join("0.4.0-rc.1")
            .join("hash-dsh")
            .join("node_modules");
        let dsh_package = dsh_wrapper.join("@deepseek-ai").join("dsh");
        write_native_package(&dsh_package, "@deepseek-ai/dsh");
        create_dir_link(
            &rb_wrapper.join("node-addon-require-builtin"),
            &dsh_wrapper.join("node-addon-require-builtin"),
        );
        (dsh_package, rb_wrapper)
    }

    #[test]
    fn pnpm_links_layout_finds_platform_binding_wrapper() {
        let root = temp_dir("native-links");
        let store = root.join("store").join("v11").join("links");
        let (dsh_package, rb_wrapper) = write_links_core(&store, "linux-x64-gnu", true);
        let slot_package = link_slot_package(&root, &dsh_package);

        let paths = local_core_native_node_paths(&slot_package);
        assert_eq!(paths, vec![dunce::canonicalize(&rb_wrapper).unwrap()]);
        assert!(native_binding_check(&slot_package, Some("linux-x64-gnu"), None).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn native_binding_check_matches_runtime_platform_without_x64_hardcoding() {
        let root = temp_dir("native-arm64");
        let store = root.join("store").join("v11").join("links");
        let (dsh_package, _) = write_links_core(&store, "linux-arm64-gnu", true);
        let slot_package = link_slot_package(&root, &dsh_package);

        assert!(native_binding_check(&slot_package, Some("linux-arm64-gnu"), None).is_ok());
        let error = native_binding_check(&slot_package, Some("linux-x64-gnu"), None).unwrap_err();
        assert!(
            error.contains("node-addon-require-builtin-linux-x64-gnu"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn minimal_pnpm_core(root: &Path) -> (PathBuf, PathBuf) {
        let package_dir = root
            .join("pnpm")
            .join("global")
            .join("v11")
            .join("abc")
            .join("node_modules")
            .join("@deepseek-ai")
            .join("dsh");
        std::fs::create_dir_all(package_dir.join("lib")).unwrap();
        std::fs::write(
            package_dir.join("package.json"),
            r#"{"name":"@deepseek-ai/dsh","version":"0.4.0-rc.1"}"#,
        )
        .unwrap();
        std::fs::write(package_dir.join("lib").join("bin.js"), "// dsh\n").unwrap();
        let wrapper = package_wrapper_node_modules(&package_dir).unwrap();
        write_test_native_entries(&wrapper);
        (package_dir, wrapper)
    }

    #[test]
    fn pnpm_core_without_platform_binding_is_skipped_until_repaired() {
        let root = temp_dir("native-missing");
        let (package_dir, wrapper) = minimal_pnpm_core(&root);
        let bin = write_foreign_dsh(&root.join("pnpm").join("bin"));

        assert!(selected_local_core(&[bin.clone()], config::PACKAGE_MANAGER_PNPM).is_none());
        let error = native_binding_check(&package_dir, native_platform_suffix().as_deref(), None)
            .expect_err("missing platform package must be rejected");
        assert!(
            error.starts_with("CORE_LOCAL_NATIVE_BINDING_MISSING:"),
            "{error}"
        );
        assert!(error.contains("node-addon-require-builtin-"), "{error}");
        assert!(
            error.contains(&native_platform_suffix().unwrap()),
            "{error}"
        );

        write_test_native_binding_in(&wrapper, &native_platform_suffix().unwrap());
        let selected = selected_local_core(&[bin], config::PACKAGE_MANAGER_PNPM).unwrap();
        assert_eq!(selected.version, "0.4.0-rc.1");
        assert!(selected.uses_pnpm);
        std::fs::remove_dir_all(wrapper.join("node-addon-native-custom-loader")).unwrap();
        let error = native_binding_check(&package_dir, native_platform_suffix().as_deref(), None)
            .expect_err("missing loader must be rejected");
        assert!(
            error.starts_with("CORE_LOCAL_NATIVE_BINDING_LOADER_MISSING:"),
            "{error}"
        );
        assert!(error.contains("node-addon-native-custom-loader"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn native_binding_check_accepts_local_build_fallback() {
        let root = temp_dir("native-local-build");
        let (package_dir, wrapper) = minimal_pnpm_core(&root);
        let entry_dir = resolved_package_dir(&wrapper.join("node-addon-require-builtin"));
        let entry_dirs = [entry_dir];
        assert!(native_binding_check(&package_dir, Some("linux-x64-gnu"), None).is_err());

        let napi_dir = wrapper
            .join("node-addon-require-builtin")
            .join("build")
            .join("napi")
            .join("napi-v9-linux-x64-gnu");
        std::fs::create_dir_all(&napi_dir).unwrap();
        std::fs::write(napi_dir.join("require_builtin.node"), b"local build").unwrap();
        assert!(native_binding_check(&package_dir, Some("linux-x64-gnu"), None).is_ok());
        assert!(native_binding_check(&package_dir, Some("linux-arm64-gnu"), None).is_err());
        assert!(local_build_binding_available(
            &entry_dirs,
            "linux-x64-gnu",
            false,
            "auto"
        ));
        assert!(local_build_binding_available(
            &entry_dirs,
            "linux-x64-gnu",
            false,
            "napi"
        ));
        assert!(!local_build_binding_available(
            &entry_dirs,
            "linux-x64-gnu",
            false,
            "nodeabi"
        ));
        assert!(!local_build_binding_available(
            &entry_dirs,
            "linux-x64-gnu",
            true,
            "auto"
        ));
        assert!(!local_build_binding_available(
            &entry_dirs,
            "linux-x64-gnu",
            false,
            "bogus"
        ));

        let nodeabi_dir = wrapper
            .join("node-addon-require-builtin")
            .join("build")
            .join("nodeabi")
            .join("node-v149-linux-arm64-gnu");
        std::fs::create_dir_all(&nodeabi_dir).unwrap();
        std::fs::write(nodeabi_dir.join("require_builtin.node"), b"local build").unwrap();
        assert!(native_binding_check(&package_dir, Some("linux-arm64-gnu"), None).is_err());
        assert!(!local_build_binding_available(
            &entry_dirs,
            "linux-arm64-gnu",
            false,
            "auto"
        ));
        assert!(!local_build_binding_available(
            &entry_dirs,
            "linux-arm64-gnu",
            false,
            "nodeabi"
        ));
        assert!(!local_build_binding_available(
            &entry_dirs,
            "linux-arm64-gnu",
            false,
            "napi"
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn native_binding_check_respects_optional_package_policy() {
        let root = temp_dir("native-optional-policy");
        let store = root.join("store").join("v11").join("links");
        let (dsh_package, _) = write_links_core(&store, "linux-x64-gnu", true);
        let slot_package = link_slot_package(&root, &dsh_package);

        assert!(
            native_binding_check_with_policy(
                &slot_package,
                Some("linux-x64-gnu"),
                None,
                true,
                false,
                "auto",
            )
            .is_ok()
        );
        let error = native_binding_check_with_policy(
            &slot_package,
            Some("linux-x64-gnu"),
            None,
            false,
            false,
            "auto",
        )
        .expect_err("disabled optional package without local build must be rejected");
        assert!(
            error.starts_with("CORE_LOCAL_NATIVE_BINDING_MISSING:"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn native_binding_check_honors_inherited_node_path() {
        let root = temp_dir("native-node-path-env");
        let (package_dir, _) = minimal_pnpm_core(&root);
        let external = root.join("external_modules");
        let platform_name = "node-addon-require-builtin-linux-x64-gnu";
        let platform_dir = external.join(platform_name);
        std::fs::create_dir_all(&platform_dir).unwrap();
        std::fs::write(
            platform_dir.join("package.json"),
            format!(r#"{{"name":"{platform_name}","version":"0.1.10"}}"#),
        )
        .unwrap();
        let node_path = std::env::join_paths([root.join("missing_modules"), external]).unwrap();
        assert!(native_binding_check(&package_dir, Some("linux-x64-gnu"), None).is_err());
        assert!(
            native_binding_check(
                &package_dir,
                Some("linux-x64-gnu"),
                Some(node_path.as_os_str())
            )
            .is_ok()
        );
        assert!(
            native_binding_check(
                &package_dir,
                Some("linux-arm64-gnu"),
                Some(node_path.as_os_str())
            )
            .is_err()
        );
        let relative_platform = package_dir.join("relative_modules").join(platform_name);
        std::fs::create_dir_all(&relative_platform).unwrap();
        std::fs::write(
            relative_platform.join("package.json"),
            format!(r#"{{"name":"{platform_name}","version":"0.1.10"}}"#),
        )
        .unwrap();
        assert!(
            native_binding_check(
                &package_dir,
                Some("linux-x64-gnu"),
                Some(std::ffi::OsStr::new("relative_modules")),
            )
            .is_ok()
        );
        assert!(
            native_binding_check(
                &package_dir,
                Some("linux-arm64-gnu"),
                Some(std::ffi::OsStr::new("relative_modules")),
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_node_path_uses_core_working_directory() {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;

        let root = temp_dir("native-relative-cwd");
        let (package_dir, _) = minimal_pnpm_core(&root);
        let platform_name = "node-addon-require-builtin-linux-x64-gnu";
        let relative_platform = package_dir.join("relative_modules").join(platform_name);
        std::fs::create_dir_all(&relative_platform).unwrap();
        std::fs::write(
            relative_platform.join("package.json"),
            format!(r#"{{"name":"{platform_name}","version":"0.1.10"}}"#),
        )
        .unwrap();
        std::fs::write(
            relative_platform.join("index.js"),
            "module.exports = { binding: 'linux-x64-gnu' }\n",
        )
        .unwrap();
        assert!(
            native_binding_check(
                &package_dir,
                Some("linux-x64-gnu"),
                Some(std::ffi::OsStr::new("relative_modules")),
            )
            .is_ok()
        );

        let script = format!("process.stdout.write(require('{platform_name}').binding)");
        let mut from_core = std::process::Command::new("node");
        from_core
            .args(["-e", &script])
            .current_dir(&package_dir)
            .env("NODE_PATH", "relative_modules");
        #[cfg(windows)]
        {
            from_core.creation_flags(0x0800_0000);
        }
        let output = from_core.output().unwrap();
        assert!(
            output.status.success(),
            "relative NODE_PATH failed from core cwd: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), "linux-x64-gnu");

        let mut from_other = std::process::Command::new("node");
        from_other
            .args(["-e", &script])
            .current_dir(&root)
            .env("NODE_PATH", "relative_modules");
        #[cfg(windows)]
        {
            from_other.creation_flags(0x0800_0000);
        }
        let output = from_other.output().unwrap();
        assert!(
            !output.status.success(),
            "relative path must not resolve outside core cwd"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn computed_node_path_lets_loader_require_platform_binding() {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;

        let root = temp_dir("native-node-resolution");
        let store = root.join("store").join("v11").join("links");
        let (dsh_package, rb_wrapper) = write_links_core(&store, "linux-x64-gnu", true);
        let slot_package = link_slot_package(&root, &dsh_package);
        let loader_entry = rb_wrapper.join("node-addon-native-custom-loader");
        let script = "process.stdout.write(require(process.argv[1]).binding)";

        let mut without = std::process::Command::new("node");
        without
            .args(["-e", script, loader_entry.to_str().unwrap()])
            .env_remove("NODE_PATH");
        #[cfg(windows)]
        {
            without.creation_flags(0x0800_0000);
        }
        let without = without.output().unwrap();
        assert!(
            !without.status.success(),
            "isolated fixture must fail without NODE_PATH"
        );

        let paths = local_core_native_node_paths(&slot_package);
        let node_path = std::env::join_paths(&paths).unwrap();
        let mut with = std::process::Command::new("node");
        with.args(["-e", script, loader_entry.to_str().unwrap()])
            .env("NODE_PATH", &node_path);
        #[cfg(windows)]
        {
            with.creation_flags(0x0800_0000);
        }
        let with = with.output().unwrap();
        assert!(
            with.status.success(),
            "node resolution failed with NODE_PATH: {}",
            String::from_utf8_lossy(&with.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&with.stdout), "linux-x64-gnu");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pnpm_peer_layer_platform_binding_wrapper_is_found() {
        let root = temp_dir("native-peer-layer");
        let store = root.join("store").join("v11").join("links");
        let platform_name = "node-addon-require-builtin-linux-x64-gnu";
        let loader_wrapper = make_links_package(
            &store,
            "node-addon-native-custom-loader",
            "0.1.10",
            "hash-loader",
        );
        let platform_wrapper = make_links_package(&store, platform_name, "0.1.10", "hash-platform");
        let rb_wrapper =
            make_links_package(&store, "node-addon-require-builtin", "0.1.10", "hash-rb");
        create_dir_link(
            &loader_wrapper.join("node-addon-native-custom-loader"),
            &rb_wrapper.join("node-addon-native-custom-loader"),
        );
        let cordis_wrapper = store
            .join("@deepseek-ai")
            .join("cordis-plugin-loader")
            .join("1.3.0")
            .join("hash-cordis")
            .join("node_modules");
        write_native_package(
            &cordis_wrapper
                .join("@deepseek-ai")
                .join("cordis-plugin-loader"),
            "@deepseek-ai/cordis-plugin-loader",
        );
        create_dir_link(
            &rb_wrapper.join("node-addon-require-builtin"),
            &cordis_wrapper.join("node-addon-require-builtin"),
        );
        create_dir_link(
            &platform_wrapper.join(platform_name),
            &cordis_wrapper.join(platform_name),
        );
        let dsh_wrapper = store
            .join("@deepseek-ai")
            .join("dsh")
            .join("0.4.0-rc.1")
            .join("hash-dsh")
            .join("node_modules");
        let dsh_package = dsh_wrapper.join("@deepseek-ai").join("dsh");
        write_native_package(&dsh_package, "@deepseek-ai/dsh");
        std::fs::create_dir_all(dsh_wrapper.join("@deepseek-ai")).unwrap();
        create_dir_link(
            &cordis_wrapper
                .join("@deepseek-ai")
                .join("cordis-plugin-loader"),
            &dsh_wrapper
                .join("@deepseek-ai")
                .join("cordis-plugin-loader"),
        );
        create_dir_link(
            &rb_wrapper.join("node-addon-require-builtin"),
            &dsh_wrapper.join("node-addon-require-builtin"),
        );
        let slot_package = link_slot_package(&root, &dsh_package);

        let paths = local_core_native_node_paths(&slot_package);
        assert_eq!(paths, vec![dunce::canonicalize(&cordis_wrapper).unwrap()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn flat_npm_layout_needs_no_node_path_override() {
        let root = temp_dir("native-flat");
        let modules = root.join("lib").join("node_modules");
        let platform_name = "node-addon-require-builtin-linux-x64-gnu";
        write_native_package(
            &modules.join("node-addon-native-custom-loader"),
            "node-addon-native-custom-loader",
        );
        write_native_package(
            &modules.join("node-addon-require-builtin"),
            "node-addon-require-builtin",
        );
        write_native_package(&modules.join(platform_name), platform_name);
        let dsh_package = modules.join("@deepseek-ai").join("dsh");
        write_native_package(&dsh_package, "@deepseek-ai/dsh");

        assert!(local_core_native_node_paths(&dsh_package).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
