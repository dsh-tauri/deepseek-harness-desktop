// @vitest-environment jsdom
import { invoke } from '@tauri-apps/api/core'
import { act, cleanup, fireEvent, render } from '@testing-library/react'
import i18next from 'i18next'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { useListen } from '@/hooks/use-listen'
import { harness } from '@/store/modules/harness/store'
import { recovery } from '@/store/modules/recovery'
import { Shell } from './shell'

const acceptDiagnostics = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}), emitTo: vi.fn(async () => {}) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))
vi.mock('@tauri-apps/plugin-os', () => ({ type: () => 'windows' }))
vi.mock('@/config/client', () => ({ queryClient: { invalidateQueries: vi.fn() } }))
vi.mock('@/config/hooks', () => ({ hooks: { 'config.dialog.hidden': { trigger: vi.fn() } } }))
vi.mock('@/utils/toast', () => ({ toast: Object.assign(vi.fn(), { close: vi.fn() }) }))
vi.mock('@/store/modules/harness-updater', () => ({ harnessUpdater: { checkForUpdate: vi.fn() } }))
vi.mock('@/store/modules/plugins', () => import('@/store/modules/plugins/utils'))
vi.mock('@/store/modules/preinstall', () => ({ preinstall: {} }))
vi.mock('@/store/modules/setting', async () => {
  const { defineStore } = await import('valtio-define')
  return {
    setting: defineStore({
      state: () => ({ installed: true, appearance: { sidebarOnly: false, blur: true, opacity: 80, palette: 'default', terminal: false, transparency: true }, zoom_factor: 100 }),
      actions: { refresh: vi.fn(), update: vi.fn(), zoom: vi.fn() },
    }),
  }
})
vi.mock('@/store', async () => {
  const { harness } = await import('@/store/modules/harness/store')
  const { recovery } = await import('@/store/modules/recovery')
  const { setting } = await import('@/store/modules/setting')
  return { store: { harness, recovery, setting, pluginDiagnostics: { accept: acceptDiagnostics, request: vi.fn() } } }
})
vi.mock('@/hooks/use-appearance', () => ({ useAppearance: () => '' }))
vi.mock('@/hooks/use-dsh-style', () => ({ useDshStyle: () => [{}, vi.fn()] }))
vi.mock('@/hooks/use-dsh-shortcuts', () => ({ DSH_VIEW_COMMANDS: [], shortcutHint: vi.fn(), useDshShortcuts: () => [{ rows: [] }, vi.fn()] }))
vi.mock('@/hooks/use-listen', () => ({ useListen: vi.fn() }))
vi.mock('@/hooks/use-native-notifications', () => ({ useNativeNotifications: () => ({ handleAction: vi.fn(), handleClick: vi.fn() }) }))
vi.mock('@/hooks/use-notification-action', () => ({ useNotificationAction: vi.fn() }))
vi.mock('@/hooks/use-notification-clicked', () => ({ useNotificationClicked: vi.fn() }))
const openDialog = vi.hoisted(() => vi.fn(async () => {}))
vi.mock('@overlastic/react', () => ({ useOverlay: () => openDialog }))
vi.mock('@/ui/dialog/config', () => ({ ConfigDialog: () => null }))
vi.mock('./startup/preinstall', () => ({ PreinstallSetup: () => null }))
vi.mock('./navbar/full-sidebar-navbar', () => ({ FullSidebarNavbar: () => null }))
vi.mock('./navbar/navbar', () => ({ Navbar: () => <nav aria-label="Desktop" /> }))
vi.mock('@/components/panel', () => ({ Panel: { Progress: () => null } }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))

beforeEach(() => {
  recovery.reset()
  vi.spyOn(Date, 'now').mockReturnValue(1)
  vi.mocked(invoke).mockReset().mockResolvedValue(undefined)
  vi.stubGlobal('__DSH_HOSTED__', true)
  vi.stubGlobal('__DSH_BOOT__', undefined)
  Object.assign(harness, {
    status: 'ready',
    startupReason: '',
    serviceHealthy: true,
    serviceRunning: true,
    restartPending: false,
    webviewSrc: 'http://127.0.0.1:3081?t=1&dshDesktop=1',
    webviewKey: 0,
    processGeneration: 0,
    webviewLoaded: false,
    webviewAliveKey: null,
    webviewError: false,
    errorMsg: '',
    errorLogs: [],
    pluginConflictHint: '',
    inotifyLimitHint: '',
    patchLayerHint: '',
    heapOomHint: '',
    busyAction: null,
  })
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('opens plugin recovery only for an explicit desktop plugins request', () => {
  vi.mocked(useListen).mockClear()
  render(<Shell />)
  const listener = vi.mocked(useListen).mock.calls.find(([event]) => event === 'dsh://desktop-settings:open')![1]
  for (const payload of [null, { tab: 'unknown' }, { tab: 'plugins' }]) {
    listener({ event: 'dsh://desktop-settings:open', id: 1, payload })
    expect(openDialog).toHaveBeenLastCalledWith({ tab: payload?.tab === 'plugins' ? 'plugins' : undefined })
  }
})

it('forwards hosted runtime diagnostics results to the diagnostics store', () => {
  vi.mocked(useListen).mockClear()
  render(<Shell />)
  const listener = vi.mocked(useListen).mock.calls.find(([event]) => event === 'dsh://plugin-diagnostics:result')![1]
  const payload = { requestId: 'diag-1', ok: true, plugins: [], bundles: [] }
  listener({ event: 'dsh://plugin-diagnostics:result', id: 2, payload })
  expect(acceptDiagnostics).toHaveBeenCalledWith(payload)
})

it('shows a recoverable error when hosting a ready service fails in the bootstrap document', async () => {
  const failure = 'HARNESS_AUTH_UNAVAILABLE: authentication request failed'
  vi.mocked(invoke).mockRejectedValueOnce(failure)
  vi.spyOn(console, 'error').mockImplementation(() => {})
  const view = render(<Shell />)
  await act(async () => {})
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' })
  expect(view.getByTestId('dsh-setup-error').textContent).toContain(failure)
  expect(view.getByRole('button', { name: 'app.retry' }).hasAttribute('disabled')).toBe(false)
  expect(harness.serviceRunning).toBe(true)
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case 'get_runtime_info': return { service_url: 'http://127.0.0.1:3081' }
      case 'runtime_ready': return true
      case 'get_profiles': return [{ id: 'test', active: true }]
      case 'get_preinstall_pending': return false
      case 'proxy_health_check': return 'healthy'
      case 'ensure_internal_plugins':
      case 'launch_harness':
      case 'harness_ownership':
      case 'host_harness_document': return
      default: throw new Error(`Unexpected command: ${command}`)
    }
  })
  await act(async () => {
    fireEvent.click(view.getByRole('button', { name: 'app.retry' }))
  })
  expect(invoke).toHaveBeenCalledWith('proxy_health_check')
  expect(invoke).toHaveBeenCalledWith('harness_ownership')
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === 'host_harness_document')).toEqual([
    ['host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' }],
    ['host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' }],
  ])
  expect(view.queryByTestId('dsh-setup-error')).toBeNull()
})

it.each([true, false])('only offers removal for a version refusal resolved to a profile plugin: %s', async (resolved) => {
  harness.serviceHealthy = false
  harness.serviceRunning = false
  const locale = i18next.createInstance()
  await locale.init({
    lng: 'en',
    keySeparator: false,
    resources: { en: { translation: { 'plugins.blocked_incompatible_title': '{{name}} is incompatible with the current core' } } },
  })
  vi.spyOn(i18next, 't').mockImplementation(locale.t)
  const refusal = 'INTERNAL_PLUGIN_INSTALL_FAILED: PLUGIN_VERSION_INCOMPATIBLE: [{"name":"dsh-test","version":"1.2.3","runtime_version":"0.3.0-rc.1"}]'
  vi.spyOn(console, 'error').mockImplementation(() => {})
  vi.mocked(invoke).mockImplementation(async (command) => {
    switch (command) {
      case 'get_runtime_info': return { service_url: 'http://127.0.0.1:3081' }
      case 'runtime_ready': return true
      case 'get_profiles': return [{ id: 'test', active: true }]
      case 'ensure_internal_plugins': throw new Error(refusal)
      case 'detect_plugin_recovery': return { plugins: resolved ? ['dsh-test'] : [], reason: 'version_incompatible', detail: '', rawError: 'dsh-test@1.2.3 is incompatible with dsh 0.3.0-rc.1' }
      case 'begin_harness_restart': return { id: 'retry' }
      case 'prepare_harness_restart':
      case 'resume_harness_restart':
      case 'finish_harness_restart': return true
      case 'recover_plugin': return
      default: throw new Error(`Unexpected command: ${command}`)
    }
  })
  const view = render(<Shell />)
  await act(() => harness.boot())
  expect(invoke).toHaveBeenCalledWith('detect_plugin_recovery', { logs: [refusal] })
  expect(invoke).not.toHaveBeenCalledWith('recover_plugin', expect.anything())
  expect(view.queryByTestId('dsh-hosted-loading')).toBeNull()
  expect(invoke).not.toHaveBeenCalledWith('launch_harness')
  if (!resolved) {
    expect(view.getByTestId('dsh-setup-error').textContent).toContain('dsh-test@1.2.3')
    expect(view.queryByRole('button', { name: 'recovery.remove_one' })).toBeNull()
    return
  }
  expect(view.queryByTestId('dsh-setup-error')).toBeNull()
  expect(view.getByText('dsh-test')).toBeTruthy()
  expect(view.getByText('recovery.reason.version_incompatible.title')).toBeTruthy()
  expect(view.getByRole('button', { name: 'recovery.upgrade' })).toBeTruthy()
  expect(view.getByRole('button', { name: 'recovery.restart' })).toBeTruthy()
  await act(async () => {
    fireEvent.click(view.getByRole('button', { name: 'recovery.remove_one' }))
  })
  expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'recover_plugin')).toEqual([['recover_plugin', { id: 'dsh-test' }]])
  expect(invoke).toHaveBeenCalledWith('begin_harness_restart')
  expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'ensure_internal_plugins')).toHaveLength(2)
})

it.each(['pending', 'accepted'])('keeps the bootstrap loading until the DSH document exists while navigation is %s', async (navigation) => {
  if (navigation === 'pending')
    vi.mocked(invoke).mockReturnValueOnce(new Promise(() => {}))
  const view = render(<Shell />)
  await act(async () => {})
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' })
  expect(view.queryByTestId('dsh-setup-error')).toBeNull()
  expect(harness.webviewLoaded).toBe(false)
  expect(harness.webviewAlive).toBe(false)
})

it('keeps an actual hosted service document transparent without rehosting its current origin', async () => {
  const frame = document.createElement('div')
  frame.className = 'layout_frame'
  frame.append(document.createElement('section'))
  document.body.append(frame)
  vi.stubGlobal('__DSH_BOOT__', { entries: [] })
  vi.stubGlobal('location', new URL('http://127.0.0.1:3081/'))
  const view = render(<Shell />)
  await act(async () => {})
  expect(invoke).not.toHaveBeenCalled()
  expect(view.getByTestId('dsh-hosted-document').textContent).toBe('')
  expect(view.queryByText('status.loading_plugins')).toBeNull()
  expect(harness.webviewLoaded).toBe(true)
  expect(harness.webviewAlive).toBe(true)
})

it('hosts the new document when the same profile switches to another core url', async () => {
  render(<Shell />)
  await act(async () => {})
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' })
  vi.mocked(invoke).mockClear()
  harness.webviewSrc = 'http://127.0.0.1:3082?t=2&dshDesktop=1'
  await act(async () => {})
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3082?t=2&dshDesktop=1' })
})

it('rehosts a same-origin document after the kernel process was replaced', async () => {
  vi.stubGlobal('__DSH_BOOT__', { entries: [] })
  vi.stubGlobal('location', new URL('http://127.0.0.1:3081/'))
  harness.processGeneration = 1
  render(<Shell />)
  await act(async () => {})
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' })
})

it('reloads an actual same-origin document only for a pending native restart', async () => {
  vi.stubGlobal('__DSH_BOOT__', { entries: [] })
  vi.stubGlobal('location', new URL('http://127.0.0.1:3081/?t=old'))
  harness.restartPending = true
  render(<Shell />)
  await act(async () => {})
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' })
})

it('reloads the hosted document itself on F5 without touching the core service', async () => {
  const reload = vi.fn()
  vi.stubGlobal('__DSH_BOOT__', { entries: [] })
  vi.stubGlobal('location', Object.assign(new URL('http://127.0.0.1:3081/'), { reload }))
  render(<Shell />)
  await act(async () => {})
  vi.mocked(invoke).mockClear()

  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F5', cancelable: true }))

  expect(reload).toHaveBeenCalledOnce()
  expect(harness.webviewKey).toBe(0)
  expect(invoke).not.toHaveBeenCalled()
})

it('does not repeat accepted hosted navigation when service health fluctuates', async () => {
  render(<Shell />)
  await act(async () => {})
  await act(async () => {
    harness.serviceHealthy = false
  })
  await act(async () => {
    harness.serviceHealthy = true
  })
  expect(invoke).toHaveBeenCalledExactlyOnceWith('host_harness_document', { url: 'http://127.0.0.1:3081?t=1&dshDesktop=1' })
})

it('keeps service metadata covered until a visible populated DSH frame mounts', async () => {
  vi.stubGlobal('__DSH_BOOT__', { entries: [] })
  vi.stubGlobal('location', new URL('http://127.0.0.1:3081/'))
  const view = render(<Shell />)
  await act(async () => {})
  expect(view.getByText('status.loading_plugins')).toBeTruthy()
  expect(harness.webviewLoaded).toBe(false)
  expect(harness.webviewAlive).toBe(false)
  const frame = document.createElement('div')
  frame.className = 'layout_frame'
  await act(async () => {
    document.body.append(frame)
  })
  expect(view.getByText('status.loading_plugins')).toBeTruthy()
  await act(async () => {
    frame.style.visibility = 'hidden'
    frame.append(document.createElement('section'))
  })
  expect(view.getByText('status.loading_plugins')).toBeTruthy()
  await act(async () => {
    frame.style.visibility = 'visible'
  })
  expect(view.queryByText('status.loading_plugins')).toBeNull()
  expect(harness.webviewLoaded).toBe(true)
  expect(harness.webviewAlive).toBe(true)
  await act(async () => {
    harness.serviceHealthy = false
  })
  expect(view.getByText('status.loading_plugins')).toBeTruthy()
  await act(async () => {
    harness.serviceHealthy = true
    harness.restartPending = true
  })
  expect(view.getByText('status.loading_plugins')).toBeTruthy()
  await act(async () => {
    harness.restartPending = false
  })
  expect(view.queryByText('status.loading_plugins')).toBeNull()
})
it('falls to the plugin error page when the hosted document shows the boot failure card', async () => {
  vi.stubGlobal('__DSH_BOOT__', { entries: [] })
  vi.stubGlobal('location', new URL('http://127.0.0.1:3081/'))
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'read_service_logs')
      return ''
    if (command === 'detect_plugin_recovery')
      return { plugins: ['dsh-office-kit'], reason: 'load_failed', detail: '', rawError: 'dsh-office-kit: failed' }
    return undefined
  })
  const view = render(<Shell />)
  await act(async () => {})
  const boot = document.createElement('div')
  boot.setAttribute('data-dsh-boot', '')
  const card = document.createElement('div')
  for (const line of ['HARNESS', 'Failed to load plugins', 'dsh-office-kit', 'web boot: 1 entry did not activate', 'dsh-office-kit: failed']) {
    const leaf = document.createElement('div')
    leaf.textContent = line
    card.append(leaf)
  }
  boot.append(card)
  await act(async () => {
    document.body.append(boot)
  })
  await act(async () => {})
  expect(harness.status).toBe('error')
  expect(view.queryByTestId('dsh-setup-error')).toBeNull()
  expect(view.getByText('dsh-office-kit', { selector: 'code' })).toBeTruthy()
  expect(view.getByRole('button', { name: 'recovery.remove_one' })).toBeTruthy()
})
