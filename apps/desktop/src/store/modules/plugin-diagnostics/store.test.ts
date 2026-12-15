// @vitest-environment jsdom
import { emitTo } from '@tauri-apps/api/event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { pluginDiagnostics } from './store'

vi.mock('@tauri-apps/api/event', () => ({ emitTo: vi.fn(async () => {}) }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ label: 'main' }) }))

beforeEach(() => {
  pluginDiagnostics.pending = false
  pluginDiagnostics.requestId = ''
  pluginDiagnostics.snapshot = null
  pluginDiagnostics.error = ''
  vi.mocked(emitTo).mockClear()
})

afterEach(() => {
  pluginDiagnostics.accept({ requestId: pluginDiagnostics.requestId, ok: false, error: '' })
  vi.clearAllMocks()
})

it('requests runtime diagnostics and accepts only the matching response', async () => {
  pluginDiagnostics.request()
  expect(pluginDiagnostics.pending).toBe(true)
  const call = vi.mocked(emitTo).mock.calls.at(-1)
  expect(call?.[0]).toEqual({ kind: 'Window', label: 'main' })
  expect(call?.[1]).toBe('dsh://plugin-diagnostics:request')
  const requestId = (call?.[2] as { requestId: string }).requestId

  pluginDiagnostics.accept({ requestId: 'stale', ok: true, plugins: [], bundles: [] })
  expect(pluginDiagnostics.pending).toBe(true)
  expect(pluginDiagnostics.snapshot).toBeNull()

  const snapshot = {
    requestId,
    ok: true as const,
    plugins: [{ entryId: 'ui-settings-general', moduleName: '@deepseek-ai/dsh-client-ui-settings-general', enabled: false, fiberPhase: null }],
    bundles: [{ name: 'ds-bot', enabled: true, installed: true, rows: [], overrides: ['ui-settings-general'] }],
  }
  pluginDiagnostics.accept(snapshot)
  expect(pluginDiagnostics.pending).toBe(false)
  expect(pluginDiagnostics.snapshot).toEqual(snapshot)
  expect(pluginDiagnostics.error).toBe('')
})

it('records a runtime read failure', () => {
  pluginDiagnostics.request()
  const call = vi.mocked(emitTo).mock.calls.at(-1)
  const requestId = (call?.[2] as { requestId: string }).requestId
  pluginDiagnostics.accept({ requestId, ok: false, error: 'permission denied' })
  expect(pluginDiagnostics.pending).toBe(false)
  expect(pluginDiagnostics.snapshot).toBeNull()
  expect(pluginDiagnostics.error).toBe('permission denied')
})
