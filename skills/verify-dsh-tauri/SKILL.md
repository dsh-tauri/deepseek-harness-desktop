---
name: verify-dsh-tauri
description: 在 dsh-tauri 项目验证桌面端改动、复现启动异常、做隔离 Electron 实机回归或 Playwright/CDP 交互截图、生成同条件 Before/After、核验 PR 截图附件时使用。实机不可用时可另做明确标注的 Chromium 组件预览与 IPC 回放。不是个人档案维护、发版或自动提交工具。
---

# 桌面验证与截图

在项目根目录操作。先读 `AGENTS.md`、`docs/specs/{devlopment,testing,desktop.baisc,desktop.test,screenshot}.md`，涉及组件再读 `desktop.ui.md`，插件按矩阵补齐。以当前 `config/vitest.desktop.config.ts`、`tests/e2e/setup/{shell,harness}.ts` 和同域用例核实路径与 API。旧截图文档提及的 WebdriverIO 不适用于现行 Electron 驱动。

先确定验收动作、预期结果、不能发生的副作用、目标版本与证据等级。默认只在本地验证；禁止接管用户窗口、探查个人档案或凭据、关用户进程、覆盖开发热更新产物、提交或上传。若要求实机，只有**真实 Electron**满足；预览、单测和 CI 结果都不能替代。

## 1. 实机优先

1. 记录 `git rev-parse HEAD`、`git status --short`、`git submodule status`、系统架构及工具版本。缺少产物不是直接降级的理由：先补齐依赖并构建。仅在已授权的独立测试检出执行，不在用户 Dev 目录安装、刷新子模块或复用运行中的服务。共享缓存缺少可用核心时才联网下载。已提交版本可用 `git clone --local --no-hardlinks . .temp/native` 创建新副本，再进入该副本核对 HEAD；已有副本先检查归属和状态，不覆盖。未提交改动须另行同步并核对差异，否则验证的是旧版本。
2. 在独立 PowerShell 进程按以下顺序运行。安装时用 CI 模式避免根包 preinstall 额外安装技能，不要省略内置插件部署。任一步非零立即停并诊断；已核实版本的已有产物无需重建。缺少图形环境的 Linux 通过 `xvfb-run -a` 运行测试。

```powershell
git submodule update --init --depth 1 --jobs 4
if ($LASTEXITCODE) { throw 'submodule checkout failed' }
$env:CI='true'
pnpm install --frozen-lockfile
if ($LASTEXITCODE) { throw 'dependency install failed' }
pnpm run build:plugins
if ($LASTEXITCODE) { throw 'plugin deploy failed' }
pnpm --filter dsh-desktop build
if ($LASTEXITCODE) { throw 'renderer build failed' }
cargo build --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --features tauri/custom-protocol
if ($LASTEXITCODE) { throw 'desktop build failed' }
node node_modules/vitest/vitest.mjs run --config skills/verify-dsh-tauri/scripts/electron.config.mjs
```

3. 入口 [electron.e2e.ts](scripts/electron.e2e.ts) 适用于默认 Debug 路径，验证主窗口打开应用设置、当前选项、关闭后页面与异常；结果存入 `.temp/electron-*/`。它不继承外部 `DSH_*` 覆盖。另跑现有车道时用 `node node_modules/vitest/vitest.mjs run --project desktop tests/e2e/desktop/boot.e2e.ts`，先排除继承的真实路径或外部二进制覆盖；注意仓库车道默认按工作树使用各自的 `node_modules/.cache/dsh-e2e`，不是跨工作树缓存。重型车道为 `desktop-heavy`。不要把独立截图脚本当成全车道通过。
   - 默认复用跨工作树共享的持久下载缓存：主检出与所有工作树共用 `<主仓>/.temp/verify-download-cache/<platform>/<arch>`（由 `git rev-parse --git-common-dir` 定位）。缓存缺少可用核心或版本不满足时才下载并校验；之后每次使用全新隔离档案也直接复用。清理只删本轮 scratch，绝不删除共享缓存。可用 `$env:VERIFY_DOWNLOAD_CACHE='<绝对路径>'` 指向其他稳定目录。`result.json` 的 `downloadCache.coreReused` 和前后文件状态可核对是否改写缓存。
   - 共享缓存带跨进程锁，同一缓存的验证会串行等待，避免多个工作树冷启动同时重复下载；`$env:VERIFY_CACHE_LOCK='0'` 仅用于明确知道风险的并发调试。
   - 其他仓库车道运行前，在每个已同步本技能的工作树执行一次 `node skills/verify-dsh-tauri/scripts/share-download-cache.mjs`，把 `node_modules/.cache/dsh-e2e` 接到共享缓存根；脚本不覆盖已有真实目录，遇冲突会停下并说明。工作树里若仍是旧版技能，先同步新版脚本再执行。
   - 只有要验证冷下载/首次安装流程时，才把 `VERIFY_DOWNLOAD_CACHE` 指向 `.temp` 下的空目录并明确标注为冷装配测试。也可把本轮可信发行包的独立副本放在隔离检出 `.temp/fixture-core/core.asar`，记录版本和哈希，启动前设 `$env:VERIFY_LOCAL_CORE='1'`；此模式不读写共享缓存，不代表验证了下载流程。不可指向个人或在用的核心。
   - Windows 将档案直接建在 `.temp` 下的独占目录，不要套进截图目录，否则 `.asar-native` 解包可能触发 `ENAMETOOLONG`。脚本预置动态回环端口、禁用自动更新和 CLI 集成，避免与开发实例冲突；这不是无配置的首次安装测试。
4. 改场景时在隔离副本复用 `startShellApp`；仅在其 `prepareHome(home)` 中向本轮绝对路径写合成夹具。Debug 档案根为 `home/home/.dsh.dev`，不是仅靠 `DSH_HOME` 切换。驱动创建 `app-data`、AppData 及 HOME，重定向 `DSH_E2E_HOME`、USERPROFILE、XDG；下载缓存指向共享持久目录而不是本轮档案。`TAURI_WEBDRIVER_PORT` 只是 `.store.test.dat` 哨兵，owner 取独占目录名。不得复制真实数据。启动后核实 `get_runtime_info.data_dir` 落在该根下，服务 URL 与健康检查一致。
5. 驱动动态分配回环端口，经 `TAURI_RUNTIME_ELECTRON_ARGS` 传递，轮询 `/json/list` 后 `chromium.connectOverCDP`；按 `__TAURI_INTERNALS__.metadata.currentWindow.label` 判主窗，不取第一个页面或固定开发端口。正常启动用 `completePreinstall`、`waitHealthy`；异常场景不要等成功门禁，直接等目标错误态，另断言不应出现的退级页、实际操作及结果。用 `expect.poll`、稳定 testid、`shell.ts` 导出常量和真实 IPC；捕获页面异常，不能只看无报错。原生新窗还要比对 `app.windows()` 与 `plugin:window|get_all_windows`、目标加载、原窗状态和关闭注销。内嵌业务 DOM 不新增到 L3。
6. 启动失败保留脱敏错误码、步骤和日志尾；必要时在 `stop()` 前检查本轮诊断，勿外发完整进程或环境。遇 `STARTUP_LOW_INTEGRITY` 记录 RID 并停止实机尝试；不改 ACL、不提权、不搬移绕过、不禁用沙箱。证据明确写 **实机受阻** 及所需环境。

## 2. 取证与同条件对比

- 每版在独立检出分别构建并核对 SHA、未提交差异、实际可执行文件、`apps/desktop/dist/index.html` 和 `apps/desktop/dist.shell/shell.mjs` 的哈希及时间。只重建壳时在 `apps/desktop` 执行 `node ../../node_modules/vite/bin/vite.js build --config vite.shell.config.ts`，不能当作已重建二进制。旧版没有此技能时，将同一份验证脚本置于两份隔离副本相同位置，核实驱动接口一致。
- 同一系统、内核、语言、主题、窗口几何、DPR、缩放、夹具、交互顺序和截图范围，每轮全新档案；按 `场景-before.png` / `场景-after.png` 留证。先在基线复现再验证目标修复和反向条件。不同状态、不同来源、只有一版均不能称为代码 Before/After。
- 先等目标可见、可操作、无异常遮罩、字体与动画稳定，再 `page.screenshot({ path, animations: 'disabled', caret: 'hide' })`。逐张用 `read_image` 看成图，检查上下文、裁切、遮挡、空白、隐私及可读性。禁止改 DOM、拼图或手绘结果。断言与图像分开报告。稳定性门禁需 ≥5 次独立无抖动；有失败先解释和修复。

## 3. 组件降级（按需）

实机受阻且允许补充预览时，按 [组件预览](references/preview.md) 准备一次隔离依赖，然后在独立 PowerShell 进程执行：

```powershell
$env:VERIFY_CHANNEL='chrome'; node skills/verify-dsh-tauri/scripts/preview.mjs
```

仅证明任务管理器生产组件在固定数据下折叠、展开、按 PID 过滤的交互。图注必须写 **Chromium 组件预览 + IPC 回放，非完整桌面集成截图**。未验证真实进程、原生窗口、后端写入、启动或重启。不得在实机用例注入回放。需要其他场景时替换组件、夹具、断言，不能用示例图交差。

## 4. 交付和回收

仅在用户明确授权具体目标后按 [附件上传与回读](references/attachments.md) 处理，默认不访问 GitHub。报告场景、版本、命令、结果、截图路径、来源、未验证范围和阻塞原因。未满足实机条件不能标记完成实机验收。

`finally` 关闭本轮浏览器上下文；实机 `app.stop()` 断开 CDP、停止自己的进程树并删除 scratch。确认临时档案、调试端口及进程已释放。中断后先核实目录、PID 归属和远端状态再决定重试。确认绝对路径与所有权后才清掉本轮 scratch 和废图，保留需审阅的证据及共享下载缓存；不清空整个 `.temp`。检查 `git status --short`，确保截图、临时依赖与日志未进入提交。
