// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest'
import { applyDarwinDocument, applyHostedTitlebar, frameMode, isDarwinDesktop, SHELL_NAVBAR_HEIGHT } from './window-frame'

afterEach(() => {
  delete document.documentElement.dataset.platform
  delete document.documentElement.dataset.fullscreen
  delete document.documentElement.dataset.windowsTitlebar
  document.documentElement.style.removeProperty('--dsh-windows-titlebar-height')
  document.documentElement.style.removeProperty('--dsh-frame-chrome-top')
})

describe('applyHostedTitlebar', () => {
  it('reserves the navbar height for the hosted document', () => {
    applyHostedTitlebar(true)
    expect(document.documentElement.hasAttribute('data-windows-titlebar')).toBe(true)
    expect(document.documentElement.style.getPropertyValue('--dsh-windows-titlebar-height')).toBe(`${SHELL_NAVBAR_HEIGHT}px`)
  })

  it('zeroes the chrome-top inset so modal masks cover the navbar', () => {
    // DSH 的模态遮罩用 inset: var(--dsh-frame-chrome-top) 让出原生标题栏；壳层导航栏
    // 属于内容区，遮罩必须盖住它，否则弹窗打开时导航栏仍露在外面且可点击。
    applyHostedTitlebar(true)
    expect(document.documentElement.style.getPropertyValue('--dsh-frame-chrome-top')).toBe('0px')
  })

  it('never touches the native shell page', () => {
    applyHostedTitlebar(false)
    expect(document.documentElement.hasAttribute('data-windows-titlebar')).toBe(false)
  })
})

describe('applyDarwinDocument', () => {
  it('marks the document as the macOS desktop and mirrors fullscreen', () => {
    document.documentElement.dataset.platform = 'darwin'
    applyDarwinDocument(false)
    expect(isDarwinDesktop()).toBe(true)
    expect(document.documentElement.hasAttribute('data-fullscreen')).toBe(false)
    applyDarwinDocument(true)
    expect(document.documentElement.getAttribute('data-fullscreen')).toBe('true')
    applyDarwinDocument(false)
    expect(document.documentElement.hasAttribute('data-fullscreen')).toBe(false)
  })

  it('clears the shell navbar reservation instead of reserving 44px', () => {
    document.documentElement.dataset.platform = 'darwin'
    applyHostedTitlebar(true)
    applyDarwinDocument(true)
    expect(document.documentElement.hasAttribute('data-windows-titlebar')).toBe(false)
    expect(document.documentElement.style.getPropertyValue('--dsh-windows-titlebar-height')).toBe('')
    expect(document.documentElement.style.getPropertyValue('--dsh-frame-chrome-top')).toBe('')
  })

  it('leaves a non-macOS document untouched', () => {
    applyDarwinDocument(true)
    expect(document.documentElement.dataset.platform).toBeUndefined()
    expect(document.documentElement.hasAttribute('data-fullscreen')).toBe(false)
  })
})

describe('frameMode', () => {
  it('stays off without the native frame flag', () => {
    expect(frameMode(false)).toBe('')
    expect(frameMode(true)).toBe('')
  })

  it('flattens while maximized or fullscreen', () => {
    ;(window as Window & { __DSH_FRAME__?: boolean }).__DSH_FRAME__ = true
    try {
      expect(frameMode(false)).toBe('border')
      expect(frameMode(true)).toBe('flat')
      expect(frameMode(false, true)).toBe('flat')
    }
    finally {
      delete (window as Window & { __DSH_FRAME__?: boolean }).__DSH_FRAME__
    }
  })
})

describe('hosted titlebar and drag band', () => {
  it('reserves the navbar strip through the titlebar variable', () => {
    applyHostedTitlebar(true)
    expect(document.documentElement.style.getPropertyValue('--dsh-windows-titlebar-height')).toBe(`${SHELL_NAVBAR_HEIGHT}px`)
  })
})
