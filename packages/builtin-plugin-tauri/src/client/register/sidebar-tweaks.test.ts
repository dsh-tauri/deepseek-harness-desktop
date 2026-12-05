// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { sidebarTweaksFeature } from './sidebar-tweaks'

const mocks = vi.hoisted(() => ({
  mount: vi.fn(() => ({ setAttribute: vi.fn(), unmount: vi.fn() })),
}))

vi.mock('../modules/css-render', () => ({
  CssRender: () => ({
    c: () => ({ mount: mocks.mount, unmount: vi.fn() }),
  }),
}))

let dispose: (() => void) | undefined

afterEach(() => {
  dispose?.()
  dispose = undefined
  delete document.documentElement.dataset.platform
  vi.clearAllMocks()
})

function mount(): void {
  dispose = sidebarTweaksFeature.call({} as never)
}

describe('sidebar tweaks', () => {
  it('keeps the native DSH collapse toggle on the macOS desktop', () => {
    document.documentElement.dataset.platform = 'darwin'
    mount()
    expect(mocks.mount).not.toHaveBeenCalled()
  })

  it('hides the duplicate collapse toggle outside the macOS desktop', () => {
    mount()
    expect(mocks.mount).toHaveBeenCalledTimes(1)
    expect(mocks.mount).toHaveBeenCalledWith({ id: 'dsh-tauri:sidebar-tweaks', head: true })
  })
})
