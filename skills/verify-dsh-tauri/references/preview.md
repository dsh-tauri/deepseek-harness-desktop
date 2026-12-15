# 隔离预览

示例使用 Node 24、npm、Playwright 和现有 Chrome（可用 `msedge` 或省略 `VERIFY_CHANNEL` 使用已安装的 Playwright Chromium）。先检查 `.temp` 不是联接或符号链接。仅在允许联网安装依赖且目标不存在时运行一次：

```powershell
$ErrorActionPreference='Stop'
$base = (New-Item -ItemType Directory -Path .temp/verify-deps).FullName
Copy-Item skills/verify-dsh-tauri/scripts/preview-deps.json "$base/package.json"
npm install --prefix $base --cache "$base/cache" --ignore-scripts --legacy-peer-deps --no-audit --no-fund
if ($LASTEXITCODE) { throw 'preview dependencies unavailable' }
```

已准备过则核对版本和目录归属，不覆盖。清单固定当前仓库直接依赖版本；`react-if-lite` 的 peer 声明停在 React 18，示例按仓库使用 React 19。临时 npm 依赖不等同 pnpm 锁文件和补丁，不能用于正式构建。代码升级后检查清单、CSS 依赖和选择器是否漂移。

```powershell
$env:VERIFY_CHANNEL='chrome'
node skills/verify-dsh-tauri/scripts/preview.mjs
```

入口在 `.temp/verify-deps/preview-*/work` 复制实际源码、中文资源、Tailwind 配置与样式，用 Vite 构建。只在浏览器独占上下文中拦截本地静态资源，不开服务器；退出时删除 `work`。失败非零，不能只凭 PNG 存在判通过。核对 `result.json` 和 `collapsed.png`、`expanded.png`、`filtered.png`：表格 PID 分别为 `10`、`10/40/20/30`、`10/30`。仅允许 `get_task_manager_processes`，store、toast 与 IPC 为夹具，无真实操作。保留证据前勿删除其父目录。

扩展到启动异常时，可在隔离副本使用对应版本的 `dist.shell/shell.mjs` 与真实样式；以合成日志逐条回放实际命令及事件，白名单记录参数，未知调用立即失败。分别覆盖预检与跳过预装等入口，断言目标页、互斥页、按钮可用性、请求目标及失败后可重试。区分“点击后发出回放请求”和“后端实际完成”。只允许在预览中使用这些替身。
