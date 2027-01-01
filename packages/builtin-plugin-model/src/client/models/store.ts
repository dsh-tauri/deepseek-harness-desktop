import type { SnapshotStore } from '@deepseek-ai/dsh-client-store'
import type { SettingsDescribeFace } from '@deepseek-ai/dsh-client-ui-settings/client'
import type {
  AuxiliarySlotDescriptor,
  ClientRemote,
  CredentialInfo,
  LlmCatalogGroup,
  LlmConfigurableProvider,
  LlmModelCatalog,
  LlmProviderInfo,
  LocalizedText,
  SettingsNamespaceView,
} from '../types/remotes.ts'
import type { SettingsSchemaOperations } from './schema-operations.ts'
import { createSnapshotStore } from '@deepseek-ai/dsh-client-store'
import { locale } from '../locales'

export const PI_AI_ADAPTER_NS = 'llm-pi-ai'

export const PI_AI_PROFILE_PATH: readonly string[] = ['providers', '\u0000probe']

export const AUXILIARY_NS = 'auxiliary-model'

type CatalogResult = { catalog: LlmModelCatalog } | { error: string }

export type AuxiliarySettings
  = | { catalog: LlmModelCatalog, namespace: SettingsNamespaceView }
    | { error: string }

interface ModelDirectoriesLike {
  pickerGroups: (groups: readonly LlmCatalogGroup[]) => readonly LlmCatalogGroup[]
  refreshCatalog: () => Promise<void>
  readCatalog: () => Promise<{ status: string, value: LlmModelCatalog | null, error?: string | null }>
}

export interface ModelsStoreHost {
  get: (name: string) => unknown
  resolveText?: (text: LocalizedText) => string
}

export interface ProviderDirectoryEntry {
  readonly provider: string
  readonly displayName: string
  readonly settingsNs: string
  readonly settingsPath: readonly string[]
  readonly active: boolean
  readonly declared?: boolean
  readonly error?: string
}

export function joinProviderDirectory(
  registered: readonly LlmProviderInfo[],
  directory: readonly LlmConfigurableProvider[],
): ProviderDirectoryEntry[] {
  const active = new Set(registered.map(provider => provider.id))
  const declared = new Set(directory.map(entry => entry.provider))
  const rows: ProviderDirectoryEntry[] = directory.map(entry => ({
    provider: entry.provider,
    displayName: entry.displayName,
    settingsNs: entry.settingsNs,
    settingsPath: [...entry.settingsPath],
    active: active.has(entry.provider),
    ...entry.declared === undefined ? {} : { declared: entry.declared },
    ...entry.error === undefined ? {} : { error: entry.error },
  }))
  for (const provider of registered) {
    if (declared.has(provider.id))
      continue
    rows.push({
      provider: provider.id,
      displayName: provider.name,
      settingsNs: '',
      settingsPath: [],
      active: true,
    })
  }
  return [...rows].sort((left, right) => routeRank(left.provider) - routeRank(right.provider))
}

function routeRank(provider: string): number {
  if (provider === 'deepseek-account')
    return 0
  return provider === 'deepseek-official' ? 1 : 2
}

function fieldsOf(node: unknown): string {
  return Object.keys((node as { dict?: Record<string, unknown> } | undefined)?.dict ?? {}).sort().join('\n')
}

export function adapterNsOf(
  namespace: SettingsNamespaceView,
  piAi: SettingsNamespaceView | undefined,
  schema: SettingsSchemaOperations,
): string {
  if (piAi === undefined || namespace.ns === piAi.ns)
    return namespace.ns
  const profile = fieldsOf(schema.nodeAtPath(schema.rehydrate(piAi.schema), PI_AI_PROFILE_PATH))
  // 整份表单与 pi-ai 的 profile 同形即视为 pi-ai 路由，编辑器与发现都归 pi-ai 适配器
  return profile.length > 0 && fieldsOf(schema.rehydrate(namespace.schema)) === profile ? piAi.ns : namespace.ns
}

export interface ProviderRow {
  entry: ProviderDirectoryEntry
  configured: boolean
  removable: boolean
  adapterNs: string
  apiKeyEnv: string | undefined
  credential: CredentialInfo | undefined
  derivedCredential?: CredentialInfo
  accountAvailable?: boolean
}

const ACCOUNT_PROVIDER = 'deepseek-account'

export interface ModelsSettingsState {
  status: 'idle' | 'loading' | 'ready' | 'error'
  error: string | null
  credentialError: string | null
  writable: boolean
  rows: readonly ProviderRow[]
  auxiliary?: AuxiliarySettings
  namespaces: ReadonlyMap<string, SettingsNamespaceView>
}

export function deriveKeyRef(provider: string): string {
  return `${provider.toUpperCase().replace(/[^A-Z0-9]+/g, '_')}_API_KEY`
}

export function protocolChoices(
  namespace: SettingsNamespaceView | undefined,
  path: readonly string[],
  schema: SettingsSchemaOperations,
): string[] {
  if (namespace === undefined)
    return []
  const node = schema.nodeAtPath(schema.rehydrate(namespace.schema), [...path, 'api'])
  const list = node as { type?: string, list?: readonly { value?: unknown }[] } | undefined
  if (list?.type !== 'union' || list.list === undefined)
    return []
  return list.list.map(entry => entry.value).filter((value): value is string => typeof value === 'string')
}

function apiKeyEnvOf(
  namespace: SettingsNamespaceView | undefined,
  path: readonly string[],
  schema: SettingsSchemaOperations,
): string | undefined {
  if (namespace === undefined)
    return undefined
  const profile = schema.getPath(namespace.value, path)
  if (typeof profile !== 'object' || profile === null)
    return undefined
  const ref = (profile as { apiKeyEnv?: unknown }).apiKeyEnv
  return typeof ref === 'string' && ref.length > 0 ? ref : undefined
}

export class ModelsSettingsStore {
  readonly store: SnapshotStore<ModelsSettingsState> = createSnapshotStore<ModelsSettingsState>({
    status: 'idle',
    error: null,
    credentialError: null,
    writable: false,
    rows: [],
    namespaces: new Map(),
  })

  private generation = 0

  private auxiliaryGeneration = 0

  constructor(
    private readonly remote: ClientRemote,
    readonly schema: SettingsSchemaOperations,
    private readonly describeFace: SettingsDescribeFace,
    private readonly host?: ModelsStoreHost,
  ) {}

  pickerGroups(groups: LlmModelCatalog['groups']): LlmModelCatalog['groups'] {
    return this.modelDirectories()?.pickerGroups(groups) ?? groups
  }

  slotLabel(label: AuxiliarySlotDescriptor['label']): string {
    return this.host?.resolveText?.(label) ?? (typeof label === 'string' ? label : label.en)
  }

  acceptWrite(previous: SettingsNamespaceView, saved: SettingsNamespaceView): void {
    const current = this.describeFace.getSnapshot().view?.namespaces.find(row => row.ns === previous.ns)
    if (current?.revision === previous.revision)
      this.describeFace.acceptView(saved)
    if (previous.ns === AUXILIARY_NS)
      this.updateAuxiliary(this.store.getSnapshot().auxiliary)
  }

  async reloadAuxiliary(): Promise<string | null> {
    const loadGeneration = this.generation
    const reloadGeneration = ++this.auxiliaryGeneration
    const [, result] = await Promise.all([this.describeFace.ensure({ refresh: true }), this.readCatalog(true)])
    if (reloadGeneration !== this.auxiliaryGeneration || loadGeneration !== this.generation)
      return null
    if (this.describeFace.getSnapshot().error !== null) {
      const error = locale.text('auxiliarySettingsFailed')
      this.updateAuxiliary(undefined, error)
      return error
    }
    this.updateAuxiliary(result)
    return 'error' in result ? result.error : null
  }

  private modelDirectories(): ModelDirectoriesLike | undefined {
    const candidate = this.host?.get('modelDirectories') as Partial<ModelDirectoriesLike> | null | undefined
    if (candidate === undefined || candidate === null)
      return undefined
    if (typeof candidate.pickerGroups !== 'function' || typeof candidate.refreshCatalog !== 'function' || typeof candidate.readCatalog !== 'function')
      return undefined
    return candidate as ModelDirectoriesLike
  }

  private async readCatalog(refresh = false): Promise<CatalogResult> {
    try {
      const directory = this.modelDirectories()
      if (directory !== undefined) {
        if (refresh)
          await directory.refreshCatalog()
        const snapshot = await directory.readCatalog()
        if (snapshot.status === 'ready' && snapshot.value !== null)
          return { catalog: snapshot.value }
        return { error: locale.text('loadFailed') }
      }
      const models = this.remote.models
      const call = models?.catalog
      if (typeof call !== 'function')
        return { error: locale.text('loadFailed') }
      const response = await call.call(models)
      if (!response.ok)
        return { error: response.error.message }
      return { catalog: response.value }
    }
    catch {
      return { error: locale.text('loadFailed') }
    }
  }

  private updateAuxiliary(result: CatalogResult | undefined, failure?: string): void {
    const state = this.store.getSnapshot()
    if (state.status === 'idle')
      return
    this.store.update((s) => {
      if (failure !== undefined) {
        s.auxiliary = { error: failure }
        return
      }
      this.publishNamespaces(s, new Map(state.namespaces), result)
    })
  }

  private publishNamespaces(
    state: ModelsSettingsState,
    namespaces: Map<string, SettingsNamespaceView>,
    result: CatalogResult | undefined,
    preserved?: { auxiliaryNamespace: SettingsNamespaceView | undefined },
  ): void {
    const { view } = this.describeFace.getSnapshot()
    if (view)
      state.writable = view.writable
    if (preserved !== undefined) {
      if (preserved.auxiliaryNamespace !== undefined)
        namespaces.set(AUXILIARY_NS, preserved.auxiliaryNamespace)
      else namespaces.delete(AUXILIARY_NS)
      state.namespaces = namespaces
      return
    }
    const namespace = view?.namespaces.find(row => row.ns === AUXILIARY_NS)
    if (namespace)
      namespaces.set(AUXILIARY_NS, namespace)
    else namespaces.delete(AUXILIARY_NS)
    state.namespaces = namespaces
    if (!namespace || !result)
      delete state.auxiliary
    else if ('error' in result)
      state.auxiliary = result
    else if (result.catalog.auxiliarySlots === undefined)
      delete state.auxiliary
    else state.auxiliary = { namespace, catalog: result.catalog }
  }

  async load(): Promise<void> {
    const generation = ++this.generation
    const auxiliaryGeneration = this.auxiliaryGeneration
    this.store.update((s) => {
      s.status = 'loading'
      s.error = null
    })
    const [registered, declared] = await Promise.all([
      this.remote.llm.listProviders(),
      this.remote.llm.listConfigurableProviders(),
      this.describeFace.ensure(),
    ])
    if (!registered.ok) {
      this.failLoad(generation, registered.error.message)
      return
    }
    if (!declared.ok) {
      this.failLoad(generation, declared.error.message)
      return
    }
    const mirrored = this.describeFace.getSnapshot()
    if (mirrored.view === undefined) {
      this.failLoad(generation, mirrored.error ?? 'settings are unavailable in this browser')
      return
    }
    const providers = joinProviderDirectory(registered.value, declared.value)
    const writable = mirrored.view.writable
    const views: readonly SettingsNamespaceView[] = mirrored.view.namespaces
    const namespaces = new Map(views.map(view => [view.ns, view]))
    const rows: ProviderRow[] = providers.map((entry) => {
      const namespace = namespaces.get(entry.settingsNs)
      const configured = namespace !== undefined
        && (entry.settingsPath.length === 0 || this.schema.getPath(namespace.value, entry.settingsPath) !== undefined)
      const removable = namespace !== undefined
        && entry.settingsPath.length > 0
        && this.schema.hasPath(namespace.user, entry.settingsPath)
        && !this.schema.hasPath(namespace.base, entry.settingsPath)
      const adapterNs = namespace === undefined
        ? entry.settingsNs
        : adapterNsOf(namespace, namespaces.get(PI_AI_ADAPTER_NS), this.schema)
      return {
        entry,
        configured,
        removable,
        adapterNs,
        apiKeyEnv: entry.provider === ACCOUNT_PROVIDER
          ? undefined
          : apiKeyEnvOf(namespace, entry.settingsPath, this.schema),
        credential: undefined,
      }
    })
    const refs = [...new Set(rows.filter(row => row.entry.provider !== ACCOUNT_PROVIDER).map(row => row.apiKeyEnv ?? deriveKeyRef(row.entry.provider)))]
    let credentials: Record<string, CredentialInfo> = {}
    let credentialError: string | null = null
    if (refs.length > 0) {
      const response = await this.remote.credentials.describe(refs)

      if (response.ok)
        credentials = response.value
      else credentialError = response.error.message
    }
    if (generation !== this.generation)
      return
    let result: CatalogResult | undefined
    if (namespaces.has(AUXILIARY_NS) || rows.some(row => row.entry.provider === ACCOUNT_PROVIDER)) {
      result = await this.readCatalog()
      if (generation !== this.generation)
        return
      for (const row of rows) {
        if (row.entry.provider === ACCOUNT_PROVIDER) {
          row.accountAvailable = result !== undefined && 'catalog' in result
            && result.catalog.groups.some(group => group.id === ACCOUNT_PROVIDER && group.models.length > 0)
        }
      }
    }
    const preserveAuxiliary = auxiliaryGeneration !== this.auxiliaryGeneration
    const preservedAuxiliaryNamespace = preserveAuxiliary
      ? this.store.getSnapshot().namespaces.get(AUXILIARY_NS)
      : undefined
    this.store.update((s) => {
      s.status = 'ready'
      s.error = null
      s.credentialError = credentialError
      s.writable = writable
      s.rows = rows
        .filter(row => row.entry.provider !== ACCOUNT_PROVIDER || row.accountAvailable === true)
        .map((row) => {
          if (row.entry.provider === ACCOUNT_PROVIDER)
            return row
          const named = row.apiKeyEnv === undefined ? undefined : credentials[row.apiKeyEnv]
          const derived = row.apiKeyEnv !== undefined ? undefined : credentials[deriveKeyRef(row.entry.provider)]
          return {
            ...row,
            ...named === undefined ? {} : { credential: named },
            ...derived === undefined ? {} : { derivedCredential: derived },
          }
        })
      this.publishNamespaces(s, namespaces, result, preserveAuxiliary
        ? { auxiliaryNamespace: preservedAuxiliaryNamespace }
        : undefined)
    })
  }

  private failLoad(generation: number, message: string): void {
    if (generation !== this.generation)
      return
    this.store.update((s) => {
      s.status = 'error'
      s.error = message
    })
  }
}

export function providerUsable(row: ProviderRow): boolean {
  if (!row.entry.active)
    return false
  if (row.entry.provider === ACCOUNT_PROVIDER)
    return row.accountAvailable === true
  if (row.apiKeyEnv === undefined)
    return true
  return row.credential?.configured === true
}

export type OnboardingReadiness
  = | { kind: 'loading' }
    | { kind: 'adapter-absent' }
    | { kind: 'provider-ready' }
    | { kind: 'credential-missing' }
    | {
      kind: 'unavailable'
      reason:
        | 'load-failed'
        | 'provider-inactive'
        | 'credentials-unavailable'
        | 'settings-read-only'
        | 'credential-read-only'
    }

export function onboardingReadiness(state: ModelsSettingsState): OnboardingReadiness {
  if ((state.status === 'idle' || state.status === 'loading') && state.rows.length === 0) {
    return { kind: 'loading' }
  }
  if (state.status === 'error') {
    return {
      kind: 'unavailable',
      reason: 'load-failed',
    }
  }
  if (state.rows.some(providerUsable))
    return { kind: 'provider-ready' }
  const row = state.rows.find(candidate =>
    candidate.entry.provider === 'deepseek-official'
    && candidate.entry.settingsNs === 'llm-deepseek'
    && candidate.entry.settingsPath.length === 0)
  if (row === undefined)
    return { kind: 'adapter-absent' }
  if (!row.entry.active) {
    return {
      kind: 'unavailable',
      reason: 'provider-inactive',
    }
  }

  if (state.credentialError !== null || row.credential === undefined) {
    return {
      kind: 'unavailable',
      reason: 'credentials-unavailable',
    }
  }
  if (!state.writable) {
    return {
      kind: 'unavailable',
      reason: 'settings-read-only',
    }
  }
  if (!row.credential.writable) {
    return {
      kind: 'unavailable',
      reason: 'credential-read-only',
    }
  }
  return { kind: 'credential-missing' }
}
