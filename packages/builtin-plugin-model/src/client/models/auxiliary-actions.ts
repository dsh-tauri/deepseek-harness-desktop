import type { LlmCatalogGroup, SettingsNamespaceView, SettingsPathOpView } from '../types/remotes.ts'
import type { ModelsOperations, SettingsWriteOutcome } from './operations.ts'
import type { SettingsSchemaOperations } from './schema-operations.ts'
import type { ModelsSettingsStore } from './store.ts'

export interface AuxiliaryActions {
  schema: SettingsSchemaOperations
  slotLabel: ModelsSettingsStore['slotLabel']
  pickerGroups: (groups: readonly LlmCatalogGroup[]) => readonly LlmCatalogGroup[]
  reload: ModelsSettingsStore['reloadAuxiliary']
  save: (namespace: SettingsNamespaceView, edits: SettingsPathOpView[]) => Promise<SettingsWriteOutcome>
}

export function auxiliaryActions(controller: ModelsSettingsStore, operations: ModelsOperations): Omit<AuxiliaryActions, 'reload'> {
  return {
    schema: controller.schema,
    slotLabel: label => controller.slotLabel(label),
    pickerGroups: groups => controller.pickerGroups(groups),
    save: async (namespace, edits) => {
      const outcome = await operations.writeSettings(namespace.ns, edits, namespace.revision)
      if (outcome.kind === 'written')
        controller.acceptWrite(namespace, outcome.view)
      return outcome
    },
  }
}
