// @vitest-environment jsdom
import type { SettingsTriggerProps } from './settings-trigger'
import { cleanup, render } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { store } from '../store'
import globalStyle, { GLOBAL_STYLE_ID } from '../styles/global.cssr'
import { mountStyle } from '../utils/style'

vi.mock('@deepseek-ai/dsh-client-ui-primitives', () => ({
  Menu: ({ anchor }: { anchor?: unknown }) => createElement('span', { 'data-testid': 'menu' }, anchor as never),
}))

vi.mock('@deepseek-ai/dsh-client-ui-renderer', () => ({
  SlotOutlet: ({ slotKey }: { slotKey: string }) =>
    createElement('div', { 'data-slot': slotKey }, createElement('div', { className: 'accountRoot' }, 'Edwin')),
}))

const { SettingsTrigger } = await import('./settings-trigger')

const sessionsSelector: SettingsTriggerProps['useSessions'] = selector => selector({
  phase: 'ready',
  current: undefined,
  byId: {},
} as never)

let unmountStyle: () => void

beforeEach(() => {
  unmountStyle = mountStyle(globalStyle, GLOBAL_STYLE_ID)
  store.settings.setLauncherAvailable(true)
})

afterEach(() => {
  cleanup()
  store.settings.setLauncherAvailable(false)
  unmountStyle()
  document.body.innerHTML = ''
})

function renderTrigger(wide: boolean): HTMLElement {
  const settingsArea = document.createElement('div')
  settingsArea.className = 'VOzbGW_settingsArea'
  document.body.append(settingsArea)
  render(createElement(SettingsTrigger, { wide, useSessions: sessionsSelector }), { container: settingsArea })
  return settingsArea
}

describe('settingsTrigger 账号行', () => {
  it('宽栏账号行提供插件 compact 入口使用的 triggerRow 锚点与 flex 行样式', () => {
    const area = renderTrigger(true)
    const row = area.querySelector('[class*="settingsArea"] [class*="triggerRow"]')
    const accountRoot = area.querySelector('.accountRoot')

    expect(row).not.toBeNull()
    expect(row!.contains(accountRoot)).toBe(true)
    expect(row?.classList.contains('railRow')).toBe(false)
    const style = getComputedStyle(row!)
    expect(style.display).toBe('flex')
    expect(style.alignItems).toBe('center')
    expect(style.gap).toBe('8px')
    expect(style.width).toBe('100%')
    expect(style.marginTop).toBe('4px')
    expect(style.marginBottom).toBe('4px')
  })

  it('窄栏账号行沿用官方 railRow 宽度与上下间距', () => {
    const area = renderTrigger(false)
    const row = area.querySelector('[class*="settingsArea"] [class*="triggerRow"]')

    expect(row).not.toBeNull()
    expect(row?.classList.contains('railRow')).toBe(true)
    const style = getComputedStyle(row!)
    expect(style.display).toBe('flex')
    expect(style.width).toBe('36px')
    expect(style.marginTop).toBe('8px')
    expect(style.marginBottom).toBe('10px')
  })

  it('官方账号启动器缺失时内置设置入口仍挂在 triggerRow 内', () => {
    store.settings.setLauncherAvailable(false)
    const area = renderTrigger(true)
    const row = area.querySelector('[class*="settingsArea"] [class*="triggerRow"]')

    expect(row).not.toBeNull()
    expect(row?.querySelector('[data-testid="menu"] [data-settings-trigger="dsh-tauri-ui"]')).not.toBeNull()
  })
})
