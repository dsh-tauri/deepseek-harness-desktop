// @vitest-environment jsdom
import type { ReactNode } from 'react'
import type { SettingsSidebarProps } from './settings-sidebar'
import { cleanup, render } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { store } from '../store'
import globalStyle, { GLOBAL_STYLE_ID } from '../styles/global.cssr'
import { mountStyle } from '../utils/style'

interface SlotOutletCall {
  slotKey: string
  ownerProps: Record<string, unknown>
  opts?: { only?: string, fallback?: ReactNode }
}

const outlets: SlotOutletCall[] = []

vi.mock('@deepseek-ai/dsh-client-ui-primitives', () => ({
  useModalLayer: undefined,
  Input: (props: Record<string, unknown>) => createElement('input', props),
}))

vi.mock('@deepseek-ai/dsh-client-ui-renderer', () => ({
  SlotOutlet: (props: SlotOutletCall) => {
    outlets.push(props)
    if (props.slotKey === 'settings.section.icon' && props.opts?.only === 'unified-provider')
      return createElement('span', { 'data-testid': 'plugin-layer-icon', 'data-size': props.ownerProps.size, 'data-active': String(props.ownerProps.active) })
    if (props.slotKey === 'settings.section')
      return null
    return props.opts?.fallback ?? null
  },
}))

const { SettingsSidebar } = await import('./settings-sidebar')

const sessionsSelector: SettingsSidebarProps['useSessions'] = selector => selector({ phase: 'ready', current: undefined, byId: {} } as never)

let unmountStyle: () => void

beforeEach(() => {
  outlets.length = 0
  unmountStyle = mountStyle(globalStyle, GLOBAL_STYLE_ID)
  store.sections.setRows([
    { id: 'general', order: 0, label: '通用设置' },
    { id: 'unified-provider', order: 15, label: '服务商' },
  ])
  store.settings.openAt('unified-provider')
})

afterEach(() => {
  cleanup()
  store.settings.close()
  store.sections.setRows([])
  unmountStyle()
  document.body.innerHTML = ''
})

function navButtons(): HTMLButtonElement[] {
  return Array.from(document.querySelectorAll('nav button')) as HTMLButtonElement[]
}

describe('settingsSidebar 导航图标', () => {
  it('服务商入口渲染插件在 settings.section.icon 提供的图标，而非通用齿轮', () => {
    render(createElement(SettingsSidebar, { useSessions: sessionsSelector }))
    const buttons = navButtons()
    expect(buttons.map(button => button.textContent)).toEqual(['通用设置', '服务商'])

    const [general, provider] = buttons
    expect(general.querySelector('svg')).not.toBeNull()
    expect(provider.querySelector('[data-testid="plugin-layer-icon"]')).not.toBeNull()
    expect(provider.querySelector('svg')).toBeNull()

    const iconCalls = outlets.filter(call => call.slotKey === 'settings.section.icon')
    expect(iconCalls).toHaveLength(2)
    expect(iconCalls[0].opts?.only).toBe('general')
    expect(iconCalls[1]).toMatchObject({
      slotKey: 'settings.section.icon',
      ownerProps: { size: 16, active: true },
      opts: { only: 'unified-provider' },
    })
    expect(iconCalls[1].opts?.fallback).toBeDefined()
    expect(iconCalls[1].ownerProps.active).toBe(true)
    expect(iconCalls[0].ownerProps.active).toBe(false)
  })

  it('没有插件图标时保留桌面壳原有内置图标', () => {
    render(createElement(SettingsSidebar, { useSessions: sessionsSelector }))
    const [general] = navButtons()
    const svg = general.querySelector('svg')
    expect(svg).not.toBeNull()
    expect(svg?.getAttribute('width')).toBe('16')
  })
})
