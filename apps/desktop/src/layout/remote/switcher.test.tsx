// @vitest-environment jsdom
import type { ComponentProps } from 'react'
import type { RemoteMachineRow } from '@/hooks/use-remote'
import type { RemoteSelection } from '@/hooks/use-remote-devices'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from '@testing-library/react'
import { useState } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { queryKeys } from '@/config/query-keys'
import { useDshStyle } from '@/hooks/use-dsh-style'
import { DeviceView } from './device-view'
import { RemoteSwitcher } from './switcher'

vi.mock('@/store', () => ({ store: { harness: {} } }))
vi.mock('valtio-define', () => ({ useStore: (value: unknown) => value }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string, params?: Record<string, unknown>) => params?.name !== undefined ? `${key}:${String(params.name)}` : key }),
}))
const toastSpy = vi.fn()
const manageSpy = vi.fn()
const changeSpy = vi.fn<(url: string, tint: string | null) => void>()
const { windowInfo } = vi.hoisted(() => ({ windowInfo: { label: 'main' } }))
const invokeSpy = vi.fn<(command: string, args?: { method?: string, payload?: unknown, machineId?: string, url?: string, list?: boolean }) => Promise<unknown>>()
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

async function expectReleased(guest: HTMLElement) {
  await waitFor(() => {
    expect(guest.isConnected).toBe(false)
    expect(invokeSpy).toHaveBeenCalledWith('release_browser_guest', { lease: 'test-lease' })
  })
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
  invokeSpy.mockReset()
  windowInfo.label = 'main'
  engineMachines = []
  engineEnabled = true
  engineUnreachable = false
  account = null
  studioName = 'Studio'
  eventItems = []
  invokeSpy.mockImplementation(async (command, args) => {
    if (command === 'get_remote_devices') {
      if (account instanceof Error)
        throw account
      return account && {
        scope: account,
        devices: args?.list
          ? [
              { name: studioName, url: 'https://remote.example/app/remote/studio', online: true },
              { name: 'Lab', url: 'https://remote.example/app/remote/lab', online: false },
            ]
          : [],
      }
    }
    if (command === 'acquire_browser_guest')
      return { partition: 'isolated', lease: 'test-lease' }
    if (command === 'release_browser_guest')
      return undefined
    if (command === 'remote_open_window')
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

function DeviceSwitcher() {
  const [current, setCurrent] = useState<RemoteSelection | null>(null)
  return (
    <QueryClientProvider client={queryClient}>
      <RemoteSwitcher onChange={changeSpy} selection={{ current, select: setCurrent }} />
      {current && <DeviceView device={current} onClose={() => setCurrent(null)} />}
    </QueryClientProvider>
  )
}

describe('账号设备联动 DS Harness Remote', () => {
  it('账号设备排在本地与 SSH 之间并显示在线状态，同窗切换时同步图标', async () => {
    account = 'one'
    engineMachines = [machineOf({ name: 'alpha', state: 'connected', tunnelBaseUrl: 'http://127.0.0.1:4001' })]
    render(<DeviceSwitcher />)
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
    expect(within(device).queryByRole('button')).toBeNull()
    fireEvent.click(device)
    const guest = await screen.findByLabelText('Studio')
    expect(guest.getAttribute('partition')).toBe('isolated')
    expect(guest.getAttribute('src')).toBe('about:blank#test-lease')
    expect(screen.getByText('remote.loading')).toBeTruthy()
    const navigation = Promise.withResolvers<void>()
    const loadURL = vi.fn(() => navigation.promise)
    const initialTheme = Promise.withResolvers<void>()
    const executeJavaScript = vi.fn(() => initialTheme.promise)
    Object.assign(guest, { loadURL, executeJavaScript })
    fireEvent(guest, new Event('dom-ready'))
    fireEvent(guest, new Event('dom-ready'))
    expect(loadURL).toHaveBeenCalledExactlyOnceWith('https://remote.example/app/remote/studio')
    expect(screen.getByText('remote.loading')).toBeTruthy()
    expect(executeJavaScript).not.toHaveBeenCalled()
    const style = renderHook(() => useDshStyle())
    act(() => style.result.current[1]({ colorScheme: 'dark' }))
    await act(async () => navigation.resolve())
    expect(executeJavaScript).toHaveBeenCalledWith(expect.stringContaining('dsh.remote.theme'))
    expect(executeJavaScript).toHaveBeenLastCalledWith(expect.stringContaining('newValue: \'dark\''))
    act(() => style.result.current[1]({ colorScheme: 'light' }))
    expect(screen.getByText('remote.loading')).toBeTruthy()
    await act(async () => initialTheme.resolve())
    expect(screen.queryByText('remote.loading')).toBeNull()
    expect(executeJavaScript).toHaveBeenLastCalledWith(expect.stringContaining('newValue: \'light\''))
    expect(screen.getByLabelText('Studio')).toBe(guest)
    act(() => style.result.current[1]({}))
    expect(iconOf(trigger)).toBe(iot)
    const updated = await openMenu(trigger)
    expect(within(updated).getByText('remote.current').closest('[role="menuitem"]')?.textContent).toContain('Studio')
    fireEvent.click(within(updated).getByText('Lab'))
    expect(await screen.findByLabelText('Lab')).not.toBe(guest)
    expect(screen.getByText('remote.loading')).toBeTruthy()
    await expectReleased(guest)
    expect(trigger.textContent).toBe('Lab')
    expect(invokeSpy.mock.calls.map(([command]) => command)).not.toContain('remote_open_window')
    expect(requests('POST /api/tauri/remote/machines/connect')).toHaveLength(0)
    await selectMachine('alpha')
    expect(document.querySelector('webview')).toBeNull()
    expect(iconOf(trigger)).toBe(ssh)
    expect(changeSpy).toHaveBeenLastCalledWith('http://127.0.0.1:4001', null)
    await selectMachine('Studio')
    const lastGuest = await screen.findByLabelText('Studio')
    invokeSpy.mockClear()
    await selectMachine('remote.local')
    await expectReleased(lastGuest)
    expect(iconOf(trigger)).toBe(local)
    expect(changeSpy).toHaveBeenLastCalledWith('', null)
  })

  it('主题同步失败后仍显示网页，目录改名和重选只更新名称，不重建网页', async () => {
    account = 'one'
    render(<DeviceSwitcher />)
    await selectMachine('Studio')
    const guest = await screen.findByLabelText('Studio')
    const loadURL = vi.fn().mockResolvedValue(undefined)
    Object.assign(guest, { loadURL, executeJavaScript: vi.fn().mockRejectedValue(new Error('theme unavailable')) })
    fireEvent(guest, new Event('dom-ready'))
    await waitFor(() => expect(screen.queryByText('remote.loading')).toBeNull())
    studioName = 'Renamed'
    const trigger = screen.getByRole('button', { name: 'remote.switcher' })
    const menu = await openMenu(trigger)
    const item = await within(menu).findByText('Renamed')
    await waitFor(() => expect(trigger.textContent).toBe('Renamed'))
    fireEvent.click(item)
    await waitFor(() => expect(menu.isConnected).toBe(false))
    expect(screen.getByLabelText('Renamed')).toBe(guest)
    expect(loadURL).toHaveBeenCalledTimes(1)
    expect(invokeSpy).not.toHaveBeenCalledWith('release_browser_guest', expect.anything())
  })

  it('网页加载失败保留原视图并释放隔离分区的租约', async () => {
    account = 'one'
    engineEnabled = false
    render(<DeviceSwitcher />)
    await selectMachine('Studio')
    const guest = await screen.findByLabelText('Studio')
    Object.assign(guest, { loadURL: vi.fn().mockRejectedValue(new Error('offline')) })
    fireEvent(guest, new Event('dom-ready'))
    await expectReleased(guest)
    expect(screen.queryByLabelText('Studio')).toBeNull()
    expect(screen.queryByText('remote.loading')).toBeNull()
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toBe('remote.local')
    expect(toastSpy).toHaveBeenCalledWith('remote.connect_failed', {})
  })

  it('账号刷新失败和恢复保留原网页，确认换号后才释放旧会话', async () => {
    account = 'one'
    render(<DeviceSwitcher />)
    await selectMachine('Studio')
    const guest = await screen.findByLabelText('Studio')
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
    expect(screen.queryByLabelText('Studio')).toBe(guest)
    account = 'one'
    await refreshAccount()
    expect(queryClient.getQueryState(queryKeys.remoteAccount)?.status).toBe('success')
    expect(screen.queryByLabelText('Studio')).toBe(guest)
    expect(invokeSpy).not.toHaveBeenCalledWith('release_browser_guest', expect.anything())

    account = 'two'
    await refreshAccount()
    vi.useRealTimers()
    await expectReleased(guest)
    expect(screen.getByRole('button', { name: 'remote.switcher' }).textContent).toBe('remote.local')
  })

  it('未启用 SSH 也能登录后选机，退出后销毁网页并隐藏账号设备', async () => {
    engineEnabled = false
    render(<DeviceSwitcher />)
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.remoteAccount)).toBeNull())
    expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull()
    account = 'one'
    fireEvent(window, new Event('focus'))
    await selectMachine('Lab')
    const guest = await screen.findByLabelText('Lab')
    account = null
    fireEvent(window, new Event('focus'))
    await expectReleased(guest)
    expect(document.querySelector('webview')).toBeNull()
    expect(screen.queryByRole('button', { name: 'remote.switcher' })).toBeNull()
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
