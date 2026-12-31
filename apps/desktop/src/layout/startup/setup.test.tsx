// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { createInstance } from 'i18next'
import { I18nextProvider } from 'react-i18next'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import enUS from '@/i18n/locales/en-US.json'
import { Setup } from './setup'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  settingUpdate: vi.fn(),
  settingRefresh: vi.fn(),
  toast: vi.fn(),
  harness: {
    __state: {
      status: 'installing',
      installer: { title: 'Installing dependencies...', detail: '', percentage: 0, logs: [] },
      errorMsg: '',
      errorLogs: [],
      pluginConflictHint: '',
      inotifyLimitHint: '',
      patchLayerHint: '',
      heapOomHint: '',
      startupDiagnostics: null as null | {
        activeCore: { id: string, source: 'local' | 'app', version: string } | null
        fallbackCore: { id: string, source: 'local' | 'app', version: string } | null
        lastExit: { pid: number, exitCode: number | null } | null
        serviceLogPath: string
        desktopLogPath: string
      },
      startupRecoveryError: '',
      busyAction: null as string | null,
      startupPhase: '',
      startupReason: '',
    },
    boot: vi.fn(async () => {}),
    recoverWithFallbackCore: vi.fn(async () => {}),
  },
  setting: {
    __state: {
      core_npm_registry: null as string | null,
      core_asar: true,
    },
    update: vi.fn(),
    refresh: vi.fn(),
  },
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@/utils/toast', () => ({ toast: mocks.toast }))
vi.mock('@/store/modules/harness', () => ({ containsPatchEntryUnresolved: () => false }))
vi.mock('valtio-define', () => ({ useStore: (target: { __state: unknown }) => target.__state }))
vi.mock('@/store', () => ({ store: { harness: mocks.harness, setting: mocks.setting } }))

let translations = createInstance()

async function renderSetup() {
  return render(
    <I18nextProvider i18n={translations}>
      <Setup />
    </I18nextProvider>,
  )
}

beforeEach(async () => {
  vi.clearAllMocks()
  mocks.setting.update = mocks.settingUpdate
  mocks.setting.refresh = mocks.settingRefresh
  mocks.harness.__state.status = 'installing'
  mocks.harness.__state.installer = { title: 'Installing dependencies...', detail: '', percentage: 0, logs: [] }
  mocks.harness.__state.startupDiagnostics = null
  mocks.harness.__state.startupRecoveryError = ''
  mocks.harness.__state.busyAction = null
  mocks.setting.__state.core_npm_registry = null
  mocks.setting.__state.core_asar = true
  mocks.invoke.mockResolvedValue(undefined)
  mocks.settingUpdate.mockResolvedValue(undefined)
  mocks.settingRefresh.mockResolvedValue(undefined)
  translations = createInstance()
  await translations.init({
    lng: 'en-US',
    fallbackLng: 'en-US',
    resources: { 'en-US': { translation: enUS } },
    interpolation: { escapeValue: false },
  })
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

it('默认 ASAR 下载中不显示 NPM 源切换，也不修改 ASAR 勾选', async () => {
  await renderSetup()

  expect(screen.queryByTestId('dsh-setup-npm-registry')).toBeNull()
  expect(screen.queryByRole('option', { name: enUS['setup.npm_registry_npmmirror'] })).toBeNull()
  expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())
})

it('仅 npm 渠道下载时显示 NPM 源选择，不显示下方说明文字，也不调用 ASAR 开关', async () => {
  mocks.setting.__state.core_asar = false
  await renderSetup()

  const select = screen.getByTestId('dsh-setup-npm-registry') as HTMLSelectElement
  expect(select.value).toBe('auto')
  expect(select.closest('label')!.parentElement!.children.length).toBe(1)
  expect(screen.queryByText(/Choosing an NPM source|installs the core with pnpm/i)).toBeNull()
  expect(screen.queryByRole('option', { name: /GitHub/i })).toBeNull()

  fireEvent.change(select, { target: { value: 'https://registry.npmmirror.com/' } })

  await waitFor(() => expect(mocks.settingUpdate).toHaveBeenCalledWith({
    coreNpmRegistry: 'https://registry.npmmirror.com/',
  }))
  expect(mocks.settingRefresh).toHaveBeenCalled()
  expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())
  await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['setup.core_source_saved'], { timeout: 3000 }))
})

it('npm 渠道安装错误时仍可切换 NPM 源后重试', async () => {
  mocks.setting.__state.core_asar = false
  mocks.setting.__state.core_npm_registry = 'https://registry.npmmirror.com/'
  mocks.harness.__state.status = 'error'
  mocks.harness.__state.errorMsg = 'CORE_DOWNLOAD_FAILED: timeout'
  await renderSetup()

  const select = screen.getByTestId('dsh-setup-npm-registry') as HTMLSelectElement
  expect(select.value).toBe('https://registry.npmmirror.com/')
  expect(screen.getByRole('option', { name: 'npmmirror mirror' })).toBeTruthy()
  expect(screen.getByRole('option', { name: 'npmjs official' })).toBeTruthy()

  fireEvent.change(select, { target: { value: 'https://registry.npmjs.org/' } })

  await waitFor(() => expect(mocks.settingUpdate).toHaveBeenCalledWith({
    coreNpmRegistry: 'https://registry.npmjs.org/',
  }))
  expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())
  expect(screen.getByRole('button', { name: enUS['setup.retry_start'] })).toBeTruthy()
})

it('启动失败时显示退出码、核心与日志路径，并提供回退核心和重试启动入口', async () => {
  mocks.harness.__state.status = 'error'
  mocks.harness.__state.errorMsg = 'Harness exited unexpectedly (exit code 1)'
  mocks.harness.__state.startupDiagnostics = {
    activeCore: { id: 'local', source: 'local', version: '0.4.0-rc.1' },
    fallbackCore: { id: 'app', source: 'app', version: '0.4.0-rc.2' },
    lastExit: { pid: 4321, exitCode: 1 },
    serviceLogPath: '/home/demo/.config/dsh/logs/tauri/dsh-web.log',
    desktopLogPath: '/home/demo/.config/dsh/logs/desktop.log',
  }
  await renderSetup()

  expect(screen.getByTestId('dsh-setup-diagnostics').textContent).toContain('Local core 0.4.0-rc.1')
  expect(screen.getByTestId('dsh-setup-exit-code').textContent).toContain('1')
  expect(screen.getByTestId('dsh-setup-service-log').textContent).toContain('/home/demo/.config/dsh/logs/tauri/dsh-web.log')
  expect(screen.getByTestId('dsh-setup-desktop-log').textContent).toContain('/home/demo/.config/dsh/logs/desktop.log')
  expect(screen.getByText(enUS['setup.fallback_hint'])).toBeTruthy()

  fireEvent.click(screen.getByTestId('dsh-setup-fallback'))
  await waitFor(() => expect(mocks.harness.recoverWithFallbackCore).toHaveBeenCalledOnce())
  fireEvent.click(screen.getByTestId('dsh-setup-retry'))
  expect(mocks.harness.boot).toHaveBeenCalledOnce()
})

it('回退核心进行中禁用恢复操作，切换失败时显示原因', async () => {
  mocks.harness.__state.status = 'error'
  mocks.harness.__state.errorMsg = 'Harness exited unexpectedly (exit code 1)'
  mocks.harness.__state.busyAction = 'start'
  mocks.harness.__state.startupRecoveryError = 'CORE_SWITCH_FAILED: fixture'
  mocks.harness.__state.startupDiagnostics = {
    activeCore: { id: 'local', source: 'local', version: '0.4.0-rc.1' },
    fallbackCore: { id: 'app', source: 'app', version: '0.4.0-rc.2' },
    lastExit: { pid: 4321, exitCode: 1 },
    serviceLogPath: '/tmp/dsh-web.log',
    desktopLogPath: '/tmp/desktop.log',
  }
  await renderSetup()

  const fallback = screen.getByTestId('dsh-setup-fallback') as HTMLButtonElement
  expect(fallback.disabled).toBe(true)
  expect(fallback.textContent).toContain(enUS['setup.switching_core'])
  expect((screen.getByTestId('dsh-setup-retry') as HTMLButtonElement).disabled).toBe(true)
  expect(screen.getByTestId('dsh-setup-recovery-error').textContent).toContain('CORE_SWITCH_FAILED: fixture')
})

it('仅有退出码时未知退出码显示明确占位而无回退核心时不显示回退按钮', async () => {
  mocks.harness.__state.status = 'error'
  mocks.harness.__state.errorMsg = 'Harness exited unexpectedly'
  mocks.harness.__state.startupDiagnostics = {
    activeCore: { id: 'app', source: 'app', version: '0.4.0-rc.2' },
    fallbackCore: null,
    lastExit: { pid: 4321, exitCode: null },
    serviceLogPath: '/tmp/dsh-web.log',
    desktopLogPath: '/tmp/desktop.log',
  }
  await renderSetup()

  expect(screen.getByTestId('dsh-setup-exit-code').textContent).toContain(enUS['setup.exit_code_unknown'])
  expect(screen.queryByTestId('dsh-setup-fallback')).toBeNull()
  expect(screen.getByTestId('dsh-setup-diagnostics').textContent).toContain('Desktop core 0.4.0-rc.2')
})
