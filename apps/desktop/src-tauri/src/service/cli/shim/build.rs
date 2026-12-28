//! shim 脚本内容生成：`dsh` / `pnpm` 的 cmd、ps1、sh 包装脚本构建函数。
//! 各构建函数是纯函数（便于测试），落盘见 [`super::write`]。
//! shim 文本必须全英文：cmd/ps1 按系统代码页解析，中文注释会乱码成命令执行。

use std::path::{Path, PathBuf};

use super::escape_path_ps1;
use super::escape_path_sh;
use super::portable_path_cmd;
#[cfg(not(windows))]
use super::templates::SH_USER_DSH_PRECEDENCE;
#[cfg(not(windows))]
use super::templates::SH_USER_NODE_PRECEDENCE;
use super::templates::{
    CMD_USER_DSH_PRECEDENCE, PS1_USER_DSH_PRECEDENCE, SH_NODE_RESOLVE, cmd_node_resolve,
    cmd_tool_node_resolve, cmd_user_node_precedence, ps1_node_resolve, ps1_pnpm_node_resolve,
    ps1_tool_node_resolve,
};

/// shim 内烘焙的依赖路径：全部来自运行时解析（依赖映射表 + 清单 `entry`），
/// 因此 shim 不再假设 AppData 下的 `dependencies/<name>` 布局，也不依赖
/// `APP_DIR` 推导——依赖可以被映射到任意位置（含 `resources/*` 捆绑副本）。
#[derive(Debug, Clone)]
pub struct ShimPaths {
    /// node 可执行文件绝对路径
    pub node_bin: PathBuf,
    /// 选定工具链的 Node 可执行文件（工具 shim 使用；None 时回退 node_bin）
    pub tool_node: Option<PathBuf>,
    /// 选定工具 Node 是否就是随包 Electron（需要 ELECTRON_RUN_AS_NODE=1）
    pub tool_node_electron: bool,
    /// 解析后的 npm CLI 入口（npm-cli.js）
    pub npm_cli: Option<PathBuf>,
    /// 解析后的 pnpm CLI 入口（pnpm.cjs 或已验证的原生适配器）
    pub pnpm_cli: Option<PathBuf>,
    /// 解析后的 pnpm 入口是否为原生可执行适配器
    pub pnpm_native: bool,
    /// npm 解析时检查过的候选（错误信息用）
    pub npm_candidates: Vec<String>,
    /// pnpm 解析时检查过的候选（错误信息用）
    pub pnpm_candidates: Vec<String>,
    /// 各工具是否由 DSH 接管（检测到用户兼容工具时为 false）
    pub node_takeover: bool,
    pub npm_takeover: bool,
    pub pnpm_takeover: bool,
    /// dsh `bin.js` 绝对路径
    pub dsh_bin: PathBuf,
    /// pnpm `pnpm.cjs` 绝对路径
    pub pnpm_bin: PathBuf,
    /// 捆绑 MinGit 的 `cmd` 目录（系统 Git 缺 HTTPS helper 时注入 PATH）
    pub bundled_git_dir: Option<PathBuf>,
    /// 运行时是否认识 `--use-system-ca`（issue #1530）：由生成侧按 node 版本门槛定好，
    /// 构建函数只负责把它拼到各自 node 的 argv 上（issue #1731），不再经 NODE_OPTIONS
    /// 下传——环境变量会被 pnpm 派生的 lifecycle 子进程继承，那边的 node 可能不认识它。
    pub system_ca: bool,
    /// 本机版本兼容的原生 Node（优先于随包 Electron，issue #1739）；无则 None。
    pub user_node: Option<PathBuf>,
    /// node argv 是否挂隐藏控制台预载（Electron 是 GUI 镜像，issue #1739）。
    pub hide_console: bool,
    /// 显式指定包管理器偏好并命中对应本地核心时，dsh shim 直接运行该核心，不再按 PATH 转发用户 dsh。
    pub prefer_baked_dsh: bool,
}

impl ShimPaths {
    /// node 所在目录（注入 PATH 用）
    fn node_dir(&self) -> PathBuf {
        self.node_bin
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    fn git_dir(&self) -> PathBuf {
        self.bundled_git_dir.clone().unwrap_or_default()
    }

    pub fn tool_node_bin(&self) -> &Path {
        self.tool_node.as_deref().unwrap_or(&self.node_bin)
    }

    fn tool_node_dir(&self) -> PathBuf {
        self.tool_node_bin()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    fn tool_node_cmd(&self) -> String {
        portable_path_cmd(self.tool_node_bin())
    }

    fn tool_node_ps1(&self) -> String {
        escape_path_ps1(self.tool_node_bin())
    }

    fn tool_node_dir_cmd(&self) -> String {
        portable_path_cmd(&self.tool_node_dir())
    }

    fn tool_node_dir_ps1(&self) -> String {
        escape_path_ps1(&self.tool_node_dir())
    }

    fn npm_entry_for(&self, cli_file: &str) -> Option<PathBuf> {
        let base = self.npm_cli.as_ref()?;
        if cli_file == "npm-cli.js" {
            return Some(base.clone());
        }
        base.parent().map(|dir| dir.join(cli_file))
    }

    fn pnpm_cli_cmd(&self) -> String {
        self.pnpm_cli
            .as_deref()
            .map(portable_path_cmd)
            .unwrap_or_else(|| portable_path_cmd(&self.pnpm_bin))
    }

    fn pnpm_cli_ps1(&self) -> String {
        self.pnpm_cli
            .as_deref()
            .map(escape_path_ps1)
            .unwrap_or_else(|| escape_path_ps1(&self.pnpm_bin))
    }

    #[cfg_attr(windows, allow(dead_code))]
    fn pnpm_cli_sh(&self) -> String {
        self.pnpm_cli
            .as_deref()
            .map(escape_path_sh)
            .unwrap_or_else(|| escape_path_sh(&self.pnpm_bin))
    }

    /// 系统信任库开关在 shim 里的内联形态：带前导空格，便于直接接在 `"%NODE%"` /
    /// `$node` / `"$NODE"` 之后；运行时不认识该开关时为空串（不认识会让 node 拒绝启动）。
    fn system_ca_flag(&self) -> &'static str {
        if self.system_ca { " --use-system-ca" } else { "" }
    }

    fn user_node_cmd(&self) -> Option<String> {
        self.user_node.as_deref().map(portable_path_cmd)
    }

    fn console_preload_cmd(&self) -> &'static str {
        if self.hide_console {
            r#" --require "%~dp0console-hide.cjs""#
        } else {
            ""
        }
    }

    fn console_preload_ps1(&self) -> &'static str {
        if self.hide_console {
            " --require (Join-Path $PSScriptRoot 'console-hide.cjs')"
        } else {
            ""
        }
    }
}

/// Windows `.cmd` 统一为 CRLF 行尾。
///
/// 批处理由 `cmd.exe` 按行解析，本文件被 `.gitattributes` 固定为 LF（`*.rs
/// text eol=lf`），Rust 多行字符串里的 LF 会原样落盘。LF-only 的 `.cmd` 在部分
/// Windows 环境下会让批处理 label/括号块的解析错位，命令以退出码 1 结束
/// （issue #581：`dsh plugin install` 因此全部失败）。所有 `.cmd` 内容在返回前
/// 转换，落盘即与手写的 Windows 批处理一致。
fn normalize_cmd_line_endings(content: String) -> String {
    content.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn cmd_echo_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '%' => out.push_str("%%"),
            '&' | '|' | '<' | '>' | '^' => {
                out.push('^');
                out.push(ch);
            }
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn candidates_text(candidates: &[String]) -> String {
    if candidates.is_empty() {
        "(none)".to_string()
    } else {
        candidates.join("; ")
    }
}

fn ps1_single_quote(text: &str) -> String {
    text.replace('\'', "''")
}

fn sh_single_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

// ---------------------------------------------------------------------------
// dsh shim
// ---------------------------------------------------------------------------

/// Windows `dsh.cmd` 内容。`paths` 为解析后的依赖入口路径，`dsh_home` 为官方
/// `$DSH_HOME`（release 为 `~/.dsh`，生成时写死，与桌面端/官方一致）。
#[cfg_attr(debug_assertions, allow(dead_code))] // 仅 release 构建写入 dsh shim
pub fn build_cmd_shim(paths: &ShimPaths, dsh_home: &Path) -> String {
    let asar = crate::config::asar_ancestor(&paths.dsh_bin);
    let user_dsh = if paths.prefer_baked_dsh {
        ""
    } else {
        CMD_USER_DSH_PRECEDENCE
    };
    normalize_cmd_line_endings(format!(
        r#"@echo off
rem DeepSeek Harness Desktop - dsh command shim (generated)
rem Do not edit: regenerated by the desktop app on install/startup.
setlocal
set "NODE_BIN={node_bin}"
set "NODE_DIR={node_dir}"
rem Use bundled MinGit only when system Git lacks its HTTPS transport helper.
rem Never export it as GIT_DIR: that variable names a repository, not a bin dir.
set "SYSTEM_GIT_WORKS="
for /f "delims=" %%g in ('git --exec-path 2^>nul') do if exist "%%g\git-remote-https.exe" set "SYSTEM_GIT_WORKS=1"
if not defined SYSTEM_GIT_WORKS if exist "{git_dir}\git.exe" set "PATH={git_dir};%PATH%"
rem Tools run with Electron's asar shim off (issue #1739); the CLI itself needs it
rem back to read the archived core, so this must precede user-dsh forwarding.
set "ELECTRON_NO_ASAR="
{user_dsh}
set "DSH_BIN={dsh_bin}"
set "DSH_HOME={dsh_home}"
set "DSH_TELEMETRY_DISABLED=1"
{node_resolve}
:launch
if not exist "{dsh_file}" goto :no_cli
"%NODE%"{native_bridge}{console_preload}{system_ca} --input-type=module "{carrier}" "%DSH_BIN%" %*
exit /b %ERRORLEVEL%

:no_cli
echo [dsh] Harness CLI not found. Please run DeepSeek Harness Desktop to install it first. 1>&2
exit /b 1

:no_node
echo [dsh] Node.js runtime not found. Please run DeepSeek Harness Desktop to install it first. 1>&2
exit /b 1
"#,
        node_bin = portable_path_cmd(&paths.node_bin),
        node_dir = portable_path_cmd(&paths.node_dir()),
        git_dir = portable_path_cmd(&paths.git_dir()),
        dsh_bin = portable_path_cmd(&paths.dsh_bin),
        dsh_file = portable_path_cmd(asar.unwrap_or(&paths.dsh_bin)),
        native_bridge = if asar.is_some() {
            r#" --require "%~dp0asar-native.cjs""#
        } else {
            ""
        },
        system_ca = paths.system_ca_flag(),
        dsh_home = portable_path_cmd(dsh_home),
        carrier = crate::service::profile::carrier_node_args(false)[1].to_string_lossy(),
        user_dsh = user_dsh,
        node_resolve = cmd_node_resolve(None),
        console_preload = paths.console_preload_cmd(),
    ))
}

/// Windows `dsh.ps1` 内容
#[cfg_attr(debug_assertions, allow(dead_code))] // 仅 release 构建写入 dsh shim
pub fn build_ps1_shim(paths: &ShimPaths, dsh_home: &Path) -> String {
    let asar = crate::config::asar_ancestor(&paths.dsh_bin);
    let user_dsh = if paths.prefer_baked_dsh {
        ""
    } else {
        PS1_USER_DSH_PRECEDENCE
    };
    format!(
        r#"# DeepSeek Harness Desktop - dsh command shim (generated)
# Do not edit: regenerated by the desktop app on install/startup.
$ErrorActionPreference = "Stop"
$nodeBin = '{node_bin}'
$nodeDir = '{node_dir}'
$gitDir = '{git_dir}'
$dshBin = '{dsh_bin}'
# Use bundled MinGit only when system Git lacks its HTTPS transport helper.
$systemGitWorks = $false
try {{
    $gitExecPath = & git --exec-path 2> $null
    $systemGitWorks = ($LASTEXITCODE -eq 0) -and (Test-Path -LiteralPath (Join-Path $gitExecPath 'git-remote-https.exe'))
}} catch {{}}
if (-not $systemGitWorks -and $gitDir -and (Test-Path -LiteralPath (Join-Path $gitDir 'git.exe'))) {{
    $env:PATH = $gitDir + ';' + $env:PATH
}}
# Tools run with Electron's asar shim off (issue #1739); the CLI itself needs it back.
$env:ELECTRON_NO_ASAR = $null
{user_dsh}
$dshHome = '{dsh_home}'
$env:DSH_TELEMETRY_DISABLED = '1'
{node_resolve}
if (-not (Test-Path -LiteralPath '{dsh_file}')) {{
    Write-Error '[dsh] Harness CLI not found. Please run DeepSeek Harness Desktop to install it first.'
    exit 1
}}
$env:DSH_HOME = $dshHome
Invoke-DshNode{native_bridge}{console_preload}{system_ca} --input-type=module '{carrier}' $dshBin @args
exit $LASTEXITCODE
"#,
        node_bin = escape_path_ps1(&paths.node_bin),
        node_dir = escape_path_ps1(&paths.node_dir()),
        git_dir = escape_path_ps1(&paths.git_dir()),
        dsh_bin = escape_path_ps1(&paths.dsh_bin),
        dsh_file = escape_path_ps1(asar.unwrap_or(&paths.dsh_bin)),
        native_bridge = if asar.is_some() {
            " --require (Join-Path $PSScriptRoot 'asar-native.cjs')"
        } else {
            ""
        },
        system_ca = paths.system_ca_flag(),
        carrier = crate::service::profile::carrier_node_args(false)[1]
            .to_string_lossy()
            .replace('\'', "''"),
        user_dsh = user_dsh,
        node_resolve = ps1_node_resolve(None),
        console_preload = paths.console_preload_ps1(),
        dsh_home = escape_path_ps1(dsh_home),
    )
}

/// Unix `dsh` shell 脚本内容（POSIX sh）
#[cfg(not(windows))]
#[cfg_attr(debug_assertions, allow(dead_code))] // 仅 release 构建写入 dsh shim
pub fn build_sh_shim(paths: &ShimPaths, dsh_home: &Path) -> String {
    let asar = crate::config::asar_ancestor(&paths.dsh_bin);
    let user_dsh = if paths.prefer_baked_dsh {
        ""
    } else {
        SH_USER_DSH_PRECEDENCE
    };
    format!(
        r#"#!/bin/sh
# DeepSeek Harness Desktop - dsh command shim (generated)
# Do not edit: regenerated by the desktop app on install/startup.
NODE_BIN='{node_bin}'
NODE_DIR='{node_dir}'
DSH_BIN='{dsh_bin}'
{user_dsh}
export DSH_HOME='{dsh_home}'
export DSH_TELEMETRY_DISABLED=1
{node_resolve}
if [ ! -f '{dsh_file}' ]; then
  echo "[dsh] Harness CLI not found. Please run DeepSeek Harness Desktop to install it first." >&2
  exit 1
fi
exec "$NODE"{native_bridge}{system_ca} --input-type=module '{carrier}' "$DSH_BIN" "$@"
"#,
        node_bin = escape_path_sh(&paths.node_bin),
        node_dir = escape_path_sh(&paths.node_dir()),
        dsh_bin = escape_path_sh(&paths.dsh_bin),
        dsh_file = escape_path_sh(asar.unwrap_or(&paths.dsh_bin)),
        native_bridge = if asar.is_some() {
            r#" --require "$(dirname "$0")/asar-native.cjs""#
        } else {
            ""
        },
        system_ca = paths.system_ca_flag(),
        carrier = crate::service::profile::carrier_node_args(false)[1]
            .to_string_lossy()
            .replace('\'', "'\"'\"'"),
        user_dsh = user_dsh,
        dsh_home = escape_path_sh(dsh_home),
        node_resolve = SH_NODE_RESOLVE,
    )
}

// ---------------------------------------------------------------------------
// pnpm shim（额外带"用户 pnpm 优先"逻辑，见各函数注释）
//
// `DSH_PREFER_BUNDLED_PNPM=1`（应用内部插件安装注入，见 service/plugin/install.rs）
// 时改为捆绑版优先：跳过用户 pnpm 直接运行捆绑 pnpm.cjs，仅当捆绑缺失时回退
// 用户 pnpm。默认（未设置）行为不变：用户 pnpm 优先。
// ---------------------------------------------------------------------------

/// Windows `pnpm.cmd` 内容：用显式交接的 Node + pnpm CLI 入口直接执行，
/// 不再搜索 PATH 或转发 `.cmd` 包装器；`DSH_PREFER_BUNDLED_PNPM=1` 时捆绑版优先。
///
/// 实现要点：
/// - 不用 `findstr` 匹配路径（`\` 会被当正则转义导致过滤失效）；
/// - 块内变量判断用 for 变量（`%%~xp`）而非 `%VAR%`（块解析时机陷阱）；
/// - 转发用户/选定 pnpm 时直接调用目标、**不得用 `call`**：批处理会把原始 `%*`
///   再展开一次，`call` 即多出一层解释，把调用方（execa 只按单层批处理转义）
///   已经转义好的 `^` 翻倍成 `^^`，`pnpm add "x@^0.21.1"` 因此整批失败
///   （issue #715）。Unix 侧用 `exec` 转发本就没有多余层，此处与之一致。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))] // 仅 Windows 的 shim 落盘与单测使用
pub fn build_pnpm_cmd_shim(paths: &ShimPaths) -> String {
    let pnpm_candidates = cmd_echo_text(&candidates_text(&paths.pnpm_candidates));
    // When the bundled package exists it is the local fallback; a resolved user
    // pnpm CLI entry (if any) is baked explicitly and never guessed from PATH.
    let resolved_cli = paths.pnpm_cli_cmd();
    let pnpm_native = if paths.pnpm_native { "1" } else { "0" };
    let node_resolve = if paths.tool_node.is_some() {
        cmd_tool_node_resolve(&paths.tool_node_cmd(), true, paths.tool_node_electron)
    } else {
        format!(
            "set \"NODE=\"\nset \"PNPM_NODE_FALLBACK=\"\nif defined DSH_NODE set \"NODE=%DSH_NODE%\"\nif not defined NODE goto :pnpm_node_ready\nif \"%NODE:~0,4%\"==\"\\\\?\\\" set \"NODE=%NODE:~4%\"\nif not exist \"%NODE%\" set \"NODE=\"\n:pnpm_node_ready\nif not defined NODE if exist \"{node_bin}\" set \"PNPM_NODE_FALLBACK=1\"\nif not defined NODE if exist \"{node_bin}\" set \"NODE={node_bin}\"\nif not defined NODE goto :no_node\nif \"%PNPM_NODE_FALLBACK%\"==\"1\" set \"ELECTRON_RUN_AS_NODE=1\"\nfor %%d in (\"%NODE%\") do set \"PATH=%%~dpd;%PATH%\"\n",
            node_bin = paths.tool_node_cmd(),
        )
    };
    normalize_cmd_line_endings(format!(
        r#"@echo off
rem DeepSeek Harness Desktop - pnpm command shim (generated)
rem Do not edit: regenerated by the desktop app on install/startup.
setlocal
set "NODE_BIN={node_bin}"
set "NODE_DIR={node_dir}"
set "PNPM_BIN={pnpm_bin}"
set "PNPM_CLI={pnpm_cli}"
set "PNPM_NATIVE={pnpm_native}"
rem Tools must not see Electron's asar shim (issue #1739): it reads any path
rem containing ".asar" as an archive, so a directory below one only yields ENOTDIR.
set "ELECTRON_NO_ASAR=1"
rem Runtime override: this file is read through the console code page, so a baked
rem path containing non-ASCII (e.g. user name) is corrupted on parse. The desktop
rem app passes the real path in DSH_PNPM_BIN, which arrives as UTF-16 and is safe.
if exist "%DSH_PNPM_BIN%" set "PNPM_BIN=%DSH_PNPM_BIN%"
rem Use bundled MinGit only when system Git lacks its HTTPS transport helper.
rem Never export it as GIT_DIR: that variable names a repository, not a bin dir.
set "SYSTEM_GIT_WORKS="
for /f "delims=" %%g in ('git --exec-path 2^>nul') do if exist "%%g\git-remote-https.exe" set "SYSTEM_GIT_WORKS=1"
if not defined SYSTEM_GIT_WORKS if exist "{git_dir}\git.exe" set "PATH={git_dir};%PATH%"
rem Explicit toolchain handoff wins; never search PATH or forward through .cmd.
if defined DSH_TOOLCHAIN_PNPM_CLI if exist "%DSH_TOOLCHAIN_PNPM_CLI%" set "PNPM_CLI=%DSH_TOOLCHAIN_PNPM_CLI%"
if defined DSH_TOOLCHAIN_PNPM_CLI if exist "%DSH_TOOLCHAIN_PNPM_CLI%" if defined DSH_TOOLCHAIN_PNPM_NATIVE set "PNPM_NATIVE=%DSH_TOOLCHAIN_PNPM_NATIVE%"
rem App-internal installs (DSH_PREFER_BUNDLED_PNPM=1) use the bundled pnpm,
rem falling back to the user's only when the bundled one is missing.
if "%DSH_PREFER_BUNDLED_PNPM%"=="1" if exist "%PNPM_BIN%" set "PNPM_CLI=%PNPM_BIN%"
if "%DSH_PREFER_BUNDLED_PNPM%"=="1" if exist "%PNPM_BIN%" set "PNPM_NATIVE=0"
:launch
if not exist "%PNPM_CLI%" goto :no_pnpm
if "%PNPM_NATIVE%"=="1" goto :launch_native
{node_resolve}
if not defined NODE goto :no_node
"%NODE%"{console_preload}{system_ca} "%PNPM_CLI%" %*
exit /b %ERRORLEVEL%

:launch_native
"%PNPM_CLI%" %*
exit /b %ERRORLEVEL%

:no_pnpm
echo [pnpm] pnpm entry not found: "%PNPM_CLI%" 1>&2
echo [pnpm] checked candidates: {pnpm_candidates} 1>&2
exit /b 1

:no_node
echo [pnpm] Node.js runtime not found. Please run DeepSeek Harness Desktop to install it first. 1>&2
echo [pnpm] resolved node: "%NODE%" 1>&2
exit /b 1
"#,
        node_bin = paths.tool_node_cmd(),
        node_dir = paths.tool_node_dir_cmd(),
        git_dir = portable_path_cmd(&paths.git_dir()),
        pnpm_bin = portable_path_cmd(&paths.pnpm_bin),
        pnpm_cli = resolved_cli,
        pnpm_native = pnpm_native,
        pnpm_candidates = pnpm_candidates,
        system_ca = paths.system_ca_flag(),
        node_resolve = node_resolve,
        console_preload = paths.console_preload_cmd(),
    ))
}
/// Windows `pnpm.ps1` 内容：与 cmd 版本一致，按显式路径直启 Node + pnpm 入口。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))] // 仅 Windows 的 shim 落盘与单测使用
pub fn build_pnpm_ps1_shim(paths: &ShimPaths) -> String {
    format!(
        r#"# DeepSeek Harness Desktop - pnpm command shim (generated)
# Do not edit: regenerated by the desktop app on install/startup.
$ErrorActionPreference = "Stop"
$nodeBin = '{node_bin}'
$nodeDir = '{node_dir}'
$gitDir = '{git_dir}'
$pnpmBin = '{pnpm_bin}'
$pnpmCli = '{pnpm_cli}'
$pnpmNative = {pnpm_native}
# Runtime override: the baked literal may be non-ASCII; the desktop app passes the
# real path in DSH_PNPM_BIN (see the cmd shim note).
if ($env:DSH_PNPM_BIN -and (Test-Path -LiteralPath $env:DSH_PNPM_BIN -PathType Leaf)) {{ $pnpmBin = $env:DSH_PNPM_BIN }}
# Use bundled MinGit only when system Git lacks its HTTPS transport helper.
$systemGitWorks = $false
try {{
    $gitExecPath = & git --exec-path 2> $null
    $systemGitWorks = ($LASTEXITCODE -eq 0) -and (Test-Path -LiteralPath (Join-Path $gitExecPath 'git-remote-https.exe'))
}} catch {{}}
if (-not $systemGitWorks -and $gitDir -and (Test-Path -LiteralPath (Join-Path $gitDir 'git.exe'))) {{
    $env:PATH = $gitDir + ';' + $env:PATH
}}
# Explicit toolchain handoff wins; never search PATH or forward through .cmd.
if ($env:DSH_TOOLCHAIN_PNPM_CLI -and (Test-Path -LiteralPath $env:DSH_TOOLCHAIN_PNPM_CLI -PathType Leaf)) {{
    $pnpmCli = $env:DSH_TOOLCHAIN_PNPM_CLI
    if ($env:DSH_TOOLCHAIN_PNPM_NATIVE -eq '1') {{ $pnpmNative = $true }}
    if ($env:DSH_TOOLCHAIN_PNPM_NATIVE -eq '0') {{ $pnpmNative = $false }}
}}
if ($env:DSH_PREFER_BUNDLED_PNPM -eq '1' -and (Test-Path -LiteralPath $pnpmBin -PathType Leaf)) {{ $pnpmCli = $pnpmBin; $pnpmNative = $false }}

if (-not (Test-Path -LiteralPath $pnpmCli -PathType Leaf)) {{
    [Console]::Error.WriteLine("[pnpm] pnpm entry not found: $pnpmCli")
    [Console]::Error.WriteLine('[pnpm] checked candidates: {pnpm_candidates}')
    exit 1
}}
if ($pnpmNative) {{
    & $pnpmCli @args
    exit $LASTEXITCODE
}}
{node_resolve}
Invoke-DshNode{console_preload}{system_ca} $pnpmCli @args
exit $LASTEXITCODE
"#,
        node_bin = escape_path_ps1(paths.tool_node_bin()),
        node_dir = paths.tool_node_dir_ps1(),
        git_dir = escape_path_ps1(&paths.git_dir()),
        pnpm_bin = escape_path_ps1(&paths.pnpm_bin),
        pnpm_cli = paths.pnpm_cli_ps1(),
        pnpm_native = if paths.pnpm_native { "$true" } else { "$false" },
        pnpm_candidates = ps1_single_quote(&candidates_text(&paths.pnpm_candidates)),
        system_ca = paths.system_ca_flag(),
        node_resolve = ps1_pnpm_node_resolve(
            &paths.tool_node_ps1(),
            paths.tool_node.is_some(),
            paths.tool_node_electron,
        ),
        console_preload = paths.console_preload_ps1(),
    )
}
/// Unix `pnpm` shell 脚本内容（POSIX sh）：按显式路径直启 Node + pnpm 入口。
#[allow(dead_code)]
pub fn build_pnpm_sh_shim(paths: &ShimPaths) -> String {
    let use_tool_node = paths.tool_node.is_some();
    let tool_node_baked = escape_path_sh(paths.tool_node_bin());
    let node_resolve = if use_tool_node {
        let electron_export = if paths.tool_node_electron {
            "\nexport ELECTRON_RUN_AS_NODE=1"
        } else {
            ""
        };
        format!(
            r#"NODE=""
if [ -n "$DSH_TOOLCHAIN_NODE" ] && [ -x "$DSH_TOOLCHAIN_NODE" ]; then
  NODE="$DSH_TOOLCHAIN_NODE"
fi
if [ -z "$NODE" ] && [ -x '{tool_node_baked}' ]; then
  NODE='{tool_node_baked}'
fi
if [ -z "$NODE" ]; then
  echo "Runtime not found. Please run DeepSeek Harness Desktop to install it first." >&2
  exit 1
fi
export PATH="$(dirname "$NODE"):$PATH"{electron_export}
"#,
            electron_export = electron_export,
        )
    } else {
        let node_bin_baked = escape_path_sh(paths.tool_node_bin());
        format!(
            r#"NODE=""
if [ -n "$DSH_NODE" ] && [ -x "$DSH_NODE" ]; then
  NODE="$DSH_NODE"
fi
if [ -z "$NODE" ] && [ -x '{node_bin_baked}' ]; then
  NODE='{node_bin_baked}'
  export ELECTRON_RUN_AS_NODE=1
  export PATH="$(dirname "$NODE"):$PATH"
fi
if [ -z "$NODE" ]; then
  echo "Runtime not found. Please run DeepSeek Harness Desktop to install it first." >&2
  exit 1
fi
"#
        )
    };
    let pnpm_candidates = sh_single_quote(&format!(
        "[pnpm] checked candidates: {}",
        candidates_text(&paths.pnpm_candidates)
    ));
    format!(
        r#"#!/bin/sh
# DeepSeek Harness Desktop - pnpm command shim (generated)
# Do not edit: regenerated by the desktop app on install/startup.
NODE_BIN='{node_bin}'
NODE_DIR='{node_dir}'
PNPM_BIN='{pnpm_bin}'
PNPM_CLI='{pnpm_cli}'
PNPM_NATIVE={pnpm_native}
# Runtime override: the desktop app passes the real bundled pnpm path here.
if [ -n "$DSH_PNPM_BIN" ] && [ -f "$DSH_PNPM_BIN" ]; then PNPM_BIN="$DSH_PNPM_BIN"; fi
# Explicit toolchain handoff wins; never search PATH or forward through .cmd.
if [ -n "$DSH_TOOLCHAIN_PNPM_CLI" ] && [ -f "$DSH_TOOLCHAIN_PNPM_CLI" ]; then
  PNPM_CLI="$DSH_TOOLCHAIN_PNPM_CLI"
  if [ -n "$DSH_TOOLCHAIN_PNPM_NATIVE" ]; then PNPM_NATIVE="$DSH_TOOLCHAIN_PNPM_NATIVE"; fi
fi
if [ "$DSH_PREFER_BUNDLED_PNPM" = "1" ] && [ -f "$PNPM_BIN" ]; then PNPM_CLI="$PNPM_BIN"; PNPM_NATIVE=0; fi

if [ ! -f "$PNPM_CLI" ]; then
  echo "[pnpm] pnpm entry not found: $PNPM_CLI" >&2
  printf '%s\n' {pnpm_candidates} >&2
  exit 1
fi
if [ "$PNPM_NATIVE" = "1" ]; then
  exec "$PNPM_CLI" "$@"
fi
{node_resolve}
exec "$NODE"{system_ca} "$PNPM_CLI" "$@"
"#,
        node_bin = escape_path_sh(paths.tool_node_bin()),
        node_dir = escape_path_sh(&paths.tool_node_dir()),
        pnpm_bin = escape_path_sh(&paths.pnpm_bin),
        pnpm_cli = paths.pnpm_cli_sh(),
        pnpm_native = if paths.pnpm_native { "1" } else { "0" },
        pnpm_candidates = pnpm_candidates,
        system_ca = paths.system_ca_flag(),
        node_resolve = node_resolve,
    )
}
// ---------------------------------------------------------------------------
// node 启动器（`node` / `node.cmd`）
//
// 没有独立 Node 运行时：dsh、pnpm 与包脚本仍会按名字解析 `node`。这里放一个
// 只做转发的启动器，把参数交给随包 Electron 的 Node 模式，与上游 desktop 的做法
// 一致（Windows 上是 node.cmd，不是 node.exe；Unix 上是 sh 脚本）。
// `--expose-internals` 是 Cordis loader 的要求：它用 Node 的内部 ESM loader，
// 而在 Electron 下原生 builtin accessor 找不到所需符号，必须显式开启。
//
// 解析顺序（issue #1486）：DSH_NODE → PATH 上用户自己的 node → 烘焙 Electron。
// 前两者之外的分支只在用户环境里走到，应用自己的子进程始终带 DSH_NODE，因此
// 用户终端/其它应用解析到的 `node` 仍是系统 node，不再被随包 Electron 顶替。
// ---------------------------------------------------------------------------

/// Windows `node.cmd` 内容。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))]
pub fn build_node_cmd_shim(paths: &ShimPaths) -> String {
    normalize_cmd_line_endings(format!(
        r#"@echo off
rem DeepSeek Harness Desktop - node launcher (generated)
rem Do not edit: regenerated by the desktop app on install/startup.
setlocal
set "NODE_BIN={node_bin}"
set "NODE_DIR={node_dir}"
{user_node}
if not exist "%NODE_BIN%" goto :no_node
set "NODE=%NODE_BIN%"
set "PATH=%NODE_DIR%;%PATH%"
:launch
rem The bundled Electron needs Node mode; without it, Electron starts its GUI.
set "ELECTRON_RUN_AS_NODE=1"
rem Tools must not see Electron's asar shim (issue #1739): it reads any path
rem containing ".asar" as an archive, so a directory below one only yields ENOTDIR.
set "ELECTRON_NO_ASAR=1"
"%NODE%"{console_preload} --expose-internals %*
exit /b %ERRORLEVEL%

:no_node
echo [node] Runtime not found: %NODE_BIN% 1>&2
exit /b 1
"#,
        node_bin = paths.tool_node_cmd(),
        node_dir = paths.tool_node_dir_cmd(),
        user_node = cmd_user_node_precedence(paths.user_node_cmd().as_deref()),
        console_preload = paths.console_preload_cmd(),
    ))
}

/// Unix `node` shell 脚本内容。
#[cfg(not(windows))]
pub fn build_node_sh_shim(paths: &ShimPaths) -> String {
    format!(
        r#"#!/bin/sh
# DeepSeek Harness Desktop - node launcher (generated)
# Do not edit: regenerated by the desktop app on install/startup.
# There is no standalone Node runtime: the bundled Electron in Node mode is the
# fallback. ELECTRON_RUN_AS_NODE is mandatory for it, otherwise Electron starts
# its GUI; a user-installed node on PATH runs with the caller arguments as-is.
NODE_BIN='{node_bin}'
{user_node}
export ELECTRON_RUN_AS_NODE=1
if [ -n "$NODE" ]; then
  exec "$NODE" --expose-internals "$@"
fi
exec "$NODE_BIN" --expose-internals "$@"
"#,
        node_bin = escape_path_sh(paths.tool_node_bin()),
        user_node = SH_USER_NODE_PRECEDENCE,
    )
}

// ---------------------------------------------------------------------------
// npx / npm shim（用 node 运行 npm 自带的 cli 入口）
//
// 这两个名字在应用自身 bin 目录里必须存在：插件安装器与 MCP 服务端常以
// `cmd /c npx -y <pkg>` 拉起，而用户 PATH 上的 npx 可能是 npm 官方安装器留
// 下的相对路径包装（`%~dp0` 自指），一旦 node 不在同一目录就会静默失败或
// 长时间卡住。cli 入口按「与所选 node 同目录的 npm 安装」→「应用捆绑 node 的
// 同级 npm」→「PATH 上的用户 npx」顺序解析，全部只依赖已烘焙的绝对路径。
// ---------------------------------------------------------------------------

fn build_npm_cli_cmd_shim(paths: &ShimPaths, shim_name: &str, cli_file: &str) -> String {
    let baked_cli = paths
        .npm_entry_for(cli_file)
        .as_deref()
        .map(portable_path_cmd)
        .unwrap_or_default();
    let cli_display = if baked_cli.is_empty() {
        format!("(no npm cli resolved for {cli_file})")
    } else {
        baked_cli.clone()
    };
    let npm_candidates = cmd_echo_text(&candidates_text(&paths.npm_candidates));
    let handoff = if cli_file == "npm-cli.js" {
        "if defined DSH_TOOLCHAIN_NPM_CLI set \"NPM_CLI=%DSH_TOOLCHAIN_NPM_CLI%\"".to_string()
    } else {
        format!("if defined DSH_TOOLCHAIN_NPM_CLI for %%f in (\"%DSH_TOOLCHAIN_NPM_CLI%\") do set \"NPM_CLI=%%~dpf{cli_file}\"")
    };
    normalize_cmd_line_endings(format!(
        r#"@echo off
rem DeepSeek Harness Desktop - {shim_name} command shim (generated)
rem Do not edit: regenerated by the desktop app on install/startup.
setlocal
set "NODE_BIN={node_bin}"
set "NODE_DIR={node_dir}"
set "NPM_CLI={npm_cli}"
rem Use bundled MinGit only when system Git lacks its HTTPS transport helper.
rem Never export it as GIT_DIR: that variable names a repository, not a bin dir.
set "SYSTEM_GIT_WORKS="
for /f "delims=" %%g in ('git --exec-path 2^>nul') do if exist "%%g\git-remote-https.exe" set "SYSTEM_GIT_WORKS=1"
if not defined SYSTEM_GIT_WORKS if exist "{git_dir}\git.exe" set "PATH={git_dir};%PATH%"
rem Tools must not see Electron's asar shim (issue #1739): it reads any path
rem containing ".asar" as an archive, so a directory below one only yields ENOTDIR.
set "ELECTRON_NO_ASAR=1"
{node_resolve}
:launch
rem Resolve the npm CLI from the explicit toolchain handoff; never guess it by
rem searching PATH or reading a wrapper's text.
{handoff}
if not exist "%NPM_CLI%" goto :no_npm
if not defined NODE goto :no_node
"%NODE%"{console_preload}{system_ca} "%NPM_CLI%" %*
exit /b %ERRORLEVEL%

:no_npm
echo [{shim_name}] npm cli not found: "%NPM_CLI%" 1>&2
echo [{shim_name}] resolved node: "%NODE%" 1>&2
echo [{shim_name}] checked candidates: {npm_candidates} 1>&2
exit /b 1

:no_node
echo [{shim_name}] Node.js runtime not found. Please run DeepSeek Harness Desktop to install it first. 1>&2
echo [{shim_name}] resolved node: "%NODE%" 1>&2
exit /b 1
"#,
        node_bin = paths.tool_node_cmd(),
        node_dir = paths.tool_node_dir_cmd(),
        git_dir = portable_path_cmd(&paths.git_dir()),
        shim_name = shim_name,
        npm_cli = cli_display,
        npm_candidates = npm_candidates,
        handoff = handoff,
        system_ca = paths.system_ca_flag(),
        node_resolve = cmd_tool_node_resolve(
            &paths.tool_node_cmd(),
            paths.tool_node.is_some(),
            paths.tool_node_electron,
        ),
        console_preload = paths.console_preload_cmd(),
    ))
}
/// Windows `npx.cmd` 内容（见 npx/npm shim 段注释）。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))]
pub fn build_npx_cmd_shim(paths: &ShimPaths) -> String {
    build_npm_cli_cmd_shim(paths, "npx", "npx-cli.js")
}

/// Windows `npm.cmd` 内容（见 npx/npm shim 段注释）。
#[cfg_attr(all(not(windows), not(test)), allow(dead_code))]
pub fn build_npm_cmd_shim(paths: &ShimPaths) -> String {
    build_npm_cli_cmd_shim(paths, "npm", "npm-cli.js")
}

#[cfg(windows)]
fn build_npm_cli_ps1_shim(paths: &ShimPaths, shim_name: &str, cli_file: &str) -> String {
    let baked_cli = paths
        .npm_entry_for(cli_file)
        .as_deref()
        .map(escape_path_ps1)
        .unwrap_or_default();
    let cli_display = if baked_cli.is_empty() {
        format!("(no npm cli resolved for {cli_file})")
    } else {
        baked_cli.clone()
    };
    let handoff = if cli_file == "npm-cli.js" {
        "if ($env:DSH_TOOLCHAIN_NPM_CLI -and (Test-Path -LiteralPath $env:DSH_TOOLCHAIN_NPM_CLI -PathType Leaf)) { $npmCli = $env:DSH_TOOLCHAIN_NPM_CLI }".to_string()
    } else {
        format!("if ($env:DSH_TOOLCHAIN_NPM_CLI -and (Test-Path -LiteralPath $env:DSH_TOOLCHAIN_NPM_CLI -PathType Leaf)) {{ $npmCli = Join-Path (Split-Path -Parent $env:DSH_TOOLCHAIN_NPM_CLI) '{cli_file}' }}")
    };
    format!(
        r#"# DeepSeek Harness Desktop - {shim_name} command shim (generated)
# Do not edit: regenerated by the desktop app on install/startup.
$ErrorActionPreference = "Stop"
$nodeBin = '{node_bin}'
$nodeDir = '{node_dir}'
$gitDir = '{git_dir}'
$npmCli = '{npm_cli}'
# Use bundled MinGit only when system Git lacks its HTTPS transport helper.
$systemGitWorks = $false
try {{
    $gitExecPath = & git --exec-path 2> $null
    $systemGitWorks = ($LASTEXITCODE -eq 0) -and (Test-Path -LiteralPath (Join-Path $gitExecPath 'git-remote-https.exe'))
}} catch {{}}
if (-not $systemGitWorks -and $gitDir -and (Test-Path -LiteralPath (Join-Path $gitDir 'git.exe'))) {{
    $env:PATH = $gitDir + ';' + $env:PATH
}}
# Resolve the npm CLI from the explicit toolchain handoff; never guess it via
# PATH or a .cmd wrapper's text.
{handoff}
{node_resolve}
if (-not (Test-Path -LiteralPath $npmCli -PathType Leaf)) {{
    [Console]::Error.WriteLine("[{shim_name}] npm cli not found: $npmCli")
    [Console]::Error.WriteLine("[{shim_name}] resolved node: $node")
    [Console]::Error.WriteLine('[{shim_name}] checked candidates: {npm_candidates}')
    exit 1
}}
Invoke-DshNode{console_preload}{system_ca} $npmCli @args
exit $LASTEXITCODE
"#,
        node_bin = escape_path_ps1(paths.tool_node_bin()),
        node_dir = paths.tool_node_dir_ps1(),
        git_dir = escape_path_ps1(&paths.git_dir()),
        shim_name = shim_name,
        npm_cli = cli_display,
        handoff = handoff,
        npm_candidates = ps1_single_quote(&candidates_text(&paths.npm_candidates)),
        system_ca = paths.system_ca_flag(),
        node_resolve = ps1_tool_node_resolve(
            &paths.tool_node_ps1(),
            paths.tool_node.is_some(),
            paths.tool_node_electron,
        ),
        console_preload = paths.console_preload_ps1(),
    )
}
/// Windows `npx.ps1` 内容（见 npx/npm shim 段注释）。
#[cfg(windows)]
pub fn build_npx_ps1_shim(paths: &ShimPaths) -> String {
    build_npm_cli_ps1_shim(paths, "npx", "npx-cli.js")
}

/// Windows `npm.ps1` 内容（见 npx/npm shim 段注释）。
#[cfg(windows)]
pub fn build_npm_ps1_shim(paths: &ShimPaths) -> String {
    build_npm_cli_ps1_shim(paths, "npm", "npm-cli.js")
}

/// Windows：Electron 运行时的隐藏控制台预载脚本内容。
///
/// 随包 Electron 是 GUI 子系统镜像、进程没有控制台；pnpm 的 shell: true 与 .cmd
/// 垫片会让 Windows 为每个 console 子进程新建一个可见控制台（issue #1739）。预载
/// 在 Electron 进程里 AllocConsole + SW_HIDE，后代逐级继承这一条隐藏控制台；本机
/// Node 自带控制台，直接空转。koffi 解析失败时同样空转——预载绝不能拖垮 CLI。
#[cfg(windows)]
pub fn build_console_preload(paths: &ShimPaths) -> String {
    let baked = serde_json::to_string(&console_preload_candidates(paths))
        .unwrap_or_else(|_| "[]".to_string());
    let mut script = String::from("// DeepSeek Harness Desktop - hidden console preload (generated)\n// Do not edit: regenerated by the desktop app on install/startup.\n'use strict'\n");
    script.push_str("const candidates = ");
    script.push_str(&baked);
    script.push('\n');
    script.push_str(CONSOLE_PRELOAD_BODY);
    script
}

#[cfg(windows)]
const CONSOLE_PRELOAD_BODY: &str = r#"
function loadKoffi() {
  const { createRequire } = require('node:module')
  for (const candidate of candidates) {
    try {
      const koffi = createRequire(candidate)('koffi')
      if (koffi) return koffi
    } catch {
      continue
    }
  }
  return undefined
}

function hideConsole() {
  if (process.platform !== 'win32') return
  if (process.versions.electron === undefined) return
  const koffi = loadKoffi()
  if (!koffi) return
  try {
    const kernel32 = koffi.load('kernel32.dll')
    const getConsoleWindow = kernel32.func('GetConsoleWindow', 'void*', [])
    if (getConsoleWindow()) return
    const allocConsole = kernel32.func('AllocConsole', 'bool', [])
    if (!allocConsole()) return
    const window = getConsoleWindow()
    if (!window) return
    const user32 = koffi.load('user32.dll')
    const showWindow = user32.func('ShowWindow', 'bool', ['void*', 'int'])
    showWindow(window, 0)
  } catch {
    return
  }
}

hideConsole()
"#;

/// 预载脚本可用的 koffi 解析入口：载荷里的 FFI 包 + dsh 入口本身。
#[cfg(windows)]
fn console_preload_candidates(paths: &ShimPaths) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(root) = core_root(&paths.dsh_bin) {
        for relative in [
            "node_modules/@deepseek-ai/dsh-win32-process/lib/index.js",
            "node_modules/koffi/index.js",
        ] {
            candidates.push(root.join(relative).to_string_lossy().into_owned());
        }
    }
    candidates.push(paths.dsh_bin.to_string_lossy().into_owned());
    candidates
}

/// 核心根：asar 归档本身，或目录核心里 `node_modules` 的父目录。
#[cfg(windows)]
fn core_root(dsh_bin: &Path) -> Option<PathBuf> {
    if let Some(archive) = crate::config::asar_ancestor(dsh_bin) {
        return Some(archive.to_path_buf());
    }
    dsh_bin
        .ancestors()
        .find(|candidate| candidate.file_name().is_some_and(|name| name == "node_modules"))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::super::test_util::{
        sample_app_dir, sample_dsh_home, sample_shim_paths, shim_paths_for, temp_dir,
    };
    use super::*;
    use std::path::PathBuf;

    fn sample_local_node() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Program Files\nodejs\node.exe")
        } else {
            PathBuf::from("/usr/local/bin/node")
        }
    }


    #[test]
    fn dsh_shim_keeps_the_bundled_electron_runtime() {
        let mut paths = sample_shim_paths();
        let local = sample_local_node();
        paths.user_node = Some(local.clone());
        let content = build_cmd_shim(&paths, &sample_dsh_home());
        assert!(!content.contains(&portable_path_cmd(&local)), "{content}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_shims_hide_the_electron_console() {
        let dir = temp_dir("console-preload");
        let bin_dir = dir.join("bin");
        let paths = shim_paths_for(&dir.join("app"));
        super::super::write::write_shims_at(&bin_dir, &paths, &dir.join("home")).unwrap();

        let preload =
            std::fs::read_to_string(bin_dir.join(super::super::CONSOLE_PRELOAD_NAME)).unwrap();
        assert!(preload.starts_with("// DeepSeek Harness Desktop - hidden console preload"), "{preload}");
        assert!(preload.contains("process.versions.electron === undefined"), "{preload}");
        assert!(preload.contains("AllocConsole"), "{preload}");
        assert!(preload.contains("ShowWindow"), "{preload}");
        assert!(preload.contains("koffi"), "{preload}");

        for name in [
            super::super::NODE_SHIM_CMD_NAME,
            super::super::PNPM_SHIM_CMD_NAME,
        ] {
            let content = std::fs::read_to_string(bin_dir.join(name)).unwrap();
            assert!(content.contains(r#"--require "%~dp0console-hide.cjs""#), "{name}: {content}");
        }
    }
    #[test]
    fn dsh_shims_omit_native_bridge_for_directory_core() {
        let paths = sample_shim_paths();
        for content in [
            build_cmd_shim(&paths, &sample_dsh_home()),
            build_ps1_shim(&paths, &sample_dsh_home()),
            #[cfg(not(windows))]
            build_sh_shim(&paths, &sample_dsh_home()),
        ] {
            assert!(!content.contains("--require"), "{content}");
            assert!(!content.contains("asar-native.cjs"), "{content}");
            assert!(content.contains("--input-type=module"), "{content}");
        }
    }

    #[test]
    fn dsh_shims_require_native_bridge_for_asar_core() {
        let mut paths = sample_shim_paths();
        paths.dsh_bin = sample_app_dir().join("core.asar/lib/bin.js");
        for (content, launch) in [
            (
                build_cmd_shim(&paths, &sample_dsh_home()),
                r#""%NODE%" --require "%~dp0asar-native.cjs" --input-type=module"#,
            ),
            (
                build_ps1_shim(&paths, &sample_dsh_home()),
                "Invoke-DshNode --require (Join-Path $PSScriptRoot 'asar-native.cjs') --input-type=module",
            ),
            #[cfg(not(windows))]
            (
                build_sh_shim(&paths, &sample_dsh_home()),
                r#"exec "$NODE" --require "$(dirname "$0")/asar-native.cjs" --input-type=module"#,
            ),
        ] {
            assert!(content.contains(launch), "{content}");
        }
    }

    /// 工具进程按普通 Node 语义处理文件：命令垫片给整棵工具树关掉 asar 垫片
    /// （issue #1739），否则含 .asar 的路径下建目录只剩 ENOTDIR。
    #[test]
    fn tool_shims_disable_the_electron_asar_shim() {
        let paths = sample_shim_paths();
        for content in [
            build_node_cmd_shim(&paths),
            build_pnpm_cmd_shim(&paths),
            build_npm_cmd_shim(&paths),
            build_npx_cmd_shim(&paths),
        ] {
            assert!(content.contains(r#"set "ELECTRON_NO_ASAR=1""#), "{content}");
        }
    }

    /// 工具树带着 ELECTRON_NO_ASAR（issue #1739），CLI 自己要读归档核心，
    /// 启动前必须把这个开关清掉，否则归档里的路径全部 ENOTDIR。
    #[test]
    fn dsh_shims_restore_asar_support_for_the_cli() {
        let paths = sample_shim_paths();
        let cmd = build_cmd_shim(&paths, &sample_dsh_home());
        assert!(cmd.contains(r#"set "ELECTRON_NO_ASAR=""#), "{cmd}");
        let ps1 = build_ps1_shim(&paths, &sample_dsh_home());
        assert!(ps1.contains("$env:ELECTRON_NO_ASAR = $null"), "{ps1}");
    }

    #[cfg(windows)]
    #[test]
    fn cmd_shim_contains_baked_paths() {
        let paths = sample_shim_paths();
        let content = build_cmd_shim(&paths, &sample_dsh_home());
        assert!(content.contains(r"C:\Users\test\AppData\Roaming"));
        // 解析后的依赖入口直接烘焙进 shim（不再有 APP_DIR 相对拼接）
        assert!(content.contains(&paths.dsh_bin.to_string_lossy().to_string()));
        assert!(content.contains(&paths.node_bin.to_string_lossy().to_string()));
        assert!(content.contains(r"C:\Users\test\.dsh"));
        assert!(!content.contains("data/dsh"));
        assert!(content.contains("%*"));
    }

    #[test]
    fn cmd_shim_escapes_percent() {
        let dir = PathBuf::from(r"C:\Users\100%test\AppData\Roaming\dsh-tauri");
        let content = build_cmd_shim(&shim_paths_for(&dir), &sample_dsh_home());
        assert!(content.contains("100%%test"));
        assert!(!content.contains(r#"set "APP_DIR=C:\Users\100%test""#));
    }

    #[cfg(windows)]
    #[test]
    fn node_cmd_shim_strips_verbatim_prefix() {
        let mut paths = sample_shim_paths();
        paths.node_bin =
            PathBuf::from(r"\\?\G:\Deepseek Harness Desktop\runtime\win32-x64\DSH Tauri.exe");
        let content = build_node_cmd_shim(&paths);
        assert!(content.contains(
            r#"set "NODE_BIN=G:\Deepseek Harness Desktop\runtime\win32-x64\DSH Tauri.exe""#
        ));
        assert!(!content.contains(r#"set "NODE_BIN=\\?\"#));
    }

    /// 真实执行生成的 `node.cmd`：解析顺序为 DSH_NODE → PATH 上用户自己的
    /// node（排除自身 shim 目录）→ 烘焙 Electron。
    /// issue #1486：没有 DSH_NODE 的终端/其它应用必须落回系统 node，而不是被
    /// 随包 Electron 接管；转发用户 node 时不得追加 `--expose-internals`，也不得
    /// 让 `ELECTRON_RUN_AS_NODE` 泄漏给它拉起的 Electron 应用。
    #[cfg(windows)]
    #[tokio::test]
    async fn node_cmd_shim_resolves_runtime_in_real_cmd() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let selected = root.join("selected node.cmd");
        let unicode = root.join("运行时");
        std::fs::create_dir(&unicode).unwrap();
        let unicode_node = unicode.join("node.cmd");
        let baked = root.join("baked node.cmd");
        let path_dir = root.join("path");
        std::fs::create_dir(&path_dir).unwrap();
        let path_node = path_dir.join("node.cmd");
        for (node, marker) in [
            (&selected, "SELECTED"),
            (&unicode_node, "UNICODE"),
            (&baked, "BAKED"),
        ] {
            std::fs::write(
                node,
                format!("@echo off\r\necho {marker} %ELECTRON_RUN_AS_NODE% %*\r\nexit /b 37\r\n"),
            )
            .unwrap();
        }
        std::fs::write(
            &path_node,
            "@echo off\r\necho USER_NODE [%ELECTRON_RUN_AS_NODE%] %*\r\nexit /b 37\r\n",
        )
        .unwrap();
        let missing = root.join("missing.exe");
        let verbatim = std::fs::canonicalize(&unicode_node).unwrap();
        let shim = root.join("node.cmd");
        let system32 = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        // 自身 shim 目录（root）始终排在 PATH 首位：解析必须先跳过它再取用户 node。
        for (override_node, baked_node, with_user_node, expected) in [
            (
                Some(selected.as_path()),
                baked.as_path(),
                true,
                "SELECTED 1 --expose-internals probe-1452 \"two words\"",
            ),
            (
                Some(selected.as_path()),
                missing.as_path(),
                true,
                "SELECTED 1 --expose-internals probe-1452 \"two words\"",
            ),
            (
                Some(verbatim.as_path()),
                missing.as_path(),
                true,
                "UNICODE 1 --expose-internals probe-1452 \"two words\"",
            ),
            (
                None,
                baked.as_path(),
                false,
                "BAKED 1 --expose-internals probe-1452 \"two words\"",
            ),
            (
                Some(missing.as_path()),
                baked.as_path(),
                false,
                "BAKED 1 --expose-internals probe-1452 \"two words\"",
            ),
            (
                None,
                baked.as_path(),
                true,
                "USER_NODE [] probe-1452 \"two words\"",
            ),
            (
                None,
                missing.as_path(),
                true,
                "USER_NODE [] probe-1452 \"two words\"",
            ),
            (None, missing.as_path(), false, ""),
            (Some(missing.as_path()), missing.as_path(), false, ""),
        ] {
            let mut paths = shim_paths_for(&root);
            paths.node_bin = baked_node.to_path_buf();
            std::fs::write(&shim, build_node_cmd_shim(&paths)).unwrap();
            let path = if with_user_node {
                std::env::join_paths([&root, &path_dir, &system32]).unwrap()
            } else {
                std::env::join_paths([&root, &system32]).unwrap()
            };
            let mut command = tokio::process::Command::new(system32.join("cmd.exe"));
            command
                .args(["/d", "/c"])
                .arg(&shim)
                .args(["probe-1452", "two words"])
                .env("PATH", path)
                .env_remove("DSH_NODE")
                .env_remove("ELECTRON_RUN_AS_NODE")
                .kill_on_drop(true);
            if let Some(node) = override_node {
                command.env("DSH_NODE", node);
            }
            let output = tokio::time::timeout(std::time::Duration::from_secs(10), command.output())
                .await
                .expect("node.cmd must terminate")
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            if expected.is_empty() {
                assert_eq!(output.status.code(), Some(1), "{stdout} {stderr}");
                assert!(stderr.contains("[node] Runtime not found"), "{stderr}");
            } else {
                assert_eq!(
                    output.status.code(),
                    Some(37),
                    "{expected}: {stdout} {stderr}"
                );
                assert_eq!(stdout.trim(), expected, "{stdout} {stderr}");
            }
        }
    }

    #[test]
    fn cmd_shims_use_crlf_line_endings() {
        for (name, content) in [
            (
                "dsh.cmd",
                build_cmd_shim(&sample_shim_paths(), &sample_dsh_home()),
            ),
            ("node.cmd", build_node_cmd_shim(&sample_shim_paths())),
            ("pnpm.cmd", build_pnpm_cmd_shim(&sample_shim_paths())),
            ("npx.cmd", build_npx_cmd_shim(&sample_shim_paths())),
            ("npm.cmd", build_npm_cmd_shim(&sample_shim_paths())),
        ] {
            assert!(content.contains("@echo off"), "{name}: missing header");
            let bytes = content.as_bytes();
            for (index, byte) in bytes.iter().enumerate() {
                if *byte == b'\n' {
                    assert!(
                        index > 0 && bytes[index - 1] == b'\r',
                        "{name}: unpaired LF at byte {index}"
                    );
                }
                if *byte == b'\r' {
                    assert_eq!(
                        bytes.get(index + 1),
                        Some(&b'\n'),
                        "{name}: unpaired CR at byte {index}"
                    );
                }
            }
        }
    }

    #[test]
    fn normalize_cmd_line_endings_converts_lone_lf_and_is_idempotent() {
        assert_eq!(normalize_cmd_line_endings("a\nb".into()), "a\r\nb");
        assert_eq!(normalize_cmd_line_endings("a\r\nb".into()), "a\r\nb");
        assert_eq!(
            normalize_cmd_line_endings("a\r\nb\nc".into()),
            "a\r\nb\r\nc"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_shims_configure_bundled_git_without_shadowing_system_git() {
        let dsh_cmd = build_cmd_shim(&sample_shim_paths(), &sample_dsh_home());
        let dsh_ps1 = build_ps1_shim(&sample_shim_paths(), &sample_dsh_home());
        let pnpm_cmd = build_pnpm_cmd_shim(&sample_shim_paths());
        let pnpm_ps1 = build_pnpm_ps1_shim(&sample_shim_paths());

        let git_dir = sample_shim_paths()
            .bundled_git_dir
            .expect("bundled MinGit dir");
        let git_dir_text = git_dir.to_string_lossy().to_string();
        for content in [&dsh_cmd, &pnpm_cmd] {
            assert!(content.contains("git --exec-path 2^>nul"));
            assert!(content.contains("git-remote-https.exe"));
            // 捆绑 Git 目录直接内联进 PATH 注入行：导出 GIT_DIR 会污染子进程
            // （Git 把该变量当成仓库目录，`git init`/`git status` 直接失败）
            assert!(!content.contains("set \"GIT_DIR="));
            assert!(!content.contains("%GIT_DIR%"));
            assert!(content.contains(&format!("if exist \"{git_dir_text}\\git.exe\"")));
            assert!(content.contains(&format!("set \"PATH={git_dir_text};%PATH%\"")));
            assert!(content.contains(&git_dir_text));
            let system_probe = content.find("git --exec-path").expect("system Git probe");
            // 捆绑 Git 只在系统 Git 缺 HTTPS helper 时才注入 PATH：探测必须在前
            let bundled_git = content
                .find("if not defined SYSTEM_GIT_WORKS")
                .expect("bundled Git activation");
            assert!(system_probe < bundled_git);
        }
        for content in [&dsh_ps1, &pnpm_ps1] {
            assert!(content.contains("& git --exec-path 2> $null"));
            assert!(content.contains("git-remote-https.exe"));
            assert!(content.contains(&git_dir_text));
            assert!(content.contains("$env:PATH = $gitDir + ';' + $env:PATH"));
        }
    }

    /// 生成的 `dsh.cmd` 必须能真正跑起来，且不给子进程留下 `GIT_DIR`。
    ///
    /// 内联捆绑 Git 目录后，批处理里不再有 `set "GIT_DIR=..."`：`setlocal` 对未定义
    /// 变量不做展开，残留的 `%GIT_DIR%` 会让判断行退化成相对当前盘根的空路径。
    /// 这里用真实的 `cmd.exe` 跑一遍生成的 shim，由替身 node 回报它看到的变量值。
    #[cfg(windows)]
    #[test]
    fn generated_dsh_cmd_runs_and_leaves_no_git_dir() {
        let dir = temp_dir("cmd-git-dir");
        let paths = shim_paths_for(&dir);
        let git_dir = paths.bundled_git_dir.clone().expect("bundled MinGit dir");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(git_dir.join("git.exe"), b"MZ").unwrap();
        std::fs::create_dir_all(paths.dsh_bin.parent().unwrap()).unwrap();
        std::fs::write(&paths.dsh_bin, "// stub").unwrap();

        let node = dir.join("fake-node.cmd");
        std::fs::write(
            &node,
            "@echo off\r\necho GIT_DIR=[%GIT_DIR%]\r\nexit /b 0\r\n",
        )
        .unwrap();

        let shim = dir.join("dsh.cmd");
        std::fs::write(&shim, build_cmd_shim(&paths, &sample_dsh_home())).unwrap();

        let mut command = std::process::Command::new("cmd");
        command.args(["/C", shim.to_str().unwrap(), "--print-git-dir"]);
        // 父进程带哨兵值：shim 若还导出捆绑目录，子进程看到的就不是它。
        // PATH 只留 System32：本机安装的 dsh shim 会被优先转发（用户优先级），
        // 那样测的就不是本次生成的脚本了。
        command.env("GIT_DIR", "sentinel-from-parent");
        command.env("DSH_NODE", &node);
        let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        command.env("PATH", Path::new(&system_root).join("System32"));
        let output = command.output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);

        assert!(
            output.status.success(),
            "generated dsh.cmd exited with {:?}: {stdout}",
            output.status
        );
        assert!(
            stdout.contains("GIT_DIR=[sentinel-from-parent]"),
            "the shim rewrote GIT_DIR of its child process: {stdout}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }



    #[cfg(windows)]
    #[tokio::test]
    async fn pnpm_ps1_waits_for_gui_runtime_and_returns_its_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let mut paths = shim_paths_for(&root);
        paths.node_bin = root.join("Test Runtime.exe");
        paths.pnpm_bin = root.join("test cli.cjs");
        std::fs::write(&paths.pnpm_bin, "").unwrap();
        std::fs::write(root.join("pnpm.ps1"), format!("\u{feff}{}", build_pnpm_ps1_shim(&paths))).unwrap();
        std::fs::write(
            root.join("driver.ps1"),
            r#"$ErrorActionPreference = 'Stop'
Add-Type -OutputAssembly "$pwd\Test Runtime.exe" -OutputType WindowsApplication -TypeDefinition @'
using System;
public class Probe {
    public static int Main(string[] args) {
        args[0] = System.IO.Path.GetFileName(args[0]);
        Console.WriteLine(String.Join("|", args));
        return 7;
    }
}
'@
$global:LASTEXITCODE = 0
& .\pnpm.ps1 'two words' 'a&b' 'a"b' '' 'end\'
Write-Output "returned=$LASTEXITCODE"
$captured = & .\pnpm.ps1 'captured' '%PATH%' '!TEMP!' '^|<>'
Write-Output "value=$captured"
& .\pnpm.ps1 'redirected' > stdout.txt
Write-Output "file=$(Get-Content stdout.txt)"
exit $LASTEXITCODE
"#,
        )
        .unwrap();
        let system32 = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let output = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            tokio::process::Command::new(system32.join("WindowsPowerShell/v1.0/powershell.exe"))
                .creation_flags(0x08000000)
                .current_dir(&root)
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "driver.ps1"])
                .env("PATH", &system32)
                .env("DSH_PREFER_BUNDLED_PNPM", "1")
                .env_remove("DSH_NODE")
                .env_remove("DSH_PNPM_BIN")
                .kill_on_drop(true)
                .output(),
        )
        .await
        .expect("pnpm.ps1 must finish")
        .unwrap();
        assert_eq!(output.status.code(), Some(7), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).lines().collect::<Vec<_>>(),
            [
                r#"test cli.cjs|two words|a&b|a"b||end\"#,
                "returned=7",
                "value=test cli.cjs|captured|%PATH%|!TEMP!|^|<>",
                "file=test cli.cjs|redirected",
            ]
        );
    }













    /// 回归：`DSH_PNPM` 指向的 shim 若按 PATH 解析回本 shim（mise shims 的真实
    /// 行为，见 `cli::path::pnpm` 的 mise 目录回退），没有重入保护时两者会互相
    /// `exec` 形成死循环——安装子进程永不退出，应用表现为永久卡在
    /// 「Loading internal plugins…」且后端日志一行输出都没有。有保护时必须有界
    /// 结束并回退捆绑 pnpm。
    #[cfg(unix)]
    #[test]
    fn pnpm_sh_shim_breaks_self_referential_forward_loop() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("pnpm-sh-reentry");
        let app_dir = dir.join("app");
        let pnpm_bin = app_dir.join("dependencies/pnpm/bin/pnpm.cjs");
        std::fs::create_dir_all(pnpm_bin.parent().unwrap()).unwrap();
        std::fs::write(&pnpm_bin, "fixture").unwrap();

        let bin_dir = dir.join("bin");
        let loop_dir = dir.join("loop-bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&loop_dir).unwrap();

        let node = dir.join("node");
        std::fs::write(&node, "#!/bin/sh\necho BUNDLED \"$@\"\n").unwrap();
        // 本 shim 落在 PATH 中，等价于桌面端把自身 shim 目录前置到子进程 PATH。
        let shim = bin_dir.join("pnpm");
        std::fs::write(&shim, build_pnpm_sh_shim(&shim_paths_for(&app_dir))).unwrap();
        // 模拟 mise shim：自身没有实现，只把调用交回 PATH 上的 pnpm。
        let forwarder = loop_dir.join("pnpm");
        std::fs::write(&forwarder, "#!/bin/sh\nexec pnpm \"$@\"\n").unwrap();

        for path in [&node, &shim, &forwarder] {
            let mut permissions = std::fs::metadata(path).unwrap().permissions();
            permissions.set_mode(0o700);
            std::fs::set_permissions(path, permissions).unwrap();
        }

        let path_env = std::env::join_paths([
            bin_dir.clone(),
            loop_dir.clone(),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
        ])
        .unwrap();
        let child = std::process::Command::new(&shim)
            .arg("reentry")
            .env("PATH", &path_env)
            .env("DSH_NODE", &node)
            .env("DSH_PNPM", &forwarder)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // exec 保留 pid，因此超时后按 pid 一定杀得中循环中的那个进程。
        let pid = child.id();

        let (sender, receiver) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let output = child.wait_with_output();
            let _ = sender.send(output);
        });
        let output = match receiver.recv_timeout(std::time::Duration::from_secs(20)) {
            Ok(output) => output.unwrap(),
            Err(_) => {
                let _ = std::process::Command::new("kill")
                    .args(["-9", &pid.to_string()])
                    .status();
                let _ = waiter.join();
                let _ = std::fs::remove_dir_all(&dir);
                panic!(
                    "self-referential pnpm shim chain must terminate instead of looping forever"
                );
            }
        };
        let _ = waiter.join();

        assert!(output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("BUNDLED"),
            "re-entered shim must fall back to the bundled pnpm"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// issue #1486：没有 DSH_NODE 时 Unix 启动器转发 PATH 上用户自己的 node
    /// （跳过自身 shim 目录），转发时不带 `--expose-internals`、不置
    /// `ELECTRON_RUN_AS_NODE`——那两个开关属于随包 Electron。
    #[cfg(unix)]
    #[test]
    fn node_sh_shim_forwards_to_the_user_node_on_path_without_dsh_node() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("node-sh-user-node");
        let bin_dir = dir.join("bin");
        let user_dir = dir.join("user");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&user_dir).unwrap();
        let baked = dir.join("baked-node");
        std::fs::write(&baked, "#!/bin/sh\necho BAKED \"$@\"\n").unwrap();
        let user_node = user_dir.join("node");
        std::fs::write(
            &user_node,
            "#!/bin/sh\necho USER_NODE \"[${ELECTRON_RUN_AS_NODE-}]\" \"$@\"\nexit 37\n",
        )
        .unwrap();
        let shim = bin_dir.join("node");
        let mut paths = shim_paths_for(&dir.join("app"));
        paths.node_bin = baked.clone();
        std::fs::write(&shim, build_node_sh_shim(&paths)).unwrap();
        for path in [&baked, &user_node, &shim] {
            let mut permissions = std::fs::metadata(path).unwrap().permissions();
            permissions.set_mode(0o700);
            std::fs::set_permissions(path, permissions).unwrap();
        }

        let output = std::process::Command::new(&shim)
            .args(["probe", "two words"])
            .env(
                "PATH",
                std::env::join_paths([
                    bin_dir.clone(),
                    user_dir.clone(),
                    PathBuf::from("/usr/bin"),
                    PathBuf::from("/bin"),
                ])
                .unwrap(),
            )
            .env_remove("DSH_NODE")
            .env_remove("ELECTRON_RUN_AS_NODE")
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(37));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "USER_NODE [] probe two words\n"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// issue #121：桌面端注入的 DSH_NODE（预检解析出的 node 路径）必须在
    /// 本地 node / 捆绑运行时解析之前被采用——shim 与应用预检保持一致。
    #[test]
    fn ps1_shim_prefers_dsh_node_before_local_node() {
        let content = build_ps1_shim(&sample_shim_paths(), &sample_dsh_home());
        let dsh_node_at = content.find("$env:DSH_NODE").unwrap();
        let baked_at = content.find("$node = $nodeBin").unwrap();
        assert!(
            dsh_node_at < baked_at,
            "DSH_NODE must be checked before the baked runtime"
        );
        // Same verbatim-prefix stripping as the CMD shim.
        assert!(content.contains("StartsWith"));
        assert!(content.contains("Substring(4)"));
    }

    #[test]
    fn dsh_ps1_shim_does_not_use_toolchain_node() {
        let content = build_ps1_shim(&sample_shim_paths(), &sample_dsh_home());
        assert!(!content.contains("DSH_TOOLCHAIN_NODE"));
    }

    #[test]
    fn npx_shim_converts_npm_handoff_to_npx_cli() {
        let cmd = build_npx_cmd_shim(&sample_shim_paths());
        assert!(cmd.contains("set \"NPM_CLI=%%~dpfnpx-cli.js\""), "{cmd}");
        #[cfg(windows)]
        {
            let ps1 = build_npx_ps1_shim(&sample_shim_paths());
            assert!(ps1.contains("'npx-cli.js'"), "{ps1}");
        }
    }

    #[test]
    fn pnpm_shims_honor_native_adapter_flag() {
        let mut paths = shim_paths_for(&sample_app_dir());
        paths.pnpm_native = true;
        paths.pnpm_cli = Some(sample_app_dir().join("dependencies/pnpm/pnpm.exe"));
        let cmd = build_pnpm_cmd_shim(&paths);
        assert!(cmd.contains("set \"PNPM_NATIVE=1\""), "{cmd}");
        assert!(cmd.contains("goto :launch_native"), "{cmd}");
        let ps1 = build_pnpm_ps1_shim(&paths);
        assert!(ps1.contains("$pnpmNative = $true"), "{ps1}");
        assert!(ps1.contains("& $pnpmCli @args"), "{ps1}");
        let sh = build_pnpm_sh_shim(&paths);
        assert!(sh.contains("PNPM_NATIVE=1"), "{sh}");
        assert!(sh.contains("exec \"$PNPM_CLI\" \"$@\""), "{sh}");
        assert!(
            cmd.contains(
                "if defined DSH_TOOLCHAIN_PNPM_CLI if exist \"%DSH_TOOLCHAIN_PNPM_CLI%\" if defined DSH_TOOLCHAIN_PNPM_NATIVE"
            ),
            "{cmd}"
        );
        assert!(
            cmd.find("if \"%PNPM_NATIVE%\"==\"1\" goto :launch_native").unwrap()
                < cmd.find("if not defined NODE goto :no_node").unwrap()
        );
        assert!(ps1.find("if ($pnpmNative)").unwrap() < ps1.find("$node = $null").unwrap());
        assert!(sh.find("if [ \"$PNPM_NATIVE\" = \"1\" ]; then").unwrap() < sh.find("NODE=\"\"").unwrap());
    }

    #[test]
    fn bundled_electron_tool_node_sets_node_mode_in_tool_shims() {
        let mut paths = sample_shim_paths();
        paths.tool_node = Some(paths.node_bin.clone());
        paths.tool_node_electron = true;
        let npm_cmd = build_npm_cmd_shim(&paths);
        assert!(npm_cmd.contains("set \"ELECTRON_RUN_AS_NODE=1\""), "{npm_cmd}");
        let pnpm_cmd = build_pnpm_cmd_shim(&paths);
        assert!(pnpm_cmd.contains("set \"ELECTRON_RUN_AS_NODE=1\""), "{pnpm_cmd}");
        let pnpm_ps1 = build_pnpm_ps1_shim(&paths);
        assert!(
            pnpm_ps1.contains("$env:ELECTRON_RUN_AS_NODE = '1'"),
            "{pnpm_ps1}"
        );
        let pnpm_sh = build_pnpm_sh_shim(&paths);
        assert!(
            pnpm_sh.contains("export ELECTRON_RUN_AS_NODE=1"),
            "{pnpm_sh}"
        );
        #[cfg(windows)]
        {
            let npm_ps1 = build_npm_ps1_shim(&paths);
            assert!(
                npm_ps1.contains("$env:ELECTRON_RUN_AS_NODE = '1'"),
                "{npm_ps1}"
            );
        }
    }

    #[test]
    fn pnpm_candidate_diagnostics_are_shell_literals() {
        let mut paths = shim_paths_for(&sample_app_dir());
        paths.pnpm_candidates = vec![
            "C:\\$(touch marker)\\pnpm.cjs".to_string(),
            "C:\\o'brien\\pnpm.cjs".to_string(),
        ];

        let ps1 = build_pnpm_ps1_shim(&paths);
        assert!(
            ps1.contains("[Console]::Error.WriteLine('[pnpm] checked candidates: C:\\$(touch marker)\\pnpm.cjs; C:\\o''brien\\pnpm.cjs')"),
            "{ps1}"
        );
        let sh = build_pnpm_sh_shim(&paths);
        assert!(
            sh.contains("printf '%s\\n' '[pnpm] checked candidates: C:\\$(touch marker)\\pnpm.cjs; C:\\o'\\''brien\\pnpm.cjs'"),
            "{sh}"
        );
    }

    #[test]
    fn pnpm_shims_only_enter_electron_node_mode_for_the_baked_fallback() {
        let mut paths = shim_paths_for(&sample_app_dir());
        let ps1_fallback = build_pnpm_ps1_shim(&paths);
        assert!(ps1_fallback.contains("$env:ELECTRON_RUN_AS_NODE = '1'"));
        let sh_fallback = build_pnpm_sh_shim(&paths);
        assert!(sh_fallback.contains("export ELECTRON_RUN_AS_NODE=1"));

        paths.tool_node = Some(sample_app_dir().join("runtime/node.exe"));
        let ps1_tool = build_pnpm_ps1_shim(&paths);
        assert!(!ps1_tool.contains("ELECTRON_RUN_AS_NODE"), "{ps1_tool}");
        let sh_tool = build_pnpm_sh_shim(&paths);
        assert!(!sh_tool.contains("ELECTRON_RUN_AS_NODE"), "{sh_tool}");
    }

    #[test]
    fn sh_shim_prefers_dsh_node_before_local_node() {
        #[cfg(not(windows))]
        {
            let content = build_sh_shim(&sample_shim_paths(), &sample_dsh_home());
            let dsh_node_at = content.find("$DSH_NODE").unwrap();
            let baked_at = content.find(r#"$NODE_BIN"#).unwrap();
            assert!(
                dsh_node_at < baked_at,
                "DSH_NODE must be checked before the baked runtime"
            );
            assert!(content.contains("export ELECTRON_RUN_AS_NODE=1"));
        }
    }

    /// 三种 shim 的版本门槛必须与应用预检及当前 DSH engines 保持一致。
    /// cmd shim 不得把 Node 预发布版本误判为满足稳定版 engines 范围。
    #[cfg(windows)]
    #[test]
    fn ps1_shim_escapes_quotes() {
        let dir = PathBuf::from(r"C:\Users\o'brien\AppData\Roaming\dsh-tauri");
        let content = build_ps1_shim(&shim_paths_for(&dir), &sample_dsh_home());
        assert!(content.contains(r"o''brien"));
        // dsh_home 同样走 ps1 转义
        assert!(content.contains(r"C:\Users\test\.dsh"));
    }

    #[test]
    fn cmd_shim_prefers_user_dsh() {
        let content = build_cmd_shim(&sample_shim_paths(), &sample_dsh_home());
        assert!(content.contains("USER_DSH"));
        assert!(content.contains(r#"call "%USER_DSH%" %*"#));
        assert!(content.contains("SELF_PREFIX"));
        // 用户 dsh 优先转发应出现在烘焙运行时启动之前
        let user_at = content.find("USER_DSH").unwrap();
        let launch_at = content.find("\n:launch").unwrap();
        assert!(user_at < launch_at);
        // 运行时是 Electron：必须显式进入 Node 模式，否则会拉起 GUI。
        assert!(content.contains(r#"set "ELECTRON_RUN_AS_NODE=1""#));
    }

    #[test]
    fn ps1_shim_prefers_user_dsh() {
        let content = build_ps1_shim(&sample_shim_paths(), &sample_dsh_home());
        assert!(content.contains("Get-Command dsh -All"));
        assert!(content.contains("$userDsh.Source"));
        assert!(content.contains("$PSScriptRoot"));
        // DSH_HOME 绑定只在捆绑启动分支注入（转发用户 dsh 时保留用户环境）
        let user_at = content.find("$userDsh").unwrap();
        let home_at = content.find("$env:DSH_HOME = $dshHome").unwrap();
        assert!(user_at < home_at);
    }

    #[test]
    fn sh_shim_prefers_user_dsh() {
        #[cfg(not(windows))]
        {
            let content = build_sh_shim(&sample_shim_paths(), &sample_dsh_home());
            assert!(content.contains(r#"exec "$dir/dsh" "$@""#));
            assert!(content.contains(r#"[ "$dir/dsh" -ef "$0" ]"#));
            // 用户 dsh 优先 > 注入 DSH_HOME
            let user_at = content.find(r#""$dir/dsh""#).unwrap();
            let home_at = content.find("export DSH_HOME").unwrap();
            assert!(user_at < home_at);
        }
    }

    #[test]
    fn preferred_local_core_shim_skips_path_forwarding_and_bakes_core_bin() {
        let mut paths = sample_shim_paths();
        paths.prefer_baked_dsh = true;
        let local_bin =
            PathBuf::from("/opt/pnpm-core/node_modules/@deepseek-ai/dsh/lib/bin.js");
        paths.dsh_bin = local_bin.clone();
        let expected = local_bin.to_string_lossy().to_string();
        let cmd = build_cmd_shim(&paths, &sample_dsh_home());
        assert!(!cmd.contains("USER_DSH"));
        assert!(cmd.contains(&expected));
        let ps1 = build_ps1_shim(&paths, &sample_dsh_home());
        assert!(!ps1.contains("$userDsh"));
        assert!(ps1.contains(&expected));
        #[cfg(not(windows))]
        {
            let sh = build_sh_shim(&paths, &sample_dsh_home());
            assert!(!sh.contains(r#"exec "$dir/dsh" "$@""#));
            assert!(sh.contains(&expected));
        }
    }

    /// issue #1731：系统信任库开关必须落在各 shim 自己 node 的 argv 上，而不是
    /// 写进 NODE_OPTIONS。后者是进程级环境变量，会原样传给 pnpm 派生的 lifecycle
    /// 子进程；那些子进程按 PATH 解析到用户自己的 node，早于 22.15 的 node 不认识
    /// 这个开关，`postinstall` 直接以退出码 9 失败（issue #1530 的代理对齐因此反向
    /// 打断了所有带 lifecycle 脚本的安装）。argv 只作用于本进程。
    #[test]
    fn shims_pass_the_system_ca_switch_on_the_node_argv() {
        let mut paths = sample_shim_paths();
        paths.system_ca = true;
        for (content, launch) in [
            (
                build_cmd_shim(&paths, &sample_dsh_home()),
                r#""%NODE%" --use-system-ca --input-type=module"#,
            ),
            (
                build_pnpm_cmd_shim(&paths),
                r#""%NODE%" --use-system-ca "%PNPM_CLI%" %*"#,
            ),
            (
                build_npm_cli_cmd_shim(&paths, "npm", "npm-cli.js"),
                r#""%NODE%" --use-system-ca "%NPM_CLI%" %*"#,
            ),
            (
                build_ps1_shim(&paths, &sample_dsh_home()),
                "Invoke-DshNode --use-system-ca --input-type=module",
            ),
            (
                build_pnpm_ps1_shim(&paths),
                "Invoke-DshNode --use-system-ca $pnpmCli @args",
            ),
            #[cfg(windows)]
            (
                build_npm_cli_ps1_shim(&paths, "npm", "npm-cli.js"),
                "Invoke-DshNode --use-system-ca $npmCli @args",
            ),
            #[cfg(not(windows))]
            (
                build_sh_shim(&paths, &sample_dsh_home()),
                r#"exec "$NODE" --use-system-ca --input-type=module"#,
            ),
            #[cfg(not(windows))]
            (
                build_pnpm_sh_shim(&paths),
                r#"exec "$NODE" --use-system-ca "$PNPM_CLI" "$@""#,
            ),
        ] {
            assert!(content.contains(launch), "{content}");
        }
    }

    /// 运行时不认识这个开关时一个都不许带：未知开关会让 node 以 "bad option"
    /// 直接退出（版本门槛与核心进程共用 [`config::proxy::node_supports_system_ca`]）。
    #[test]
    fn shims_omit_the_system_ca_switch_when_the_runtime_refuses_it() {
        let paths = sample_shim_paths();
        assert!(!paths.system_ca);
        for content in [
            build_cmd_shim(&paths, &sample_dsh_home()),
            build_ps1_shim(&paths, &sample_dsh_home()),
            build_pnpm_cmd_shim(&paths),
            build_pnpm_ps1_shim(&paths),
            build_npm_cli_cmd_shim(&paths, "npm", "npm-cli.js"),
            #[cfg(not(windows))]
            build_sh_shim(&paths, &sample_dsh_home()),
            #[cfg(not(windows))]
            build_pnpm_sh_shim(&paths),
        ] {
            assert!(!content.contains("--use-system-ca"), "{content}");
        }
    }

    /// 任何 shim 都不许读写 NODE_OPTIONS：它是进程级的，改了会跟着 pnpm 派生的
    /// lifecycle 子进程走（issue #1731）。转发用户 npm/pnpm 的分支因此不再需要
    /// 「记住并还原调用者的原值」那套逻辑。
    #[test]
    fn shims_never_touch_node_options() {
        let mut paths = sample_shim_paths();
        paths.system_ca = true;
        for content in [
            build_cmd_shim(&paths, &sample_dsh_home()),
            build_ps1_shim(&paths, &sample_dsh_home()),
            build_pnpm_cmd_shim(&paths),
            build_pnpm_ps1_shim(&paths),
            build_npm_cli_cmd_shim(&paths, "npm", "npm-cli.js"),
            build_npm_cli_cmd_shim(&paths, "npx", "npx-cli.js"),
            #[cfg(windows)]
            build_npm_cli_ps1_shim(&paths, "npm", "npm-cli.js"),
            #[cfg(windows)]
            build_npm_cli_ps1_shim(&paths, "npx", "npx-cli.js"),
            #[cfg(not(windows))]
            build_sh_shim(&paths, &sample_dsh_home()),
            #[cfg(not(windows))]
            build_pnpm_sh_shim(&paths),
        ] {
            assert!(!content.contains("NODE_OPTIONS"), "{content}");
        }
    }

    /// 真实执行生成的 `pnpm.cmd`：捆绑 pnpm 的 node argv 带系统信任库开关，
    /// 而交给 pnpm 的环境里没有 NODE_OPTIONS —— lifecycle 子进程因此拿不到这个
    /// 开关（issue #1731）。
    #[cfg(windows)]
    #[test]
    fn pnpm_cmd_shim_keeps_the_system_ca_switch_off_the_environment() {
        let dir = dunce::canonicalize(temp_dir("pnpm-system-ca")).unwrap();
        let mut paths = shim_paths_for(&dir.join("app"));
        paths.node_bin = dir.join("node-stub.cmd");
        std::fs::write(
            &paths.node_bin,
            "@echo off\r\necho NODE_ARGV=%*\r\necho NODE_OPTIONS=[%NODE_OPTIONS%]\r\n",
        )
        .unwrap();
        paths.pnpm_bin = dir.join("pnpm-stub.cjs");
        std::fs::write(&paths.pnpm_bin, "").unwrap();
        paths.system_ca = true;
        let shim = dir.join("pnpm.cmd");
        std::fs::write(&shim, build_pnpm_cmd_shim(&paths)).unwrap();
        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let system32 = PathBuf::from(&system_root).join("System32");
        let output = std::process::Command::new(system32.join("cmd.exe"))
            .args(["/d", "/c"])
            .arg(&shim)
            .arg("install")
            .env("PATH", std::env::join_paths([&dir, &system32]).unwrap())
            .env("SystemRoot", &system_root)
            .env_remove("NODE_OPTIONS")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        assert!(
            stdout.contains(&format!(
                "NODE_ARGV=--use-system-ca \"{}\" install",
                paths.pnpm_bin.display()
            )),
            "unexpected stdout: {stdout:?} stderr: {stderr:?} status: {:?}",
            output.status
        );
        assert!(
            stdout.contains("NODE_OPTIONS=[]"),
            "the switch must not leak through NODE_OPTIONS: {stdout:?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    fn npm_shim_fixture(root: &std::path::Path) -> (ShimPaths, PathBuf, PathBuf) {
        let node = root.join("node-stub.cmd");
        std::fs::write(
            &node,
            "@echo off\r\necho NODE_ARGS=[%*] ELECTRON_RUN_AS_NODE=[%ELECTRON_RUN_AS_NODE%]\r\nexit /b 37\r\n",
        )
        .unwrap();
        let cli = root.join("npm-cli.js");
        std::fs::write(&cli, "// fixture").unwrap();
        let mut paths = shim_paths_for(&root.join("app"));
        paths.tool_node = Some(node.clone());
        paths.npm_cli = Some(cli.clone());
        paths.npm_candidates = vec![
            cli.to_string_lossy().into_owned(),
            root.join("missing/npm-cli.js").to_string_lossy().into_owned(),
        ];
        (paths, node, cli)
    }

    #[cfg(windows)]
    fn run_cmd_shim(shim: &Path, extra_env: &[(&str, &std::ffi::OsStr)]) -> std::process::Output {
        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let system32 = PathBuf::from(&system_root).join("System32");
        let mut command = std::process::Command::new(system32.join("cmd.exe"));
        command
            .args(["/d", "/c"])
            .arg(shim)
            .args(["--version", "arg with space"])
            .env("PATH", &system32)
            .env("SystemRoot", &system_root)
            .env_remove("DSH_TOOLCHAIN_NODE")
            .env_remove("DSH_TOOLCHAIN_NPM_CLI")
            .env_remove("DSH_NODE");
        for (key, value) in extra_env {
            command.env(key, value);
        }
        command.output().unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn npm_shim_runs_resolved_node_and_cli_directly_and_forwards_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let (paths, node, cli) = npm_shim_fixture(&root);
        let shim = root.join("npm.cmd");
        std::fs::write(&shim, build_npm_cmd_shim(&paths)).unwrap();
        let content = build_npm_cmd_shim(&paths);
        assert!(!content.contains("where npm"), "{content}");

        let output = run_cmd_shim(&shim, &[]);
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        assert_eq!(output.status.code(), Some(37), "{stdout} {stderr}");
        assert!(
            stdout.contains(&format!(
                "NODE_ARGS=[\"{}\" --version \"arg with space\"]",
                cli.display()
            )),
            "unexpected stdout: {stdout:?} stderr: {stderr:?}"
        );
        assert!(node.is_file());
    }

    #[cfg(windows)]
    #[test]
    fn npm_shim_honors_explicit_handoff_and_ignores_legacy_electron_dsh_node() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let (paths, _node, cli) = npm_shim_fixture(&root);
        let override_node = root.join("override-node.cmd");
        std::fs::write(
            &override_node,
            "@echo off\r\necho OVERRIDE_NODE=[%*]\r\nexit /b 7\r\n",
        )
        .unwrap();
        let override_cli = root.join("override-npm-cli.js");
        std::fs::write(&override_cli, "// override").unwrap();
        let legacy_node = root.join("electron-node.cmd");
        std::fs::write(
            &legacy_node,
            "@echo off\r\necho LEGACY_DSH_NODE_USED\r\nexit /b 9\r\n",
        )
        .unwrap();
        let shim = root.join("npm.cmd");
        std::fs::write(&shim, build_npm_cmd_shim(&paths)).unwrap();

        let output = run_cmd_shim(
            &shim,
            &[
                ("DSH_TOOLCHAIN_NODE", override_node.as_os_str()),
                ("DSH_TOOLCHAIN_NPM_CLI", override_cli.as_os_str()),
                ("DSH_NODE", legacy_node.as_os_str()),
            ],
        );
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        assert_eq!(output.status.code(), Some(7), "{stdout}");
        assert!(
            stdout.contains(&format!(
                "OVERRIDE_NODE=[\"{}\" --version \"arg with space\"]",
                override_cli.display()
            )),
            "{stdout}"
        );
        assert!(!stdout.contains("LEGACY_DSH_NODE_USED"), "{stdout}");

        // 未设置工具链交接时也必须使用烘焙的选定 Node，而不是回退到 DSH_NODE Electron。
        let output = run_cmd_shim(&shim, &[("DSH_NODE", legacy_node.as_os_str())]);
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        assert_eq!(output.status.code(), Some(37), "{stdout}");
        assert!(stdout.contains(&cli.display().to_string()), "{stdout}");
        assert!(!stdout.contains("LEGACY_DSH_NODE_USED"), "{stdout}");
    }

    #[cfg(windows)]
    #[test]
    fn npm_shim_failure_lists_resolved_paths_candidates_and_exit_status() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let (paths, node, cli) = npm_shim_fixture(&root);
        std::fs::remove_file(&cli).unwrap();
        let shim = root.join("npm.cmd");
        std::fs::write(&shim, build_npm_cmd_shim(&paths)).unwrap();

        let output = run_cmd_shim(&shim, &[]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(&cli.display().to_string()), "{stderr}");
        assert!(stderr.contains(&node.display().to_string()), "{stderr}");
        assert!(stderr.contains("checked candidates"), "{stderr}");
        assert!(stderr.contains("missing/npm-cli.js"), "{stderr}");
    }


}
