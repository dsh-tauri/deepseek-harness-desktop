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
  boot: vi.fn(),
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

it('初次下载核心时显示下载源，切换到 NPM 源会关闭 ASAR 并保存源', async () => {
  await renderSetup()

  const select = screen.getByTestId('dsh-setup-npm-registry') as HTMLSelectElement
  expect(select.value).toBe('pkg')

  fireEvent.change(select, { target: { value: 'https://registry.npmmirror.com/' } })

  await waitFor(() => expect(mocks.settingUpdate).toHaveBeenCalledWith({
    coreNpmRegistry: 'https://registry.npmmirror.com/',
  }))
  expect(mocks.invoke).toHaveBeenCalledWith('set_core_asar', { enabled: false })
  await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['setup.core_source_saved'], { timeout: 3000 }))
})

it('从 NPM 源切回 GitHub 发布包会重新开启 ASAR', async () => {
  mocks.setting.__state.core_asar = false
  mocks.setting.__state.core_npm_registry = 'https://registry.npmmirror.com/'
  await renderSetup()

  const select = screen.getByTestId('dsh-setup-npm-registry') as HTMLSelectElement
  expect(select.value).toBe('https://registry.npmmirror.com/')
  expect(screen.getByRole('option', { name: 'npmmirror mirror' })).toBeTruthy()

  fireEvent.change(select, { target: { value: 'pkg' } })

  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_core_asar', { enabled: true }))
  expect(mocks.settingUpdate).not.toHaveBeenCalled()
})

it('安装错误时仍可切换下载源后重试', async () => {
  mocks.harness.__state.status = 'error'
  mocks.harness.__state.errorMsg = 'CORE_DOWNLOAD_FAILED: timeout'
  await renderSetup()

  const select = screen.getByTestId('dsh-setup-npm-registry') as HTMLSelectElement
  fireEvent.change(select, { target: { value: 'https://registry.npmjs.org/' } })

  await waitFor(() => expect(mocks.settingUpdate).toHaveBeenCalledWith({
    coreNpmRegistry: 'https://registry.npmjs.org/',
  }))
  expect(mocks.invoke).toHaveBeenCalledWith('set_core_asar', { enabled: false })
  expect(screen.getByRole('button', { name: 'Retry' })).toBeTruthy()
})
