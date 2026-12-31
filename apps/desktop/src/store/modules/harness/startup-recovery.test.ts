import type { StartupDiagnostics } from './types'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import i18next from 'i18next'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/plugin-os', () => ({ type: () => 'linux' }))
vi.mock('@/config/client', () => ({ queryClient: { invalidateQueries: vi.fn() } }))
vi.mock('@/config/hooks', () => ({ hooks: { 'config.dialog.hidden': { trigger: vi.fn() } } }))
vi.mock('@/utils/toast', () => ({ toast: Object.assign(vi.fn(() => 'toast'), { close: vi.fn() }) }))
vi.mock('../harness-updater', () => ({ harnessUpdater: { checkForUpdate: vi.fn() } }))
vi.mock('../plugins', () => import('../plugins/utils'))
vi.mock('../preinstall', () => ({ preinstall: { load: vi.fn(), skip: vi.fn() } }))
vi.mock('../recovery', () => ({ recovery: { listen: vi.fn(), clear: vi.fn(), reset: vi.fn(), hide: vi.fn(), reviewStartupRecovery: vi.fn(async () => {}) } }))
vi.mock('../setting', () => ({ setting: { $state: { installed: true, core_asar: true }, refresh: vi.fn() } }))

const localDiagnostics: StartupDiagnostics = {
  activeCore: { id: 'local', source: 'local', version: '0.4.0-rc.1' },
  fallbackCore: { id: 'app', source: 'app', version: '0.4.0-rc.2' },
  lastExit: { pid: 4321, exitCode: 1 },
  serviceLogPath: '/home/demo/.config/dsh/logs/tauri/dsh-web.log',
  desktopLogPath: '/home/demo/.config/dsh/logs/desktop.log',
}

let harness: typeof import('./store').harness
let launchImpl: () => Promise<void>
let probeImpl: () => Promise<string>
let diagnostics: StartupDiagnostics
let setActiveCore: (id: string) => Promise<unknown>

function processExitListener() {
  const call = vi.mocked(listen).mock.calls.find(([event]) => event === 'harness-process-exited')
  expect(call).toBeDefined()
  return call![1] as (event: { payload: { pid: number, exitCode: number | null } }) => void
}

beforeEach(async () => {
  vi.resetModules()
  vi.clearAllMocks()
  vi.spyOn(console, 'warn').mockImplementation(() => {})
  vi.spyOn(console, 'error').mockImplementation(() => {})
  await i18next.init({
    lng: 'en',
    keySeparator: false,
    interpolation: { escapeValue: false },
    resources: { en: { translation: {
      'errors.process_exited_with_code': 'Harness exited unexpectedly (exit code {{code}}).',
      'errors.process_exited_without_code': 'Harness exited unexpectedly.',
      'errors.process_exited_native_crash': 'Harness crashed (exit code {{code}}).',
      'errors.startup_failed': 'Startup failed: {{reason}}',
    } } },
  })
  launchImpl = async () => {}
  probeImpl = async () => 'healthy'
  diagnostics = localDiagnostics
  setActiveCore = async () => undefined
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    switch (command) {
      case 'get_harness_restart': return null
      case 'get_runtime_info': return { service_url: 'http://127.0.0.1:3080' }
      case 'runtime_ready': return true
      case 'pkg_directory_repair_pending': return false
      case 'install_dependencies': return false
      case 'get_profiles': return [{ id: 'tauri', active: true }]
      case 'ensure_internal_plugins': return undefined
      case 'cancel_internal_plugins': return undefined
      case 'get_preinstall_pending': return false
      case 'launch_harness': return launchImpl()
      case 'harness_ownership': return undefined
      case 'proxy_health_check': return probeImpl()
      case 'read_service_logs': return ''
      case 'get_startup_diagnostics': return diagnostics
      case 'set_active_core': {
        const id = (args as { id: string }).id
        return setActiveCore(id)
      }
      default: throw new Error(`Unexpected command: ${command}`)
    }
  })
  ;({ harness } = await import('./store'))
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('accepts an early exit event while launch_harness is still pending and surfaces exit code and diagnostics', async () => {
  let finishLaunch!: () => void
  launchImpl = () => new Promise<void>((resolve) => {
    finishLaunch = resolve
  })
  probeImpl = async () => Promise.reject(new Error('HARNESS_NOT_OWNED'))
  const startup = harness.initialize()
  await vi.waitFor(() => expect(finishLaunch).toBeTypeOf('function'))
  expect(harness.launching).toBe(true)
  expect(harness.status).not.toBe('error')
  processExitListener()({ payload: { pid: 4321, exitCode: 1 } })
  await vi.waitFor(() => expect(harness.status).toBe('error'))
  expect(harness.errorMsg).toBe('Harness exited unexpectedly (exit code 1).')
  expect(harness.serviceHealthy).toBe(false)
  expect(harness.serviceRunning).toBe(false)
  expect(harness.startupDiagnostics).toEqual(localDiagnostics)
  finishLaunch()
  await startup
  expect(harness.status).toBe('error')
})

it('accepts an early exit during the readiness wait instead of staying on the loading screen', async () => {
  let rejectFirstProbe!: (error: Error) => void
  let probeCalls = 0
  probeImpl = () => {
    probeCalls++
    if (probeCalls === 1)
      return new Promise<string>((_, reject) => { rejectFirstProbe = reject })
    return Promise.reject(new Error('HARNESS_NOT_OWNED'))
  }
  const startup = harness.initialize()
  await vi.waitFor(() => expect(rejectFirstProbe).toBeTypeOf('function'))
  expect(harness.serviceRunning).toBe(true)
  expect(harness.serviceHealthy).toBe(false)
  processExitListener()({ payload: { pid: 4321, exitCode: 1 } })
  await vi.waitFor(() => expect(harness.status).toBe('error'))
  expect(harness.errorMsg).toBe('Harness exited unexpectedly (exit code 1).')
  expect(harness.startupDiagnostics).toEqual(localDiagnostics)
  rejectFirstProbe(new Error('HARNESS_NOT_OWNED'))
  await startup
  expect(harness.status).toBe('error')
  expect(harness.serviceHealthy).toBe(false)
})

it('shows pre-spawn launch diagnostics and recovers through the fallback core into a ready Harness', async () => {
  let launches = 0
  const order: string[] = []
  launchImpl = async () => {
    launches++
    order.push(`launch-${launches}`)
    if (launches === 1)
      throw new Error('PROCESS_START_FAILED: fixture')
  }
  setActiveCore = async (id) => {
    order.push(`switch-${id}`)
    diagnostics = { ...localDiagnostics, activeCore: { id, source: 'app', version: '0.4.0-rc.2' }, fallbackCore: null, lastExit: null }
  }
  diagnostics = { ...localDiagnostics, lastExit: null }
  await harness.initialize()
  expect(harness.status).toBe('error')
  expect(harness.errorMsg).toContain('PROCESS_START_FAILED: fixture')
  expect(harness.startupDiagnostics).toEqual(diagnostics)
  await harness.recoverWithFallbackCore()
  expect(order).toEqual(['launch-1', 'switch-app', 'launch-2'])
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
  expect(harness.serviceRunning).toBe(true)
  expect(harness.startupDiagnostics).toBeNull()
  expect(harness.startupRecoveryError).toBe('')
  expect(harness.busyAction).toBeNull()
})

it('keeps the diagnostic error page and exposes the switch failure when fallback recovery cannot switch', async () => {
  let launches = 0
  launchImpl = async () => {
    launches++
    throw new Error('PROCESS_START_FAILED: fixture')
  }
  setActiveCore = async () => {
    throw new Error('CORE_SWITCH_FAILED: fixture')
  }
  await harness.initialize()
  expect(harness.status).toBe('error')
  await harness.recoverWithFallbackCore()
  expect(launches).toBe(1)
  expect(harness.status).toBe('error')
  expect(harness.startupRecoveryError).toBe('CORE_SWITCH_FAILED: fixture')
  expect(harness.busyAction).toBeNull()
  expect(harness.startupDiagnostics).toEqual(localDiagnostics)
})

it('clears stale error diagnostics after a retry succeeds', async () => {
  let launches = 0
  launchImpl = async () => {
    launches++
    if (launches === 1)
      throw new Error('PROCESS_START_FAILED: transient')
  }
  await harness.initialize()
  expect(harness.status).toBe('error')
  expect(harness.startupDiagnostics).toEqual(localDiagnostics)
  await harness.boot()
  expect(harness.status).toBe('ready')
  expect(harness.serviceHealthy).toBe(true)
  expect(harness.startupDiagnostics).toBeNull()
  expect(harness.startupRecoveryError).toBe('')
})

it('loads startup diagnostics for synchronous error page entry such as document hosting failure', async () => {
  harness.fail('HARNESS_DOCUMENT_AUTH_FAILED: fixture')
  expect(harness.status).toBe('error')
  await vi.waitFor(() => expect(harness.startupDiagnostics).toEqual(localDiagnostics))
})

it('keeps the newer launch active when an earlier launch resolves and surfaces an early exit during it', async () => {
  let finishFirst!: () => void
  let finishSecond!: () => void
  let launches = 0
  launchImpl = () => {
    launches++
    if (launches === 1) {
      return new Promise<void>((resolve) => {
        finishFirst = resolve
      })
    }
    return new Promise<void>((resolve) => {
      finishSecond = resolve
    })
  }
  probeImpl = async () => Promise.reject(new Error('HARNESS_NOT_OWNED'))
  const first = harness.initialize()
  await vi.waitFor(() => expect(finishFirst).toBeTypeOf('function'))
  expect(harness.launching).toBe(true)
  const second = harness.boot()
  await vi.waitFor(() => expect(finishSecond).toBeTypeOf('function'))
  expect(harness.launching).toBe(true)
  finishFirst()
  await Promise.resolve()
  await Promise.resolve()
  expect(harness.launching).toBe(true)
  processExitListener()({ payload: { pid: 9001, exitCode: 1 } })
  await vi.waitFor(() => expect(harness.status).toBe('error'))
  expect(harness.errorMsg).toBe('Harness exited unexpectedly (exit code 1).')
  expect(harness.startupDiagnostics).toEqual(localDiagnostics)
  finishSecond()
  await Promise.all([first, second])
  expect(harness.launching).toBe(false)
  expect(harness.status).toBe('error')
})
