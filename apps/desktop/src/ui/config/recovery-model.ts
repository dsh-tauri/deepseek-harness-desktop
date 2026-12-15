import type { PluginDiagnosticsSuccess, RuntimePluginEntry } from '@/store/modules/plugin-diagnostics'
import type { Plugin } from '@/store/modules/plugins'

export type PluginActualState = 'loaded' | 'not-loaded' | 'unknown'
export type PluginRecoveryStatus = 'loaded' | 'disabled' | 'enabled-not-loaded' | 'disabled-but-loaded' | 'unknown'

export interface PluginRecoveryRow {
  id: string
  name: string
  version: string
  disabled: boolean
  actual: PluginActualState
  status: PluginRecoveryStatus
  selectable: boolean
  diagnostics: string[]
}

export interface SettingsComponentDiagnosis {
  entryId: string
  state: 'loaded' | 'disabled' | 'missing' | 'unknown'
  disabledBy: string[]
}

export interface PluginRecoveryDiagnosis {
  rows: PluginRecoveryRow[]
  settings: SettingsComponentDiagnosis
}

const SETTINGS_ENTRY_ID = 'ui-settings-general'
const SETTINGS_MODULE = '@deepseek-ai/dsh-client-ui-settings-general'

function isActive(entry: RuntimePluginEntry): boolean {
  return entry.enabled && entry.fiberPhase === 'active'
}

export function diagnosePlugins(plugins: Plugin[], snapshot: PluginDiagnosticsSuccess | null): PluginRecoveryDiagnosis {
  const entries = snapshot?.plugins ?? []
  const bundles = snapshot?.bundles ?? []
  const entriesById = new Map(entries.map(entry => [entry.entryId, entry]))
  const bundleByName = new Map(bundles.map(bundle => [bundle.name, bundle]))
  const rows: PluginRecoveryRow[] = []

  for (const plugin of plugins) {
    const bundle = bundleByName.get(plugin.id)
    const matched: RuntimePluginEntry[] = []
    const seen = new Set<string>()
    const add = (entry: RuntimePluginEntry | undefined) => {
      if (entry === undefined || seen.has(entry.entryId))
        return
      seen.add(entry.entryId)
      matched.push(entry)
    }
    if (snapshot !== null) {
      if (bundle !== undefined) {
        for (const row of bundle.rows) {
          add((row.entryId === undefined ? undefined : entriesById.get(row.entryId))
            ?? entries.find(entry => entry.entryId === row.rowId || entry.moduleName === row.moduleName))
        }
      }
      if (matched.length === 0) {
        for (const entry of entries) {
          if (entry.entryId === plugin.id || entry.moduleName === plugin.id || entry.moduleName.startsWith(`${plugin.id}/`))
            add(entry)
        }
      }
    }

    let actual: PluginActualState = 'unknown'
    if (snapshot !== null) {
      if (matched.length > 0)
        actual = matched.some(isActive) ? 'loaded' : 'not-loaded'
      else if (bundle !== undefined && bundle.rows.length > 0)
        actual = 'not-loaded'
    }
    const status: PluginRecoveryStatus = plugin.disabled
      ? (actual === 'loaded' ? 'disabled-but-loaded' : 'disabled')
      : (actual === 'not-loaded' ? 'enabled-not-loaded' : actual === 'loaded' ? 'loaded' : 'unknown')
    if (!plugin.disabled && status !== 'enabled-not-loaded')
      continue

    rows.push({
      id: plugin.id,
      name: plugin.name,
      version: plugin.version,
      disabled: plugin.disabled,
      actual,
      status,
      selectable: plugin.disabled,
      diagnostics: matched.map(entry => entry.diagnostic).filter((item): item is string => typeof item === 'string' && item !== ''),
    })
  }

  const settingsEntries = entries.filter(entry => entry.entryId === SETTINGS_ENTRY_ID || entry.moduleName === SETTINGS_MODULE)
  const settingsState: SettingsComponentDiagnosis['state'] = snapshot === null
    ? 'unknown'
    : settingsEntries.some(isActive) ? 'loaded' : settingsEntries.length > 0 ? 'disabled' : 'missing'

  return {
    rows,
    settings: {
      entryId: SETTINGS_ENTRY_ID,
      state: settingsState,
      disabledBy: snapshot === null ? [] : bundles.filter(bundle => bundle.enabled && bundle.overrides.includes(SETTINGS_ENTRY_ID)).map(bundle => bundle.name),
    },
  }
}
