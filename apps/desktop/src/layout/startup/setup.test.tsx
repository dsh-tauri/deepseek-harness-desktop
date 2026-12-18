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
      startupPhase: '',
      startupReason: '',
    },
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
  expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy()
})
