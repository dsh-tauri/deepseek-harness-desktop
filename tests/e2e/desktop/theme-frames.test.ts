import { JSDOM } from 'jsdom'
import { describe, expect, it } from 'vitest'
import { expectThemeCanvas, readCanvas, recordThemeFrames } from './theme-frames'

const GLOBAL_KEYS = ['window', 'document', 'getComputedStyle', 'requestAnimationFrame', 'location'] as const

function createWindow(bodyHtml: string, bodyStyle = 'background-color: rgba(0, 0, 0, 0)'): Window {
  const dom = new JSDOM(`<!doctype html><html><body style="${bodyStyle}">${bodyHtml}</body></html>`)
  Object.defineProperty(dom.window.document, 'readyState', { configurable: true, get: () => 'complete' })
  return dom.window as unknown as Window
}

function withWindow<T>(win: Window, run: () => T): T {
  const holder = globalThis as Record<string, unknown>
  const previous = GLOBAL_KEYS.map(key => holder[key])
  holder.window = win
  holder.document = win.document
  holder.getComputedStyle = win.getComputedStyle.bind(win)
  holder.requestAnimationFrame = typeof win.requestAnimationFrame === 'function' ? win.requestAnimationFrame.bind(win) : () => 0
  holder.location = win.location
  try {
    return run()
  }
  finally {
    GLOBAL_KEYS.forEach((key, index) => {
      holder[key] = previous[index]
    })
  }
}

function recordOnce(win: Window) {
  const callbacks: FrameRequestCallback[] = []
  win.requestAnimationFrame = (callback) => {
    callbacks.push(callback)
    return callbacks.length
  }
  return withWindow(win, () => {
    recordThemeFrames()
    expect(callbacks).toHaveLength(1)
    callbacks[0](0)
    return win.__dshThemeFrames
  })
}

describe('theme canvas sampling', () => {
  it('reads the upstream boot page while darwin body is transparent and AppFrame is not mounted', () => {
    const win = createWindow('<div id="root"><div data-dsh-boot style="background-color: rgb(255, 255, 255)"></div></div>')
    expect(withWindow(win, readCanvas)).toBe('rgb(255, 255, 255)')
  })

  it('records a settled boot-page frame as the persisted light canvas', () => {
    const win = createWindow('<div id="root"><div data-dsh-boot style="background-color: rgb(255, 255, 255)"></div></div><div data-dsh-shell-host data-theme="light"></div>')
    win.document.documentElement.dataset.dsThemeSource = 'light'
    const frames = recordOnce(win)
    expect(frames).toEqual([expect.objectContaining({
      canvas: 'rgb(255, 255, 255)',
      body: 'rgba(0, 0, 0, 0)',
      hostTheme: 'light',
      source: 'light',
      ready: 'complete',
    })])
    expect(() => expectThemeCanvas(frames, 'rgb(255, 255, 255)', 'fixture')).not.toThrow()
  })

  it('prefers the mounted center column over the boot page', () => {
    const win = createWindow('<div class="pI_x6G_centerCol" style="background-color: rgb(21, 21, 23)"></div><div data-dsh-boot style="background-color: rgb(255, 255, 255)"></div>')
    expect(withWindow(win, readCanvas)).toBe('rgb(21, 21, 23)')
  })

  it('keeps an opaque body as the canvas before checking other layers', () => {
    const win = createWindow('<div data-dsh-boot style="background-color: rgb(21, 21, 23)"></div>', 'background-color: rgb(255, 255, 255)')
    expect(withWindow(win, readCanvas)).toBe('rgb(255, 255, 255)')
  })

  it('rejects a boot page painted with the opposite theme', () => {
    const win = createWindow('<div id="root"><div data-dsh-boot style="background-color: rgb(21, 21, 23)"></div></div>')
    const frames = recordOnce(win)
    expect(frames[0]?.canvas).toBe('rgb(21, 21, 23)')
    expect(() => expectThemeCanvas(frames, 'rgb(255, 255, 255)', 'fixture')).toThrow(/不能出现非持久主题的画布帧/)
  })

  it('still reports an empty canvas when no paint layer exists', () => {
    const win = createWindow('')
    expect(withWindow(win, readCanvas)).toBe('')
    const frames = recordOnce(win)
    expect(frames[0]?.canvas).toBe('')
    expect(() => expectThemeCanvas(frames, 'rgb(255, 255, 255)', 'fixture')).toThrow(/落定后画布必须是持久主题色/)
  })
})
