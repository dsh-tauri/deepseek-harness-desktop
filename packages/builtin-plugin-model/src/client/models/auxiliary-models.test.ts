// @vitest-environment jsdom
import type { SettingsDescribeFace, SettingsMirrorSnapshot } from '@deepseek-ai/dsh-client-ui-settings/client'
import type { ClientRemote, JsonValue, LlmModelCatalog, SettingsNamespaceView } from '../types/remotes.ts'
import type { ModelsSectionInjected } from './ModelsSection.tsx'
import type { SettingsSchemaOperations } from './schema-operations.ts'
import type { ModelsSettingsState } from './store.ts'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { createElement, useSyncExternalStore } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { AuxiliaryModels } from './AuxiliaryModels.tsx'
import { en } from './locales.ts'
import { ModelsSection } from './ModelsSection.tsx'
import { createModelsOperations } from './operations.ts'
import { PluginModels } from './PluginModels.tsx'
import { ModelsSettingsStore } from './store.ts'

vi.mock('@deepseek-ai/dsh-client-ui-primitives/client', async () => {
  const { createElement } = await import('react')
  return {
    IconChevronDownOutlineRegular: () => null,
    Button: ({ children, ...props }: Record<string, unknown>) => createElement('button', props, children as never),
    Modal: () => null,
    Menu: (props: {
      open: boolean
      items: readonly ({ id?: string, label?: unknown, text?: string, type?: string })[]
      onSelect: (key: string) => void
      anchor: unknown
    }) => createElement(
      'div',
      null,
      props.anchor as never,
      props.open
        ? createElement('div', { role: 'menu' }, props.items.flatMap((item) => {
            if (item.type === 'label' || item.id === undefined)
              return []
            const label = typeof item.label === 'string' ? item.label : item.text ?? item.id
            return [createElement('button', { key: item.id, type: 'button', role: 'menuitem', onClick: () => props.onSelect(item.id!) }, label)]
          }))
        : null,
    ),
  }
})

vi.mock('../ui/model-extras', () => ({
  ModelConfigToolbar: () => null,
  modelExtrasTranslate: (key: string) => key,
}))

afterEach(() => {
  cleanup()
  document.body.innerHTML = ''
})

const t = ((key: keyof typeof en) => en[key]) as ModelsSectionInjected['t']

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
  return { ns: name, schema: {}, value, applies: 'live', secrets: [], revision }
}

const catalog: LlmModelCatalog = {
  default: { provider: 'deepseek-official', model: 'deepseek-chat' },
  routableProviders: ['deepseek-official'],
  auxiliaryAutomatic: { provider: 'deepseek-official', model: 'deepseek-chat' },
  auxiliarySlots: [{
    id: 'session-title',
    settingsNs: 'auxiliary-model-session-title',
    label: { en: 'Session titles', zh: '标题总结模型' },
    defaultModel: 'auxiliary',
    defaultEffort: 'lowest',
  }],
  groups: [{
    id: 'deepseek-official',
    name: 'DeepSeek',
    models: [
      { id: 'deepseek-chat', name: 'DeepSeek Chat', reasoning: { efforts: [{ id: 'high', name: 'High' }], defaultEffort: 'high' } },
      { id: 'deepseek-reasoner', name: 'DeepSeek Reasoner' },
    ],
  }],
}

function createDescribeFace(namespaces: SettingsNamespaceView[], writable = true) {
  let snapshot: SettingsMirrorSnapshot = {
    status: 'ready',
    view: { namespaces, writable, hasDocument: false },
    error: null,
  }
  const listeners = new Set<() => void>()
  const notify = (): void => {
    for (const listener of listeners)
      listener()
  }
  const face: SettingsDescribeFace = {
    getSnapshot: () => snapshot,
    subscribe: (listener) => {
      listeners.add(listener)
      return () => {
        listeners.delete(listener)
      }
    },
    ensure: async () => {},
    acceptView: (view) => {
      const current = snapshot.view
      if (current === undefined)
        throw new Error('missing view')
      snapshot = {
        ...snapshot,
        view: { ...current, namespaces: current.namespaces.map(row => row.ns === view.ns ? view : row) },
      }
      notify()
    },
  }
  return face
}

function createRemote(mutate: ClientRemote['settings']['mutate']): ClientRemote {
  return {
    settings: { mutate },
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
    models: { catalog: async () => ({ ok: true, value: catalog }) },
    desktopFiles: {},
    $on: () => () => {},
  }
}

function auxiliaryProps(overrides?: Record<string, unknown>) {
  return {
    schema,
    slotLabel: (label: { readonly en: string, readonly zh?: string } | string) => typeof label === 'string' ? label : label.zh ?? label.en,
    pickerGroups: (groups: readonly LlmModelCatalog['groups'][number][]) => groups,
    reload: vi.fn(async () => null),
    save: vi.fn(async () => ({ kind: 'written' as const, view: ns('auxiliary-model', {}, 2) })),
    data: { catalog, namespace: ns('auxiliary-model', { model: { provider: 'deepseek-official', model: 'deepseek-chat' } }, 1) },
    readOnly: false,
    loading: false,
    t,
    ...overrides,
  }
}

describe('auxiliaryModels', () => {
  it('renders the auxiliary model section and saves a picked model route', async () => {
    const props = auxiliaryProps()
    render(createElement(AuxiliaryModels, props))

    expect(screen.getByRole('heading', { name: 'Auxiliary models' })).toBeTruthy()
    const trigger = screen.getByRole('button', { name: 'Default auxiliary model' })
    expect(trigger.textContent).toContain('DeepSeek Chat · DeepSeek')

    fireEvent.click(trigger)
    fireEvent.click(await screen.findByText('DeepSeek Reasoner · DeepSeek'))

    await waitFor(() => {
      expect(props.save).toHaveBeenCalledWith(
        { ns: 'auxiliary-model', schema: {}, value: { model: { provider: 'deepseek-official', model: 'deepseek-chat' } }, applies: 'live', secrets: [], revision: 1 },
        [
          { op: 'set', path: ['model'], value: { provider: 'deepseek-official', model: 'deepseek-reasoner' } },
          { op: 'unset', path: ['reasoningEffort'] },
        ],
      )
    })
  })

  it('renders per-task rows and keeps them disabled when settings are read-only', () => {
    const taskNamespace = ns('auxiliary-model-session-title', { model: 'auxiliary' }, 3)
    render(createElement(AuxiliaryModels, auxiliaryProps({
      readOnly: true,
      tasks: [{ ...catalog.auxiliarySlots![0]!, namespace: taskNamespace }],
    })))

    expect(screen.getByRole('heading', { name: 'Models' })).toBeTruthy()
    expect(screen.getByText('Session titles')).toBeTruthy()
    const triggers = screen.getAllByRole('button', { name: /Session titles/ })
    expect(triggers.length).toBeGreaterThan(0)
    for (const trigger of triggers)
      expect((trigger as HTMLButtonElement).disabled).toBe(true)
  })

  it('surfaces load errors and retries', async () => {
    const props = auxiliaryProps({ data: { error: 'offline' } })
    render(createElement(AuxiliaryModels, props))

    expect(screen.getByRole('alert').textContent).toContain('offline')
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await waitFor(() => expect(props.reload).toHaveBeenCalledTimes(1))
  })
})

describe('modelsSection auxiliary integration', () => {
  it('shows the auxiliary section under providers and persists a picked model', async () => {
    const initial = ns('auxiliary-model', { model: { provider: 'deepseek-official', model: 'deepseek-chat' } }, 4)
    const saved = ns('auxiliary-model', { model: { provider: 'deepseek-official', model: 'deepseek-reasoner' } }, 5)
    const mutate = vi.fn(async () => ({ ok: true as const, value: saved }))
    const remote = createRemote(mutate)
    const page = new ModelsSettingsStore(remote, schema, createDescribeFace([initial]))
    await page.load()
    const useSnapshot = <T>(selector: (state: ModelsSettingsState) => T): T =>
      useSyncExternalStore(page.store.subscribe, () => selector(page.store.getSnapshot()))

    render(createElement(ModelsSection, {
      controller: page,
      useSnapshot,
      operations: createModelsOperations(remote),
      schema,
      t,
      renderSlot: () => null,
    } as never))

    expect(screen.getByRole('heading', { name: 'Auxiliary models' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Default auxiliary model' }))
    fireEvent.click(await screen.findByText('DeepSeek Reasoner · DeepSeek'))

    await waitFor(() => {
      expect(mutate).toHaveBeenCalledWith('auxiliary-model', [
        { op: 'set', path: ['model'], value: { provider: 'deepseek-official', model: 'deepseek-reasoner' } },
        { op: 'unset', path: ['reasoningEffort'] },
      ], 4)
    })
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Default auxiliary model' }).textContent).toContain('DeepSeek Reasoner · DeepSeek')
    })
  })
})

describe('pluginModels', () => {
  const hooks = {
    useCatalog: <T>(selector: (state: { value: LlmModelCatalog | null, status: 'ready', error: null }) => T): T =>
      selector({ value: catalog, status: 'ready', error: null }),
    useSettings: <T>(selector: (state: SettingsMirrorSnapshot) => T): T => selector({
      status: 'ready',
      view: { namespaces: [ns('auxiliary-model', { model: 'automatic' }, 2), ns('auxiliary-model-session-title', { model: 'auxiliary', reasoningEffort: 'high' }, 3)], writable: true, hasDocument: false },
      error: null,
    }),
  }

  it('renders task overrides on a bundle settings page', async () => {
    const rowCatalog: LlmModelCatalog = {
      ...catalog,
      auxiliarySlots: [{ ...catalog.auxiliarySlots![0]!, rowId: 'row-1' }],
    }
    const props = auxiliaryProps()
    render(createElement(PluginModels, {
      ...props,
      useSettings: hooks.useSettings,
      useCatalog: <T>(selector: (state: { value: LlmModelCatalog | null, status: 'ready', error: null }) => T): T =>
        selector({ value: rowCatalog, status: 'ready', error: null }),
      subject: {
        kind: 'bundle',
        pkg: {
          name: 'bundle-x',
          installed: true,
          availability: {},
          official: true,
          enabled: true,
          rows: [{ rowId: 'row-1', moduleName: 'plugin-x', enabled: true }],
        },
      },
    } as never))
    expect(screen.getByRole('heading', { name: 'Models' })).toBeTruthy()
    expect(screen.getByText('Session titles')).toBeTruthy()
    const modelTrigger = screen.getByRole('button', { name: 'Session titles' }) as HTMLButtonElement
    expect(modelTrigger.value).toBe('auxiliary')
    expect(modelTrigger.textContent).toContain('Use auxiliary model')
    expect(modelTrigger.disabled).toBe(false)
    const reasoningTrigger = screen.getByRole('button', { name: 'Session titles · Reasoning levels' }) as HTMLButtonElement
    expect(reasoningTrigger.value).toBe('high')
    expect(reasoningTrigger.textContent).toBe('High')
    expect(reasoningTrigger.disabled).toBe(false)

    fireEvent.click(modelTrigger)
    fireEvent.click(screen.getByRole('menuitem', { name: 'Use primary model' }))
    await waitFor(() => {
      expect(props.save).toHaveBeenCalledWith(
        expect.objectContaining({ ns: 'auxiliary-model-session-title', revision: 3 }),
        [
          { op: 'set', path: ['model'], value: 'primary' },
          { op: 'unset', path: ['reasoningEffort'] },
        ],
      )
    })
  })

  it('renders a built-in task page', () => {
    render(createElement(PluginModels, {
      ...auxiliaryProps(),
      ...hooks,
      taskId: 'session-title',
      view: 'page',
    } as never))
    expect(screen.getByText('Session titles')).toBeTruthy()
    const modelTrigger = screen.getByRole('button', { name: 'Session titles' }) as HTMLButtonElement
    expect(modelTrigger.value).toBe('auxiliary')
    expect(modelTrigger.textContent).toContain('Use auxiliary model')
    expect(modelTrigger.disabled).toBe(false)
    const reasoningTrigger = screen.getByRole('button', { name: 'Session titles · Reasoning levels' }) as HTMLButtonElement
    expect(reasoningTrigger.value).toBe('high')
    expect(reasoningTrigger.textContent).toBe('High')
    expect(reasoningTrigger.disabled).toBe(false)
  })

  it('renders a summary for the plugin list', () => {
    const { container } = render(createElement(PluginModels, {
      ...auxiliaryProps(),
      ...hooks,
      view: 'summary',
      subject: { kind: 'item', id: 'auxiliary-model:session-title' },
    } as never))
    expect(container.textContent).toBe('Choose a model and reasoning effort for this task.')
    expect(screen.queryByRole('button')).toBeNull()
    expect(screen.queryByRole('heading')).toBeNull()
    expect(screen.queryByRole('menu')).toBeNull()
  })
})
