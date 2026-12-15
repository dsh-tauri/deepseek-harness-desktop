// @vitest-environment jsdom
import type { ComponentType } from 'react'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { emit } from 'dsh-tauri/client'
import { createElement } from 'react'
import { afterEach, expect, it, vi } from 'vitest'
import { registerDesktopSettings } from './desktop-settings'

vi.mock('dsh-tauri/client', async original => ({
  ...await original<typeof import('dsh-tauri/client')>(),
  emit: vi.fn(async () => {}),
}))
vi.mock('@deepseek-ai/dsh-client-ui-primitives', () => ({ Button: 'button' }))

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

function sidebarOnly() {
  const unregister = vi.fn()
  const register = vi.fn((_options: { name: string, priority: number }, _component: ComponentType<{ wide: boolean }>) => unregister)
  const inject = (name: string, mount: () => () => void) => name === 'sidebar.settings' ? mount() : () => {}
  const dispose = registerDesktopSettings.call({ slots: { inject, register } })
  return { register, unregister, dispose }
}

it('没有通用设置时提供低优先级桌面入口，展开与折叠都能打开插件管理', () => {
  vi.stubGlobal('dshDesktop', {})
  const { register, unregister, dispose } = sidebarOnly()
  try {
    expect(register).toHaveBeenCalledTimes(1)
    const [options, Trigger] = register.mock.calls[0]!
    expect(options.name).toBe('sidebar.settings')
    expect(options.priority).toBeGreaterThan(0)
    const view = render(createElement(Trigger, { wide: true }))
    const name = 'Desktop settings and plugins'
    const button = screen.getByRole('button', { name })
    expect(button.textContent).toContain(name)
    expect(emit).not.toHaveBeenCalled()
    fireEvent.click(button)
    expect(emit).toHaveBeenCalledExactlyOnceWith('dsh://desktop-settings:open', { tab: 'plugins' })
    vi.mocked(emit).mockClear()
    view.rerender(createElement(Trigger, { wide: false }))
    fireEvent.click(screen.getByRole('button', { name }))
    expect(emit).toHaveBeenCalledExactlyOnceWith('dsh://desktop-settings:open', { tab: 'plugins' })
  }
  finally {
    dispose()
  }
  expect(unregister).toHaveBeenCalledOnce()
})

it('普通网页不注册桌面恢复入口', () => {
  const { register, dispose } = sidebarOnly()
  dispose()
  expect(register).not.toHaveBeenCalled()
})
