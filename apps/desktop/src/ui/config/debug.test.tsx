// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ConfigDebug } from './debug'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  toast: vi.fn(),
  update: vi.fn(),
  build: vi.fn(),
  settingState: { proxy_url: '', port: 3080, host: '', zoom_factor: 1, harness_max_heap_mb: null } as Record<string, unknown>,
  harnessState: { serviceRunning: true, busyAction: null } as Record<string, unknown>,
  harnessUpdaterState: { updateInfo: null } as Record<string, unknown>,
  changeLanguage: vi.fn(async () => {}),
  openBrowser: vi.fn(),
  reloadWebview: vi.fn(),
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@/utils/toast', () => ({ toast: mocks.toast }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'zh-CN' } }),
}))
vi.mock('@/i18n', () => ({ changeLanguage: mocks.changeLanguage }))
vi.mock('@/hooks/use-listen', () => ({ useListen: () => {} }))
vi.mock('@/ui/config/components/close-action', () => ({ ConfigCloseAction: () => null }))
vi.mock('@/ui/config/components/auto-update', () => ({ ConfigAutoUpdate: () => null }))
vi.mock('@/ui/config/components/launch-on-login', () => ({ ConfigLaunchOnLogin: () => null }))
vi.mock('valtio-define', () => {
  const store = (state: unknown) => ({
    $state: state,
    update: mocks.update,
    build: mocks.build,
    refresh: vi.fn(),
    launchAndWait: vi.fn(),
  })
  return {
    defineStore: (name: unknown) => store(name),
    useStore: (value: { $state: Record<string, unknown> }) => value.$state,
  }
})
vi.mock('@/store/modules/setting', () => ({
  HARNESS_HEAP_MIN_MB: 512,
  HARNESS_HEAP_MAX_MB: 32768,
  setting: { $state: mocks.settingState, update: mocks.update },
}))
vi.mock('@/store/modules/harness', () => ({
  harness: { $state: mocks.harnessState, restart: vi.fn(), shutdown: vi.fn(), openBrowser: mocks.openBrowser, reloadWebview: mocks.reloadWebview },
}))
vi.mock('@/store/modules/harness-updater', () => ({
  harnessUpdater: { $state: mocks.harnessUpdaterState, showToast: vi.fn(), handleUpdate: vi.fn() },
}))
vi.mock('@/apis/remote', () => ({
  getCoreCurrent: vi.fn(async () => ({ item: undefined })),
  postMachinesDisconnect: vi.fn(async () => ({})),
  postMachinesRestart: vi.fn(async () => ({})),
}))
vi.mock('@/hooks/use-remote', () => ({
  loadRemoteMachines: vi.fn(async () => ({ enabled: true, machines: [] })),
}))
vi.mock('@/store', () => ({
  store: {
    setting: { $state: mocks.settingState, update: mocks.update },
    harness: { $state: mocks.harnessState, restart: vi.fn(), shutdown: vi.fn(), openBrowser: mocks.openBrowser, reloadWebview: mocks.reloadWebview },
    harnessUpdater: { $state: mocks.harnessUpdaterState, showToast: vi.fn(), handleUpdate: vi.fn() },
  },
}))

function renderDebug() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <ConfigDebug />
    </QueryClientProvider>,
  )
}

function hostInput(): HTMLInputElement {
  return screen.getByTestId('dsh-config-host') as HTMLInputElement
}

function portInput(): HTMLInputElement {
  return screen.getByTestId('dsh-config-port') as HTMLInputElement
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.settingState.proxy_url = ''
  mocks.settingState.port = 3080
  mocks.settingState.host = ''
  mocks.settingState.zoom_factor = 1
  mocks.settingState.harness_max_heap_mb = null
  mocks.harnessState.serviceRunning = true
  mocks.harnessState.busyAction = null
  mocks.harnessUpdaterState.updateInfo = null
  mocks.invoke.mockImplementation((command: string) => {
    if (command === 'get_app_config')
      return Promise.resolve({ ...mocks.settingState })
    if (command === 'get_runtime_info')
      return Promise.resolve({ app_version: '1.0.0', dsh_version: '1.0.0', node_version: '22.0.0', platform: 'linux', arch: 'x64', service_url: 'http://127.0.0.1:3080', harness_path: '', data_dir: '', node_path: '', pnpm_path: '' })
    return Promise.resolve(null)
  })
})

afterEach(() => {
  cleanup()
})

describe('配置面板服务地址', () => {
  it('host 与端口同一行保存，并给出现有的重启引导', async () => {
    renderDebug()

    await waitFor(() => expect(hostInput().value).toBe(''))
    expect(hostInput().placeholder).toBe('127.0.0.1')
    expect(portInput().value).toBe('3080')
    const row = screen.getByTestId('dsh-config-address-row')
    expect(row.contains(hostInput())).toBe(true)
    expect(row.contains(portInput())).toBe(true)
    expect(row.contains(screen.getByTestId('dsh-config-address-save'))).toBe(true)

    fireEvent.change(hostInput(), { target: { value: '192.168.1.20' } })
    fireEvent.change(portInput(), { target: { value: '4000' } })
    fireEvent.click(screen.getByTestId('dsh-config-address-save'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ host: '192.168.1.20', port: 4000 }))
    expect(mocks.toast).toHaveBeenCalledWith('messages.address_changed', expect.objectContaining({
      description: 'messages.port_restart_hint',
    }))
  })

  it('留空即默认回环：保存空 host 时按空串落库', async () => {
    mocks.settingState.host = '192.168.1.20'
    renderDebug()

    await waitFor(() => expect(hostInput().value).toBe('192.168.1.20'))
    fireEvent.change(hostInput(), { target: { value: '' } })
    fireEvent.click(screen.getByTestId('dsh-config-address-save'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ host: '', port: 3080 }))
  })

  it('监听地址接受 IPv6 字面量并按原样提交', async () => {
    renderDebug()

    await waitFor(() => expect(hostInput().value).toBe(''))
    fireEvent.change(hostInput(), { target: { value: '::1' } })
    fireEvent.click(screen.getByTestId('dsh-config-address-save'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ host: '::1', port: 3080 }))
  })

  it.each(['localhost', '0.0.0.0', '::', 'example.com', '1.2.3.4.5'])('非法监听地址 %s 在保存前拦下', async (invalid) => {
    renderDebug()

    await waitFor(() => expect(hostInput().value).toBe(''))
    fireEvent.change(hostInput(), { target: { value: invalid } })
    fireEvent.click(screen.getByTestId('dsh-config-address-save'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('messages.host_invalid', { variant: 'danger' }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('非法端口在保存前拦下，且不会把 host 一起写进去', async () => {
    renderDebug()

    await waitFor(() => expect(portInput().value).toBe('3080'))
    fireEvent.change(hostInput(), { target: { value: '192.168.1.20' } })
    fireEvent.change(portInput(), { target: { value: '70000' } })
    fireEvent.click(screen.getByTestId('dsh-config-address-save'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('messages.port_invalid', { variant: 'danger' }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('没有改动时保存按钮禁用', async () => {
    renderDebug()

    await waitFor(() => expect(hostInput().value).toBe(''))
    expect((screen.getByTestId('dsh-config-address-save') as HTMLButtonElement).disabled).toBe(true)

    fireEvent.change(hostInput(), { target: { value: '192.168.1.20' } })
    expect((screen.getByTestId('dsh-config-address-save') as HTMLButtonElement).disabled).toBe(false)
  })

  it('环境信息、代理、内存上限与命令行集成都不在「应用」首屏', async () => {
    renderDebug()

    await screen.findByTestId('dsh-config-reload-page')
    expect(screen.queryByTestId('dsh-config-copy-environment')).toBeNull()
    expect(screen.queryByText('ui.current_version')).toBeNull()
    expect(screen.queryByText('ui.dsh_version')).toBeNull()
    expect(screen.queryByTestId('dsh-proxy-url')).toBeNull()
    expect(screen.queryByTestId('dsh-config-heap-input')).toBeNull()
    expect(screen.queryByText('ui.cli_link_enabled')).toBeNull()
  })

  it('复制登录链接通过原生命令写入剪贴板并提示凭据风险', async () => {
    renderDebug()

    const copy = await screen.findByTestId('dsh-config-copy-login-link')
    fireEvent.click(copy)

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('copy_login_link'))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('messages.login_link_copied', expect.objectContaining({
      description: 'messages.login_link_warning',
    })))
    expect(mocks.invoke.mock.calls.some(([command]) => command === 'write_clipboard_text')).toBe(false)
    expect(mocks.invoke.mock.calls.some(([command]) => command === 'read_clipboard_text')).toBe(false)
  })

  it('复制登录链接失败时提示错误且不报成功', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    mocks.invoke.mockImplementation((command: string) => {
      if (command === 'copy_login_link')
        return Promise.reject(new Error('HARNESS_NOT_READY: waiting for this Harness process launch URL'))
      if (command === 'get_runtime_info')
        return Promise.resolve({ app_version: '1.0.0', dsh_version: '1.0.0', node_version: '22.0.0', platform: 'linux', arch: 'x64', service_url: 'http://127.0.0.1:3080', harness_path: '', data_dir: '', node_path: '', pnpm_path: '' })
      return Promise.resolve(null)
    })
    renderDebug()

    fireEvent.click(await screen.findByTestId('dsh-config-copy-login-link'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('messages.login_link_failed', { variant: 'danger' }))
    expect(mocks.toast).not.toHaveBeenCalledWith('messages.login_link_copied', expect.anything())
    errorSpy.mockRestore()
  })

  it('服务未运行时禁用复制登录链接', async () => {
    mocks.harnessState.serviceRunning = false
    renderDebug()

    const copy = await screen.findByTestId('dsh-config-copy-login-link')
    expect((copy as HTMLButtonElement).disabled).toBe(true)
  })
})

describe('配置面板的运行控制按钮', () => {
  it('刷新页面按钮只刷新文档，不触发服务重启或关闭', async () => {
    renderDebug()

    const reload = await screen.findByRole('button', { name: 'app.reload_page' })
    fireEvent.click(reload)

    expect(mocks.reloadWebview).toHaveBeenCalledOnce()
    expect(mocks.harnessState.busyAction).toBeNull()
    expect(mocks.invoke).not.toHaveBeenCalledWith('restart_harness', expect.anything())
    expect(mocks.invoke).not.toHaveBeenCalledWith('shutdown_harness', expect.anything())
  })

  it('刷新页面按钮排在「在浏览器中打开」右侧', async () => {
    renderDebug()

    const open = await screen.findByRole('button', { name: 'app.open_browser' })
    const reload = await screen.findByRole('button', { name: 'app.reload_page' })
    expect(open.compareDocumentPosition(reload) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(open.parentElement).toBe(reload.parentElement)
  })

  it('刷新按钮常驻常规图标，不随文档加载态换形', async () => {
    renderDebug()

    const reload = await screen.findByRole('button', { name: 'app.reload_page' })
    expect(reload.querySelector('svg')).not.toBeNull()
  })

  it('服务未运行时刷新按钮禁用，避免对着已停的核心刷新页面', async () => {
    mocks.harnessState.serviceRunning = false
    renderDebug()

    const reload = await screen.findByRole('button', { name: 'app.reload_page' })
    expect((reload as HTMLButtonElement).disabled).toBe(true)
  })
})

describe('配置面板按窗口归属分叉', () => {
  it('本机窗口渲染本机核心面板', async () => {
    renderDebug()

    expect(await screen.findByTestId('dsh-config-reload-page')).toBeTruthy()
    expect(screen.queryByTestId('dsh-config-remote-application')).toBeNull()
  })

  it('远端窗口不渲染本机核心面板，也不读本机运行时信息', async () => {
    mocks.invoke.mockImplementation((command: string) => {
      if (command === 'get_remote_shell_state')
        return Promise.resolve({ machineId: 'build' })
      if (command === 'get_app_config')
        return Promise.resolve({ ...mocks.settingState })
      return Promise.resolve(null)
    })
    renderDebug()

    expect(await screen.findByTestId('dsh-config-remote-application')).toBeTruthy()
    expect(screen.queryByTestId('dsh-config-reload-page')).toBeNull()
    expect(mocks.invoke).not.toHaveBeenCalledWith('get_runtime_info')
    expect(mocks.invoke).not.toHaveBeenCalledWith('get_cli_link_status')
  })
})
