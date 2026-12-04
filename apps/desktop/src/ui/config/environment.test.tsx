// @vitest-environment jsdom
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { ConfigEnvironment } from './environment'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  toast: vi.fn(),
  update: vi.fn(),
  writeClipboard: vi.fn(),
  settingState: { proxy_url: '', port: 3080, host: '', zoom_factor: 1, harness_max_heap_mb: null } as Record<string, unknown>,
  proxyTestResult: { ok: true, reason: null, status: 200, latency_ms: 12 } as Record<string, unknown>,
  heapLimit: null as Record<string, unknown> | null,
  heapLimitDeferred: false,
  resolveHeapLimit: null as ((value: unknown) => void) | null,
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@/utils/toast', () => ({ toast: mocks.toast }))
vi.mock('@/utils/clipboard', () => ({ writeClipboardText: mocks.writeClipboard }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))
vi.mock('@/hooks/use-listen', () => ({ useListen: () => {} }))
vi.mock('valtio-define', () => {
  const store = (state: unknown) => ({
    $state: state,
    update: mocks.update,
    restart: vi.fn(),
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
  harness: { $state: {}, restart: vi.fn(), shutdown: vi.fn() },
}))
vi.mock('@/store', () => ({
  store: {
    setting: { $state: mocks.settingState, update: mocks.update },
    harness: { $state: {}, restart: vi.fn(), shutdown: vi.fn() },
  },
}))

const SAVED = 'socks5h://127.0.0.1:1080'
const EDITED = 'http://127.0.0.1:7897'

function deferUpdate() {
  let release!: () => void
  const pending = new Promise<void>((resolve) => {
    release = () => resolve()
  })
  mocks.update.mockReturnValue(pending)
  return release
}

function renderEnvironment() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <ConfigEnvironment />
    </QueryClientProvider>,
  )
}

function proxyInput(): HTMLInputElement {
  return screen.getByTestId('dsh-proxy-url') as HTMLInputElement
}

function heapInput(): HTMLInputElement {
  return screen.getByTestId('dsh-config-heap-input') as HTMLInputElement
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.settingState.proxy_url = SAVED
  mocks.settingState.port = 3080
  mocks.settingState.host = ''
  mocks.settingState.harness_max_heap_mb = null
  mocks.proxyTestResult = { ok: true, reason: null, status: 200, latency_ms: 12 }
  mocks.heapLimit = null
  mocks.heapLimitDeferred = false
  mocks.resolveHeapLimit = null
  mocks.invoke.mockImplementation((command: string) => {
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

afterEach(cleanup)

describe('环境面板布局', () => {
  it('复制环境信息放在标题行右侧，内容区不重复', async () => {
    renderEnvironment()

    const title = screen.getByTestId('dsh-config-panel-title')
    const copy = screen.getByTestId('dsh-config-copy-environment')
    expect(title.parentElement).toBe(copy.parentElement)
    expect(title.compareDocumentPosition(copy) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(copy.textContent).toContain('buttons.copy_environment')
  })

  it('环境信息四行之后用分隔线与代理、内存上限、命令行集成隔开', async () => {
    renderEnvironment()

    await waitFor(() => expect(screen.getByTestId('dsh-config-environment').textContent).toContain('ui.current_version'))
    expect(screen.getByTestId('dsh-config-environment').textContent).toContain('ui.dsh_version')
    expect(screen.getByTestId('dsh-config-environment').textContent).toContain('ui.node_version')
    expect(screen.getByTestId('dsh-config-environment').textContent).toContain('ui.platform')

    const environment = screen.getByTestId('dsh-config-environment')
    const divider = screen.getByTestId('dsh-config-environment-divider')
    expect(environment.compareDocumentPosition(divider) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()

    // 启用 dsh 命令排在代理地址之前，两者之间也有一条分隔线。
    const cliLabel = screen.getByText('ui.cli_link_enabled')
    const proxy = screen.getByTestId('dsh-proxy-url')
    expect(divider.compareDocumentPosition(cliLabel) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(cliLabel.compareDocumentPosition(proxy) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(screen.getByTestId('dsh-config-heap-input')).toBeTruthy()
  })

  it('复制按钮把环境四行写进剪贴板', async () => {
    renderEnvironment()

    await waitFor(() => expect(screen.getByTestId('dsh-config-environment').textContent).toContain('1.0.0'))
    fireEvent.click(screen.getByTestId('dsh-config-copy-environment'))

    await waitFor(() => expect(mocks.writeClipboard).toHaveBeenCalledWith(
      [
        'ui.current_version: 1.0.0',
        'ui.dsh_version: 1.0.0',
        'ui.node_version: v22.0.0',
        'ui.platform: linux / x64',
      ].join('\n'),
      'messages.environment_copied',
    ))
  })
})

describe('环境面板代理地址保存', () => {
  it('代理地址以普通文本输入框呈现，不做密码遮掩', async () => {
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    expect(proxyInput().type).toBe('text')
  })

  it('保存成功且期间未再编辑时，输入框回落到已保存值', async () => {
    const release = deferUpdate()
    renderEnvironment()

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
    renderEnvironment()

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
    renderEnvironment()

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

describe('环境面板服务内存上限', () => {
  it('运行时上限探测完成前禁用保存，避免按旧范围落库', async () => {
    mocks.heapLimitDeferred = true
    renderEnvironment()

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
    renderEnvironment()

    await waitFor(() => expect(heapInput().value).toBe(''))
    await screen.findByTestId('dsh-config-heap-runtime')
    expect(screen.getByTestId('dsh-config-heap-runtime').textContent).toBe('ui.heap_limit_runtime')
    expect(heapInput().max).toBe('4192')
  })

  it('超过运行时上限的数值按非法输入拦下，不落库', async () => {
    mocks.heapLimit = { effective_mb: 4096, runtime_max_mb: 4192, clamped: false }
    renderEnvironment()

    await screen.findByTestId('dsh-config-heap-runtime')
    fireEvent.change(heapInput(), { target: { value: '5000' } })
    fireEvent.click(screen.getByTestId('dsh-config-heap-save'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('messages.heap_invalid', { variant: 'danger' }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('运行时上限内的数值正常保存', async () => {
    mocks.heapLimit = { effective_mb: 4096, runtime_max_mb: 4192, clamped: false }
    renderEnvironment()

    await screen.findByTestId('dsh-config-heap-runtime')
    fireEvent.change(heapInput(), { target: { value: '4096' } })
    fireEvent.click(screen.getByTestId('dsh-config-heap-save'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ harnessMaxHeapMb: 4096 }))
  })

  it('已保存值被运行时收窄时说明实际生效值', async () => {
    mocks.settingState.harness_max_heap_mb = 15000
    mocks.heapLimit = { effective_mb: 4192, runtime_max_mb: 4192, clamped: true }
    renderEnvironment()

    await waitFor(() => expect(screen.getByTestId('dsh-config-heap-runtime').textContent).toBe('ui.heap_limit_clamped'))
    expect(heapInput().value).toBe('15000')
  })
})

describe('环境面板 SOCKS 代理提示', () => {
  it('已保存 SOCKS 代理时提示核心侧直连', async () => {
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))
    expect(screen.getByTestId('dsh-proxy-socks-warning').textContent).toContain('network.socks_warning')
  })

  it('http 代理不显示该提示', async () => {
    mocks.settingState.proxy_url = EDITED
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(EDITED))
    expect(screen.queryByTestId('dsh-proxy-socks-warning')).toBeNull()
  })

  it('输入框里改成 SOCKS 时立即提示', async () => {
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: 'http://127.0.0.1:7897' } })
    expect(screen.queryByTestId('dsh-proxy-socks-warning')).toBeNull()

    fireEvent.change(proxyInput(), { target: { value: 'socks5://127.0.0.1:1080' } })
    expect(screen.getByTestId('dsh-proxy-socks-warning')).toBeTruthy()
  })
})

describe('环境面板代理连通性测试', () => {
  it('测试按钮在保存值上直接发起测试并提示成功', async () => {
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('test_proxy'))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('network.test_ok', { variant: 'success', description: 'network.test_scope' }))
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('代理不是 SOCKS 时不附带只覆盖桌面端通路的说明', async () => {
    mocks.settingState.proxy_url = EDITED
    renderEnvironment()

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
    renderEnvironment()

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
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: EDITED } })
    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.update).toHaveBeenCalledWith({ proxyUrl: EDITED }))
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('test_proxy'))
  })

  it('代理不可达时按失败分类提示', async () => {
    mocks.proxyTestResult = { ok: false, reason: 'connect', status: null, latency_ms: 8 }
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.click(screen.getByTestId('dsh-proxy-test'))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('network.test_connect', { variant: 'danger' }))
  })

  it('代理地址为空时禁用测试按钮', async () => {
    mocks.settingState.proxy_url = ''
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(''))
    expect((screen.getByTestId('dsh-proxy-test') as HTMLButtonElement).disabled).toBe(true)
  })

  it('清空输入框后禁用测试按钮，避免把空地址当成可用代理', async () => {
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: '' } })

    expect((screen.getByTestId('dsh-proxy-test') as HTMLButtonElement).disabled).toBe(true)
    expect(mocks.update).not.toHaveBeenCalled()
  })

  it('只输入空白字符时同样禁用测试按钮', async () => {
    renderEnvironment()

    await waitFor(() => expect(proxyInput().value).toBe(SAVED))

    fireEvent.change(proxyInput(), { target: { value: '   ' } })

    expect((screen.getByTestId('dsh-proxy-test') as HTMLButtonElement).disabled).toBe(true)
  })
})
