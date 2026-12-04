// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ConfigRuntime } from './runtime'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  writeClipboard: vi.fn(),
  updaterState: { updateInfo: null } as Record<string, unknown>,
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))
vi.mock('@/utils/clipboard', () => ({ writeClipboardText: mocks.writeClipboard }))
vi.mock('valtio-define', () => ({
  useStore: (value: { $state: Record<string, unknown> }) => value.$state,
}))
vi.mock('@/store', () => ({
  store: {
    harnessUpdater: {
      $state: mocks.updaterState,
      showToast: vi.fn(),
      handleUpdate: vi.fn(),
    },
  },
}))

const INFO = {
  app_version: '1.2.3',
  dsh_version: '0.2.3-alpha.3',
  node_version: '22.14.0',
  platform: 'win32',
  arch: 'x64',
  service_url: 'http://127.0.0.1:3080',
  harness_path: '',
  data_dir: '',
  node_path: '',
  pnpm_path: '',
}

function renderRuntime() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <ConfigRuntime />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.updaterState.updateInfo = null
  mocks.invoke.mockImplementation((command: string) => {
    if (command === 'get_runtime_info')
      return Promise.resolve({ ...INFO })
    return Promise.resolve(null)
  })
})

afterEach(cleanup)

describe('运行配置面板环境分区', () => {
  it('独立承接版本四行与复制环境信息按钮', async () => {
    renderRuntime()

    expect(screen.getByTestId('dsh-config-panel-title').textContent).toBe('config.runtime')
    await waitFor(() => expect(screen.getByText('1.2.3')).toBeTruthy())
    expect(screen.getByTestId('dsh-config-environment').textContent).toContain('config.runtime.environment')
    expect(screen.getByText('0.2.3-alpha.3')).toBeTruthy()
    expect(screen.getByText('v22.14.0')).toBeTruthy()
    expect(screen.getByText('win32 / x64')).toBeTruthy()
    expect(screen.getByTestId('dsh-config-copy-environment')).toBeTruthy()
  })

  it('复制按钮把环境四行写进剪贴板', async () => {
    renderRuntime()

    await waitFor(() => expect(screen.getByText('1.2.3')).toBeTruthy())
    fireEvent.click(screen.getByTestId('dsh-config-copy-environment'))

    await waitFor(() => expect(mocks.writeClipboard).toHaveBeenCalledWith(
      [
        'ui.current_version: 1.2.3',
        'ui.dsh_version: 0.2.3-alpha.3',
        'ui.node_version: v22.14.0',
        'ui.platform: win32 / x64',
      ].join('\n'),
      'messages.environment_copied',
    ))
  })
})
