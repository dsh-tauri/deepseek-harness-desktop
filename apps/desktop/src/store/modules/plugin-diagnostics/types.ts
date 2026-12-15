export const PLUGIN_DIAGNOSTICS_REQUEST = 'dsh://plugin-diagnostics:request'
export const PLUGIN_DIAGNOSTICS_RESULT = 'dsh://plugin-diagnostics:result'

export interface RuntimePluginEntry {
  readonly entryId: string
  readonly moduleName: string
  readonly enabled: boolean
  readonly fiberPhase: string | null
  readonly diagnostic?: string
}

export interface RuntimeBundleRow {
  readonly rowId: string
  readonly moduleName: string
  readonly entryId?: string
}

export interface RuntimeBundleEntry {
  readonly name: string
  readonly enabled: boolean
  readonly installed: boolean
  readonly rows: readonly RuntimeBundleRow[]
  readonly overrides: readonly string[]
}

export interface PluginDiagnosticsSuccess {
  readonly requestId: string
  readonly ok: true
  readonly plugins: readonly RuntimePluginEntry[]
  readonly bundles: readonly RuntimeBundleEntry[]
}

export interface PluginDiagnosticsFailure {
  readonly requestId: string
  readonly ok: false
  readonly error: string
}

export type PluginDiagnosticsResult
  = | PluginDiagnosticsSuccess
    | PluginDiagnosticsFailure

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

export function isPluginDiagnosticsResult(value: unknown): value is PluginDiagnosticsResult {
  if (!isRecord(value) || typeof value.requestId !== 'string' || typeof value.ok !== 'boolean')
    return false
  if (!value.ok)
    return typeof value.error === 'string'
  return Array.isArray(value.plugins) && Array.isArray(value.bundles)
}
