// @vitest-environment jsdom
import type { ComponentProps } from 'react'
import type { RemoteMachineRow } from '@/hooks/use-remote'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { queryKeys } from '@/config/query-keys'
import { RemoteSwitcher } from './switcher'

const { reloadWebview, windowInfo } = vi.hoisted(() => ({ reloadWebview: vi.fn(), windowInfo: { label: 'main' } }))
vi.mock('@/store', () => ({ store: { harness: { reloadWebview } } }))
vi.mock('valtio-define', () => ({ useStore: (value: unknown) => value }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string, params?: Record<string, unknown>) => params?.name !== undefined ? `${key}:${String(params.name)}` : key }),
}))
const toastSpy = vi.fn()
const manageSpy = vi.fn()
const changeSpy = vi.fn<(url: string, tint: string | null) => void>()
const switchDevice = vi.fn<() => Promise<void>>()
const openDeviceWindow = vi.fn<() => Promise<void>>()
const invokeSpy = vi.fn<(command: string, args?: { method?: string, payload?: unknown, machineId?: string, list?: boolean, scope?: string, deviceId?: string | null }) => Promise<unknown>>()
vi.mock('@/utils/toast', () => ({
  toast: (...args: unknown[]) => { toastSpy(...args) },
}))
vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: Parameters<typeof invokeSpy>) => invokeSpy(...args),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => windowInfo }))

function machineOf(partial: Partial<RemoteMachineRow>): RemoteMachineRow {
  return { id: 'm1', name: 'machine', state: 'disconnected', ...partial }
}

let queryClient: QueryClient
let engineMachines: RemoteMachineRow[]
let engineEnabled: boolean
let engineUnreachable: boolean
let account: string | null | Error
let activeDeviceId: string | null
let studioName: string
let eventItems: { seq: number, line: string }[]

function switcherElement(props: Partial<ComponentProps<typeof RemoteSwitcher>> = {}) {
  return (
    <QueryClientProvider client={queryClient}>
      <RemoteSwitcher onChange={changeSpy} onManage={manageSpy} {...props} />
    </QueryClientProvider>
  )
}

function renderSwitcher(props: Partial<ComponentProps<typeof RemoteSwitcher>> = {}) {
  return render(switcherElement(props))
}

async function openMenu(trigger?: HTMLElement) {
  fireEvent.click(trigger ?? await screen.findByRole('button', { name: 'remote.switcher' }))
  return screen.findByRole('menu')
}

async function selectMachine(name: string) {
  const menu = await openMenu()
  fireEvent.click(await within(menu).findByText(name))
  await waitFor(() => expect(menu.isConnected).toBe(false))
}

async function refreshMachines() {
  await act(async () => {
    await queryClient.invalidateQueries({ queryKey: queryKeys.remoteMachines })
  })
}

function requests(method: string) {
  return invokeSpy.mock.calls.filter(([command, args]) => command === 'remote' && args?.method === method)
}

beforeEach(() => {
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: 0 }, mutations: { retry: false } } })
  toastSpy.mockClear()
  manageSpy.mockClear()
  changeSpy.mockClear()
  reloadWebview.mockClear()
  switchDevice.mockReset().mockResolvedValue(undefined)
  openDeviceWindow.mockReset().mockResolvedValue(undefined)
  invokeSpy.mockReset()
  windowInfo.label = 'main'
  engineMachines = []
  engineEnabled = true
  engineUnreachable = false
  account = null
  activeDeviceId = null
  studioName = 'Studio'
  eventItems = []
  invokeSpy.mockImplementation(async (command, args) => {
    if (command === 'get_remote_devices') {
      if (account instanceof Error)
        throw account
      return account && {
        scope: account,
        activeId: activeDeviceId,
        devices: args?.list
          ? [
              { id: 'studio', name: studioName, online: true },
              { id: 'lab', name: 'Lab', online: false },
            ]
          : [],
      }
    }
    if (command === 'switch_remote_device') {
      await switchDevice()
      activeDeviceId = args?.deviceId ?? null
      return undefined
    }
    if (command === 'open_remote_device_window')
      return openDeviceWindow()
    if (command === 'remote_open_window' || command === 'navigate_remote_harness')
      return undefined
    if (command !== 'remote')
      throw new Error(`Unexpected native command: ${command}`)
    switch (args?.method) {
      case 'GET /api/tauri/remote/machines':
        if (engineUnreachable)
          throw new TypeError('fetch failed')
        return { enabled: engineEnabled, items: engineMachines, discovered: [] }
      case 'GET /api/tauri/remote/machines/events': {
        const { sinceSeq } = args.payload as { sinceSeq: number }
        return { items: eventItems.filter(item => item.seq >= sinceSeq) }
      }
      case 'POST /api/tauri/remote/machines/connect': {
        const { machineId } = args.payload as { machineId: string }
        engineMachines = engineMachines.map(machine => machine.id === machineId ? { ...machine, state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' } : machine)
        return { tunnelBaseUrl: 'http://127.0.0.1:4001' }
      }
      case 'POST /api/tauri/remote/machines/disconnect': {
        const { machineId } = args.payload as { machineId: string }
        engineMachines = engineMachines.map(machine => machine.id === machineId ? { ...machine, state: 'disconnected', tunnelBaseUrl: undefined } : machine)
        return {}
      }
      default:
        throw new Error(`Unexpected remote request: ${args?.method}`)
    }
  })
})

afterEach(() => {
  cleanup()
  queryClient.clear()
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('账号设备联动 DS Harness Remote', () => {
  it('账号设备排在本地与 SSH 之间，复用插件授权切换并刷新当前窗口', async () => {
    account = 'one'
    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    const createElement = vi.spyOn(document, 'createElement')
    renderSwitcher()
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    const menu = await openMenu(trigger)
    const device = await within(menu).findByRole('menuitem', { name: 'Studio' })
    const iconOf = (node: Element) => node.querySelector('svg')!.innerHTML
    const home = within(menu).getByText('remote.local').closest('[role="menuitem"]')!
    const server = (await within(menu).findByText('alpha')).closest('[role="menuitem"]')!
    const lab = within(menu).getByRole('menuitem', { name: 'Lab' })
    expect(within(menu).getAllByRole('menuitem').slice(0, 4)).toEqual([home, device, lab, server])
    expect(device.querySelector('.rounded-full')?.classList.contains('bg-success')).toBe(true)
    expect(lab.querySelector('.rounded-full')?.classList.contains('bg-line-strong')).toBe(true)
    const local = iconOf(home)
    const ssh = iconOf(server)
    const iot = iconOf(device)
    expect(new Set([local, ssh, iot]).size).toBe(3)
    expect(iconOf(trigger)).toBe(local)
    expect(device.textContent).toBe('Studio')
    fireEvent.click(device)
    await waitFor(() => {
      expect(menu.isConnected).toBe(false)
      expect(reloadWebview).toHaveBeenCalledOnce()
    })
    expect(invokeSpy).toHaveBeenCalledWith('switch_remote_device', { scope: 'one', deviceId: 'studio' })
    await waitFor(() => expect(trigger.textContent).toBe('Studio'))
    expect(iconOf(trigger)).toBe(iot)
    const updated = await openMenu(trigger)
    expect(within(updated).getByText('remote.current').closest('[role="menuitem"]')?.textContent).toContain('Studio')
    fireEvent.click(within(updated).getByText('remote.local'))
    await waitFor(() => expect(reloadWebview).toHaveBeenCalledTimes(2))
    expect(invokeSpy).toHaveBeenCalledWith('switch_remote_device', { scope: 'one', deviceId: null })
    await waitFor(() => expect(iconOf(trigger)).toBe(local))
    expect(createElement.mock.calls.map(([tag]) => tag)).not.toContain('webview')
    expect(invokeSpy).not.toHaveBeenCalledWith('acquire_browser_guest', expect.anything())
    expect(invokeSpy).not.toHaveBeenCalledWith('remote_open_window', expect.anything())
    expect(openDeviceWindow).not.toHaveBeenCalled()
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
  })

  it('从插件活动设备直接切到 SSH，优先显示 SSH 名称、图标与选中标记', async () => {
    account = 'one'
    activeDeviceId = 'studio'
    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    renderSwitcher()
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    await waitFor(() => expect(trigger.textContent).toBe('Studio'))
    await selectMachine('alpha')
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', null))
    const menu = await openMenu(trigger)
    const current = within(menu).getByText('remote.current').closest('[role="menuitem"]')!
    expect(current.textContent).toContain('alpha')
    expect(trigger.textContent).toBe('alpha')
    expect(trigger.querySelector('svg')!.innerHTML).toBe(current.querySelector('svg')!.innerHTML)
    expect(switchDevice).not.toHaveBeenCalled()
    expect(reloadWebview).not.toHaveBeenCalled()
  })

  it('从 SSH 文档切到 Remote：共享档案时留在 SSH，授权成功后才回到插件所在文档', async () => {
    vi.stubGlobal('__TAURI_INTERNALS__', {})
    vi.stubGlobal('__DSH_HOSTED__', true)
    vi.stubGlobal('__DSH_BOOT__', { entries: [] })
    account = 'one'
    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: location.origin })]
    switchDevice.mockRejectedValueOnce('REMOTE_PROFILE_SHARED')
    renderSwitcher()
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    await waitFor(() => expect(trigger.textContent).toBe('alpha'))
    await selectMachine('Studio')
    await waitFor(() => expect(toastSpy).toHaveBeenCalledExactlyOnceWith('remote.profile_shared', { variant: 'danger' }))
    expect(trigger.textContent).toBe('alpha')
    expect(invokeSpy).not.toHaveBeenCalledWith('navigate_remote_harness', expect.anything())
    await selectMachine('Studio')
    await waitFor(() => expect(invokeSpy).toHaveBeenCalledWith('navigate_remote_harness', { machineId: null }))
    expect(activeDeviceId).toBe('studio')
    expect(reloadWebview).not.toHaveBeenCalled()
  })

  it('切换期间阻止重复请求，失败提示一次并保留原设备', async () => {
    account = 'one'
    activeDeviceId = 'lab'
    const switching = Promise.withResolvers<void>()
    switchDevice.mockReturnValueOnce(switching.promise)
    renderSwitcher()
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    await waitFor(() => expect(trigger.textContent).toBe('Lab'))
    await selectMachine('Studio')
    await screen.findByText('remote.loading')
    expect(switchDevice).toHaveBeenCalledOnce()
    expect(reloadWebview).not.toHaveBeenCalled()
    const menu = await openMenu(trigger)
    const item = within(menu).getByRole('menuitem', { name: 'Studio' })
    expect(item.getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(item)
    switching.reject(new Error('offline'))
    await waitFor(() => expect(screen.queryByText('remote.loading')).toBeNull())
    expect(toastSpy).toHaveBeenCalledExactlyOnceWith('remote.connect.failed_title', { variant: 'danger' })
    expect(switchDevice).toHaveBeenCalledOnce()
    expect(reloadWebview).not.toHaveBeenCalled()
    expect(trigger.textContent).toBe('Lab')
  })

  it('账号刷新失败与恢复保留活动设备，确认换号后回到本地', async () => {
    account = 'one'
    activeDeviceId = 'studio'
    renderSwitcher()
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    await waitFor(() => expect(trigger.textContent).toBe('Studio'))
    vi.useFakeTimers()
    async function refreshAccount() {
      await act(async () => {
        await queryClient.refetchQueries({ queryKey: queryKeys.remoteAccount })
        await vi.advanceTimersByTimeAsync(0)
      })
    }

    account = new Error('offline')
    await refreshAccount()
    expect(queryClient.getQueryState(queryKeys.remoteAccount)?.status).toBe('error')
    expect(trigger.textContent).toBe('Studio')
    account = 'one'
    await refreshAccount()
    expect(queryClient.getQueryState(queryKeys.remoteAccount)?.status).toBe('success')
    expect(trigger.textContent).toBe('Studio')

    account = 'two'
    activeDeviceId = null
    await refreshAccount()
    vi.useRealTimers()
    await waitFor(() => expect(trigger.textContent).toBe('remote.local'))
    expect(switchDevice).not.toHaveBeenCalled()
  })

  it('未启用 SSH 时登录即显示活动设备，改名后按 ID 保持选择，退出后隐藏', async () => {
    engineEnabled = false
    renderSwitcher()
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.remoteAccount)).toBeNull())
    expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull()
    account = 'one'
    activeDeviceId = 'studio'
    fireEvent(window, new Event('focus'))
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    await waitFor(() => expect(trigger.textContent).toBe('Studio'))
    studioName = 'Renamed'
    await selectMachine('Renamed')
    expect(trigger.textContent).toBe('Renamed')
    expect(switchDevice).not.toHaveBeenCalled()
    account = null
    fireEvent(window, new Event('focus'))
    await waitFor(() => expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull())
  })
})

describe('remoteSwitcher 渲染', () => {
  it('空态显示本地和引导，管理与同步分别触发，缺回调时置灰', async () => {
    const syncSpy = vi.fn()
    const { unmount } = renderSwitcher({ onSync: syncSpy })
    const menu = await openMenu()
    expect(within(menu).getByText('remote.local')).toBeTruthy()
    expect(within(menu).getByText('remote.empty')).toBeTruthy()
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(within(menu).getByText('remote.manage')).toBeTruthy()
    fireEvent.click(within(menu).getByText('remote.sync'))
    await waitFor(() => expect(syncSpy).toHaveBeenCalledOnce())
    expect(manageSpy).not.toHaveBeenCalled()
    fireEvent.click(within(await openMenu()).getByText('remote.manage'))
    await waitFor(() => expect(manageSpy).toHaveBeenCalledOnce())
    expect(syncSpy).toHaveBeenCalledOnce()
    unmount()

    renderSwitcher({ onManage: undefined })
    const bare = await openMenu()
    expect(within(bare).getByText('remote.manage').closest('[role="menuitem"]')?.getAttribute('aria-disabled')).toBe('true')
    expect(within(bare).getByText('remote.sync').closest('[role="menuitem"]')?.getAttribute('aria-disabled')).toBe('true')
  })

  it('未选机时不显示断开、状态、倒计时或凭据，地址与失败原因只在悬停时显示', async () => {
    engineMachines = [
      machineOf({ id: 'alpha', name: 'alpha', host: '10.1.1.1', port: 22, user: 'root' }),
      machineOf({ id: 'retry', name: 'retry', state: 'reconnecting', nextRetryAt: Date.now() + 42_000 }),
      machineOf({ id: 'green', name: 'green', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001', authMethod: 'key' }),
      machineOf({ id: 'red', name: 'red', state: 'given-up', lastError: 'connect failed after 3 attempt(s): refused' }),
    ]
    renderSwitcher()
    const menu = within(await openMenu())
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(menu.queryByText('remote.disconnect_active')).toBeNull()
    expect(menu.queryByText('remote.state.connected')).toBeNull()
    expect(menu.queryByText('remote.retry_in')).toBeNull()
    expect(menu.queryByText('remote.state.reconnecting')).toBeNull()
    expect(menu.queryByText('remote.auth.key')).toBeNull()
    expect(menu.queryByText('root@10.1.1.1:22')).toBeNull()
    expect(menu.getByText('alpha').closest('[title]')?.getAttribute('title')).toBe('root@10.1.1.1:22')
    expect(menu.getByText('red').closest('[title]')?.getAttribute('title')).toContain('refused')
  })

  it('触发按钮显示活动机器名与标识色点；无活动时显示本地', async () => {
    engineMachines = [machineOf({ id: 'm1', name: 'alpha', color: '#123456', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    renderSwitcher()
    await selectMachine('alpha')
    const trigger = screen.getByRole('button', { name: 'remote.switcher' })
    expect(trigger.textContent).toContain('alpha')
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', null)

    fireEvent.click(within(await openMenu()).getByText('remote.local'))
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('', null))
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('remote.local')
  })
})

describe('remoteSwitcher 交互与降级', () => {
  it('未启用（或插件未加载）时壳层不渲染「本地」控件；启用后随下一轮轮询出现', async () => {
    engineEnabled = false
    renderSwitcher()
    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith('remote', { method: 'GET /api/tauri/remote/machines', payload: null })
      expect(queryClient.getQueryState(queryKeys.remoteMachines)?.status).toBe('success')
      expect(queryClient.getQueryState(queryKeys.remoteMachines)?.fetchStatus).toBe('idle')
    })
    expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull()
    expect(changeSpy).toHaveBeenLastCalledWith('', null)

    engineEnabled = true
    fireEvent(window, new Event('focus'))
    expect(await screen.findByRole('button', { name: 'remote.switcher' })).toBeTruthy()
  })

  it('点击已连接机器项：切换视图（activeId/隧道 URL）', async () => {
    engineMachines = [machineOf({ id: 'm1', name: 'alpha', color: '#123456', tintBorder: true, state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    renderSwitcher()
    await selectMachine('alpha')
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', '#123456'))
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('alpha')
    expect(screen.queryByRole('dialog')).toBeNull()
    const menu = await openMenu()
    expect(within(menu).getByText('alpha').closest('[role="menuitem"]')?.textContent).toContain('remote.current')
    expect(within(menu).getByText('remote.disconnect_active')).toBeTruthy()
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
  })

  it('点击本地项：回本地并撤销挂起切换', async () => {
    engineMachines = [
      machineOf({ id: 'm1', name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' }),
      machineOf({ id: 'm2', name: 'beta', state: 'connecting', progress: { phase: 'installing' } }),
    ]
    renderSwitcher()
    await selectMachine('alpha')
    await selectMachine('beta')
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('remote.connect.title:beta')).toBeTruthy()
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', null)
    fireEvent.click(within(dialog).getByRole('button', { name: 'buttons.close' }))
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull())
    fireEvent.click(within(await openMenu()).getByText('remote.local'))
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('', null))

    engineMachines = engineMachines.map(machine => machine.id === 'm2' ? { ...machine, state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4002' } : machine)
    await refreshMachines()
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('remote.local')
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(requests('POST /api/tauri/remote/machines/disconnect')).toHaveLength(0)
    const menu = await openMenu()
    expect(within(menu).getByText('beta').closest('[role="menuitem"]')?.getAttribute('aria-disabled')).not.toBe('true')
    expect(within(menu).queryByText('remote.disconnect_active')).toBeNull()
  })

  it('本地实例不可达：降级提示 + 远端项禁用（不弹错误风暴），恢复后自动复原', async () => {
    engineMachines = [machineOf({ id: 'm1', name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    renderSwitcher()
    await screen.findByRole('button', { name: 'remote.switcher' })
    engineUnreachable = true
    await refreshMachines()
    const menu = await openMenu()
    expect(await within(menu).findByText('remote.degraded')).toBeTruthy()
    const item = within(menu).getByText('alpha').closest('[role="menuitem"]')
    expect(item?.getAttribute('aria-disabled')).toBe('true')
    fireEvent.click(within(menu).getByText('alpha'))
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)

    engineUnreachable = false
    fireEvent(window, new Event('focus'))
    await waitFor(() => {
      expect(screen.queryByText('remote.degraded')).toBeNull()
      expect(within(menu).getByText('alpha').closest('[role="menuitem"]')?.getAttribute('aria-disabled')).not.toBe('true')
    })
    expect(toastSpy).not.toHaveBeenCalled()
  })

  it('重连保留活动 URL，标识色与描边开关更新立即回报，禁用插件清空视图', async () => {
    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001', color: '#123456', tintBorder: true })]
    renderSwitcher()
    await selectMachine('alpha')
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', '#123456')
    engineMachines = [machineOf({ name: 'alpha', state: 'reconnecting', color: '#654321', tintBorder: true })]
    await refreshMachines()
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', '#654321'))
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('alpha')
    engineMachines = [machineOf({ name: 'alpha', state: 'reconnecting', color: '#654321' })]
    await refreshMachines()
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', null))
    engineMachines = [machineOf({ name: 'alpha', state: 'reconnecting', tintBorder: true })]
    await refreshMachines()
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', null)

    engineEnabled = false
    await refreshMachines()
    await waitFor(() => expect(changeSpy).toHaveBeenLastCalledWith('', null))
    expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull()
  })

  it('内部连接弹窗呈现阶段与事件日志，取消向引擎断开且不切换视图', async () => {
    engineMachines = [machineOf({ name: 'alpha', state: 'connecting', progress: { phase: 'installing' } })]
    eventItems = [{ seq: 0, line: '[installing] download 42%' }]
    renderSwitcher()
    await selectMachine('alpha')
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('remote.connect.title:alpha')).toBeTruthy()
    expect(within(dialog).getByText('remote.step.installing')).toBeTruthy()
    expect(await within(dialog).findByText('[installing] download 42%')).toBeTruthy()
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    fireEvent.click(within(dialog).getByRole('button', { name: 'remote.connect.cancel' }))
    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith('remote', { method: 'POST /api/tauri/remote/machines/disconnect', payload: { machineId: 'm1' } })
      expect(screen.queryByRole('dialog')).toBeNull()
    })
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(screen.queryByText('remote.connect.failed_title')).toBeNull()
  })

  it('隐藏时仍启动远端窗口目标并轮询，显示后保留同一视图，卸载停止请求', async () => {
    vi.useFakeTimers()
    vi.stubGlobal('__TAURI_INTERNALS__', {})
    windowInfo.label = 'remote-m1'
    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001', color: '#123456', tintBorder: true })]
    const { rerender, unmount } = renderSwitcher({ visible: false })
    await act(async () => {
      await vi.advanceTimersByTimeAsync(100)
    })
    expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull()
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', '#123456')
    expect(requests('GET /api/tauri/remote/machines')).toHaveLength(1)

    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4002', color: '#654321', tintBorder: true })]
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000)
    })
    expect(requests('GET /api/tauri/remote/machines')).toHaveLength(2)
    expect(invokeSpy).not.toHaveBeenCalledWith('get_remote_devices', expect.anything())
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4002', '#654321')
    rerender(switcherElement())
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('alpha')
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4002', '#654321')
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
    unmount()
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000)
    })
    expect(requests('GET /api/tauri/remote/machines')).toHaveLength(2)
  })
})

describe('remoteSwitcher 增强（4.4）', () => {
  it('活动机器：底部「断开当前连接」一键断开并回本地', async () => {
    engineMachines = [machineOf({ id: 'm1', name: 'alpha', color: '#ff00ff', tintBorder: true, state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    renderSwitcher()
    await selectMachine('alpha')
    const menu = await openMenu()

    fireEvent.click(within(menu).getByText('remote.disconnect_active'))
    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith('remote', { method: 'POST /api/tauri/remote/machines/disconnect', payload: { machineId: 'm1' } })
      expect(changeSpy).toHaveBeenLastCalledWith('', null)
    })
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('remote.local')
  })
})

describe('remoteSwitcher 行内双动作（当前窗口 vs 新窗口）', () => {
  it.each(['Enter', ' '])('设备行新窗口按钮可聚焦并由 %s 激活，不触发行切换', async (key) => {
    account = 'one'
    activeDeviceId = 'lab'
    renderSwitcher()
    const menu = await openMenu()
    const studio = await within(menu).findByRole('menuitem', { name: 'Studio' })
    const button = within(studio).getByRole('button', { name: 'remote.open_new_window' })
    expect(button.tagName).toBe('BUTTON')
    expect(button.tabIndex).toBe(0)
    button.focus()
    expect(document.activeElement).toBe(button)
    fireEvent.keyDown(button, { key })
    fireEvent.keyUp(button, { key })
    await waitFor(() => expect(openDeviceWindow).toHaveBeenCalledOnce())
    expect(invokeSpy).toHaveBeenCalledWith('open_remote_device_window', { deviceId: 'studio' })
    expect(switchDevice).not.toHaveBeenCalled()
    expect(reloadWebview).not.toHaveBeenCalled()
    expect(menu.isConnected).toBe(true)
  })

  it.each(['Enter', ' '])('机器行新窗口按钮可聚焦并由 %s 激活，不触发行切换', async (key) => {
    engineMachines = [machineOf({ id: 'm1', name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    renderSwitcher()
    const menu = await openMenu()
    const alpha = await within(menu).findByRole('menuitem', { name: 'alpha' })
    const button = within(alpha).getByRole('button', { name: 'remote.open_new_window' })
    expect(button.tagName).toBe('BUTTON')
    expect(button.tabIndex).toBe(0)
    button.focus()
    expect(document.activeElement).toBe(button)
    fireEvent.keyDown(button, { key })
    fireEvent.keyUp(button, { key })
    await waitFor(() => expect(invokeSpy).toHaveBeenCalledWith('remote_open_window', { machineId: 'm1' }))
    expect(changeSpy).not.toHaveBeenCalledWith('http://127.0.0.1:4001', null)
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
    expect(menu.isConnected).toBe(true)
  })

  it.each([
    { activeId: 'lab', current: 'Lab', target: 'Studio', deviceId: 'studio' },
    { activeId: 'studio', current: 'Studio', target: 'Lab', deviceId: 'lab' },
  ])('点击 Remote 设备 $target 的图标只请求新建窗口，原窗口保留 $current', async ({ activeId, current, target, deviceId }) => {
    account = 'two'
    activeDeviceId = activeId
    engineMachines = [machineOf({ id: deviceId, name: 'alpha' })]
    const opening = Promise.withResolvers<void>()
    openDeviceWindow.mockReturnValueOnce(opening.promise)
    renderSwitcher()
    const trigger = await screen.findByRole('button', { name: 'remote.switcher' })
    await waitFor(() => expect(trigger.textContent).toBe(current))
    const menu = await openMenu(trigger)
    const device = within(menu).getByRole('menuitem', { name: target })
    const button = within(device).getByRole('button', { name: 'remote.open_new_window' })
    fireEvent.pointerDown(button)
    fireEvent.pointerUp(button)
    fireEvent.click(button)
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('true'))
    fireEvent.click(button)
    opening.resolve()
    await waitFor(() => expect(button.getAttribute('aria-busy')).toBe('false'))
    expect(openDeviceWindow).toHaveBeenCalledOnce()
    expect(invokeSpy).toHaveBeenCalledWith('open_remote_device_window', { deviceId })
    expect(switchDevice).not.toHaveBeenCalled()
    expect(reloadWebview).not.toHaveBeenCalled()
    expect(invokeSpy).not.toHaveBeenCalledWith('navigate_remote_harness', expect.anything())
    expect(invokeSpy).not.toHaveBeenCalledWith('remote_open_window', expect.anything())
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
    expect(trigger.textContent).toBe(current)
    expect(toastSpy).not.toHaveBeenCalled()
  })

  it('当前 Remote 设备也能另开窗口，创建失败只提示一次且可重试', async () => {
    account = 'one'
    activeDeviceId = 'studio'
    openDeviceWindow.mockRejectedValueOnce(new Error('window creation failed'))
    renderSwitcher()
    const menu = await openMenu()
    const studio = await within(menu).findByRole('menuitem', { name: /^Studio\b/, description: 'remote.current' })
    const button = within(studio).getByRole('button', { name: 'remote.open_new_window' })
    fireEvent.click(button)
    await waitFor(() => expect(toastSpy).toHaveBeenCalledExactlyOnceWith('remote.open_window_failed', { variant: 'danger' }))
    fireEvent.click(button)
    await waitFor(() => expect(openDeviceWindow).toHaveBeenCalledTimes(2))
    expect(switchDevice).not.toHaveBeenCalled()
    expect(reloadWebview).not.toHaveBeenCalled()
    expect(within(menu).getByRole('menuitem', { description: 'remote.current' })).toBe(studio)
  })

  it('固定 remote 档案被占用时提示先关闭窗口', async () => {
    account = 'one'
    openDeviceWindow.mockRejectedValueOnce(new Error('REMOTE_WINDOW_IN_USE'))
    renderSwitcher()
    const menu = await openMenu()
    const studio = await within(menu).findByRole('menuitem', { name: /Studio/ })
    fireEvent.click(within(studio).getByRole('button', { name: 'remote.open_new_window' }))
    await waitFor(() => expect(toastSpy).toHaveBeenCalledExactlyOnceWith('remote.window.in_use', {}))
    expect(switchDevice).not.toHaveBeenCalled()
    expect(reloadWebview).not.toHaveBeenCalled()
  })

  it('新窗口按钮常驻所有机器行：点击只发 remote_open_window，不触发切换', async () => {
    engineMachines = [
      machineOf({ id: 'm1', name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' }),
      machineOf({ id: 'm2', name: 'beta', state: 'disconnected' }),
    ]
    renderSwitcher()
    const menu = await openMenu()
    const buttons = within(menu).getAllByRole('button', { name: 'remote.open_new_window' })
    expect(buttons).toHaveLength(2)
    fireEvent.click(buttons[0]!)
    await waitFor(() => expect(invokeSpy).toHaveBeenCalledWith('remote_open_window', { machineId: 'm1' }))
    expect(within(menu).queryByText('remote.disconnect_active')).toBeNull()
    fireEvent.keyDown(menu, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull())
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('remote.local')
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
  })

  it('未连接机器的新窗口按钮：先等连接成功再开新窗口', async () => {
    engineMachines = [machineOf({ id: 'm2', name: 'beta', state: 'disconnected' })]
    renderSwitcher()
    const menu = await openMenu()
    fireEvent.click(within(menu).getByRole('button', { name: 'remote.open_new_window' }))
    await waitFor(() => expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(1))
    await waitFor(() => expect(invokeSpy).toHaveBeenCalledWith('remote_open_window', { machineId: 'm2' }))
    fireEvent.keyDown(menu, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull())
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toContain('remote.local')
    expect(screen.queryByRole('dialog')).toBeNull()
  })
})
