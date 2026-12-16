//! shim 共享脚本片段（纯文本常量，作为 format! 的参数嵌入各构建函数）。
//!
//! shim 文本必须全英文：cmd/ps1 按系统代码页解析，中文注释会乱码成命令执行。
//! 变量约定：cmd 用 `%NODE_BIN%` / `%NODE_DIR%` / `%DSH_BIN%` / `%PNPM_BIN%`，
//! ps1 用 `$nodeBin` / `$nodeDir` / `$gitDir` / `$dshBin` / `$pnpmBin`，sh 用同名
//! 大写下划线形式。cmd 侧不设 `GIT_DIR`：该变量对 Git 是仓库目录语义，导出会给所有
//! 子进程注入一个假仓库根；捆绑 Git 目录由构建函数直接内联进 PATH 注入行。路径全部
//! 由桌面端在生成 shim 时按依赖映射表解析后写死（不再假设
//! `<AppData>/dependencies/<name>` 布局）；这些常量里的 `{`/`}` 是字面量（由
//! format! 的参数占位符区分）。

// ---------------------------------------------------------------------------
// shim 共享片段：node 解析逻辑（dsh / pnpm / npm / npx shim 共用）
//
// 运行时只有一个：随包分发的 Electron，以 Node 模式运行（ELECTRON_RUN_AS_NODE=1）。
// 没有独立 Node 运行时，也不再去 PATH 里挑本地 node —— 那会让 shim 与桌面端
// 实际拉起的运行时分叉，且本地 node 的 ABI 未必能加载核心的原生模块。
//
// 顺序：桌面端注入的 DSH_NODE（与宿主同一二进制）> 已烘焙的 NODE_BIN。
// 两者都要显式置上 ELECTRON_RUN_AS_NODE，否则 Electron 会当 GUI 启动。
// DSH_NODE 只在桌面端自身派生的子进程里存在，终端用户环境不受影响。
//
// 唯一的例外是 node 启动器（`node` / `node.cmd`）：它在 DSH_NODE 缺失时先转发
// 用户自己的 node，避免把系统 node 抢成随包 Electron，见本文件的
// `CMD_USER_NODE_PRECEDENCE` / `SH_USER_NODE_PRECEDENCE`（issue #1486）。
//
// 系统信任库开关（`--use-system-ca`，issue #1530）**不写进 NODE_OPTIONS**：那是进程级
// 环境变量，会原样传给 pnpm 派生的 lifecycle 子进程，而那些子进程按 PATH 解析到的是
// 用户自己的 node，早于 22.15 的 node 不认识这个开关，postinstall 直接以退出码 9 失败
// （issue #1731）。开关改由各 shim 在自己的 node argv 上追加（占位符 `{system_ca}`，
// 由构建函数按运行时版本门槛填值），只作用于本进程。
// ---------------------------------------------------------------------------

/// Windows cmd 侧 node 解析：本机兼容 Node 优先，其次 DSH_NODE，最后烘焙 Electron。
///
/// 本机 Node 走原生控制台；随包 Electron 是 GUI 镜像、进程没有控制台，它派生的
/// .cmd 垫片与 pnpm 的 shell: true 子进程会被 Windows 各建一个可见控制台
/// （issue #1739）。命中本机 Node 时不再置 ELECTRON_RUN_AS_NODE。
pub(super) fn cmd_node_resolve(user_node: Option<&str>) -> String {
    let mut block = String::from("set \"ELECTRON_RUN_AS_NODE=1\"\n");
    if let Some(node) = user_node {
        block.push_str(
            "rem A compatible Node runtime on this machine keeps the tool tree\nrem on the caller's console; the bundled Electron is a GUI image without\nrem one (issue #1739).\n",
        );
        block.push_str(&format!(
            "set \"NODE={node}\"\nif exist \"%NODE%\" goto :launch\nset \"NODE=\"\n"
        ));
    }
    block.push_str(CMD_NODE_RESOLVE_REST);
    block
}

const CMD_NODE_RESOLVE_REST: &str = r#"
rem The bundled Electron in Node mode is the fallback; DSH_NODE (injected by the
rem app into its own child processes) wins over it so the shim and the app agree.
if not defined DSH_NODE goto :skip_dsh_node
set "NODE=%DSH_NODE%"
rem Windows canonical paths may carry a \\?\ verbatim prefix that cmd.exe
rem cannot launch directly; strip it before checking/using the path.
if "%NODE:~0,4%"=="\\?\" set "NODE=%NODE:~4%"
if exist "%NODE%" goto :launch
set "NODE="
:skip_dsh_node
if not exist "%NODE_BIN%" goto :no_node
set "NODE=%NODE_BIN%"
set "PATH=%NODE_DIR%;%PATH%"
"#;

/// Windows PowerShell 侧 node 解析（规则与 [`cmd_node_resolve`] 一致）。
pub(super) fn ps1_node_resolve(user_node: Option<&str>) -> String {
    let mut block = String::from("$node = $null\n");
    if let Some(node) = user_node {
        block.push_str("# A compatible Node runtime on this machine keeps the tool tree\n# on the caller's console (issue #1739).\n");
        block.push_str(&format!(
            "if (-not $node -and (Test-Path -LiteralPath '{node}')) {{ $node = '{node}' }}\n"
        ));
    }
    block.push_str(PS1_NODE_RESOLVE_REST);
    block.push_str(PS1_INVOKE_DSH_NODE);
    block.push_str("$env:ELECTRON_RUN_AS_NODE = '1'\n");
    block
}

/// Windows PowerShell 工具 shim 的 Node 解析：DSH_TOOLCHAIN_NODE 显式交接优先，
/// 其次烘焙的选定工具链 Node；不再回退到 PATH 上随包的 Electron。
pub(super) fn ps1_tool_node_resolve(
    tool_node_baked: &str,
    use_tool_node: bool,
    electron_node: bool,
) -> String {
    if !use_tool_node {
        return ps1_node_resolve(None);
    }
    let mut block = String::from("$node = $null\n");
    block.push_str("if ($env:DSH_TOOLCHAIN_NODE -and (Test-Path -LiteralPath $env:DSH_TOOLCHAIN_NODE -PathType Leaf)) { $node = $env:DSH_TOOLCHAIN_NODE }\n");
    block.push_str(&format!(
        "if (-not $node -and (Test-Path -LiteralPath '{tool_node_baked}')) {{ $node = '{tool_node_baked}' }}\n"
    ));
    block.push_str(
        "if (-not $node) {\n    Write-Error 'Runtime not found. Please run DeepSeek Harness Desktop to install it first.'\n    exit 1\n}\n",
    );
    block.push_str("$env:PATH = (Split-Path -Parent $node) + ';' + $env:PATH\n");
    if electron_node {
        block.push_str("$env:ELECTRON_RUN_AS_NODE = '1'\n");
    }
    block.push_str(PS1_INVOKE_DSH_NODE);
    block
}

/// pnpm 的 PowerShell 解析：只有回退到烘焙的 Electron 时才启用 Node 模式，
/// 选定工具 Node 或 DSH_NODE 不设置 ELECTRON_RUN_AS_NODE。
pub(super) fn ps1_pnpm_node_resolve(
    tool_node_baked: &str,
    use_tool_node: bool,
    electron_node: bool,
) -> String {
    if use_tool_node {
        return ps1_tool_node_resolve(tool_node_baked, true, electron_node);
    }
    let mut block = String::from("$node = $null\n");
    block.push_str(
        "if ($env:DSH_NODE) {\n    $node = $env:DSH_NODE\n    if ($node.StartsWith('\\\\?\\')) { $node = $node.Substring(4) }\n    if (-not (Test-Path -LiteralPath $node)) { $node = $null }\n}\n",
    );
    block.push_str(&format!(
        "if (-not $node -and (Test-Path -LiteralPath '{tool_node_baked}')) {{ $node = '{tool_node_baked}'; $env:PATH = (Split-Path -Parent $node) + ';' + $env:PATH; $env:ELECTRON_RUN_AS_NODE = '1' }}\n"
    ));
    block.push_str(
        "if (-not $node) {\n    Write-Error 'Runtime not found. Please run DeepSeek Harness Desktop to install it first.'\n    exit 1\n}\n",
    );
    block.push_str(PS1_INVOKE_DSH_NODE);
    block
}

/// Windows cmd 工具 shim 的 Node 解析（与 [`ps1_tool_node_resolve`] 同规则）。
pub(super) fn cmd_tool_node_resolve(
    tool_node: &str,
    use_tool_node: bool,
    electron_node: bool,
) -> String {
    if !use_tool_node {
        return std::iter::once(CMD_NODE_RESOLVE_REST.to_string()).collect();
    }
    let mut block = String::from("set \"NODE=\"\n");
    block.push_str("if not defined DSH_TOOLCHAIN_NODE goto :tool_after_override\nset \"NODE=%DSH_TOOLCHAIN_NODE%\"\nif \"%NODE:~0,4%\"==\"\\\\?\\\" set \"NODE=%NODE:~4%\"\nif not exist \"%NODE%\" set \"NODE=\"\n:tool_after_override\n");
    block.push_str(&format!(
        "if defined NODE goto :tool_node_ready\nif exist \"{tool_node}\" set \"NODE={tool_node}\"\n:tool_node_ready\n"
    ));
    block.push_str("if not defined NODE goto :no_node\nfor %%d in (\"%NODE%\") do set \"PATH=%%~dpd;%PATH%\"\n");
    if electron_node {
        block.push_str("set \"ELECTRON_RUN_AS_NODE=1\"\n");
    }
    block
}

const PS1_NODE_RESOLVE_REST: &str = r#"
$localNode = $node
# The bundled Electron in Node mode is the fallback; DSH_NODE (injected by the
# app into its own child processes) wins over it so the shim and the app agree.
if (-not $node -and $env:DSH_NODE) {
    $node = $env:DSH_NODE
    # Windows canonical paths may carry a \\?\ verbatim prefix; strip it so
    # PowerShell/cmd can launch the path directly.
    if ($node.StartsWith('\\?\')) { $node = $node.Substring(4) }
    if (-not (Test-Path -LiteralPath $node)) { $node = $null }
}
if (-not $node) {
    if (Test-Path -LiteralPath $nodeBin) {
        $node = $nodeBin
        $env:PATH = $nodeDir + ';' + $env:PATH
    }
}
if (-not $node) {
    Write-Error 'Runtime not found. Please run DeepSeekRuntime Desktop to install it first.'
    exit 1
}
"#;

const PS1_INVOKE_DSH_NODE: &str = r#"
# A console host makes PowerShell wait and route output for GUI Electron (issue #1751).
function Invoke-DshNode {
    if ($node -eq $localNode -or $node -notlike '*.exe') {
        & $node @args
        return
    }
    $shell = if ($PSVersionTable.PSEdition -eq 'Core') { 'pwsh.exe' } else { 'powershell.exe' }
    $quoted = foreach ($arg in $args) {
        '"' + ([string]$arg -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1') + '"'
    }
    $beforeNode = $env:DSH_SHIM_EXE
    $beforeArgs = $env:DSH_SHIM_ARGS
    try {
        $env:DSH_SHIM_EXE = $node
        $env:DSH_SHIM_ARGS = $quoted -join ' '
        & (Join-Path $PSHOME $shell) -NoProfile -NonInteractive -Command @'
$ErrorActionPreference = 'Stop'
$start = [Diagnostics.ProcessStartInfo]::new($env:DSH_SHIM_EXE, $env:DSH_SHIM_ARGS)
$start.UseShellExecute = $false
$env:DSH_SHIM_EXE = $null
$env:DSH_SHIM_ARGS = $null
$process = [Diagnostics.Process]::Start($start)
try {
    while (-not $process.WaitForExit(200)) {}
    exit $process.ExitCode
} finally {
    if (-not $process.HasExited) {
        if ($PSVersionTable.PSVersion.Major -ge 7) { $process.Kill($true) }
        else { & (Join-Path $env:SystemRoot 'System32\taskkill.exe') /T /F /PID $process.Id > $null }
    }
    $process.Dispose()
}
'@
    } finally {
        $env:DSH_SHIM_EXE = $beforeNode
        $env:DSH_SHIM_ARGS = $beforeArgs
    }
}
"#;

#[allow(dead_code)]
pub(super) const SH_NODE_RESOLVE: &str = r#"
NODE=""
# The only runtime is the bundled Electron in Node mode — see the CMD shim for
# why DSH_NODE wins and why ELECTRON_RUN_AS_NODE is mandatory.
if [ -n "$DSH_NODE" ] && [ -x "$DSH_NODE" ]; then
  NODE="$DSH_NODE"
fi
if [ -z "$NODE" ]; then
  if [ -x "$NODE_BIN" ]; then
    NODE="$NODE_BIN"
    export PATH="$NODE_DIR:$PATH"
  fi
fi
if [ -z "$NODE" ]; then
  echo "Runtime not found. Please run DeepSeekRuntime Desktop to install it first." >&2
  exit 1
fi
export ELECTRON_RUN_AS_NODE=1
"#;

// ---------------------------------------------------------------------------
// node 启动器专用片段：本机兼容 Node > DSH_NODE > PATH 上的 node > 烘焙 Electron
//
// issue #1486：`node` 这个名字落到本应用后，终端与其它应用的 node 不该被顶替，
// 所以 DSH_NODE 之外还按 PATH 搜一遍用户自己的 node。issue #1739：本机兼容 Node
// 是原生控制台运行时，优先用它；Electron 是 GUI 镜像、进程没有控制台，命中
// 本机 Node 时不追加 `--expose-internals`、也不置 ELECTRON_RUN_AS_NODE。
// ---------------------------------------------------------------------------

pub(super) fn cmd_user_node_precedence(user_node: Option<&str>) -> String {
    let mut block = String::from("set \"NODE=\"\n");
    block.push_str("if defined DSH_TOOLCHAIN_NODE set \"NODE=%DSH_TOOLCHAIN_NODE%\"\nif not defined NODE goto :after_toolchain_node\nif \"%NODE:~0,4%\"==\"\\\\?\\\" set \"NODE=%NODE:~4%\"\nif not exist \"%NODE%\" set \"NODE=\"\nif defined NODE goto :launch\n:after_toolchain_node\n");
    if let Some(node) = user_node {
        block.push_str(&format!("rem A compatible Node runtime on this machine keeps the\nrem tool tree on the caller's console (issue #1739).\nset \"NODE={node}\"\nif not exist \"%NODE%\" set \"NODE=\"\nif not defined NODE goto :after_baked_node\n\"%NODE%\" %*\nexit /b %ERRORLEVEL%\n:after_baked_node\n"));
    }
    block.push_str(CMD_USER_NODE_PRECEDENCE_REST);
    block
}

const CMD_USER_NODE_PRECEDENCE_REST: &str = r#"
if defined DSH_NODE set "NODE=%DSH_NODE%"
if not defined NODE goto :search_user_node
rem Windows canonical paths may carry a \\?\ verbatim prefix that cmd.exe
rem cannot launch directly; strip it before checking/using the path.
if "%NODE:~0,4%"=="\\?\" set "NODE=%NODE:~4%"
if not exist "%NODE%" set "NODE="
if defined NODE goto :launch
:search_user_node
set "SELF_PREFIX=%~dp0"
set "SELF_PREFIX=%SELF_PREFIX:~0,-1%"
set "USER_NODE="
for /f "delims=" %%n in ('where node 2^>nul') do (
  if not defined USER_NODE (
    if /i not "%%n"=="%SELF_PREFIX%\node.cmd" (
      if /i not "%%n"=="%SELF_PREFIX%\node.exe" (
        if /i not "%%n"=="%SELF_PREFIX%\node.bat" (
          if /i "%%~xn"==".cmd" set "USER_NODE=%%n"
          if /i "%%~xn"==".exe" set "USER_NODE=%%n"
          if /i "%%~xn"==".bat" set "USER_NODE=%%n"
        )
      )
    )
  )
)
if not defined USER_NODE goto :after_user_node
rem Forward as-is: --expose-internals and ELECTRON_RUN_AS_NODE belong to the
rem bundled Electron, not to the user runtime.
"%USER_NODE%" %*
exit /b %ERRORLEVEL%
:after_user_node
"#;

#[cfg_attr(windows, allow(dead_code))] // 仅 Unix node 启动器使用
pub(super) const SH_USER_NODE_PRECEDENCE: &str = r#"
NODE=""
if [ -n "$DSH_TOOLCHAIN_NODE" ] && [ -x "$DSH_TOOLCHAIN_NODE" ]; then
  NODE="$DSH_TOOLCHAIN_NODE"
fi
if [ -z "$NODE" ]; then
if [ -n "$DSH_NODE" ] && [ -x "$DSH_NODE" ]; then
  NODE="$DSH_NODE"
fi
fi
if [ -z "$NODE" ]; then
  remaining_path=${PATH-}:
  while [ -n "$remaining_path" ]; do
    dir=${remaining_path%%:*}
    remaining_path=${remaining_path#*:}
    dir=${dir:-.}
    if [ "$dir/node" -ef "$0" ]; then
      continue
    fi
    if [ -x "$dir/node" ]; then
      exec "$dir/node" "$@"
    fi
  done
  unset remaining_path
fi
"#;

// ---------------------------------------------------------------------------
// dsh shim 共享片段：用户已安装的 dsh 优先（避免覆盖/遮蔽用户自己的 dsh 与
// $DSH_HOME）。与 pnpm shim 的"用户优先"策略一致：先转发 PATH 中（排除本
// shim 目录）的用户 dsh，转发时不注入本应用的 DSH_HOME，保留用户环境；
// 仅找不到用户 dsh 时才回退到捆绑 dsh。
// 变量约定：cmd 用 %SELF_PREFIX%/%USER_DSH%，ps1 用 $selfDir/$userDsh，
// sh 用 $SELF_DIR。dsh shim 仅 release 构建写入（debug 构建不覆盖共享的
// dsh shim，见 write_shims），debug 下这些常量/函数未使用，允许 dead_code。
// ---------------------------------------------------------------------------

#[cfg_attr(debug_assertions, allow(dead_code))]
pub(super) const CMD_USER_DSH_PRECEDENCE: &str = r#"
rem Prefer a user-installed dsh on PATH (skip our own shim dir), fall back to bundled.
rem This preserves your own dsh binary and its $DSH_HOME config; nothing is overwritten.
set "SELF_PREFIX=%~dp0"
set "SELF_PREFIX=%SELF_PREFIX:~0,-1%"
set "USER_DSH="
for /f "delims=" %%d in ('where dsh 2^>nul') do (
  if not defined USER_DSH (
    if /i not "%%d"=="%SELF_PREFIX%\dsh.cmd" (
      if /i not "%%d"=="%SELF_PREFIX%\dsh.ps1" (
        if /i not "%%d"=="%SELF_PREFIX%\dsh.exe" (
          if /i not "%%d"=="%SELF_PREFIX%\dsh.bat" (
            if /i "%%~xd"==".cmd" set "USER_DSH=%%d"
            if /i "%%~xd"==".exe" set "USER_DSH=%%d"
            if /i "%%~xd"==".bat" set "USER_DSH=%%d"
          )
        )
      )
    )
  )
)
if defined USER_DSH (
  call "%USER_DSH%" %*
  exit /b %ERRORLEVEL%
)
"#;

#[cfg_attr(debug_assertions, allow(dead_code))]
pub(super) const PS1_USER_DSH_PRECEDENCE: &str = r#"
# Prefer a user-installed dsh on PATH (skip our own shim dir), fall back to bundled.
# This preserves your own dsh binary and its $env:DSH_HOME config; nothing is overwritten.
$selfDir = $PSScriptRoot.TrimEnd('\') + '\'
$userDsh = Get-Command dsh -All -ErrorAction SilentlyContinue |
    Where-Object { $_.Source -and -not $_.Source.StartsWith($selfDir, [System.StringComparison]::OrdinalIgnoreCase) } |
    Select-Object -First 1
if ($userDsh) {
    & $userDsh.Source @args
    exit $LASTEXITCODE
}
"#;

#[cfg_attr(any(windows, debug_assertions), allow(dead_code))] // 仅 Unix shim 使用
pub(super) const SH_USER_DSH_PRECEDENCE: &str = r#"
# Prefer a user-installed dsh on PATH (skip our own shim dir), fall back to bundled.
# This preserves your own dsh binary and its $DSH_HOME config; nothing is overwritten.
remaining_path=${PATH-}:
while [ -n "$remaining_path" ]; do
  dir=${remaining_path%%:*}
  remaining_path=${remaining_path#*:}
  dir=${dir:-.}
  if [ "$dir/dsh" -ef "$0" ]; then
    continue
  fi
  if [ -x "$dir/dsh" ]; then
    exec "$dir/dsh" "$@"
  fi
done
unset remaining_path
"#;

#[cfg(all(test, unix))]
mod tests {
    use super::SH_USER_DSH_PRECEDENCE;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn dsh_shim_skips_aliases_and_preserves_user_command_arguments_and_status() {
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "dsh-shim-alias-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        )));
        let root = &scratch.0;
        let bin = root.join("shim bin");
        std::fs::create_dir_all(&bin).unwrap();
        let shim = bin.join("dsh");
        std::fs::write(
            &shim,
            format!("#!/bin/sh\n{SH_USER_DSH_PRECEDENCE}\nprintf 'FALLBACK\\n'\n"),
        )
        .unwrap();
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
        let alias = root.join("alias");
        symlink(&bin, &alias).unwrap();
        let file_alias = root.join("file-alias");
        std::fs::create_dir_all(&file_alias).unwrap();
        symlink(&shim, file_alias.join("dsh")).unwrap();
        let hard_link = root.join("hard-link");
        std::fs::create_dir_all(&hard_link).unwrap();
        std::fs::hard_link(&shim, hard_link.join("dsh")).unwrap();

        for prefix in [
            bin.display().to_string(),
            format!("{}/", bin.display()),
            format!("{}:{}", bin.display(), alias.display()),
            file_alias.display().to_string(),
            hard_link.display().to_string(),
            ".".into(),
            String::new(),
        ] {
            let output = tokio::time::timeout(
                Duration::from_secs(2),
                tokio::process::Command::new(&shim)
                    .current_dir(&bin)
                    .env_clear()
                    .env("PATH", format!("{prefix}:{}", root.join("missing").display()))
                    .kill_on_drop(true)
                    .output(),
            )
            .await
            .expect("shim must not re-execute itself")
            .unwrap();
            assert!(output.status.success(), "PATH prefix: {prefix}");
            assert_eq!(output.stdout, b"FALLBACK\n", "PATH prefix: {prefix}");
        }

        let user_bin = root.join("user[bin]");
        std::fs::create_dir_all(&user_bin).unwrap();
        let user_dsh = user_bin.join("dsh");
        std::fs::write(&user_dsh, "#!/bin/sh\nprintf '%s\\n' \"$@\"\nexit 7\n").unwrap();
        std::fs::set_permissions(&user_dsh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let decoy = root.join("userb");
        std::fs::create_dir_all(&decoy).unwrap();
        let decoy_dsh = decoy.join("dsh");
        std::fs::write(&decoy_dsh, "#!/bin/sh\nexit 99\n").unwrap();
        std::fs::set_permissions(&decoy_dsh, std::fs::Permissions::from_mode(0o755)).unwrap();
        for path in [
            format!("{}:{}", bin.display(), user_bin.display()),
            format!("{}:", root.join("missing").display()),
            String::new(),
        ] {
            let output = tokio::time::timeout(
                Duration::from_secs(2),
                tokio::process::Command::new(&shim)
                    .current_dir(&user_bin)
                    .env_clear()
                    .env("PATH", &path)
                    .args(["two words", "*"])
                    .kill_on_drop(true)
                    .output(),
            )
            .await
            .expect("user command must finish")
            .unwrap();
            assert_eq!(output.status.code(), Some(7), "PATH: {path}");
            assert_eq!(output.stdout, b"two words\n*\n", "PATH: {path}");
        }
    }
}
