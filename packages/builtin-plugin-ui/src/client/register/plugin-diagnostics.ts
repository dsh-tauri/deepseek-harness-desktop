import { defineRegister, emit, listen } from 'dsh-tauri/client'

export const PLUGIN_DIAGNOSTICS_REQUEST = 'dsh://plugin-diagnostics:request'
export const PLUGIN_DIAGNOSTICS_RESULT = 'dsh://plugin-diagnostics:result'

export interface RuntimePluginEntry {
  entryId: string
  moduleName: string
  enabled: boolean
  fiberPhase: string | null
  diagnostic?: string
}

export interface RuntimeBundleRow {
  rowId: string
  moduleName: string
  entryId?: string
}

export interface RuntimeBundleEntry {
  name: string
  enabled: boolean
  installed: boolean
  rows: RuntimeBundleRow[]
  overrides: string[]
}

export type PluginDiagnosticsResult
  = | { requestId: string, ok: true, plugins: RuntimePluginEntry[], bundles: RuntimeBundleEntry[] }
    | { requestId: string, ok: false, error: string }

interface PluginManagerRemote {
  listPlugins?: () => Promise<unknown>
  listBundles?: (options: Record<string, never>) => Promise<unknown>
}

interface DiagnosticScope {
  remote?: { pluginManager?: PluginManagerRemote }
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null ? value as Record<string, unknown> : undefined
}

function optionalText(value: unknown): string | undefined {
  return typeof value === 'string' && value !== '' ? value : undefined
}

function unwrapResult(value: unknown): unknown {
  const result = asRecord(value)
  if (result === undefined || typeof result.ok !== 'boolean')
    return value
  if (!result.ok) {
    const error = asRecord(result.error)
    throw new Error(optionalText(error?.message) ?? 'pluginManager remote request failed')
  }
  return result.value
}

function mapPluginEntries(value: unknown): RuntimePluginEntry[] {
  if (!Array.isArray(value))
    return []
  const entries: RuntimePluginEntry[] = []
  for (const item of value) {
    const row = asRecord(item)
    if (row === undefined)
      continue
    const entryId = optionalText(row.entryId)
    const moduleName = optionalText(row.moduleName)
    if (entryId === undefined || moduleName === undefined)
      continue
    const diagnostic = optionalText(row.diagnostic)
    entries.push({
      entryId,
      moduleName,
      enabled: row.enabled === true,
      fiberPhase: optionalText(row.fiberPhase) ?? null,
      ...diagnostic === undefined ? {} : { diagnostic },
    })
  }
  return entries
}

function mapBundleRows(value: unknown): RuntimeBundleRow[] {
  if (!Array.isArray(value))
    return []
  const rows: RuntimeBundleRow[] = []
  for (const item of value) {
    const row = asRecord(item)
    if (row === undefined)
      continue
    const rowId = optionalText(row.rowId)
    const moduleName = optionalText(row.moduleName)
    if (rowId === undefined || moduleName === undefined)
      continue
    const entryId = optionalText(row.entryId)
    rows.push({ rowId, moduleName, ...entryId === undefined ? {} : { entryId } })
  }
  return rows
}

function mapBundles(value: unknown): RuntimeBundleEntry[] {
  if (!Array.isArray(value))
    return []
  const bundles: RuntimeBundleEntry[] = []
  for (const item of value) {
    const row = asRecord(item)
    if (row === undefined)
      continue
    const name = optionalText(row.name)
    if (name === undefined)
      continue
    bundles.push({
      name,
      enabled: row.enabled === true,
      installed: row.installed === true,
      rows: mapBundleRows(row.rows),
      overrides: Array.isArray(row.overrides) ? row.overrides.filter((id): id is string => typeof id === 'string') : [],
    })
  }
  return bundles
}

export const pluginDiagnosticsFeature = defineRegister((controller, ctx) => {
  if (typeof window === 'undefined' || !('dshDesktop' in globalThis))
    return

  ctx.inject(['remote', 'remote.pluginManager'], (scoped) => {
    const remote = (scoped as unknown as DiagnosticScope).remote
    const manager = remote?.pluginManager
    if (manager === undefined || typeof manager.listPlugins !== 'function')
      return
    const listPlugins = manager.listPlugins
    const listBundles = manager.listBundles

    let disposed = false
    let unlisten: (() => void) | undefined
    void listen<{ requestId?: unknown }>(PLUGIN_DIAGNOSTICS_REQUEST, ({ payload }) => {
      const requestId = optionalText(asRecord(payload)?.requestId)
      if (requestId === undefined)
        return
      void (async () => {
        try {
          const [pluginsValue, bundlesValue] = await Promise.all([
            listPlugins.call(manager),
            typeof listBundles === 'function' ? listBundles.call(manager, {}) : Promise.resolve([]),
          ])
          if (disposed)
            return
          await emit<PluginDiagnosticsResult>(PLUGIN_DIAGNOSTICS_RESULT, {
            requestId,
            ok: true,
            plugins: mapPluginEntries(unwrapResult(pluginsValue)),
            bundles: mapBundles(unwrapResult(bundlesValue)),
          })
        }
        catch (error) {
          if (disposed)
            return
          await emit<PluginDiagnosticsResult>(PLUGIN_DIAGNOSTICS_RESULT, {
            requestId,
            ok: false,
            error: error instanceof Error ? error.message : String(error),
          }).catch(() => undefined)
        }
      })()
    }).then((stop) => {
      if (disposed)
        stop()
      else
        unlisten = stop
    })
    controller.add(() => {
      disposed = true
      unlisten?.()
    })
  })
})
