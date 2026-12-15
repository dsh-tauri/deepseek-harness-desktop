// @vitest-environment jsdom
import { runInNewContext } from 'node:vm'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { mountDeviceGuest } from './device-guest'

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke }))

const reservation = { lease: 'lease-one', partition: 'isolated-one' }
const origin = 'https://device.example:8443'
const base = `${origin}/__remote/session-bootstrap`
const ticket = 'test-ticket-only'
const grant = vi.fn()

beforeEach(() => {
  vi.useFakeTimers()
  grant.mockReset().mockResolvedValue({ url: `${origin}/`, browserGrant: ticket, expiresAt: Date.now() + 60000 })
  invoke.mockReset().mockImplementation(async (command) => {
    switch (command) {
      case 'acquire_browser_guest': return reservation
      case 'connect_remote_device_window': return grant()
      case 'close_remote_device_window':
      case 'release_browser_guest': return undefined
      default: throw new Error(`Unexpected native command: ${command}`)
    }
  })
})

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
})

async function mount() {
  const container = document.createElement('div')
  const failure = vi.fn()
  const dispose = mountDeviceGuest(container, failure)
  await vi.advanceTimersByTimeAsync(0)
  const guest = Object.assign(container.querySelector<HTMLElement>('webview')!, {
    loadURL: vi.fn<(url: string, options: { baseURLForDataURL: string }) => Promise<void>>().mockResolvedValue(undefined),
    executeJavaScript: vi.fn<(script: string) => Promise<void>>().mockResolvedValue(undefined),
    stop: vi.fn(),
  })
  function emit(name: string, fields: Record<string, unknown> = {}) {
    guest.dispatchEvent(Object.assign(new Event(name), fields))
  }
  async function ready() {
    emit('dom-ready')
    await vi.advanceTimersByTimeAsync(0)
  }
  function expectClosed() {
    expect(container.childElementCount).toBe(0)
    expect(invoke.mock.calls).toEqual([
      ['acquire_browser_guest', { workspace: expect.any(String) }],
      ['connect_remote_device_window'],
      ['close_remote_device_window'],
      ['release_browser_guest', { lease: reservation.lease }],
    ])
  }
  return { guest, failure, dispose, emit, ready, expectClosed }
}

describe('独立 Remote 窗口授权', () => {
  it('只向同源换票页提交一次授权，根页 200 后才显示，重复销毁只释放一次', async () => {
    const { guest, ready, emit, dispose, failure, expectClosed } = await mount()
    expect(guest.getAttribute('partition')).toBe(reservation.partition)
    expect(guest.getAttribute('src')).toBe(`about:blank#${reservation.lease}`)
    expect(grant).not.toHaveBeenCalled()
    await ready()
    await ready()
    expect(guest.loadURL).toHaveBeenCalledOnce()
    const [url, options] = guest.loadURL.mock.calls[0]!
    expect(options).toEqual({ baseURLForDataURL: base })
    expect(decodeURIComponent(url)).not.toContain(ticket)
    const html = decodeURIComponent(url.slice(url.indexOf(',') + 1))
    const document = new DOMParser().parseFromString(html, 'text/html')
    const form = document.forms[0]!
    const submit = vi.spyOn(form, 'submit').mockImplementation(() => {})
    expect(form.method).toBe('post')
    expect(form.getAttribute('action')).toBe('/__remote/session')
    expect(guest.executeJavaScript).toHaveBeenCalledOnce()
    const [script] = guest.executeJavaScript.mock.calls[0]!
    for (const href of ['https://other.example/__remote/session-bootstrap', `${origin}/`]) {
      runInNewContext(script, { document, location: new URL(href) })
      expect(new FormData(form).get('browserGrant')).toBe('')
      expect(submit).not.toHaveBeenCalled()
    }
    runInNewContext(script, { document, location: new URL(base) })
    expect(submit).toHaveBeenCalledOnce()
    expect(new FormData(form).get('browserGrant')).toBe(ticket)
    expect(guest.style.visibility).toBe('hidden')
    emit('did-navigate', { url: `${origin}/`, httpResponseCode: 200 })
    expect(guest.style.visibility).toBe('visible')
    expect(guest.style.pointerEvents).toBe('auto')
    await vi.advanceTimersByTimeAsync(120000)
    dispose()
    dispose()
    expect(failure).not.toHaveBeenCalled()
    expectClosed()
  })

  it('换票页加载期间授权过期，不注入票据', async () => {
    const { guest, ready, failure, expectClosed } = await mount()
    guest.loadURL.mockImplementationOnce(async () => {
      vi.setSystemTime(Date.now() + 60000)
    })
    await ready()
    expect(guest.executeJavaScript).not.toHaveBeenCalled()
    expect(failure).toHaveBeenCalledExactlyOnceWith('REMOTE_AUTH_FAILED')
    expectClosed()
  })

  it.each(['did-start-navigation', 'did-redirect-navigation'])('%s 主框架跳到其他源立即停止并释放', async (event) => {
    const { guest, ready, emit, failure, expectClosed } = await mount()
    await ready()
    emit(event, { url: 'https://device.example/', isMainFrame: true })
    expect(guest.stop).toHaveBeenCalledOnce()
    expect(failure).toHaveBeenCalledExactlyOnceWith('REMOTE_AUTH_FAILED')
    expectClosed()
  })

  it.each([
    { url: `${origin}/`, httpResponseCode: 410 },
    { url: `${origin}/__remote/session`, httpResponseCode: 200 },
    { url: 'https://other.example/', httpResponseCode: 200 },
  ])('拒绝首次导航 $url ($httpResponseCode)，不显示错误页面', async (navigation) => {
    const { guest, ready, emit, failure, expectClosed } = await mount()
    await ready()
    emit('did-navigate', navigation)
    expect(guest.style.visibility).toBe('hidden')
    expect(failure).toHaveBeenCalledExactlyOnceWith('REMOTE_AUTH_FAILED')
    expectClosed()
  })

  it('取消后迟到的授权不会再加载页面或重复释放', async () => {
    const pending = Promise.withResolvers<unknown>()
    grant.mockReturnValueOnce(pending.promise)
    const { guest, ready, dispose, failure, expectClosed } = await mount()
    await ready()
    dispose()
    pending.resolve({ url: `${origin}/`, browserGrant: ticket, expiresAt: Date.now() + 60000 })
    await vi.advanceTimersByTimeAsync(120000)
    expect(guest.loadURL).not.toHaveBeenCalled()
    expect(guest.executeJavaScript).not.toHaveBeenCalled()
    expect(failure).not.toHaveBeenCalled()
    expectClosed()
  })

  it('分区申请期间取消，迟到的租约只归还一次，不再请求授权', async () => {
    const pending = Promise.withResolvers<typeof reservation>()
    invoke.mockReturnValueOnce(pending.promise)
    const container = document.createElement('div')
    const failure = vi.fn()
    const dispose = mountDeviceGuest(container, failure)
    dispose()
    pending.resolve(reservation)
    await vi.advanceTimersByTimeAsync(120000)
    expect(container.childElementCount).toBe(0)
    expect(failure).not.toHaveBeenCalled()
    expect(invoke.mock.calls).toEqual([
      ['acquire_browser_guest', { workspace: expect.any(String) }],
      ['close_remote_device_window'],
      ['release_browser_guest', { lease: reservation.lease }],
    ])
  })

  it('换票超时后停止等待，迟到的加载失败不重复提示', async () => {
    const { ready, emit, failure, expectClosed } = await mount()
    await ready()
    await vi.advanceTimersByTimeAsync(30000)
    emit('did-fail-load', { isMainFrame: true })
    expect(failure).toHaveBeenCalledExactlyOnceWith('RPC_TIMEOUT')
    expectClosed()
  })

  it('取消换票后迟到的根页 200 不再显示已销毁的页面', async () => {
    const { guest, ready, emit, dispose, failure, expectClosed } = await mount()
    await ready()
    dispose()
    emit('did-navigate', { url: `${origin}/`, httpResponseCode: 200 })
    expect(guest.style.visibility).toBe('hidden')
    expect(failure).not.toHaveBeenCalled()
    expectClosed()
  })

  it('并行授权被拒时保留错误码，不降级到当前窗口切换', async () => {
    grant.mockRejectedValueOnce('PARALLEL_CONNECTIONS_UNSUPPORTED')
    const { guest, ready, failure, expectClosed } = await mount()
    await ready()
    expect(failure).toHaveBeenCalledExactlyOnceWith('PARALLEL_CONNECTIONS_UNSUPPORTED')
    expect(guest.loadURL).not.toHaveBeenCalled()
    expectClosed()
  })
})
