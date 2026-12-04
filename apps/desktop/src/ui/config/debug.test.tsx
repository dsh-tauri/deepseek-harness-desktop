// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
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
  proxyTestResult: { ok: true, reason: null, status: 200, latency_ms: 12 } as Record<string, unknown>,
  heapLimit: null as Record<string, unknown> | null,
  heapLimitDeferred: false,
  resolveHeapLimit: null as ((value: unknown) => void) | null,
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

const SAVED = 'socks5h://127.0.0.1:1080'
const EDITED = 'http://127.0.0.1:7897'

/** 让 `store.setting.update` 挂起，模拟「保存仍在途」。 */
function deferUpdate() {
  let release!: () => void
  const pending = new Promise<void>((resolve) => {
    release = () => resolve()
  })
  mocks.update.mockReturnValue(pending)
  return release
}

function renderDebug() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <ConfigDebug />
    </QueryClientProvider>,
  )
}

function proxyInput(): HTMLInputElement {
  return screen.getByTestId('dsh-proxy-url') as HTMLInputElement
}

function heapInput(): HTMLInputElement {
  return screen.getByTestId('dsh-config-heap-input') as HTMLInputElement
}

function hostInput(): HTMLInputElement {
  return screen.getByTestId('dsh-config-host') as HTMLInputElement
}

function portInput(): HTMLInputElement {
  return screen.getByTestId('dsh-config-port') as HTMLInputElement
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.settingState.proxy_url = SAVED
  mocks.settingState.port = 3080
  mocks.settingState.host = ''
  mocks.settingState.zoom_factor = 1
  mocks.settingState.harness_max_heap_mb = null
  mocks.harnessState.serviceRunning = true
  mocks.harnessState.busyAction = null
  mocks.harnessUpdaterState.updateInfo = null
  mocks.proxyTestResult = { ok: true, reason: null, status: 200, latency_ms: 12 }
  mocks.heapLimit = null
  mocks.heapLimitDeferred = false
  mocks.resolveHeapLimit = null
  mocks.invoke.mockImplementation((command: string) => {
    if (command === 'get_app_config')
      return Promise.resolve({ ...mocks.settingState })
    if (command === 'get_runtime_info')
      return Promise.resolve({ app_version: '1.0.0', dsh_version: '1.0.0', node_version: '22.0.0', platform: 'linux', arch: 'x64', service_url: 'http://127.0.0.1:3080', harness_path: '', data_dir: '', node_path: '', pnpm_path: '' })
    if (command === 'get_cli_link_status')
      return Promise.resolve({ enabled: false, shim_exists: false, path_registered: false, user_dsh_preserved: false, bin_dir: '', shim_path: '' })
    if (command === 'test_proxy')
      return Promise.resolve({ ...mocks.proxyTestResult })
    if (command === 'get_heap_limit_info')
      return mocks.heapLimitDeferred ? new Promise((resolve) => { mocks.resolveHeapLimit = resolve }) : Promise.resolve(mocks.heapLimit)
    return Promise.resolve(null)
  })
})

afterEach(() => {
  cleanup()
})

describe('配置面板代理地址保存', () => {
  it('代理地址以普通文本输入框呈现，不做密码遮掩', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    expect(proxyInput().type).toBe('text')
  })

  it('保存成功且期间未再编辑时，输入框回落到已保存值', async () => {
    const release = deferUpdate()
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: EDITED } })
    fireEvent.click(screen.getByTestId('dsh-proxy-save'))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ proxyUrl: EDITED }))

    await act(async () => {
      release()
      await Promise.resolve()
    })

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))
  })

  it('保存期间用户又改了输入时，不抹掉在途的新输入', async () => {
    const release = deferUpdate()
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: EDITED } })
    fireEvent.click(screen.getByTestId('dsh-proxy-save'))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ proxyUrl: EDITED }))

    const inflight = 'https://user:secret@proxy.example:8443'
    fireEvent.change(proxyInput(), { target: { value: inflight } })

    await act(async () => {
      release()
      await Promise.resolve()
    })

    expect(proxyInput().value).toBe(inflight)
  })

  it('保存期间改回与提交值一致时，仍按已保存值收拢编辑态', async () => {
    const release = deferUpdate()
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: EDITED } })
    fireEvent.click(screen.getByTestId('dsh-proxy-save'))
    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ proxyUrl: EDITED }))

    fireEvent.change(proxyInput(), { target: { value: `  ${EDITED}  ` } })

    await act(async () => {
      release()
      await Promise.resolve()
    })

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))
  })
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

  it('环境信息不再占用「应用」首屏', async () => {
    renderDebug()

    await screen.findByTestId('dsh-config-reload-page')
    expect(screen.queryByTestId('dsh-config-copy-environment')).toBeNull()
    expect(screen.queryByText('ui.current_version')).toBeNull()
    expect(screen.queryByText('ui.dsh_version')).toBeNull()
  })
})

describe('配置面板服务内存上限', () => {
  it('运行时上限探测完成前禁用保存，避免按旧范围落库', async () => {
    mocks.heapLimitDeferred = true
    renderDebug()

    await screen.findByTestId('dsh-config-heap-input')
    expect((screen.getByTestId('dsh-config-heap-save') as HTMLButtonElement).disabled).toBe(true)

    await act(async () => {
      mocks.resolveHeapLimit?.({ effective_mb: 4096, runtime_max_mb: 4192, clamped: false })
      await Promise.resolve()
    })
    await screen.findByTestId('dsh-config-heap-runtime')
    expect((screen.getByTestId('dsh-config-heap-save') as HTMLButtonElement).disabled).toBe(false)
  })

  it('运行时上限已知时在输入框下方如实展示', async () => {
    mocks.heapLimit = { effective_mb: 4096, runtime_max_mb: 4192, clamped: false }
    renderDebug()

    await waitFor(() => expect(heapInput().value).toBe(''))
    await screen.findByTestId('dsh-config-heap-runtime')
    expect(screen.getByTestId('dsh-config-heap-runtime').textContent).toBe('ui.heap_limit_runtime')
    expect(heapInput().max).toBe('4192')
  })

  it('超过运行时上限的数值按非法输入拦下，不落库', async () => {
    mocks.heapLimit = { effective_mb: 4096, runtime_max_mb: 4192, clamped: false }
    renderDebug()

    await screen.findByTestId('dsh-config-heap-runtime')
    fireEvent.change(heapInput(), { target: { value: '5000' } })
    fireEvent.click(screen.getByTestId('dsh-config-heap-save'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('messages.heap_invalid', { variant: 'danger' }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('运行时上限内的数值正常保存', async () => {
    mocks.heapLimit = { effective_mb: 4096, runtime_max_mb: 4192, clamped: false }
    renderDebug()

    await screen.findByTestId('dsh-config-heap-runtime')
    fireEvent.change(heapInput(), { target: { value: '4096' } })
    fireEvent.click(screen.getByTestId('dsh-config-heap-save'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ harnessMaxHeapMb: 4096 }))
  })

  it('已保存值被运行时收窄时说明实际生效值', async () => {
    mocks.settingState.harness_max_heap_mb = 15000
    mocks.heapLimit = { effective_mb: 4192, runtime_max_mb: 4192, clamped: true }
    renderDebug()

    await waitFor(() => expect(screen.getByTestId('dsh-config-heap-runtime').textContent).toBe('ui.heap_limit_clamped'))
    expect(heapInput().value).toBe('15000')
  })
})
describe('配置面板 SOCKS 代理提示', () => {
  it('已保存 SOCKS 代理时提示核心侧直连', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))
    expect(screen.getByTestId('dsh-proxy-socks-warning').textContent).toContain('network.socks_warning')
  })

  it('http 代理不显示该提示', async () => {
    mocks.settingState.proxy_url = EDITED
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(EDITED))
    expect(screen.queryByTestId('dsh-proxy-socks-warning')).toBeNull()
  })

  it('输入框里改成 SOCKS 时立即提示', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: 'http://127.0.0.1:7897' } })
    expect(screen.queryByTestId('dsh-proxy-socks-warning')).toBeNull()

    fireEvent.change(proxyInput(), { target: { value: 'socks5://127.0.0.1:1080' } })
    expect(screen.getByTestId('dsh-proxy-socks-warning')).toBeTruthy()
  })
})

describe('配置面板代理连通性测试', () => {
  it('测试按钮在保存值上直接发起测试并提示成功', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('test_proxy'))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('network.test_ok', { variant: 'success', description: 'network.test_scope' }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('代理不是 SOCKS 时不附带只覆盖桌面端通路的说明', async () => {
    mocks.settingState.proxy_url = EDITED
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(EDITED))

    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('network.test_ok', { variant: 'success' }))
  })

  it('测试结果说明跟着本次被测的地址，不跟当前输入走', async () => {
    let release!: () => void
    const pending = new Promise<void>((resolve) => {
      release = resolve
    })
    const fallback = mocks.invoke.getMockImplementation()!
    mocks.invoke.mockImplementation((command: string) =>
      command === 'test_proxy'
        ? pending.then(() => ({ ...mocks.proxyTestResult }))
        : fallback(command),
    )
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.click(screen.getByTestId('dsh-proxy-test'))
    fireEvent.change(proxyInput(), { target: { value: EDITED } })

    await act(async () => {
      release()
      await Promise.resolve()
    })

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('network.test_ok', { variant: 'success', description: 'network.test_scope' }))
  })

  it('输入框有未保存修改时先保存再测试', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: EDITED } })
    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ proxyUrl: EDITED }))
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('test_proxy'))
  })

  it('代理不可达时按失败分类提示', async () => {
    mocks.proxyTestResult = { ok: false, reason: 'connect', status: null, latency_ms: 8 }
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('network.test_connect', { variant: 'danger' }))
  })

  it('代理地址为空时禁用测试按钮', async () => {
    mocks.settingState.proxy_url = ''
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(''))
    expect((screen.getByTestId('dsh-proxy-test') as HTMLButtonElement).disabled).toBe(true)
  })
  it('清空输入框后禁用测试按钮，避免把空地址当成可用代理', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: '' } })

    expect((screen.getByTestId('dsh-proxy-test') as HTMLButtonElement).disabled).toBe(true)
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('只输入空白字符时同样禁用测试按钮', async () => {
    renderDebug()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: '   ' } })

    expect((screen.getByTestId('dsh-proxy-test') as HTMLButtonElement).disabled).toBe(true)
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
