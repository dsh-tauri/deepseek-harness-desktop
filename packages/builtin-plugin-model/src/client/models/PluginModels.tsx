import type { Context } from '@deepseek-ai/cordis'
import type { SettingsDescribeFace } from '@deepseek-ai/dsh-client-ui-settings/client'
import type { InjectFace, PropsRuntime } from '@deepseek-ai/dsh-client-ui-slots/client'
import type { LlmModelCatalog } from '../types/remotes.ts'
import type { AuxiliaryActions } from './auxiliary-actions.ts'
import type { ModelsSectionInjected } from './ModelsSection.tsx'
import type { AuxiliarySettings } from './store.ts'
import { shallowEqual } from '@deepseek-ai/dsh-client-store'
import { AuxiliaryModels } from './AuxiliaryModels.tsx'
import { AUXILIARY_NS } from './store.ts'

export interface ModelCatalogState {
  value: LlmModelCatalog | null
  status: 'idle' | 'loading' | 'ready' | 'error'
  error: string | null
}

export interface CatalogObservable {
  getSnapshot: () => ModelCatalogState
  subscribe: (listener: () => void) => () => void
}

interface PluginModelsInjected extends AuxiliaryActions {
  t: ModelsSectionInjected['t']
  hooks: {
    catalog: CatalogObservable
    settings: SettingsDescribeFace
  }
}

type Task = NonNullable<LlmModelCatalog['auxiliarySlots']>[number]

type TaskPage = InjectFace<PluginModelsInjected> & (
  | Pick<PropsRuntime<'plugins.bundle.settings'>, 'subject'>
  | (Pick<PropsRuntime<'plugins.item'>, 'view'> & { taskId: string })
)

function isBuiltin(task: Task): boolean {
  return task.rowId === undefined
}

export function PluginModels(props: TaskPage) {
  const { value: catalog, error: catalogError, status } = props.useCatalog(state => state)
  const { view, error: settingsError } = props.useSettings(state => state)
  if ('view' in props && props.view === 'summary')
    return props.t('taskModelSummary')
  const namespace = view?.namespaces.find(row => row.ns === AUXILIARY_NS)
  if (view && !namespace)
    return null
  let page: string
  let tasks: LlmModelCatalog['auxiliarySlots']
  if ('taskId' in props) {
    page = props.taskId
    tasks = catalog?.auxiliarySlots?.filter(task => isBuiltin(task) && task.id === page)
  }
  else {
    const { subject } = props
    if (subject.kind !== 'bundle' || !subject.pkg.enabled)
      return null
    const active = subject.pkg.rows.filter(row => row.enabled)
    if (!active.length)
      return null
    page = subject.pkg.name
    tasks = catalog?.auxiliarySlots?.filter(task => active.some(row => row.rowId === task.rowId))
  }
  if (catalog && !tasks?.length)
    return null
  const editable = tasks?.flatMap((task) => {
    const setting = view?.namespaces.find(row => row.ns === task.settingsNs)
    return setting ? [{ ...task, namespace: setting }] : []
  })
  if (view && editable?.length === 0)
    return null
  if (!catalog && !view && (settingsError === null || catalogError === null))
    return null
  let data: AuxiliarySettings | undefined
  if (settingsError !== null)
    data = { error: props.t('auxiliarySettingsFailed') }
  else if (catalogError !== null)
    data = { error: props.t('loadFailed') }
  else if (catalog && namespace)
    data = { catalog, namespace }
  return (
    <AuxiliaryModels
      key={page}
      tasks={editable}
      data={data}
      readOnly={!view?.writable}
      loading={status !== 'ready'}
      t={props.t}
      schema={props.schema}
      slotLabel={props.slotLabel}
      pickerGroups={props.pickerGroups}
      reload={props.reload}
      save={props.save}
    />
  )
}

export function registerPluginModels(
  ctx: Context,
  cleanup: { add: (dispose: () => void) => void },
  injected: PluginModelsInjected,
): void {
  cleanup.add(ctx.slots.inject('plugins.bundle.settings', () => ctx.slots.register({
    name: 'plugins.bundle.settings',
    id: 'auxiliary-model',
    inject: () => injected,
  }, PluginModels)))
  cleanup.add(ctx.slots.inject('plugins.item', function* () {
    const pages = new Map<string, { label: Task['label'], dispose: () => void }>()
    const { catalog, settings } = injected.hooks
    const update = () => {
      const tasks = catalog.getSnapshot().value?.auxiliarySlots ?? []
      const { view } = settings.getSnapshot()
      const builtin = tasks.filter(task => isBuiltin(task) && (!view || view.namespaces.some(row => row.ns === task.settingsNs)))
      for (const [id, page] of pages) {
        if (builtin.some(task => task.id === id && shallowEqual(task.label, page.label)))
          continue
        page.dispose()
        pages.delete(id)
      }
      for (const { id, label } of builtin) {
        if (pages.has(id))
          continue
        try {
          const dispose = ctx.slots.register({
            name: 'plugins.item',
            id: `${AUXILIARY_NS}:${id}`,
            order: 50,
            label: () => injected.slotLabel(label),
            inject: () => ({ ...injected, taskId: id }),
          }, PluginModels)
          pages.set(id, { label, dispose })
        }
        catch (error) {
          console.error(`[dsh-tauri-model] Could not register the Plugins page for task "${id}"`, error)
        }
      }
    }
    yield () => {
      for (const page of pages.values())
        page.dispose()
    }
    yield catalog.subscribe(update)
    yield settings.subscribe(update)
    update()
  }))
}
