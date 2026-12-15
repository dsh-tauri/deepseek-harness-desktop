// @vitest-environment jsdom
import { invoke } from '@tauri-apps/api/core'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import i18next from 'i18next'
import { I18nextProvider } from 'react-i18next'
import { afterEach, expect, it, vi } from 'vitest'
import zhCN from '@/i18n/locales/zh-CN.json'
import { harness } from '@/store/modules/harness'
import { recovery } from '@/store/modules/recovery'
import { Recovery } from './recovery'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@/store/modules/harness', () => ({ harness: { restart: vi.fn() } }))
vi.mock('@/store', async () => {
  const { harness } = await import('@/store/modules/harness')
  const { recovery } = await import('@/store/modules/recovery')
  return { store: { harness, recovery } }
})

afterEach(() => {
  cleanup()
  recovery.reset()
  vi.resetAllMocks()
  vi.restoreAllMocks()
})

async function showRecovery(plugins: string[], fullScreen = true) {
  const i18n = i18next.createInstance()
  await i18n.init({ lng: 'zh-CN', keySeparator: false, resources: { 'zh-CN': { translation: zhCN } } })
  recovery.setRuntimeRecovery({ plugins, reason: 'load_failed', detail: '', rawError: 'Plugin load failed' })
  render(<I18nextProvider i18n={i18n}><Recovery fullScreen={fullScreen} /></I18nextProvider>)
}

it('upgrades only the listed plugins in one explicit request and restarts once on success', async () => {
  const ids = ['dsh-test', '@scope/second']
  await showRecovery(ids)
  expect(invoke).not.toHaveBeenCalled()
  const request = Promise.withResolvers<void>()
  vi.mocked(invoke).mockReturnValueOnce(request.promise)
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '升级插件' }))
  })
  expect(invoke).toHaveBeenCalledExactlyOnceWith('upgrade_recovery_plugins', { ids })
  expect(harness.restart).not.toHaveBeenCalled()
  expect(screen.getAllByRole('button').map(button => button.hasAttribute('disabled'))).toEqual([true, true, true, true])
  await act(async () => request.resolve())
  expect(harness.restart).toHaveBeenCalledTimes(1)
  expect(screen.queryByText('Plugin load failed')).toBeNull()
})

it('keeps the recovery actions available when no compatible update exists', async () => {
  await showRecovery(['dsh-test'])
  vi.mocked(invoke).mockRejectedValueOnce('NO_COMPATIBLE_PLUGIN_UPGRADE: dsh-test')
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '升级插件' }))
  })
  expect(screen.getByRole('alert').textContent).toContain('dsh-test')
  expect(screen.getByRole('alert').textContent).toContain('兼容')
  expect(invoke).toHaveBeenCalledExactlyOnceWith('upgrade_recovery_plugins', { ids: ['dsh-test'] })
  expect(harness.restart).not.toHaveBeenCalled()
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '卸除此插件并继续检测' }))
  })
  expect(invoke).toHaveBeenLastCalledWith('recover_plugin', { id: 'dsh-test' })
  expect(harness.restart).toHaveBeenCalledTimes(1)
})

it('allows a manual retry after a refusal without granting an exemption', async () => {
  await showRecovery(['dsh-test'])
  vi.mocked(invoke).mockRejectedValueOnce(new Error('PLUGIN_POLICY_BLOCKED: dsh-test'))
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '升级插件' }))
  })
  expect(screen.getByRole('alert').textContent).toContain('PLUGIN_POLICY_BLOCKED')
  expect(invoke).toHaveBeenCalledTimes(1)
  expect(harness.restart).not.toHaveBeenCalled()
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '升级插件' }))
  })
  expect(vi.mocked(invoke).mock.calls.map(([command]) => command)).toEqual(['upgrade_recovery_plugins', 'upgrade_recovery_plugins'])
  expect(harness.restart).toHaveBeenCalledTimes(1)
})

it('does not offer upgrades in the runtime dialog', async () => {
  await showRecovery(['dsh-test'], false)
  expect(screen.queryByRole('button', { name: '升级插件' })).toBeNull()
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '暂不处理' }))
  })
  expect(recovery.dismissedRecoveryIds).toEqual(['dsh-test'])
  expect(invoke).not.toHaveBeenCalled()
})

it('does not let a late upgrade result clear a newer recovery or restart it', async () => {
  await showRecovery(['dsh-test'])
  const request = Promise.withResolvers<void>()
  vi.mocked(invoke).mockReturnValueOnce(request.promise)
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: '升级插件' }))
    recovery.reset()
    recovery.setRuntimeRecovery({ plugins: ['dsh-other'], reason: 'load_failed', detail: '', rawError: 'other' })
    request.resolve()
  })
  expect(invoke).toHaveBeenCalledExactlyOnceWith('upgrade_recovery_plugins', { ids: ['dsh-test'] })
  expect(harness.restart).not.toHaveBeenCalled()
  expect(recovery.recovery.info?.plugins).toEqual(['dsh-other'])
  expect(screen.getByRole('button', { name: '升级插件' }).hasAttribute('disabled')).toBe(false)
})
