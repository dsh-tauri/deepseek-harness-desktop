import type { SettingsDescribeFace, SettingsMirrorSnapshot } from '@deepseek-ai/dsh-client-ui-settings/client'
import type { ClientRemote, JsonValue, LlmModelCatalog, SettingsNamespaceView } from '../types/remotes.ts'
import type { SettingsSchemaOperations } from './schema-operations.ts'
import { describe, expect, it, vi } from 'vitest'
import { locale } from '../locales'
import { auxiliaryActions } from './auxiliary-actions.ts'
import { createModelsOperations } from './operations.ts'
import { ModelsSettingsStore } from './store.ts'

function getPath(value: unknown, path: readonly string[]): unknown {
  let current: unknown = value
  for (const key of path) {
    if (current === null || typeof current !== 'object')
      return undefined
    current = (current as Record<string, unknown>)[key]
  }
  return current
}

const schema = {
  rehydrate: (serialized: unknown) => serialized,
  validate: () => undefined,
  nodeAtPath: () => undefined,
  getPath: (value: unknown, path: readonly string[]) => getPath(value, path),
  hasPath: (value: unknown, path: readonly string[]) => getPath(value, path) !== undefined,
  setPath: () => ({}),
  deletePath: () => ({}),
} as unknown as SettingsSchemaOperations

function ns(name: string, value: JsonValue, revision = 1): SettingsNamespaceView {
  return {
    ns: name,
    schema: {},
    value,
    applies: 'live',
    secrets: [],
    revision,
  }
}

function catalogOf(overrides?: Partial<LlmModelCatalog>): LlmModelCatalog {
  return {
    default: { provider: 'deepseek-official', model: 'deepseek-chat' },
    routableProviders: ['deepseek-official'],
    groups: [{
      id: 'deepseek-official',
      name: 'DeepSeek',
      models: [{ id: 'deepseek-chat', name: 'DeepSeek Chat', reasoning: { efforts: [{ id: 'high', name: 'High' }], defaultEffort: 'high' } }],
    }],
    auxiliaryAutomatic: { provider: 'deepseek-official', model: 'deepseek-chat' },
    auxiliarySlots: [{
      id: 'session-title',
      settingsNs: 'auxiliary-model-session-title',
      label: { en: 'Session titles', zh: '标题总结模型' },
      defaultModel: 'auxiliary',
      defaultEffort: 'lowest',
    }],
    ...overrides,
  }
}

function createDescribeFace(namespaces: SettingsNamespaceView[], options?: { writable?: boolean, onEnsure?: (face: SettingsDescribeFace) => Promise<void> }) {
  let snapshot: SettingsMirrorSnapshot = {
    status: 'ready',
    view: { namespaces, writable: options?.writable ?? true, hasDocument: false },
    error: null,
  }
  const listeners = new Set<() => void>()
  const notify = (): void => {
    for (const listener of listeners)
      listener()
  }
  const set = (next: SettingsMirrorSnapshot): void => {
    snapshot = next
    notify()
  }
  const face: SettingsDescribeFace = {
    getSnapshot: () => snapshot,
    subscribe: (listener) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    ensure: async () => {
      if (options?.onEnsure !== undefined)
        await options.onEnsure(face)
    },
    acceptView: (view) => {
      const current = snapshot.view
      if (current === undefined)
        throw new Error('missing view')
      set({
        ...snapshot,
        view: {
          ...current,
          namespaces: current.namespaces.map(row => row.ns === view.ns ? view : row),
        },
      })
    },
  }
  return {
    face,
    setError: (error: string | null) => { set({ ...snapshot, error }) },
    setNamespaces: (next: SettingsNamespaceView[]) => {
      if (snapshot.view === undefined)
        return
      set({ ...snapshot, view: { ...snapshot.view, namespaces: next } })
    },
  }
}

function createRemote(catalog: LlmModelCatalog, mutate?: ClientRemote['settings']['mutate']): ClientRemote {
  return {
    settings: {
      mutate: mutate ?? vi.fn(async () => ({ ok: false as const, error: { code: 'unused', message: 'unused' } })),
    },
    credentials: {
      describe: async () => ({ ok: true, value: {} }),
      set: async () => ({ ok: true, value: undefined }),
      unset: async () => ({ ok: true, value: undefined }),
    },
    llm: {
      listProviders: async () => ({ ok: true, value: [] }),
      listConfigurableProviders: async () => ({ ok: true, value: [] }),
      discoverModels: async () => ({ ok: true, value: [] }),
    },
    models: {
      catalog: vi.fn(async () => ({ ok: true as const, value: catalog })),
    },
    desktopFiles: {},
    $on: () => () => {},
  }
}

describe('modelsSettingsStore auxiliary model settings', () => {
  it('loads the auxiliary namespace together with the catalog slot list', async () => {
    const { face } = createDescribeFace([ns('auxiliary-model', { model: 'automatic' }, 4)])
    const remote = createRemote(catalogOf())
    const store = new ModelsSettingsStore(remote, schema, face)

    await store.load()

    const state = store.store.getSnapshot()
    expect(state.status).toBe('ready')
    expect(state.namespaces.get('auxiliary-model')?.revision).toBe(4)
    expect(state.auxiliary).toBeDefined()
    if (state.auxiliary === undefined || 'error' in state.auxiliary)
      throw new Error('expected auxiliary settings')
    expect(state.auxiliary.namespace.ns).toBe('auxiliary-model')
    expect(state.auxiliary.catalog.auxiliarySlots?.[0]?.id).toBe('session-title')
  })

  it('leaves the auxiliary section hidden on hosts without the auxiliary feature', async () => {
    const namespace = ns('auxiliary-model', { model: 'automatic' })
    const legacyCatalog = catalogOf({ auxiliarySlots: undefined })
    const { face } = createDescribeFace([namespace], { onEnsure: async () => {} })
    const remoteWithoutSlots = createRemote(legacyCatalog)
    const withoutSlots = new ModelsSettingsStore(remoteWithoutSlots, schema, face)
    await withoutSlots.load()
    expect(withoutSlots.store.getSnapshot().auxiliary).toBeUndefined()

    const { face: faceWithoutNamespace } = createDescribeFace([])
    const remoteWithoutNamespace = createRemote(catalogOf())
    const withoutNamespace = new ModelsSettingsStore(remoteWithoutNamespace, schema, faceWithoutNamespace)
    await withoutNamespace.load()
    expect(withoutNamespace.store.getSnapshot().auxiliary).toBeUndefined()
    expect(remoteWithoutNamespace.models.catalog).not.toHaveBeenCalled()
  })

  it('saves auxiliary preferences, accepts the returned view and updates the page snapshot', async () => {
    const previous = ns('auxiliary-model', { model: 'automatic' }, 4)
    const saved = ns('auxiliary-model', { model: { provider: 'deepseek-official', model: 'deepseek-chat' } }, 5)
    const mutate = vi.fn(async () => ({ ok: true as const, value: saved }))
    const { face } = createDescribeFace([previous])
    const remote = createRemote(catalogOf(), mutate)
    const store = new ModelsSettingsStore(remote, schema, face)
    await store.load()

    const operations = createModelsOperations(remote)
    const actions = auxiliaryActions(store, operations)
    const outcome = await actions.save(previous, [
      { op: 'set', path: ['model'], value: { provider: 'deepseek-official', model: 'deepseek-chat' } },
      { op: 'unset', path: ['reasoningEffort'] },
    ])

    expect(outcome.kind).toBe('written')
    expect(mutate).toHaveBeenCalledWith('auxiliary-model', [
      { op: 'set', path: ['model'], value: { provider: 'deepseek-official', model: 'deepseek-chat' } },
      { op: 'unset', path: ['reasoningEffort'] },
    ], 4)
    expect(face.getSnapshot().view?.namespaces.find(row => row.ns === 'auxiliary-model')?.revision).toBe(5)
    const auxiliary = store.store.getSnapshot().auxiliary
    if (auxiliary === undefined || 'error' in auxiliary)
      throw new Error('expected auxiliary settings')
    expect(auxiliary.namespace.revision).toBe(5)
    expect(auxiliary.namespace.value).toEqual({ model: { provider: 'deepseek-official', model: 'deepseek-chat' } })
  })

  it('reloads preferences and catalog on retry and surfaces settings failures', async () => {
    const originalCatalog = catalogOf()
    const refreshedCatalog = catalogOf({
      groups: [{
        id: 'deepseek-official',
        name: 'DeepSeek',
        models: [{ id: 'deepseek-reasoner', name: 'DeepSeek Reasoner' }],
      }],
    })
    const { face } = createDescribeFace([ns('auxiliary-model', { model: 'automatic' }, 2)])
    const remote = createRemote(originalCatalog)
    const catalogMock = remote.models.catalog as ReturnType<typeof vi.fn>
    catalogMock
      .mockResolvedValueOnce({ ok: true, value: originalCatalog })
      .mockResolvedValueOnce({ ok: true, value: refreshedCatalog })
    const store = new ModelsSettingsStore(remote, schema, face)
    await store.load()

    expect(await store.reloadAuxiliary()).toBeNull()
    const refreshed = store.store.getSnapshot().auxiliary
    if (refreshed === undefined || 'error' in refreshed)
      throw new Error('expected refreshed auxiliary settings')
    expect(refreshed.catalog.groups[0]?.models[0]?.id).toBe('deepseek-reasoner')

    const failing = createDescribeFace([ns('auxiliary-model', { model: 'automatic' }, 2)], {
      onEnsure: async () => { failing.setError('offline') },
    })
    const failingStore = new ModelsSettingsStore(createRemote(originalCatalog), schema, failing.face)
    await failingStore.load()
    const error = await failingStore.reloadAuxiliary()
    expect(error).toBe(locale.text('auxiliarySettingsFailed'))
    expect(failingStore.store.getSnapshot().auxiliary).toEqual({ error: locale.text('auxiliarySettingsFailed') })
  })

  it('uses modelDirectories for picker ordering, labels and refreshed catalogs', async () => {
    const directory = {
      pickerGroups: vi.fn((groups: LlmModelCatalog['groups']) => groups.map(group => ({ ...group, name: `Picker ${group.name}` }))),
      refreshCatalog: vi.fn(async () => {}),
      readCatalog: vi.fn(async () => ({ status: 'ready', value: catalogOf() })),
    }
    const host = {
      get: (name: string) => name === 'modelDirectories' ? directory : undefined,
      resolveText: (text: { readonly en: string, readonly zh?: string } | string) => typeof text === 'string' ? text : text.zh ?? text.en,
    }
    const { face } = createDescribeFace([ns('auxiliary-model', { model: 'automatic' }, 2)])
    const remote = createRemote(catalogOf())
    const store = new ModelsSettingsStore(remote, schema, face, host)
    await store.load()

    expect(remote.models.catalog).not.toHaveBeenCalled()
    expect(directory.readCatalog).toHaveBeenCalledTimes(1)
    expect(store.pickerGroups(catalogOf().groups)[0]?.name).toBe('Picker DeepSeek')
    expect(store.slotLabel({ en: 'Session titles', zh: '标题总结模型' })).toBe('标题总结模型')
    await store.reloadAuxiliary()
    expect(directory.refreshCatalog).toHaveBeenCalledTimes(1)
  })
})
