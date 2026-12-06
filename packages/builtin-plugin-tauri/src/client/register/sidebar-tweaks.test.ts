// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { sidebarTweaksFeature } from './sidebar-tweaks'

const mocks = vi.hoisted(() => ({
  mount: vi.fn(() => ({ setAttribute: vi.fn(), unmount: vi.fn() })),
  selectors: [] as string[],
}))

vi.mock('../modules/css-render', () => ({
  CssRender: () => ({
    c: (selector: unknown) => {
      if (typeof selector === 'string')
        mocks.selectors.push(selector)
      return { mount: mocks.mount, unmount: vi.fn() }
    },
  }),
}))

let dispose: (() => void) | undefined

afterEach(() => {
  dispose?.()
  dispose = undefined
  mocks.selectors.length = 0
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
    expect(mocks.selectors).toContain('[data-sidebar-toggle="true"]')
  })

  it('keeps the sidebar brand row visible outside the macOS desktop', () => {
    mount()
    expect(mocks.selectors.length).toBeGreaterThan(0)
    expect(mocks.selectors.some(selector => selector.includes('brand'))).toBe(false)
  })
})
