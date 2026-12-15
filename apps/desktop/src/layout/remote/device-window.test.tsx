// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { RemoteDeviceWindow } from './device-window'
import { remoteDeviceWindowTargetOf } from './device-window.utils'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>(),
  close: vi.fn(),
  harness: {
    status: 'ready',
    serviceHealthy: true,
    webviewSrc: 'http://127.0.0.1:3081',
    errorMsg: '',
    boot: vi.fn(),
  },
}))

vi.mock('@/store', () => ({ store: { harness: mocks.harness } }))
vi.mock('valtio-define', () => ({ useStore: (value: unknown) => value }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: Parameters<typeof mocks.invoke>) => mocks.invoke(...args),
}))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ close: mocks.close }),
}))

const target = { scope: 'scope-one', deviceId: 'studio' }
let queryClient: QueryClient

function renderWindow() {
  return render(
    <QueryClientProvider client={queryClient}>
      <RemoteDeviceWindow target={target} />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  queryClient = new QueryClient({ defaultOptions: { mutations: { retry: false } } })
  mocks.invoke.mockReset().mockResolvedValue(undefined)
  mocks.close.mockReset()
  mocks.harness.status = 'ready'
  mocks.harness.serviceHealthy = true
  mocks.harness.webviewSrc = 'http://127.0.0.1:3081'
  mocks.harness.errorMsg = ''
  mocks.harness.boot.mockReset()
})

afterEach(() => {
  cleanup()
  queryClient.clear()
  vi.restoreAllMocks()
})

describe('remoteDeviceWindowTargetOf', () => {
  it('解析新窗口哈希中的设备与账号作用域', () => {
    expect(remoteDeviceWindowTargetOf('#remoteDeviceScope=one&remoteDeviceId=studio%20mac')).toEqual({
      scope: 'one',
      deviceId: 'studio mac',
    })
    expect(remoteDeviceWindowTargetOf('#remoteDeviceId=studio')).toBeNull()
    expect(remoteDeviceWindowTargetOf('#remoteDeviceScope=one')).toBeNull()
    expect(remoteDeviceWindowTargetOf('')).toBeNull()
  })
})

describe('remoteDeviceWindow', () => {
  it('等待 Harness 就绪后调用 Remote 插件切换设备，再加载当前窗口文档', async () => {
    const switching = Promise.withResolvers<void>()
    mocks.invoke.mockImplementation(async (command) => {
      if (command === 'switch_remote_device_window')
        return switching.promise
      return undefined
    })
    renderWindow()
    await screen.findByTestId('dsh-remote-device-window')
    expect(screen.getByText('remote.loading')).toBeTruthy()
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('switch_remote_device_window', {
      scope: 'scope-one',
      deviceId: 'studio',
    }))
    expect(mocks.invoke).not.toHaveBeenCalledWith('host_harness_document', expect.anything())
    await act(async () => {
      switching.resolve()
      await switching.promise
    })
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('host_harness_document', {
      url: 'http://127.0.0.1:3081',
    }))
  })

  it('harness 尚未就绪时保持加载，不发切换请求', async () => {
    mocks.harness.status = 'setup'
    mocks.harness.serviceHealthy = false
    renderWindow()
    await screen.findByText('remote.loading')
    expect(mocks.invoke).not.toHaveBeenCalled()
  })

  it('切换失败时在新窗口提示错误，可重试并保留当前窗口无切换', async () => {
    mocks.invoke.mockImplementation(async (command) => {
      if (command === 'switch_remote_device_window')
        throw new Error('REMOTE_AUTH_REQUIRED')
      return undefined
    })
    renderWindow()
    await screen.findByText('remote.window.failed')
    expect(screen.getByRole('button', { name: 'app.retry' })).toBeTruthy()
    expect(screen.getByRole('button', { name: 'buttons.close' })).toBeTruthy()
    expect(mocks.invoke).not.toHaveBeenCalledWith('host_harness_document', expect.anything())

    mocks.invoke.mockImplementation(async (command) => {
      if (command === 'switch_remote_device_window')
        return undefined
      if (command === 'host_harness_document')
        return undefined
      return undefined
    })
    fireEvent.click(screen.getByRole('button', { name: 'app.retry' }))
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('host_harness_document', {
      url: 'http://127.0.0.1:3081',
    }))
  })

  it('错误页关闭按钮关闭当前窗口', async () => {
    mocks.invoke.mockRejectedValue(new Error('offline'))
    renderWindow()
    const close = await screen.findByRole('button', { name: 'buttons.close' })
    fireEvent.click(close)
    expect(mocks.close).toHaveBeenCalledOnce()
  })
})
