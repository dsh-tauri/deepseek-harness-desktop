import type { PluginDiagnosticsSuccess } from '@/store/modules/plugin-diagnostics'
import type { Plugin } from '@/store/modules/plugins'
import { expect, it } from 'vitest'
import { diagnosePlugins } from './recovery-model'

function plugin(id: string, disabled = false): Plugin {
  return {
    id,
    name: id,
    version: '1.0.0',
    description: '',
    repoUrl: '',
    bundled: !disabled,
    disabled,
    recommended: false,
    fix: false,
    internal: false,
    error: null,
    latest: null,
    updateAvailable: false,
    incompatible: false,
    latestIncompatible: false,
  }
}

function snapshot(entries: PluginDiagnosticsSuccess['plugins'], bundles: PluginDiagnosticsSuccess['bundles'] = []): PluginDiagnosticsSuccess {
  return { requestId: 'diag', ok: true, plugins: entries, bundles }
}

it('compares enabled records with actual loaded state and keeps disabled plugins selectable', () => {
  const diagnosis = diagnosePlugins(
    [plugin('dsh-better-sidebar', true), plugin('dsh-rewind-plugin', true), plugin('dshmarket'), plugin('dsh-live-compact')],
    snapshot([
      { entryId: 'rewind', moduleName: 'dsh-rewind-plugin', enabled: true, fiberPhase: 'active' },
      { entryId: 'market', moduleName: 'dshmarket', enabled: true, fiberPhase: 'failed', diagnostic: 'boom' },
      { entryId: 'live', moduleName: 'dsh-live-compact', enabled: true, fiberPhase: 'active' },
      { entryId: 'ui-settings-general', moduleName: '@deepseek-ai/dsh-client-ui-settings-general', enabled: false, fiberPhase: null },
    ], [
      { name: 'dsh-better-sidebar', enabled: false, installed: true, rows: [{ rowId: 'better', moduleName: 'dsh-better-sidebar' }], overrides: [] },
      { name: 'dsh-rewind-plugin', enabled: false, installed: true, rows: [{ rowId: 'rewind', moduleName: 'dsh-rewind-plugin', entryId: 'rewind' }], overrides: [] },
      { name: 'dshmarket', enabled: true, installed: true, rows: [{ rowId: 'market', moduleName: 'dshmarket', entryId: 'market' }], overrides: [] },
      { name: 'ds-bot', enabled: true, installed: true, rows: [], overrides: ['ui-settings-general'] },
      { name: 'disabled-helper', enabled: false, installed: true, rows: [], overrides: ['ui-settings-general'] },
    ]),
  )

  expect(diagnosis.rows).toEqual([
    expect.objectContaining({ id: 'dsh-better-sidebar', actual: 'not-loaded', status: 'disabled', selectable: true }),
    expect.objectContaining({ id: 'dsh-rewind-plugin', actual: 'loaded', status: 'disabled-but-loaded', selectable: true }),
    expect.objectContaining({ id: 'dshmarket', actual: 'not-loaded', status: 'enabled-not-loaded', selectable: false, diagnostics: ['boom'] }),
  ])
  expect(diagnosis.settings).toEqual({ entryId: 'ui-settings-general', state: 'disabled', disabledBy: ['ds-bot'] })
})

it('shows disabled plugins with unknown runtime state when the runtime snapshot is absent', () => {
  const diagnosis = diagnosePlugins([plugin('dsh-better-sidebar', true), plugin('dshmarket')], null)
  expect(diagnosis.rows).toEqual([
    expect.objectContaining({ id: 'dsh-better-sidebar', disabled: true, actual: 'unknown', status: 'disabled', selectable: true }),
  ])
  expect(diagnosis.settings).toEqual({ entryId: 'ui-settings-general', state: 'unknown', disabledBy: [] })
})

it('reports the settings entry as missing when no runtime entry owns it', () => {
  const diagnosis = diagnosePlugins([], snapshot([]))
  expect(diagnosis.settings).toEqual({ entryId: 'ui-settings-general', state: 'missing', disabledBy: [] })
})
