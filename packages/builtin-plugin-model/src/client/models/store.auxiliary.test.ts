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

function createRemote(
  catalog: LlmModelCatalog,
  mutate?: ClientRemote['settings']['mutate'],
  overrides?: {
    catalogCall?: ClientRemote['models']['catalog']
    listProviders?: ClientRemote['llm']['listProviders']
    listConfigurableProviders?: ClientRemote['llm']['listConfigurableProviders']
  },
): ClientRemote {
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
      listProviders: overrides?.listProviders ?? (async () => ({ ok: true, value: [] })),
      listConfigurableProviders: overrides?.listConfigurableProviders ?? (async () => ({ ok: true, value: [] })),
      discoverModels: async () => ({ ok: true, value: [] }),
    },
    models: {
      catalog: overrides?.catalogCall ?? vi.fn(async () => ({ ok: true as const, value: catalog })),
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

  it('keeps the full load result and newer auxiliary reload when the load finishes last', async () => {
    const loadCatalog = Promise.withResolvers<Awaited<ReturnType<ClientRemote['models']['catalog']>>>()
    const freshCatalog = catalogOf({
      groups: [{
        id: 'deepseek-official',
        name: 'DeepSeek',
        models: [{ id: 'deepseek-reasoner', name: 'DeepSeek Reasoner' }],
      }],
    })
    const catalogCall = vi.fn()
      .mockImplementationOnce(() => loadCatalog.promise)
      .mockResolvedValueOnce({ ok: true as const, value: freshCatalog })
    const { face } = createDescribeFace([
      ns('auxiliary-model', { model: 'automatic' }, 2),
      ns('llm-deepseek', {}, 1),
    ])
    const store = new ModelsSettingsStore(createRemote(catalogOf(), undefined, {
      catalogCall,
      listConfigurableProviders: async () => ({
        ok: true,
        value: [{ provider: 'deepseek-official', displayName: 'DeepSeek Official', settingsNs: 'llm-deepseek', settingsPath: [] }],
      }),
    }), schema, face)

    const load = store.load()
    await vi.waitFor(() => expect(catalogCall).toHaveBeenCalledTimes(1))
    expect(store.store.getSnapshot().status).toBe('loading')
    expect(await store.reloadAuxiliary()).toBeNull()
    const duringLoad = store.store.getSnapshot()
    expect(duringLoad.status).toBe('loading')
    const reloaded = duringLoad.auxiliary
    if (reloaded === undefined || 'error' in reloaded)
      throw new Error('expected reloaded auxiliary settings')
    expect(reloaded.catalog).toEqual(freshCatalog)

    loadCatalog.resolve({ ok: true, value: catalogOf() })
    await load
    const finalState = store.store.getSnapshot()
    expect(finalState.status).toBe('ready')
    expect(finalState.error).toBeNull()
    expect(finalState.rows.map(row => row.entry.provider)).toEqual(['deepseek-official'])
    expect(finalState.namespaces.has('llm-deepseek')).toBe(true)
    expect(finalState.namespaces.has('auxiliary-model')).toBe(true)
    const finalAuxiliary = finalState.auxiliary
    if (finalAuxiliary === undefined || 'error' in finalAuxiliary)
      throw new Error('expected latest auxiliary settings')
    expect(finalAuxiliary.catalog).toEqual(freshCatalog)
    expect(catalogCall).toHaveBeenCalledTimes(2)
  })

  it('keeps a newer reload error when a suspended full load finishes later', async () => {
    const loadCatalog = Promise.withResolvers<Awaited<ReturnType<ClientRemote['models']['catalog']>>>()
    const catalogCall = vi.fn()
      .mockImplementationOnce(() => loadCatalog.promise)
      .mockResolvedValueOnce({ ok: false as const, error: { code: 'failed', message: 'catalog down' } })
    const { face } = createDescribeFace([
      ns('auxiliary-model', { model: 'automatic' }, 2),
      ns('llm-deepseek', {}, 1),
    ])
    const store = new ModelsSettingsStore(createRemote(catalogOf(), undefined, {
      catalogCall,
      listConfigurableProviders: async () => ({
        ok: true,
        value: [{ provider: 'deepseek-official', displayName: 'DeepSeek Official', settingsNs: 'llm-deepseek', settingsPath: [] }],
      }),
    }), schema, face)

    const load = store.load()
    await vi.waitFor(() => expect(catalogCall).toHaveBeenCalledTimes(1))
    expect(await store.reloadAuxiliary()).toBe('catalog down')
    const duringLoad = store.store.getSnapshot()
    expect(duringLoad.status).toBe('loading')
    expect(duringLoad.auxiliary).toEqual({ error: 'catalog down' })

    loadCatalog.resolve({ ok: true, value: catalogOf() })
    await load
    const finalState = store.store.getSnapshot()
    expect(finalState.status).toBe('ready')
    expect(finalState.error).toBeNull()
    expect(finalState.rows.map(row => row.entry.provider)).toEqual(['deepseek-official'])
    expect(finalState.namespaces.has('llm-deepseek')).toBe(true)
    expect(finalState.auxiliary).toEqual({ error: 'catalog down' })
  })

  it('lets a newer full load replace an older in-flight load', async () => {
    const firstCatalog = Promise.withResolvers<Awaited<ReturnType<ClientRemote['models']['catalog']>>>()
    const secondCatalog = Promise.withResolvers<Awaited<ReturnType<ClientRemote['models']['catalog']>>>()
    const newerCatalog = catalogOf({
      groups: [{
        id: 'deepseek-official',
        name: 'DeepSeek',
        models: [{ id: 'deepseek-reasoner', name: 'DeepSeek Reasoner' }],
      }],
    })
    const catalogCall = vi.fn()
      .mockImplementationOnce(() => firstCatalog.promise)
      .mockImplementationOnce(() => secondCatalog.promise)
    let directoryCalls = 0
    const { face } = createDescribeFace([
      ns('auxiliary-model', { model: 'automatic' }, 2),
      ns('llm-deepseek', {}, 1),
    ])
    const store = new ModelsSettingsStore(createRemote(catalogOf(), undefined, {
      catalogCall,
      listConfigurableProviders: async () => {
        directoryCalls += 1
        return {
          ok: true,
          value: [directoryCalls === 1
            ? { provider: 'openai', displayName: 'OpenAI', settingsNs: 'llm-deepseek', settingsPath: [] }
            : { provider: 'deepseek-official', displayName: 'DeepSeek Official', settingsNs: 'llm-deepseek', settingsPath: [] }],
        }
      },
    }), schema, face)

    const firstLoad = store.load()
    await vi.waitFor(() => expect(catalogCall).toHaveBeenCalledTimes(1))
    const secondLoad = store.load()
    await vi.waitFor(() => expect(catalogCall).toHaveBeenCalledTimes(2))
    secondCatalog.resolve({ ok: true, value: newerCatalog })
    await secondLoad
    const afterSecond = store.store.getSnapshot()
    expect(afterSecond.status).toBe('ready')
    expect(afterSecond.rows.map(row => row.entry.provider)).toEqual(['deepseek-official'])
    const currentAuxiliary = afterSecond.auxiliary
    if (currentAuxiliary === undefined || 'error' in currentAuxiliary)
      throw new Error('expected newer auxiliary settings')
    expect(currentAuxiliary.catalog).toEqual(newerCatalog)

    firstCatalog.resolve({ ok: true, value: catalogOf() })
    await firstLoad
    const finalState = store.store.getSnapshot()
    expect(finalState.status).toBe('ready')
    expect(finalState.rows.map(row => row.entry.provider)).toEqual(['deepseek-official'])
    const finalAuxiliary = finalState.auxiliary
    if (finalAuxiliary === undefined || 'error' in finalAuxiliary)
      throw new Error('expected newer auxiliary settings')
    expect(finalAuxiliary.catalog).toEqual(newerCatalog)
  })

  it('keeps a newer reload result when an earlier load fails late', async () => {
    const refreshedCatalog = catalogOf({
      groups: [{
        id: 'deepseek-official',
        name: 'DeepSeek',
        models: [{ id: 'deepseek-reasoner', name: 'DeepSeek Reasoner' }],
      }],
    })
    const oldProviders = Promise.withResolvers<Awaited<ReturnType<ClientRemote['llm']['listProviders']>>>()
    const catalogCall = vi.fn(async () => ({ ok: true as const, value: refreshedCatalog }))
    const { face } = createDescribeFace([ns('auxiliary-model', { model: 'automatic' }, 2)])
    const store = new ModelsSettingsStore(createRemote(catalogOf(), undefined, {
      catalogCall,
      listProviders: () => oldProviders.promise,
    }), schema, face)

    const oldLoad = store.load()
    expect(store.store.getSnapshot().status).toBe('loading')
    expect(await store.reloadAuxiliary()).toBeNull()
    const afterReload = store.store.getSnapshot()
    expect(afterReload.status).toBe('loading')
    const reloaded = afterReload.auxiliary
    if (reloaded === undefined || 'error' in reloaded)
      throw new Error('expected reloaded auxiliary settings')
    expect(reloaded.catalog.groups[0]?.models[0]?.id).toBe('deepseek-reasoner')

    oldProviders.resolve({ ok: false, error: { code: 'stale', message: 'old load failed' } })
    await oldLoad
    const finalState = store.store.getSnapshot()
    expect(finalState.status).toBe('error')
    expect(finalState.error).toBe('old load failed')
    const finalAuxiliary = finalState.auxiliary
    if (finalAuxiliary === undefined || 'error' in finalAuxiliary)
      throw new Error('expected latest auxiliary settings')
    expect(finalAuxiliary.catalog).toEqual(refreshedCatalog)
    expect(catalogCall).toHaveBeenCalledTimes(1)
  })

  it('keeps a newer reload failure when an earlier load fails late', async () => {
    const oldProviders = Promise.withResolvers<Awaited<ReturnType<ClientRemote['llm']['listProviders']>>>()
    let failEnsure = false
    const describe = createDescribeFace([ns('auxiliary-model', { model: 'automatic' }, 2)], {
      onEnsure: async () => {
        if (failEnsure)
          describe.setError('offline')
      },
    })
    const store = new ModelsSettingsStore(createRemote(catalogOf(), undefined, {
      listProviders: () => oldProviders.promise,
    }), schema, describe.face)

    const oldLoad = store.load()
    expect(store.store.getSnapshot().status).toBe('loading')
    failEnsure = true
    const expectedError = locale.text('auxiliarySettingsFailed')
    expect(await store.reloadAuxiliary()).toBe(expectedError)
    const failedState = store.store.getSnapshot()
    expect(failedState.status).toBe('loading')
    expect(failedState.error).toBeNull()
    expect(failedState.auxiliary).toEqual({ error: expectedError })

    oldProviders.resolve({ ok: false, error: { code: 'stale', message: 'old load failed' } })
    await oldLoad
    const finalState = store.store.getSnapshot()
    expect(finalState.status).toBe('error')
    expect(finalState.error).toBe('old load failed')
    expect(finalState.auxiliary).toEqual({ error: expectedError })
  })

  it('keeps only the latest result across overlapping retries', async () => {
    const initial = catalogOf()
    const refreshed = catalogOf({
      groups: [{
        id: 'deepseek-official',
        name: 'DeepSeek',
        models: [{ id: 'deepseek-reasoner', name: 'DeepSeek Reasoner' }],
      }],
    })
    const restored = catalogOf({
      groups: [{
        id: 'deepseek-official',
        name: 'DeepSeek',
        models: [{ id: 'deepseek-flash', name: 'DeepSeek Flash' }],
      }],
    })
    const first = Promise.withResolvers<Awaited<ReturnType<ClientRemote['models']['catalog']>>>()
    const second = Promise.withResolvers<Awaited<ReturnType<ClientRemote['models']['catalog']>>>()
    const catalogCall = vi.fn()
      .mockImplementationOnce(() => first.promise)
      .mockImplementationOnce(() => second.promise)
      .mockResolvedValueOnce({ ok: false as const, error: { code: 'failed', message: 'catalog down' } })
      .mockResolvedValueOnce({ ok: true as const, value: restored })
    const auxiliaryNamespace = ns('auxiliary-model', { model: 'automatic' }, 2)
    const { face } = createDescribeFace([auxiliaryNamespace])
    const store = new ModelsSettingsStore(createRemote(catalogOf(), undefined, { catalogCall }), schema, face)
    store.store.set({
      status: 'ready',
      error: null,
      credentialError: null,
      writable: true,
      rows: [],
      auxiliary: { namespace: auxiliaryNamespace, catalog: initial },
      namespaces: new Map([['auxiliary-model', auxiliaryNamespace]]),
    })

    const firstReload = store.reloadAuxiliary()
    const secondReload = store.reloadAuxiliary()
    second.resolve({ ok: true, value: refreshed })
    expect(await secondReload).toBeNull()
    first.resolve({ ok: false, error: { code: 'stale', message: 'stale failure' } })
    expect(await firstReload).toBeNull()
    const latest = store.store.getSnapshot()
    expect(latest.status).toBe('ready')
    expect(latest.error).toBeNull()
    const latestAuxiliary = latest.auxiliary
    if (latestAuxiliary === undefined || 'error' in latestAuxiliary)
      throw new Error('expected latest auxiliary settings')
    expect(latestAuxiliary.catalog.groups[0]?.models[0]?.id).toBe('deepseek-reasoner')

    expect(await store.reloadAuxiliary()).toBe('catalog down')
    expect(store.store.getSnapshot().auxiliary).toEqual({ error: 'catalog down' })
    expect(await store.reloadAuxiliary()).toBeNull()
    const retried = store.store.getSnapshot()
    expect(retried.status).toBe('ready')
    const retriedAuxiliary = retried.auxiliary
    if (retriedAuxiliary === undefined || 'error' in retriedAuxiliary)
      throw new Error('expected restored auxiliary settings')
    expect(retriedAuxiliary.catalog.groups[0]?.models[0]?.id).toBe('deepseek-flash')
  })
})
