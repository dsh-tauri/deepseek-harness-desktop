// @vitest-environment jsdom
import { emit, listen } from 'dsh-tauri/client'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import {
  PLUGIN_DIAGNOSTICS_REQUEST,
  PLUGIN_DIAGNOSTICS_RESULT,
  pluginDiagnosticsFeature,
} from './plugin-diagnostics'

interface RequestEvent {
  payload?: unknown
}

vi.mock('dsh-tauri/client', async original => ({
  ...await original<typeof import('dsh-tauri/client')>(),
  emit: vi.fn(async () => {}),
  listen: vi.fn(async () => () => {}),
}))

let handler: ((event: RequestEvent) => void) | undefined

beforeEach(() => {
  vi.stubGlobal('dshDesktop', {})
  handler = undefined
  vi.mocked(listen).mockImplementation((async (_event: unknown, callback: (event: RequestEvent) => void) => {
    handler = callback
    return () => {}
  }) as never)
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.clearAllMocks()
})

function startFeature(pluginManager: Record<string, unknown>): void {
  const ctx = {
    inject: (_names: string[], callback: (scope: { remote: { pluginManager: Record<string, unknown> } }) => void) => {
      callback({ remote: { pluginManager } })
    },
  }
  pluginDiagnosticsFeature.call(ctx as never)
}

it('answers a runtime diagnostics request with loaded entries and bundles', async () => {
  const listPlugins = vi.fn(async () => ({
    ok: true,
    value: [{
      entryId: 'ui-settings-general',
      moduleName: '@deepseek-ai/dsh-client-ui-settings-general',
      enabled: false,
      fiberPhase: null,
      diagnostic: 'disabled by patch',
      ignored: 'not sent',
    }],
  }))
  const listBundles = vi.fn(async () => ({
    ok: true,
    value: [{
      name: 'ds-bot',
      enabled: true,
      installed: true,
      rows: [{ rowId: 'bot', moduleName: 'ds-bot', entryId: 'bot', ignored: 1 }],
      overrides: ['ui-settings-general'],
      extra: 'not sent',
    }],
  }))
  startFeature({ listPlugins, listBundles })
  await Promise.resolve()
  expect(handler).toBeTypeOf('function')
  expect(listen).toHaveBeenCalledWith(PLUGIN_DIAGNOSTICS_REQUEST, expect.any(Function))
  handler?.({ payload: { requestId: 'diag-1' } })
  await vi.waitFor(() => expect(emit).toHaveBeenCalledOnce())
  expect(listPlugins).toHaveBeenCalledOnce()
  expect(listBundles).toHaveBeenCalledWith({})
  expect(emit).toHaveBeenCalledWith(PLUGIN_DIAGNOSTICS_RESULT, {
    requestId: 'diag-1',
    ok: true,
    plugins: [{ entryId: 'ui-settings-general', moduleName: '@deepseek-ai/dsh-client-ui-settings-general', enabled: false, fiberPhase: null, diagnostic: 'disabled by patch' }],
    bundles: [{ name: 'ds-bot', enabled: true, installed: true, rows: [{ rowId: 'bot', moduleName: 'ds-bot', entryId: 'bot' }], overrides: ['ui-settings-general'] }],
  })
})

it('returns the remote error instead of throwing from the request handler', async () => {
  startFeature({
    listPlugins: vi.fn(async () => ({ ok: false, error: { message: 'permission denied' } })),
    listBundles: vi.fn(async () => ({ ok: true, value: [] })),
  })
  await Promise.resolve()
  handler?.({ payload: { requestId: 'diag-2' } })
  await vi.waitFor(() => expect(emit).toHaveBeenCalledOnce())
  expect(emit).toHaveBeenCalledWith(PLUGIN_DIAGNOSTICS_RESULT, { requestId: 'diag-2', ok: false, error: 'permission denied' })
})
