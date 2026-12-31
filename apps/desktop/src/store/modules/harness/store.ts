import type { UnlistenFn } from '@tauri-apps/api/event'
import type { PolicyBlockedVersion } from '../preinstall'
import type { ReadinessProbeResult, StartupPhase } from './readiness'
import type {
  HarnessProcessExitedPayload,
  InstallerState,
  InstallProgress,
  InternalPluginsPhasePayload,
  PatchRepairAction,
  SetupStatus,
  SidebarBusyAction,
  StartupDiagnostics,
  StartupError,
} from './types'
import type { PatchEntryStripReport, PatchQuarantineReport } from '@/types/plugin'
import type { Profile } from '@/types/profile'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import i18next from 'i18next'
import semver from 'semver'
import { defineStore } from 'valtio-define'
import { queryClient } from '@/config/client'
import { hooks } from '@/config/hooks'
import { queryKeys } from '@/config/query-keys'
import { installPercent } from '@/utils/install-percent'
import { toast } from '@/utils/toast'
import { isHostedDocument, isHostedServiceDocument } from '@/utils/window-presentation'
import { harnessUpdater } from '../harness-updater'
import { parseBlockedRefusal } from '../plugins'
import { preinstall } from '../preinstall'
import { recovery } from '../recovery'
import { setting } from '../setting'
import {
  PLUGIN_ABSOLUTE_TIMEOUT,
  PLUGIN_ACTIVITY_CHECK_INTERVAL,
  PLUGIN_INACTIVITY_TIMEOUT,
  STARTUP_ABSOLUTE_TIMEOUT,
  WEBVIEW_FRAME_GRACE_TIMEOUT,
  WEBVIEW_LOAD_TIMEOUT,
  WEBVIEW_RECOVERY_ABSOLUTE_TIMEOUT,
  WEBVIEW_RELOAD_MAX_ATTEMPTS,
} from './constants'
import { BoundedReloadGate, SingleFlight, waitForActivityTask } from './readiness'
import { isNativeCrashCode, runtimeExitMessageKey, shouldAcceptRuntimeExit } from './runtime'
import {
  attachStartupDiagnostics,
  checkHealthViaProxy,
  consumePortConflictRestart,
  generateTimestampedUrl,
  internalPluginReason,
  notifyPatchEntryStrip,
  notifyPatchQuarantine,
  pollHarnessReadiness,
  resetPortConflictRestarts,
  startupError,
} from './utils'

/** 启动阶段 → 加载文案 i18n 键（webview 的 Loadable 副标题） */
const STARTUP_STATUS_KEYS: Record<StartupPhase, string> = {
  'plugin-install': 'status.loading_internal',
  'process-boot': 'status.loading_process',
  'client-modules': 'status.loading_client_modules',
}

/** 补丁层修复动作的失败日志前缀（保留各入口原有的可检索文案） */
const PATCH_REPAIR_LOG: Record<PatchRepairAction, string> = {
  quarantine: '[Harness] quarantine broken patch layers failed:',
  strip: '[Harness] strip unresolved patch entries failed:',
}

const initialInstaller: InstallerState = {
  title: '',
  detail: '',
  percentage: 0,
  logs: [],
}

/** 启动流程令牌：boot 并发/重复调用时只采纳最后一次的结果 */
let bootToken = 0
let launchAttempt = 0
/** 最终健康复核到 ready 提交之间的启动代；退出事件可使该提交失效。 */
let readinessCommitToken: number | null = null
/** 首次自动启动去重（React StrictMode 会重复挂载 effect） */
let bootStarted = false
let pluginActivitySequence = 0
let pluginActivityReason = ''
const restartFlight = new SingleFlight<void>()
const webviewReloadGate = new BoundedReloadGate(WEBVIEW_RELOAD_MAX_ATTEMPTS)
let webviewRefreshTimer: ReturnType<typeof setTimeout> | undefined
let policyApprovalKey: string | undefined
let restartOperationId: string | undefined
let restartPhase: 'leaving' | 'stopping' | 'loading' | undefined
const restoreRestartFlight = new SingleFlight<boolean>()
const finishRestartFlight = new SingleFlight<boolean>()

const VERSION_FAILURE = /^(?:INTERNAL_PLUGIN_INSTALL_FAILED: )*PLUGIN_VERSION_INCOMPATIBLE:/

function pluginVersionFailure(message: string) {
  const cause = message.replace(/^(?:INTERNAL_PLUGIN_INSTALL_FAILED: )+/, '')
  const refusal = parseBlockedRefusal(cause)
  if (refusal?.kind !== 'incompatible' || !Array.isArray(refusal.versions)
    || !refusal.versions.every(item => item && [item.name, item.version, item.runtime_version].every(value => typeof value === 'string' && value.trim()))) {
    return message
  }
  return refusal.versions.map(({ name, version, runtime_version }) => {
    const title = i18next.t('plugins.blocked_incompatible_title', { name: `${name}@${version}` })
    return `${title} (dsh ${runtime_version})`
  }).join('\n')
}

/**
 * 桌面外壳核心业务模块：安装/启动流程、服务生命周期（启动/健康检查/重启/停止）、
 * webview 加载状态与挂起兜底。
 *
 * 拆分说明（参考 damn-reports 的 store 组织方式）：
 * - 版本更新 → `harness-updater`，下载完成提示 → `download`；
 * - 预装插件引导 → `preinstall`，插件异常修复 → `recovery`；
 * - 无状态的探测/日志/错误装饰 → `utils`，时序常量 → `constants`。
 * 本模块只保留「服务怎么起来、页面怎么挂上」这一条主线。
 */
export const harness = defineStore({
  state: () => ({
    status: 'ready' as SetupStatus,
    installer: initialInstaller,
    errorMsg: '',
    /** 启动失败时从 dsh 服务日志中读取的真实错误行（Loadable 错误态日志面板） */
    errorLogs: [] as string[],
    /** 识别到插件路由冲突时的针对性提示（Loadable children 展示） */
    pluginConflictHint: '',
    /** 识别到 Linux inotify 文件监视上限（ENOSPC）时的针对性提示（Loadable children 展示） */
    inotifyLimitHint: '',
    /** 识别到补丁层 YAML 语法错误时的针对性提示（含文件与行列号，Loadable children 展示） */
    patchLayerHint: '',
    heapOomHint: '',
    startupDiagnostics: null as StartupDiagnostics | null,
    startupRecoveryError: '',
    launching: false,
    serviceUrl: 'http://127.0.0.1:3080',
    /** 带时间戳的 webview 地址（boot 时生成一次，避免缓存） */
    webviewSrc: '',
    frontendGeneration: 0,
    frontendBootHtml: null as string | null,
    webviewLoaded: false,
    webviewError: false,
    /**
     * 已确认承载 dsh 文档的 webview 代（`webviewKey`）。
     *
     * webview 的 load 事件不足以证明页面加载成功：浏览器内部错误页（代理拦截、
     * DNS 失败等）同样触发 load，且永远不会发出帧内消息（issue #705）。因此页面
     * 是否真的起来只以「帧内自报」为准，并把确认绑定到具体那一代 webview——重挂
     * 之后旧文档的迟到消息不能替新文档背书。
     */
    webviewAliveKey: null as number | null,
    webviewKey: 0,
    /**
     * 内核进程代：每次确认 owned 进程退出即自增。
     *
     * 内核重启后端口与文档地址常常不变，宿主导航若只比对 URL 就会认为「已经在这个
     * 地址上」而跳过重挂，页面于是停在旧内核的残缺连接上白屏（issue #1510）。
     */
    processGeneration: 0,
    restartPending: false,
    serviceHealthy: false,
    serviceRunning: false,
    startupPhase: 'plugin-install' as StartupPhase,
    startupReason: '',
    busyAction: null as SidebarBusyAction,
  }),
  getters: {
    /** 当前启动阶段对应的加载文案 i18n 键 */
    startupStatusKey(): string {
      return STARTUP_STATUS_KEYS[this.startupPhase]
    },
    /** 服务健康但 webview 加载失败：页面覆盖层展示重试入口 */
    showWebviewError(): boolean {
      return this.serviceHealthy && this.webviewError
    },
    /** 当前这一代 webview 是否已自报承载 dsh 文档（重挂即失效，见 `webviewAliveKey`） */
    webviewAlive(): boolean {
      return this.webviewAliveKey === this.webviewKey
    },
    /**
     * 内嵌页面加载失败的补充说明：服务已就绪却没有任何帧内消息，说明帧里根本没
     * 起来 dsh 页面（典型是一张浏览器内部错误页），而不是服务没跑起来。
     */
    webviewErrorHint(): string {
      return this.webviewAlive ? '' : i18next.t('ui.webview_unreachable_hint')
    },
  },
  actions: {
    restoreRestartOperation(): Promise<boolean> {
      return restoreRestartFlight.run(async () => {
        if (restartOperationId !== undefined)
          return true
        try {
          const operation = await invoke<{ id: string, phase: 'leaving' | 'stopping' | 'loading' } | null>('get_harness_restart')
          if (restartOperationId !== undefined)
            return true
          if (!operation)
            return false
          restartOperationId = operation.id
          restartPhase = operation.phase
          this.restartPending = true
          return true
        }
        catch (error) {
          console.error('[Harness] restore restart operation failed:', error)
          return false
        }
      })
    },

    completeRestartDocument(): Promise<boolean> {
      return this.finishRestartOperation('success')
    },

    /** 只收尾原生重启操作：失败详情由错误页（`fail()` 已置 error 态）承载，再弹同文 toast 只会重复遮屏（#1707）。 */
    finishRestartOperation(outcome: 'success' | 'error'): Promise<boolean> {
      return finishRestartFlight.run(async () => {
        await this.restoreRestartOperation()
        const id = restartOperationId
        if (id === undefined)
          return false
        try {
          const accepted = await invoke<boolean>('finish_harness_restart', { id, outcome })
          if (!accepted || restartOperationId !== id)
            return false
          restartOperationId = undefined
          this.restartPending = false
        }
        catch (error) {
          console.error('[Harness] settle restart operation failed:', error)
          return false
        }
        return true
      })
    },

    resetFrontendPreload() {
      this.frontendGeneration++
      this.frontendBootHtml = null
    },

    /** 首次挂载时自动启动（StrictMode 重复挂载下保证只执行一次） */
    startup() {
      if (bootStarted)
        return
      bootStarted = true
      void this.initialize()
    },

    async initialize() {
      await Promise.all([
        recovery.listen(),
        this.listenInternalPhase(),
        this.listenProcessExit(),
        this.listenPluginBootFailure(),
      ])
      if (isHostedServiceDocument()) {
        // 文档即 DSH 时不走 boot，boot 收尾的更新检查也一并消失，核心新版因此
        // 一直推不出来（导航栏与设置页全靠 updateInfo 渲染入口）。这里补上同一步。
        await setting.refresh()
        if (setting.$state.installed)
          void harnessUpdater.checkForUpdate()
        return
      }
      await this.restoreRestartOperation()
      if (restartOperationId !== undefined && (restartPhase === 'leaving' || restartPhase === 'stopping')) {
        this.busyAction = 'restart'
        try {
          if (!await invoke<boolean>('resume_harness_restart', { id: restartOperationId }))
            throw new Error('HARNESS_RESTART_RESUME_REJECTED')
          restartPhase = 'loading'
        }
        catch (error) {
          this.fail(String(error))
          return
        }
        finally {
          this.busyAction = null
        }
      }
      await this.boot()
    },

    /** 订阅当前持有的 Harness 根进程退出事件，及时撤下失效 webview。 */
    async listenProcessExit() {
      try {
        await listen<HarnessProcessExitedPayload>('harness-process-exited', (event) => {
          void this.handleProcessExit(event.payload)
        })
      }
      catch (err) {
        console.error('[Harness] failed to listen harness-process-exited:', err)
      }
    },

    /**
     * 订阅内嵌 guest 上报的启动失败卡片：`plugin_boot.js.inc` 把上游失败页逐项发出，
     * 壳层据此走与「文档即 DSH」相同的恢复流程。`dsh://` 事件按窗口投递，必须显式
     * 声明目标窗口，否则收不到。
     */
    async listenPluginBootFailure() {
      try {
        await listen<{ label?: string, detail?: string }>('dsh://plugin-boot:failed', ({ payload }) => {
          if (payload?.detail === undefined || payload.detail === '')
            return
          void this.handleWebviewBootFailure(payload.detail)
        }, { target: { kind: 'Window', label: getCurrentWindow().label } })
      }
      catch (err) {
        console.error('[Harness] failed to listen dsh://plugin-boot:failed:', err)
      }
    },

    /**
     * 处理运行期退出：先通过 ownership-aware 健康代理确认事件仍属于当前代，
     * 避免延迟事件覆盖已重启的新进程；确认后使旧启动链失效并展示可重试错误页。
     */
    async handleProcessExit(payload: HarnessProcessExitedPayload) {
      const observedToken = bootToken
      if (!shouldAcceptRuntimeExit({
        serviceHealthy: this.serviceHealthy,
        serviceRunning: this.serviceRunning,
        launching: this.launching,
        readinessCommitPending: readinessCommitToken === observedToken,
        busyAction: this.busyAction,
        observedToken,
        currentToken: bootToken,
        notOwned: true,
      })) {
        return
      }

      if (isHostedServiceDocument() && await invoke('get_remote_shell_state') !== null)
        return

      const probe = await checkHealthViaProxy()
      if (!shouldAcceptRuntimeExit({
        serviceHealthy: this.serviceHealthy,
        serviceRunning: this.serviceRunning,
        launching: this.launching,
        readinessCommitPending: readinessCommitToken === observedToken,
        busyAction: this.busyAction,
        observedToken,
        currentToken: bootToken,
        notOwned: probe.notOwned,
      })) {
        return
      }

      const exitToken = ++bootToken
      this.processGeneration++
      this.resetFrontendPreload()
      const message = i18next.t(runtimeExitMessageKey(payload.exitCode), {
        code: payload.exitCode,
      })
      let exitDetail = '(exit code unavailable)'
      if (payload.exitCode != null)
        exitDetail = `(exit code ${payload.exitCode})`
      console.warn(
        `[Harness] owned process ${payload.pid} exited unexpectedly`,
        exitDetail,
      )
      webviewReloadGate.reset()
      if (webviewRefreshTimer !== undefined) {
        clearTimeout(webviewRefreshTimer)
        webviewRefreshTimer = undefined
      }
      this.serviceHealthy = false
      this.webviewLoaded = false
      this.webviewError = false
      this.webviewAliveKey = null

      const error = await attachStartupDiagnostics(new Error(message), true)
      if (exitToken !== bootToken)
        return
      await this.refreshStartupDiagnostics()
      if (exitToken !== bootToken)
        return
      // 端口被占用而崩：重启换一个端口即可自愈，不该停在错误页等用户点重试。
      if (consumePortConflictRestart(error.logLines ?? [])) {
        console.warn('[Harness] port in use; restarting to pick another port')
        await this.boot()
        return
      }

      this.fail(message)
      if (isNativeCrashCode(payload.exitCode)) {
        // ponytail: 原生访问冲突不写日志，服务端日志尾无法指认插件；保留既有弹窗只会误伤健康插件（#279）
        recovery.clear()
      }
      else {
        await recovery.reviewStartupRecovery(
          error.logLines ?? error.logs ?? [],
          () => exitToken === bootToken,
        )
        if (exitToken !== bootToken)
          return
      }
      this.fail(
        error.message,
        error.logs,
        error.pluginConflictHint,
        error.inotifyLimitHint,
        undefined,
        error.patchLayerHint,
        error.heapOomHint,
      )
    },

    /**
     * 订阅后端「内置插件核对阶段」推送：`internal-plugins-phase` 事件
     * （loading / progress / done），加载屏据此在「Loading internal plugins…」与
     * 「Loading plugins…」之间切换。事件在服务启动前发出，健康轮询期间到达。
     */
    async listenInternalPhase() {
      try {
        await listen<InternalPluginsPhasePayload>('internal-plugins-phase', (event) => {
          const payload = event.payload
          pluginActivitySequence++
          pluginActivityReason = internalPluginReason(payload, pluginActivityReason, key => i18next.t(key))
          if (payload.phase !== 'done') {
            this.startupPhase = 'plugin-install'
            this.startupReason = pluginActivityReason
          }
        })
      }
      catch (err) {
        console.error('[Harness] failed to listen internal-plugins-phase:', err)
      }
    },

    /** 刷新 webview：清除加载态并延迟重新挂载 */
    refreshWebview() {
      this.webviewLoaded = false
      this.webviewError = false
      this.webviewAliveKey = null
      if (webviewRefreshTimer !== undefined) {
        clearTimeout(webviewRefreshTimer)
      }
      webviewRefreshTimer = setTimeout(() => {
        webviewRefreshTimer = undefined
        this.webviewKey++
      }, 800)
    },

    /** webview 加载成功/失败时由视图回调更新状态 */
    markWebviewLoaded() {
      this.webviewLoaded = true
      this.webviewError = false
    },

    markWebviewError() {
      this.webviewError = true
      this.webviewLoaded = false
    },

    markWebviewAlive(generation: number) {
      if (generation !== this.webviewKey)
        return
      this.webviewAliveKey = generation
    },

    markWebviewLeaving() {
      this.webviewAliveKey = null
      this.webviewLoaded = false
    },

    /**
     * 文档即 DSH：本 webview 本身就是服务产物，启动流程被跳过，这里把运行时状态
     * 直接推进到「已就绪」，否则 `status` / `serviceHealthy` 会停在初值，
     * 依赖它们的导航栏控件（侧栏开关、远程/本地切换）全部不渲染。
     */
    markHostedReady() {
      this.serviceHealthy = true
      this.serviceRunning = true
      this.status = 'ready'
      this.errorMsg = ''
    },

    markWebviewBootReady() {
      webviewReloadGate.markReady()
      if (webviewRefreshTimer !== undefined) {
        clearTimeout(webviewRefreshTimer)
        webviewRefreshTimer = undefined
      }
    },

    async recoverWebviewBoot() {
      const generation = this.webviewKey
      const token = bootToken
      const current = () => token === bootToken && generation === this.webviewKey && this.serviceRunning
      const decision = webviewReloadGate.request(generation)
      if (decision === 'duplicate' || decision === 'ready')
        return
      if (decision === 'exhausted') {
        const reason = i18next.t('errors.client_boot_stalled')
        const error = startupError('client-modules', reason, 'absolute')
        this.fail(error.message, undefined, undefined, undefined, this.serviceRunning)
        return
      }

      const result = await pollHarnessReadiness(WEBVIEW_RECOVERY_ABSOLUTE_TIMEOUT, current)
      if (!current())
        return
      if (result.healthy) {
        this.refreshWebview()
        return
      }

      const phase = result.phase ?? 'client-modules'
      const reason = result.reason ?? i18next.t('errors.no_readiness_reason')
      const kind = result.notOwned ? 'exited' : result.timeout ?? 'failed'
      const error = startupError(phase, reason, kind)
      if (result.reason)
        await recovery.reviewStartupRecovery(result.reason.split('\n'), current)
      if (current())
        this.fail(error.message, undefined, undefined, undefined, !result.notOwned)
    },

    async handleWebviewBootFailure(detail?: string) {
      // 下面两次异步等待期间可能已经重启/重挂：沿用旧结论会把新一轮启动改成错误态。
      const generation = this.webviewKey
      const token = bootToken
      const current = () => generation === this.webviewKey && token === bootToken
      const message = detail && detail.includes('Failed to load plugins')
        ? detail
        : i18next.t('errors.client_boot_failed')
      const error = await attachStartupDiagnostics(new Error(message))
      // 失败页文本是最直接的证据，优先作为日志行参与插件定位（pending 行正则
      // 可命中 `dsh-tauri-rightclick: pending (waiting for service: remote.session)`）
      const reported = detail ? detail.split(/\n/).filter(line => line.trim() !== '') : []
      const lines = [...reported, ...(error.logLines ?? error.logs ?? [])]
      await recovery.reviewStartupRecovery(lines, current)
      if (!current())
        return
      // 服务日志里往往没有这张失败页（插件在客户端激活失败，宿主侧无异常行），
      // 因此错误页必须展示失败页原文，否则用户只看到「客户端报告了失败」。
      this.fail(
        error.message,
        reported.length > 0 ? reported : error.logs,
        error.pluginConflictHint,
        error.inotifyLimitHint,
        this.serviceRunning,
        error.patchLayerHint,
        error.heapOomHint,
      )
    },

    /** 安装进度流：只前进不后退，供首次安装/手动更新共用 */
    async listenInstallProgress(): Promise<UnlistenFn> {
      return listen<InstallProgress>('install-progress', (e) => {
        const payload = e.payload
        const percentage = installPercent(payload.percentage, this.installer.percentage)
        if (percentage < this.installer.percentage)
          return
        const logs = payload.log
          ? [...this.installer.logs, payload.log].slice(-5)
          : this.installer.logs
        this.installer = {
          title: payload.title || this.installer.title,
          detail: payload.detail || this.installer.detail,
          percentage,
          logs,
        }
      })
    },

    /** 服务探测通过后的统一收尾；token 用于阻止旧启动流程覆盖新状态 */
    async completeReadiness(token: number, probe?: ReadinessProbeResult): Promise<boolean> {
      if (token !== bootToken)
        return false

      // poll 通过与 ready 提交之间仍可能退出，因此提交窗口开启前复核一次 ownership；
      // 但不再为此重跑全量探测（实测 93 个 / 18MB / 311ms，纯粹推迟 webview 挂载）：
      // ownership 只取决于后端进程槽位与启动守卫，纯内存查询即可判定。上一轮 poll 已
      // 确认就绪，故只有 ownership 丢失才推翻结果，短暂 IPC 失败不降级。
      let ownershipFailure: string | null = null
      try {
        await invoke('harness_ownership')
      }
      catch (err) {
        ownershipFailure = String(err)
      }
      if (token !== bootToken)
        return false
      if (ownershipFailure?.includes('HARNESS_NOT_OWNED')) {
        this.serviceRunning = false
        throw startupError('process-boot', ownershipFailure, 'exited')
      }

      const readyInfo = await invoke<{ service_url: string }>('get_runtime_info')
      if (token !== bootToken)
        return false

      this.serviceUrl = readyInfo.service_url
      this.webviewSrc = generateTimestampedUrl(readyInfo.service_url)
      this.frontendBootHtml = probe?.bootOrigin === readyInfo.service_url ? probe.bootHtml ?? null : null
      resetPortConflictRestarts()
      this.serviceHealthy = true
      this.serviceRunning = true
      this.status = 'ready'
      this.errorMsg = ''
      this.errorLogs = []
      this.pluginConflictHint = ''
      this.inotifyLimitHint = ''
      this.patchLayerHint = ''
      this.heapOomHint = ''
      preinstall.error = ''
      // 服务（重）启动成功：清空插件异常修复态（若曾进入），并重置已「暂不处理」的插件
      recovery.reset()
      webviewReloadGate.reset()
      if (webviewRefreshTimer !== undefined) {
        clearTimeout(webviewRefreshTimer)
        webviewRefreshTimer = undefined
      }
      // 服务（重）启动成功后，dsh 版本/端口/CLI 链接状态等运行时信息可能已变化
      // （典型：Harness 更新后旧版本缓存仍在，调试侧边栏需刷新页面才显示新版本）。
      // 使侧边栏相关查询缓存失效，重新打开/已挂载时自动拉取最新值。
      void queryClient.invalidateQueries({ queryKey: queryKeys.info })
      void queryClient.invalidateQueries({ queryKey: queryKeys.cliStatus })
      void queryClient.invalidateQueries({ queryKey: queryKeys.heapLimit })
      // 档案/核心切换后重启：当前档案的插件列表、核心来源状态一并刷新
      void queryClient.invalidateQueries({ queryKey: queryKeys.plugins })
      void queryClient.invalidateQueries({ queryKey: queryKeys.profiles })
      void queryClient.invalidateQueries({ queryKey: queryKeys.cores })
      return true
    },

    /** 拉起服务并等待健康检查通过，通过后才允许挂载 webview */
    async launchAndWait(token?: number) {
      const launchToken = token ?? ++bootToken
      if (launchToken !== bootToken)
        return
      if (token === undefined)
        this.resetFrontendPreload()
      this.frontendBootHtml = null
      this.status = 'ready'
      this.installer = initialInstaller
      this.errorMsg = ''
      this.errorLogs = []
      this.pluginConflictHint = ''
      this.inotifyLimitHint = ''
      this.patchLayerHint = ''
      this.heapOomHint = ''
      recovery.reset()
      this.serviceHealthy = false
      this.webviewLoaded = false
      this.webviewError = false
      this.webviewAliveKey = null
      this.startupPhase = 'process-boot'
      this.startupReason = i18next.t('status.loading_process')
      try {
        const attempt = ++launchAttempt
        this.launching = true
        try {
          await invoke('launch_harness')
        }
        finally {
          if (attempt === launchAttempt)
            this.launching = false
        }
        if (launchToken !== bootToken)
          return
        this.serviceRunning = true
        this.startupPhase = 'process-boot'
        this.startupReason = i18next.t('status.loading_process')
        // 后端遇到端口占用时会自动递增并持久化端口，启动后重新读取真实地址。
        const runtimeInfo = await invoke<{ service_url: string }>('get_runtime_info')
        if (launchToken !== bootToken)
          return
        this.serviceUrl = runtimeInfo.service_url
        this.webviewSrc = generateTimestampedUrl(runtimeInfo.service_url)

        const result = await pollHarnessReadiness(
          STARTUP_ABSOLUTE_TIMEOUT,
          () => launchToken === bootToken,
          (probe) => {
            if (probe.phase) {
              this.startupPhase = probe.phase
            }
            this.startupReason = probe.reason ?? ''
          },
        )
        if (launchToken !== bootToken) {
          return
        }
        if (!result.healthy) {
          const phase = result.phase ?? this.startupPhase
          const reason = result.reason ?? (this.startupReason || i18next.t('errors.no_readiness_reason'))
          if (result.notOwned) {
            this.serviceRunning = false
            throw startupError(phase, reason, 'exited')
          }
          if (result.timeout) {
            throw startupError(phase, reason, result.timeout)
          }
          throw startupError(phase, reason, 'failed')
        }
        // 服务已就绪后再取一次真实地址：`launch_harness` 可能因后端已在并发拉起
        // （auto_start）而提前返回，此刻端口若尚未落库，上面读到的 service_url 会是
        // 旧端口；健康检查通过意味着服务已在最终端口就绪，此时读取必然准确。
        // 避免 webview 挂载到一个无人监听的地址（表现为首次加载失败、刷新后恢复）。
        const readinessToken = launchToken
        readinessCommitToken = readinessToken
        try {
          return await this.completeReadiness(readinessToken, result)
        }
        finally {
          if (readinessCommitToken === readinessToken)
            readinessCommitToken = null
        }
      }
      catch (err) {
        await this.failStartup(err, launchToken)
      }
    },

    /** 启动流程：检测环境/安装依赖 → 拉起服务 → 已安装时后台检查更新 */
    async boot() {
      const token = ++bootToken
      this.resetFrontendPreload()
      if (policyApprovalKey !== undefined) {
        toast.close(policyApprovalKey)
        policyApprovalKey = undefined
      }
      webviewReloadGate.reset()
      if (webviewRefreshTimer !== undefined) {
        clearTimeout(webviewRefreshTimer)
        webviewRefreshTimer = undefined
      }
      // 回到加载态：已安装时不再显示检测/启动界面，直接进入页面加载状态
      this.serviceHealthy = false
      this.webviewLoaded = false
      this.webviewError = false
      this.webviewAliveKey = null
      // 重新启动/进入启动流程时先退出上一轮的错误与修复态（重启可能由插件修复、
      // 配置切换触发），避免旧的「启动失败 / Preview」等信息在启动期间闪现。
      // 注意：保留 attempts 计数，连续失败仍能命中「频繁失败」提示。
      this.errorMsg = ''
      this.errorLogs = []
      this.pluginConflictHint = ''
      this.inotifyLimitHint = ''
      this.patchLayerHint = ''
      this.heapOomHint = ''
      this.startupDiagnostics = null
      this.startupRecoveryError = ''
      this.launching = false
      recovery.clear()
      this.status = 'ready'
      let unlistenInstall: UnlistenFn | null = null
      let policyApproval: { versions: PolicyBlockedVersion[], profile: string } | undefined

      try {
        // 不应阻断启动流程，因此容错跳过。
        try {
          unlistenInstall = await this.listenInstallProgress()
        }
        catch (err) {
          console.error('[Harness] failed to listen install-progress:', err)
        }
        if (token !== bootToken)
          return
        const runtimeInfo = await invoke<{ service_url: string }>('get_runtime_info')
        if (token !== bootToken)
          return
        this.serviceUrl = runtimeInfo.service_url
        this.webviewSrc = generateTimestampedUrl(runtimeInfo.service_url)

        // 已安装过则跳过安装界面，避免每次启动都闪现"正在安装依赖..."
        // 设置由 setting store 持有（与 Rust 共享同一份 .store.dat）。必须先等水合
        // 完成再读，否则会把默认值当成真实安装状态：多跑一次安装，还漏掉更新检查。
        await setting.refresh()
        if (token !== bootToken)
          return
        // 取快照：后面的 `install_dependencies` 会把 installed 置位并广播，
        // 而本次 boot 的判断应当基于「启动开始时是否已安装」
        const config = { ...setting.$state }

        // 每次启动都做纯本地运行时检查：旧版本升级后 installed 仍为 true，但新版
        // 可能新增依赖（如 Windows 空白环境需要的 MinGit），必须进入幂等自愈。
        // 已全部就绪时不调用安装命令，因此不会联网，也不会闪现安装界面。
        const ready = await invoke<boolean>('runtime_ready')
        if (token !== bootToken)
          return
        const pkgRepairPending = ready && config.installed && config.core_asar === false
          ? await invoke<boolean>('pkg_directory_repair_pending')
          : false
        if (token !== bootToken)
          return
        if (!ready || !config.installed || pkgRepairPending) {
          if (!ready || pkgRepairPending) {
            this.status = 'installing'
            this.installer = { ...initialInstaller, title: i18next.t('status.installing') }
          }
          await invoke('install_dependencies')
          if (token !== bootToken)
            return
        }

        // 内置插件自愈是独立、显式且有界的启动阶段。后端 heartbeat 只延长无活动
        // deadline，绝对上限不会延长；旧启动 token 失效时立即停止采纳结果。
        this.startupPhase = 'plugin-install'
        this.startupReason = i18next.t('status.loading_internal')
        pluginActivitySequence++
        pluginActivityReason = i18next.t('status.internal_waiting')
        const installProfile = (await invoke<Profile[]>('get_profiles')).find(item => item.active)?.id
        if (token !== bootToken)
          return
        try {
          const result = await waitForActivityTask({
            task: invoke('ensure_internal_plugins'),
            getActivity: () => ({
              sequence: pluginActivitySequence,
              reason: pluginActivityReason,
            }),
            inactivityTimeoutMs: PLUGIN_INACTIVITY_TIMEOUT,
            absoluteTimeoutMs: PLUGIN_ABSOLUTE_TIMEOUT,
            intervalMs: PLUGIN_ACTIVITY_CHECK_INTERVAL,
            shouldContinue: () => token === bootToken,
          })
          if (result.cancelled) {
            return
          }
          if (result.timeout) {
            try {
              await invoke('cancel_internal_plugins')
            }
            catch (cancelError) {
              console.error('[Harness] failed to cancel timed-out internal plugin install:', cancelError)
              throw startupError('plugin-install', String(cancelError), 'failed')
            }
            console.warn('[Harness] internal plugin install timed out; continuing startup:', result.reason)
          }
        }
        catch (err) {
          if (err instanceof Error && (err as StartupError).phase) {
            throw err
          }
          if (token !== bootToken)
            return
          const message = err instanceof Error ? err.message : String(err)
          if (VERSION_FAILURE.test(message))
            throw err
          if ([
            'PNPM_PROBE_TREE_CLEANUP_FAILED:',
            'PNPM_PROBE_CLEANUP_',
            'PLUGIN_PROCESS_',
            'PREINSTALL_WAIT:',
            'INTERNAL_PLUGIN_PROCESS_REAP_TIMEOUT:',
            'INTERNAL_PLUGIN_ENSURE_DROPPED:',
          ].some(prefix => message.startsWith(prefix))) {
            throw startupError('plugin-install', message, 'failed')
          }
          const policyMessage = message.replace(/^INTERNAL_PLUGIN_INSTALL_FAILED: /, '')
          if (policyMessage.startsWith('PLUGIN_POLICY_BLOCKED:')) {
            const refusal = !policyMessage.includes('\n') ? parseBlockedRefusal(policyMessage) : null
            if (refusal?.kind !== 'policy' || !Array.isArray(refusal.versions)
              || !refusal.versions.every(item => item && typeof item.name === 'string' && item.name.trim() !== ''
                && typeof item.version === 'string' && semver.valid(item.version))) {
              throw startupError('plugin-install', message, 'failed')
            }
            const profiles = await invoke<Profile[]>('get_profiles')
            const profile = profiles.find(item => item.active)?.id
            if (!installProfile || profile !== installProfile)
              throw startupError('plugin-install', message, 'failed')
            policyApproval = { versions: refusal.versions, profile }
          }
          else {
            console.warn('[Harness] internal plugin install failed; continuing startup:', err)
          }
        }
        // 预装插件引导：首次安装、老版本升级（无指纹基线）或清单 plugins 节
        // 内容变更（社区新增推荐插件）时重新进入预设流程，装完/跳过后才拉起服务。
        // 清单随安装包发布、每次安装被强制覆盖，旧内容不可比对，
        // 由 Rust 侧记录内容指纹到 app-data（.store.dat），启动时比对是否有变更。
        if (await invoke<boolean>('get_preinstall_pending')) {
          this.status = 'preinstall'
          preinstall.isFirstTime = true
          await preinstall.load()
          return
        }

        const launched = await this.launchAndWait(token)
        if (!launched || token !== bootToken)
          return
        // 已安装时后台静默检查新版，发现后提示用户
        if (config.installed) {
          void harnessUpdater.checkForUpdate()
        }
      }
      catch (err) {
        if (token !== bootToken)
          return
        console.error('[Harness] startup failed:', err)
        await this.failStartup(err, token)
      }
      finally {
        unlistenInstall?.()
        if (policyApproval && token === bootToken) {
          const { versions, profile } = policyApproval
          let granting = false
          const key = toast(i18next.t('plugins.blocked_policy_title', { name: versions.map(item => item.name).join('、') }), {
            variant: 'warning',
            timeout: 0,
            sticky: true,
            description: i18next.t('plugins.blocked_policy_desc', { blocked: versions.map(item => `${item.name}@${item.version}`).join('、') }),
            actionProps: {
              children: i18next.t('buttons.authorize'),
              onPress: async () => {
                if (granting || token !== bootToken || this.busyAction || preinstall.installing)
                  return
                granting = true
                try {
                  const profiles = await invoke<Profile[]>('get_profiles')
                  if (token !== bootToken || profiles.find(item => item.active)?.id !== profile) {
                    toast.close(key)
                    return
                  }
                  if (!await preinstall.allowPolicyVersions(versions, profile)) {
                    toast(i18next.t('plugins.authorize_failed'), { variant: 'danger', description: preinstall.error })
                    return
                  }
                  toast.close(key)
                  if (token === bootToken)
                    await this.restart()
                }
                catch (error) {
                  toast(i18next.t('plugins.authorize_failed'), { variant: 'danger', description: String(error) })
                }
                finally {
                  granting = false
                }
              },
            },
          })
          policyApprovalKey = key
        }
      }
    },

    /** 进入安装态（手动更新前复用，标题区分"安装/更新"） */
    prepareInstall(title: string) {
      this.status = 'installing'
      this.installer = { ...initialInstaller, title }
    },

    async failStartup(err: unknown, token: number) {
      const current = () => token === bootToken
      if (!current())
        return
      const message = err instanceof Error ? (err as StartupError).lastReason || err.message : String(err)
      if (VERSION_FAILURE.test(message)) {
        await recovery.reviewStartupRecovery([message], current)
        if (current())
          this.fail(pluginVersionFailure(message))
        return
      }
      const error = await attachStartupDiagnostics(err, message.includes('HARNESS_NOT_OWNED') || message.includes('Harness exited early'))
      if (!current())
        return
      const lines = [...message.split('\n'), ...(error.logLines ?? error.logs ?? [])]
      await recovery.reviewStartupRecovery(lines, current)
      if (current())
        await this.refreshStartupDiagnostics()
      if (current())
        this.fail(error.message, error.logs, error.pluginConflictHint, error.inotifyLimitHint, this.serviceRunning, error.patchLayerHint, error.heapOomHint)
    },

    async refreshStartupDiagnostics() {
      const token = bootToken
      try {
        const diagnostics = await invoke<StartupDiagnostics>('get_startup_diagnostics')
        if (token === bootToken)
          this.startupDiagnostics = diagnostics
      }
      catch (err) {
        console.error('[Harness] failed to read startup diagnostics:', err)
        if (token === bootToken)
          this.startupDiagnostics = null
      }
    },

    async recoverWithFallbackCore() {
      if (this.busyAction)
        return
      const fallback = this.startupDiagnostics?.fallbackCore
      if (!fallback)
        return
      this.busyAction = 'start'
      this.startupRecoveryError = ''
      try {
        await invoke('set_active_core', { id: fallback.id })
      }
      catch (err) {
        this.startupRecoveryError = err instanceof Error ? err.message : String(err)
        this.busyAction = null
        return
      }
      try {
        await this.boot()
      }
      finally {
        this.busyAction = null
      }
    },

    /** 进入错误态（供本模块与 harness-updater 模块共用） */
    fail(message: string, logs?: string[], pluginConflictHint?: string, inotifyLimitHint?: string, keepServiceRunning = false, patchLayerHint?: string, heapOomHint?: string) {
      // 空消息会让错误页只剩一个空白面板，用户与 E2E 都无从判断发生了什么。
      this.errorMsg = (message ?? '').trim() === '' ? 'errors.unknown_startup_failure' : message
      this.errorLogs = logs ?? []
      this.pluginConflictHint = pluginConflictHint ?? ''
      this.inotifyLimitHint = inotifyLimitHint ?? ''
      this.patchLayerHint = patchLayerHint ?? ''
      this.heapOomHint = heapOomHint ?? ''
      this.status = 'error'
      this.serviceRunning = keepServiceRunning
      if (this.startupDiagnostics === null)
        void this.refreshStartupDiagnostics()
      if (restartOperationId !== undefined)
        void this.finishRestartOperation('error')
    },

    async switchProfile(id: string) {
      if (this.busyAction)
        return
      this.busyAction = 'start'
      ++bootToken
      this.resetFrontendPreload()
      const healthy = this.serviceHealthy
      this.serviceHealthy = false
      try {
        await invoke<Profile>('set_active_profile', { id })
      }
      catch (error) {
        this.serviceHealthy = healthy
        this.busyAction = null
        throw error
      }
      try {
        this.serviceRunning = false
        void hooks['config.dialog.hidden'].trigger()
        await this.boot()
      }
      finally {
        this.busyAction = null
      }
    },

    /** 重启服务：先强杀再拉起，最终回到就绪/错误态 */
    restart(): Promise<void> {
      return restartFlight.run(async () => {
        if (this.busyAction)
          return
        this.busyAction = 'restart'
        const previouslyHealthy = this.serviceHealthy
        this.serviceHealthy = false
        try {
          const operation = await invoke<{ id: string }>('begin_harness_restart')
          restartOperationId = operation.id
          this.restartPending = true
        }
        catch (error) {
          this.busyAction = null
          this.serviceHealthy = previouslyHealthy
          toast(i18next.t('messages.harness_restart_failed'), {
            placement: 'bottom end',
            variant: 'danger',
            description: String(error),
          })
          return
        }
        ++bootToken
        this.resetFrontendPreload()
        // 重启旧进程前先撤下旧 webview；这样延迟到达的旧进程退出事件不会被
        // 误当成新一代启动失败。新进程通过 completeReadiness 后再恢复 healthy。
        this.serviceHealthy = false
        this.webviewLoaded = false
        this.webviewError = false
        // 手动重启（含修复界面上的「重启 Harness」）：先退出恢复态，
        // 若重启仍失败，boot 的 catch 会重新定位问题插件并再次弹出。
        recovery.hide()
        const leaving = isHostedServiceDocument()
        try {
          void hooks['config.dialog.hidden'].trigger()
          if (!await invoke<boolean>('prepare_harness_restart', { id: restartOperationId }))
            throw new Error('HARNESS_RESTART_PREPARE_REJECTED')
          if (leaving)
            return
          if (!await invoke<boolean>('resume_harness_restart', { id: restartOperationId }))
            throw new Error('HARNESS_RESTART_RESUME_REJECTED')
          restartPhase = 'loading'
          this.serviceRunning = false
          await this.boot()
        }
        catch (error) {
          this.fail(String(error), undefined, undefined, undefined, this.serviceRunning)
        }
        finally {
          if (!leaving || this.status === 'error')
            this.busyAction = null
        }
      })
    },

    /**
     * 隔离解析不了的补丁层（当前档案层 + home 层）并重启：错误页在补丁层语法
     * 错误时的专用恢复入口，让用户留在自己的档案里恢复，不切档案、不动插件。
     * 补丁文件只改名保存为 `.broken-<时间戳>` 备份，修好语法后改回原名即可恢复。
     */
    async quarantineBrokenPatchLayers() {
      await this.runPatchRepair('quarantine', async () => {
        const report = await invoke<PatchQuarantineReport>('quarantine_broken_patch_layers')
        notifyPatchQuarantine(report)
      })
    },

    /**
     * 移除补丁层里解析不到包的 insert 条目并重启：错误页在「补丁层引用了未安装的
     * 包」时的专用恢复入口（与语法错误的「隔离」入口互斥，见 setup.tsx）。
     *
     * 判定与启动前预检完全一致，只剥离悬空条目——同一条目里的其它 insert、其它
     * 条目与其它配置原样保留，因此不会顺手删掉还能用的插件。改写前先把原文件备份
     * 成 `.bak-<时间戳>`，结果用 toast 告知备份路径。
     */
    async stripUnresolvedPatchEntries() {
      await this.runPatchRepair('strip', async () => {
        const report = await invoke<PatchEntryStripReport>('strip_unresolved_patch_entries')
        notifyPatchEntryStrip(report)
      })
    },

    /**
     * 补丁层修复动作的共用骨架：在第一个 await 之前就占住忙态并推进 bootToken。
     * 修复本身可能耗到秒级，这期间退出处理器的自动恢复若照常判定，就会把用户刚
     * 点下的这次修复覆盖掉（它自己随后也要重启）；推进令牌让在飞的启动链与自动
     * 恢复一次性作废。忙态在交给 restart 之前释放——restart 自己会重新占住它。
     */
    async runPatchRepair(action: PatchRepairAction, repair: () => Promise<void>) {
      if (this.busyAction)
        return
      ++bootToken
      this.resetFrontendPreload()
      this.busyAction = 'repair'
      try {
        await repair()
      }
      catch (err) {
        console.error(PATCH_REPAIR_LOG[action], err)
        const error = await attachStartupDiagnostics(err)
        this.fail(
          error.message,
          error.logs,
          error.pluginConflictHint,
          error.inotifyLimitHint,
          undefined,
          error.patchLayerHint,
        )
        return
      }
      finally {
        this.busyAction = null
      }
      await this.restart()
    },

    /** 停止服务并回到停止态界面 */
    async shutdown() {
      if (this.busyAction)
        return
      this.busyAction = 'shutdown'
      ++bootToken
      this.resetFrontendPreload()
      // 停止服务后应用回到「已停止」态，配置弹窗已无意义，与 restart 一致地关闭它
      void hooks['config.dialog.hidden'].trigger()
      try {
        await invoke('shutdown_harness')
      }
      catch (err) {
        console.error('[Harness] shutdown failed:', err)
      }
      finally {
        this.busyAction = null
      }
      this.serviceRunning = false
      this.status = 'error'
      this.errorMsg = i18next.t('ui.stopped')
      this.errorLogs = []
      this.pluginConflictHint = ''
      this.inotifyLimitHint = ''
      this.patchLayerHint = ''
      this.heapOomHint = ''
      this.startupDiagnostics = null
      this.startupRecoveryError = ''
      this.launching = false
      recovery.reset()
    },

    /** 在系统浏览器中打开服务地址 */
    async openBrowser() {
      if (this.busyAction)
        return
      this.busyAction = 'openBrowser'
      try {
        await invoke('open_in_browser')
      }
      catch (err) {
        console.error('[Harness] open in browser failed:', err)
        toast(i18next.t('messages.open_link_failed'), { variant: 'danger' })
      }
      finally {
        this.busyAction = null
      }
    },

    /**
     * 只刷新承载文档的页面，不碰核心进程。
     *
     * 本窗口文档就是那个页面，没有可重挂的子视图：`webviewKey` 只驱动壳层状态，
     * 推进它不会重新拉取页面，表现为「点了没反应」。这种形态只能整页重载——注入
     * 脚本会在新文档上重新挂起壳层。
     */
    reloadWebview() {
      if (!this.serviceRunning)
        return
      webviewReloadGate.reset()
      if (isHostedDocument()) {
        globalThis.location.reload()
        return
      }
      this.refreshWebview()
    },
  },
})

let webviewWatch: { key: number, loaded: boolean, timer: ReturnType<typeof setTimeout> } | null = null
harness.$subscribe(() => {
  // 主窗口文档即 DSH 时没有原生子视图，`harness-webview-state` 不会回来；看门狗在这种
  // 形态下必然误判，把已经正常显示的页面切成错误页（issue #1426 的反复闪烁）。
  if (isHostedDocument())
    return
  const { status, serviceHealthy, webviewKey, webviewLoaded, webviewError } = harness.$state
  const watching = status === 'ready' && serviceHealthy && !harness.webviewAlive && !webviewError
  const context = {
    status,
    serviceHealthy,
    serviceRunning: harness.serviceRunning,
    webviewKey: harness.webviewKey,
    webviewLoaded,
    webviewAlive: harness.webviewAlive,
    webviewError,
  }
  if (!watching) {
    if (webviewWatch) {
      console.warn('[Harness] webview watchdog cancelled', context)
      clearTimeout(webviewWatch.timer)
      webviewWatch = null
    }
    return
  }
  if (webviewWatch?.key === webviewKey && webviewWatch.loaded === webviewLoaded)
    return
  if (webviewWatch) {
    clearTimeout(webviewWatch.timer)
  }
  const timeoutMs = webviewLoaded ? WEBVIEW_FRAME_GRACE_TIMEOUT : WEBVIEW_LOAD_TIMEOUT
  console.warn('[Harness] webview watchdog armed', { ...context, timeoutMs })
  webviewWatch = {
    key: webviewKey,
    loaded: webviewLoaded,
    timer: setTimeout(() => {
      if (harness.webviewKey !== webviewKey || harness.status !== 'ready' || !harness.serviceHealthy || harness.webviewAlive || harness.webviewError)
        return
      webviewWatch = null
      console.warn('[Harness] webview watchdog expired', {
        status: harness.status,
        serviceHealthy: harness.serviceHealthy,
        serviceRunning: harness.serviceRunning,
        webviewKey: harness.webviewKey,
        webviewLoaded: harness.webviewLoaded,
        webviewAlive: harness.webviewAlive,
        webviewError: harness.webviewError,
        timeoutMs,
      })
      harness.webviewLoaded = false
      harness.webviewError = true
    }, timeoutMs),
  }
})
