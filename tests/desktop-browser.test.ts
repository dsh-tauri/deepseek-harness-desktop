import { readFileSync } from 'node:fs'
import { runInNewContext } from 'node:vm'
import { describe, expect, it, vi } from 'vitest'

const script = readFileSync(new URL('../apps/desktop/src-tauri/src/desktop/browser.js.inc', import.meta.url), 'utf8')

function setup(notification?: unknown) {
  let callback: ((event: { payload: unknown }) => void) | undefined
  const invoke = vi.fn(async (command: string, _args?: unknown): Promise<unknown> => {
    if (command === 'plugin:event|listen')
      return 7
    if (command === 'acquire_browser_guest')
      return { lease: 'lease-a', partition: 'partition-a' }
  })
  const ipc = {
    invoke,
    transformCallback: vi.fn((handler: typeof callback) => {
      callback = handler
      return 42
    }),
    unregisterCallback: vi.fn(),
    metadata: { currentWebview: { label: 'harness-1' } },
  }
  const window = { __TAURI_INTERNALS__: ipc, dshDesktop: { existing: true }, Notification: notification } as {
    [key: string]: unknown
    Notification: typeof Notification
    __TAURI_INTERNALS__: typeof ipc
    dshDesktop: {
      existing: boolean
      protocolVersion: number
      deviceInfo: () => Promise<string>
      browser: {
        acquire: (workspace: string) => Promise<{ lease: string, partition: string }>
        release: (lease: string) => Promise<void>
        onOpenRequested: (lease: string, listener: (url: string) => void) => () => void
      }
    }
    dshDesktopBoot?: unknown
  }
  const document = {
    documentElement: { dataset: { platform: 'darwin' } },
    hasFocus: () => true,
  }
  const warn = vi.fn()
  runInNewContext(script, { window, navigator: { userAgent: 'desktop-test' }, console: { ...console, warn }, crypto, document, Event })
  return {
    window,
    ipc,
    document,
    warn,
    dispatch: (lease: string, url: string) => callback?.({ payload: { lease, url } }),
    dispatchRaw: (payload: unknown) => callback?.({ payload }),
  }
}

describe('desktop web notifications', () => {
  it('closes only the requested notification once, after its delivery completes', async () => {
    const { window, ipc } = setup(class {})
    window.__DSH_NOTIFICATIONS_AVAILABLE__ = true
    const delivery = Promise.withResolvers<boolean>()
    ipc.invoke.mockReturnValueOnce(delivery.promise).mockResolvedValueOnce(true)
    const first = new window.Notification('first', { body: 'done', tag: 'task' })
    const second = new window.Notification('second', { tag: 'task' })
    const closed = vi.fn()
    first.onclose = closed
    first.close()
    first.close()
    await Promise.resolve()

    expect(ipc.invoke).toHaveBeenCalledTimes(2)
    const [firstId, secondId] = ipc.invoke.mock.calls.map(([, args]) => (args as { options: { id: number } }).options.id)
    expect(firstId).toBeLessThan(0)
    expect(secondId).not.toBe(firstId)
    expect(ipc.invoke).toHaveBeenCalledWith('plugin:notifications|notify', {
      options: expect.objectContaining({ id: firstId, title: 'first', body: 'done' }),
    })
    delivery.resolve(true)
    await vi.waitFor(() => expect(closed).toHaveBeenCalledOnce())
    expect(ipc.invoke).toHaveBeenCalledTimes(3)
    expect(ipc.invoke).toHaveBeenLastCalledWith('plugin:notifications|remove_active', { notifications: [{ id: firstId }] })
    second.close()
    await vi.waitFor(() => expect(ipc.invoke).toHaveBeenLastCalledWith('plugin:notifications|remove_active', { notifications: [{ id: secondId }] }))
  })

  it('reports failed delivery without trying to remove an undelivered notification', async () => {
    const { window, ipc } = setup(class {})
    window.__DSH_NOTIFICATIONS_AVAILABLE__ = true
    ipc.invoke.mockRejectedValueOnce(new Error('permission denied'))
    const notice = new window.Notification('task')
    const failed = vi.fn()
    notice.onerror = failed
    notice.close()
    await vi.waitFor(() => expect(failed).toHaveBeenCalledOnce())
    expect(ipc.invoke).toHaveBeenCalledTimes(1)
  })

  it('allows another close attempt after native removal fails', async () => {
    const { window, ipc, warn } = setup(class {})
    window.__DSH_NOTIFICATIONS_AVAILABLE__ = true
    const error = new Error('removal failed')
    ipc.invoke.mockResolvedValueOnce(true).mockRejectedValueOnce(error)
    const notice = new window.Notification('task')
    const closed = vi.fn()
    notice.onclose = closed
    notice.close()
    await vi.waitFor(() => expect(warn).toHaveBeenCalledWith(expect.any(String), error))
    expect(closed).not.toHaveBeenCalled()
    notice.close()
    await vi.waitFor(() => expect(closed).toHaveBeenCalledOnce())
    expect(ipc.invoke.mock.calls[2]).toEqual(ipc.invoke.mock.calls[1])
  })

  it('retains the Tauri permission API and fallback delivery when the native plugin is unavailable', async () => {
    class SendOnly {
      static permission: NotificationPermission = 'default'
      static requestPermission = vi.fn(async () => 'granted')
    }
    const { window, ipc } = setup(SendOnly)
    SendOnly.permission = 'granted'
    expect(window.Notification.permission).toBe('granted')
    await expect(window.Notification.requestPermission()).resolves.toBe('granted')
    expect(SendOnly.requestPermission).toHaveBeenCalledOnce()

    const notice = new window.Notification('fallback')
    notice.close()
    await vi.waitFor(() => expect(ipc.invoke).toHaveBeenCalledTimes(2))
    const { options } = ipc.invoke.mock.calls[0][1] as { options: { id: number } }
    expect(ipc.invoke).toHaveBeenCalledWith('plugin:notification|notify', { options: { title: 'fallback', id: expect.any(Number) } })
    expect(ipc.invoke).toHaveBeenLastCalledWith('plugin:notification|remove_active', { notifications: [{ id: options.id }] })
  })

  it('preserves a Notification implementation that already supports close', () => {
    class CompleteNotification {
      close() {}
    }
    const { window } = setup(CompleteNotification)
    expect(window.Notification).toBe(CompleteNotification)
  })
})

describe('official desktop browser bridge', () => {
  it('exposes the versioned carrier before clients start and preserves existing capabilities', async () => {
    const { window } = setup()
    expect(window.dshDesktop.protocolVersion).toBe(1)
    expect(window.dshDesktop.existing).toBe(true)
    expect(await window.dshDesktop.deviceInfo()).toBe('desktop-test')
    expect(window.dshDesktopBoot).toBeUndefined()
  })

  it('subscribes to owner events before acquiring one guest and reuses the subscription', async () => {
    const { window, ipc } = setup()
    expect(await window.dshDesktop.browser.acquire('workspace-a')).toEqual({ lease: 'lease-a', partition: 'partition-a' })
    await window.dshDesktop.browser.acquire('workspace-b')
    expect(ipc.invoke.mock.calls).toEqual([
      ['plugin:event|listen', { event: 'dsh-browser-open-requested', target: { kind: 'Webview', label: 'harness-1' }, handler: 42 }],
      ['acquire_browser_guest', { workspace: 'workspace-a' }],
      ['acquire_browser_guest', { workspace: 'workspace-b' }],
    ])
  })

  it('delivers links only to subscribed leases and clears subscriptions after release', async () => {
    const { window, ipc, dispatch } = setup()
    const browser = window.dshDesktop.browser
    await browser.acquire('workspace-a')
    const listener = vi.fn()
    const removed = vi.fn()
    browser.onOpenRequested('lease-a', listener)
    const off = browser.onOpenRequested('lease-a', removed)
    off()
    dispatch('other', 'https://wrong.test/')
    dispatch('lease-a', 'https://example.test/')
    expect(listener.mock.calls).toEqual([['https://example.test/']])
    expect(removed).not.toHaveBeenCalled()
    await browser.release('lease-a')
    expect(ipc.invoke).toHaveBeenLastCalledWith('release_browser_guest', { lease: 'lease-a' })
    dispatch('lease-a', 'https://late.test/')
    expect(listener).toHaveBeenCalledTimes(1)
  })

  it('propagates subscription errors without acquiring and permits retry', async () => {
    const { window, ipc } = setup()
    ipc.invoke.mockRejectedValueOnce(new Error('listen denied'))
    await expect(window.dshDesktop.browser.acquire('workspace-a')).rejects.toThrow('listen denied')
    expect(ipc.invoke).toHaveBeenCalledTimes(1)
    expect(ipc.unregisterCallback).toHaveBeenCalledWith(42)
    await window.dshDesktop.browser.acquire('workspace-a')
    expect(ipc.invoke).toHaveBeenLastCalledWith('acquire_browser_guest', { workspace: 'workspace-a' })
  })
})

describe('desktop shortcuts bridge', () => {
  it('forwards get/edit/recording/closeWindow to the native commands', async () => {
    const { window, ipc } = setup() as never as { window: { dshDesktop: { shortcuts: any, keyboard: any } }, ipc: { invoke: ReturnType<typeof vi.fn> } }
    await window.dshDesktop.shortcuts.get([{ id: 'page.close' }])
    await window.dshDesktop.shortcuts.edit({ type: 'reset-all' }, 'rev-1')
    await window.dshDesktop.shortcuts.recording(true)
    await window.dshDesktop.keyboard.closeWindow('rev-1')
    expect(ipc.invoke).toHaveBeenCalledWith('shortcuts_get', { definitions: [{ id: 'page.close' }] })
    expect(ipc.invoke).toHaveBeenCalledWith('shortcuts_edit', { edit: { type: 'reset-all' }, revision: 'rev-1' })
    expect(ipc.invoke).toHaveBeenCalledWith('shortcuts_recording', { active: true })
    expect(ipc.invoke).toHaveBeenCalledWith('shortcuts_close_window', { revision: 'rev-1' })
  })

  it('subscribes native input through the webview event channel and dispatches payloads', async () => {
    const { window, ipc, dispatchRaw } = setup() as never as {
      window: { dshDesktop: { keyboard: any } }
      ipc: { invoke: ReturnType<typeof vi.fn> }
      dispatchRaw: (payload: unknown) => void
    }
    const listener = vi.fn()
    const off = window.dshDesktop.keyboard.subscribe(listener)
    await vi.waitFor(() => {
      const listened = ipc.invoke.mock.calls.some(([command, args]) => command === 'plugin:event|listen'
        && (args as { event?: string }).event === 'dsh-shortcuts-input')
      expect(listened).toBe(true)
    })
    const event = { key: 'k', modifiers: ['Meta'] }
    dispatchRaw(event)
    expect(listener).toHaveBeenCalledExactlyOnceWith(event)
    off()
    dispatchRaw(event)
    expect(listener).toHaveBeenCalledOnce()
  })

  it('keeps both namespaces absent until the document is marked as a desktop view', () => {
    const { window, document } = setup() as never as {
      window: { dshDesktop: { keyboard?: unknown, shortcuts?: unknown } }
      document: { documentElement: { dataset: { platform?: string } } }
    }
    expect(window.dshDesktop.keyboard).toBeDefined()
    delete document.documentElement.dataset.platform
    expect(window.dshDesktop.keyboard).toBeUndefined()
    expect(window.dshDesktop.shortcuts).toBeUndefined()
    document.documentElement.dataset.platform = 'darwin'
    expect(window.dshDesktop.keyboard).toBeDefined()
    expect(window.dshDesktop.shortcuts).toBeDefined()
  })
})
