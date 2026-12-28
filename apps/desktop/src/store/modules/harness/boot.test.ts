import { invoke } from '@tauri-apps/api/core'
import i18next from 'i18next'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { toast } from '@/utils/toast'
import { harnessUpdater } from '../harness-updater'
import { preinstall } from '../preinstall'
import { recovery } from '../recovery'
import { setting } from '../setting'
import { PLUGIN_INACTIVITY_TIMEOUT } from './constants'
import { harness } from './store'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@tauri-apps/plugin-os', () => ({ type: () => 'windows' }))
vi.mock('@/config/client', () => ({ queryClient: { invalidateQueries: vi.fn() } }))
vi.mock('@/config/hooks', () => ({ hooks: {} }))
vi.mock('@/utils/toast', () => ({ toast: Object.assign(vi.fn(() => 'approval'), { close: vi.fn() }) }))
vi.mock('../harness-updater', () => ({ harnessUpdater: { checkForUpdate: vi.fn() } }))
vi.mock('../plugins', () => import('../plugins/utils'))
vi.mock('../recovery', () => ({ recovery: { clear: vi.fn(), reset: vi.fn(), reviewStartupRecovery: vi.fn() } }))
vi.mock('../setting', () => ({ setting: { $state: { installed: true, core_asar: true }, refresh: vi.fn() } }))

it.each([3221225477, -1073741819, 1])('handles runtime exit %s without blaming stale plugin failures for native crashes', async (exitCode) => {
  Object.assign(harness, { serviceHealthy: true, serviceRunning: true, busyAction: null })
  const log = 'Error: failed to load plugin dsh-tauri'
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'proxy_health_check')
      throw new Error('HARNESS_NOT_OWNED')
    if (command === 'read_service_logs')
      return log
    throw new Error(`Unexpected command: ${command}`)
  })
  await harness.handleProcessExit({ pid: 44856, exitCode })
  expect(harness.status).toBe('error')
  expect(harness.serviceHealthy).toBe(false)
  if (exitCode === 1) {
    expect(recovery.reviewStartupRecovery).toHaveBeenCalledWith([log], expect.any(Function))
  }
  else {
    expect(recovery.clear).toHaveBeenCalled()
    expect(recovery.reviewStartupRecovery).not.toHaveBeenCalled()
    expect(harness.errorMsg).toContain('errors.process_exited_native_crash')
  }
})

let ensure: () => Promise<void>
let cancel: () => Promise<void>
let launch: () => Promise<void>
let runtimeReady = true
let pkgRepairPending = false
let installDependencies: () => Promise<boolean>

beforeEach(async () => {
  vi.useFakeTimers()
  vi.clearAllMocks()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  vi.spyOn(console, 'error').mockImplementation(() => {})
  await i18next.init({
    lng: 'en',
    keySeparator: false,
    interpolation: { escapeValue: false },
    resources: { en: { translation: {
      'errors.startup_failed': 'Startup failed: {{reason}}',
      'plugins.blocked_incompatible_title': '{{name}} is incompatible with the current core',
    } } },
  })
  ensure = async () => {}
  cancel = async () => {}
  launch = async () => {}
  runtimeReady = true
  pkgRepairPending = false
  installDependencies = async () => false
  setting.$state.installed = true
  setting.$state.core_asar = true
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case 'get_runtime_info': return { service_url: 'http://127.0.0.1:3080' }
      case 'runtime_ready': return runtimeReady
      case 'pkg_directory_repair_pending': return pkgRepairPending
      case 'install_dependencies': return installDependencies()
      case 'get_profiles': return [{ id: 'tauri', active: true }]
      case 'ensure_internal_plugins': return ensure()
      case 'cancel_internal_plugins': return cancel()
      case 'get_preinstall_pending': return false
      case 'launch_harness': return launch()
      case 'skip_preinstall_plugins':
      case 'harness_ownership': return
      case 'proxy_health_check': return 'healthy'
      case 'read_service_logs': return ''
      default: throw new Error(`Unexpected command: ${command}`)
    }
  })
  Object.assign(harness, { serviceRunning: false, serviceHealthy: false, busyAction: null })
})

afterEach(async () => {
  harness.serviceHealthy = false
  await vi.advanceTimersByTimeAsync(0)
  vi.clearAllTimers()
  vi.useRealTimers()
  vi.restoreAllMocks()
})

it.each([
  'INTERNAL_PLUGIN_SOURCE_MISSING: dsh-tauri host entry missing',
  'INTERNAL_PLUGIN_INSTALL_FAILED: pnpm add failed',
  'INTERNAL_PLUGIN_INSTALL_FAILED: pnpm output mentions PLUGIN_VERSION_INCOMPATIBLE: []',
  'PNPM_INSTALL_FAILED: exit code 1',
  'PNPM_PROBE_LOCK_TIMEOUT: install lock busy',
  'INTERNAL_PLUGIN_INSTALL_TIMEOUT: process tree recycled',
  'INTERNAL_PLUGIN_INSTALL_CANCELLED: process tree recycled',
])('launches Harness despite the ordinary plugin failure %s', async (message) => {
  ensure = () => Promise.reject(message)
  await harness.boot()
  expect(invoke).toHaveBeenCalledWith('launch_harness')
  expect(harness.serviceHealthy).toBe(true)
  expect(harness.status).toBe('ready')
})

it('enters the install flow for a legacy Linux directory core only when pkg repair is available', async () => {
  setting.$state.core_asar = false
  pkgRepairPending = true
  installDependencies = vi.fn(async () => false)
  await harness.boot()
  expect(invoke).toHaveBeenCalledWith('pkg_directory_repair_pending')
  expect(invoke).toHaveBeenCalledWith('install_dependencies')
  expect(installDependencies).toHaveBeenCalledTimes(1)
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('boots a legacy Linux directory core without installing when no pkg repair is available', async () => {
  setting.$state.core_asar = false
  pkgRepairPending = false
  installDependencies = vi.fn(async () => false)
  await harness.boot()
  expect(invoke).toHaveBeenCalledWith('pkg_directory_repair_pending')
  expect(invoke).not.toHaveBeenCalledWith('install_dependencies')
  expect(installDependencies).not.toHaveBeenCalled()
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('still installs missing runtime dependencies without probing pkg repair', async () => {
  setting.$state.core_asar = false
  runtimeReady = false
  pkgRepairPending = false
  installDependencies = vi.fn(async () => false)
  await harness.boot()
  expect(invoke).not.toHaveBeenCalledWith('pkg_directory_repair_pending')
  expect(invoke).toHaveBeenCalledWith('install_dependencies')
  expect(installDependencies).toHaveBeenCalledTimes(1)
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('ignores a stale boot that resumes after runtime_ready was superseded', async () => {
  setting.$state.core_asar = false
  const base = vi.mocked(invoke).getMockImplementation()!
  let calls = 0
  let resolveSlow!: (value: boolean) => void
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'runtime_ready' && calls++ === 0)
      return await new Promise<boolean>((resolve) => { resolveSlow = resolve })
    return base(command, args)
  })
  const slow = harness.boot()
  await vi.advanceTimersByTimeAsync(0)
  expect(typeof resolveSlow).toBe('function')
  await harness.boot()
  expect(harness.serviceHealthy).toBe(true)
  resolveSlow(false)
  await slow
  expect(invoke).not.toHaveBeenCalledWith('install_dependencies')
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('ignores a stale boot that resumes after pkg_directory_repair_pending was superseded', async () => {
  setting.$state.core_asar = false
  const base = vi.mocked(invoke).getMockImplementation()!
  let calls = 0
  let resolveSlow!: (value: boolean) => void
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'pkg_directory_repair_pending' && calls++ === 0)
      return await new Promise<boolean>((resolve) => { resolveSlow = resolve })
    return base(command, args)
  })
  const slow = harness.boot()
  await vi.advanceTimersByTimeAsync(0)
  expect(typeof resolveSlow).toBe('function')
  await harness.boot()
  expect(harness.serviceHealthy).toBe(true)
  resolveSlow(true)
  await slow
  expect(invoke).not.toHaveBeenCalledWith('install_dependencies')
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('ignores a stale boot that resumes after install_dependencies was superseded', async () => {
  runtimeReady = false
  const base = vi.mocked(invoke).getMockImplementation()!
  let installCalls = 0
  let resolveSlow!: () => void
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'install_dependencies' && installCalls++ === 0)
      return await new Promise<boolean>((resolve) => { resolveSlow = () => resolve(false) })
    return base(command, args)
  })
  const slow = harness.boot()
  await vi.advanceTimersByTimeAsync(0)
  expect(typeof resolveSlow).toBe('function')
  runtimeReady = true
  await harness.boot()
  expect(harness.serviceHealthy).toBe(true)
  const settledPhase = harness.startupPhase
  expect(settledPhase).toBe('client-modules')
  const profileCalls = vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_profiles').length
  resolveSlow()
  await slow
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'get_profiles')).toHaveLength(profileCalls)
  expect(harness.startupPhase).toBe(settledPhase)
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('ignores a stale boot that resumes after get_profiles was superseded', async () => {
  const base = vi.mocked(invoke).getMockImplementation()!
  let profileCalls = 0
  let resolveSlow!: (value: unknown) => void
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'get_profiles' && profileCalls++ === 0)
      return await new Promise<unknown>((resolve) => { resolveSlow = resolve })
    return base(command, args)
  })
  const slow = harness.boot()
  await vi.advanceTimersByTimeAsync(0)
  expect(typeof resolveSlow).toBe('function')
  await harness.boot()
  expect(harness.serviceHealthy).toBe(true)
  const settledPhase = harness.startupPhase
  expect(settledPhase).toBe('client-modules')
  const ensureCalls = vi.mocked(invoke).mock.calls.filter(([command]) => command === 'ensure_internal_plugins').length
  resolveSlow([{ id: 'tauri', active: true }])
  await slow
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'ensure_internal_plugins')).toHaveLength(ensureCalls)
  expect(harness.startupPhase).toBe(settledPhase)
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it.each([
  'PNPM_PROBE_TREE_CLEANUP_FAILED: process tree exit unconfirmed',
  'PNPM_PROBE_CLEANUP_TIMEOUT: cleanup did not finish',
  'PLUGIN_PROCESS_COORDINATOR_DROPPED: cleanup unconfirmed',
  'PREINSTALL_WAIT: wait task failed',
  'INTERNAL_PLUGIN_PROCESS_REAP_TIMEOUT: owner active',
  'INTERNAL_PLUGIN_ENSURE_DROPPED: coordinator ended',
])('blocks Harness while cleanup is unconfirmed: %s', async (message) => {
  ensure = () => Promise.reject(message)
  await harness.boot()
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
  expect(harness.status).toBe('error')
  expect(harness.errorMsg).toContain(message)
})

it('launches Harness after a timed-out plugin task confirms cancellation', async () => {
  ensure = () => new Promise(() => {})
  let confirm!: () => void
  cancel = () => new Promise<void>((resolve) => {
    confirm = resolve
  })
  const boot = harness.boot()
  await vi.advanceTimersByTimeAsync(PLUGIN_INACTIVITY_TIMEOUT)
  expect(invoke).toHaveBeenCalledWith('cancel_internal_plugins')
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
  confirm()
  await boot
  expect(invoke).toHaveBeenCalledWith('launch_harness')
  expect(harness.serviceHealthy).toBe(true)
})

it('blocks Harness when cancellation cannot confirm process cleanup', async () => {
  ensure = () => new Promise(() => {})
  cancel = () => Promise.reject(new Error('PLUGIN_PROCESS_CLEANUP_FAILED: owner active'))
  const boot = harness.boot()
  await vi.advanceTimersByTimeAsync(PLUGIN_INACTIVITY_TIMEOUT)
  await boot
  expect(invoke).toHaveBeenCalledWith('cancel_internal_plugins')
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
  expect(harness.status).toBe('error')
  expect(harness.errorMsg).toContain('PLUGIN_PROCESS_CLEANUP_FAILED: owner active')
})

const refusal = 'PLUGIN_VERSION_INCOMPATIBLE: [{"name":"dsh-tauri","version":"1.2.3","runtime_version":"0.2.0"}]'

it.each(['', 'INTERNAL_PLUGIN_INSTALL_FAILED: ', 'INTERNAL_PLUGIN_INSTALL_FAILED: INTERNAL_PLUGIN_INSTALL_FAILED: '])('stops startup on a plugin version mismatch with wrapper "%s"', async (wrapper) => {
  ensure = () => Promise.reject(new Error(wrapper + refusal))
  await harness.boot()
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
  expect(harness.status).toBe('error')
  expect(harness.errorMsg).toContain('dsh-tauri@1.2.3 is incompatible with the current core')
  expect(harness.errorMsg).toContain('0.2.0')
  expect(recovery.reviewStartupRecovery).toHaveBeenCalledWith([wrapper + refusal], expect.any(Function))
  expect(invoke).not.toHaveBeenCalledWith('read_service_logs', expect.anything())
  expect(toast).not.toHaveBeenCalled()
})

it.each(['boot', 'skip'])('stops on a launch refusal during %s instead of leaving the shell loading', async (step) => {
  launch = () => Promise.reject(new Error(`INTERNAL_PLUGIN_INSTALL_FAILED: ${refusal}`))
  if (step === 'skip') {
    harness.status = 'preinstall'
    await preinstall.skip()
  }
  else {
    await harness.boot()
  }
  expect(invoke).toHaveBeenCalledWith('launch_harness')
  expect(harness.status).toBe('error')
  expect(harness.errorMsg).toContain('dsh-tauri@1.2.3 is incompatible with the current core')
  expect(harness.errorMsg).toContain('0.2.0')
  expect(recovery.reviewStartupRecovery).toHaveBeenCalledWith([`INTERNAL_PLUGIN_INSTALL_FAILED: ${refusal}`], expect.any(Function))
  expect(harnessUpdater.checkForUpdate).not.toHaveBeenCalled()
})

it('reviews the failing launch message after preinstall even without service logs', async () => {
  const failure = 'Failed to load plugins\ndsh-docs: failed'
  launch = () => Promise.reject(new Error(failure))
  harness.status = 'preinstall'
  await preinstall.skip()
  expect(harness.status).toBe('error')
  expect(recovery.reviewStartupRecovery).toHaveBeenCalledWith(failure.split('\n'), expect.any(Function))
  expect(harnessUpdater.checkForUpdate).not.toHaveBeenCalled()
})

it('uses the original plugin failure from a webview recovery probe', async () => {
  harness.serviceRunning = true
  const reason = `HARNESS_NOT_OWNED\n${refusal}`
  vi.mocked(invoke).mockRejectedValueOnce(reason)
  await harness.recoverWebviewBoot()
  expect(recovery.reviewStartupRecovery).toHaveBeenCalledWith(reason.split('\n'), expect.any(Function))
  expect(harness.status).toBe('error')
})

it('discards a delayed plugin diagnosis when a new boot succeeds', async () => {
  ensure = () => Promise.reject(new Error(refusal))
  vi.mocked(recovery.reviewStartupRecovery).mockImplementationOnce(async (_, current) => {
    ensure = async () => {}
    await harness.boot()
    expect(current?.()).toBe(false)
  })
  await harness.boot()
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
})

it('keeps the original diagnosis when the version refusal payload is missing fields', async () => {
  const incomplete = 'PLUGIN_VERSION_INCOMPATIBLE: [{"name":"dsh-test"}]'
  ensure = () => Promise.reject(new Error(incomplete))
  await harness.boot()
  expect(harness.status).toBe('error')
  expect(harness.errorMsg).toContain(incomplete)
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
})

it('keeps the version approval prompt while launching without the blocked plugin', async () => {
  ensure = () => Promise.reject(new Error('INTERNAL_PLUGIN_INSTALL_FAILED: PLUGIN_POLICY_BLOCKED:[{"name":"dsh-tauri","version":"1.2.3"}]'))
  await harness.boot()
  expect(invoke).toHaveBeenCalledWith('launch_harness')
  expect(harness.serviceHealthy).toBe(true)
  expect(toast).toHaveBeenCalledWith('plugins.blocked_policy_title', expect.objectContaining({
    variant: 'warning',
    actionProps: expect.objectContaining({ children: 'buttons.authorize' }),
  }))
})

it('retains failure for a malformed version policy refusal', async () => {
  ensure = () => Promise.reject(new Error('PLUGIN_POLICY_BLOCKED:[{"name":"dsh-tauri","version":"invalid"}]'))
  await harness.boot()
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
  expect(harness.status).toBe('error')
  expect(toast).not.toHaveBeenCalled()
})
