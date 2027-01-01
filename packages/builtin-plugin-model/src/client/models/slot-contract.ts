import type {} from '@deepseek-ai/dsh-client-ui-slots/client'
import type { ProviderDirectoryEntry } from './store.ts'

declare module '@deepseek-ai/dsh-client-ui-slots/client' {
  interface SlotMap {
    'settings.models.provider-card': { kind: 'keyed', scope: 'root', owner: ProviderCardExtrasOwnerProps }
    'settings.models.sign-in': { kind: 'single', scope: 'root', owner: { complete: () => void, useApiKey: () => void } }
    'settings.models.footer': { kind: 'list', scope: 'root', owner: ModelsFooterOwnerProps }
  }
}

export interface ProviderCardExtrasOwnerProps {
  provider: ProviderDirectoryEntry
  configured: boolean
  keyConfigured: boolean
}

export interface ModelsFooterOwnerProps {
  children?: never
}

export interface PluginConfigViewProps {
  readonly view: 'summary' | 'page'
  readonly form?: unknown
}

export interface PluginRowRef {
  readonly rowId: string
  readonly moduleName: string
  readonly enabled: boolean
}

export interface PluginPackageRef {
  readonly name: string
  readonly version?: string
  readonly installed: boolean
  readonly availability: unknown
  readonly official: boolean
  readonly enabled: boolean
  readonly rows: readonly PluginRowRef[]
}

export type PluginsSubject
  = | { readonly kind: 'bundle', readonly pkg: PluginPackageRef }
    | { readonly kind: 'row', readonly pkg: PluginPackageRef, readonly row: PluginRowRef }
    | { readonly kind: 'item', readonly id: string }

export interface PluginDetailProps {
  readonly subject: PluginsSubject
}

declare module '@deepseek-ai/dsh-client-ui-slots/client' {
  interface SlotMap {
    'plugins.item': { kind: 'list', scope: 'root', owner: PluginConfigViewProps }
    'plugins.bundle.settings': { kind: 'list', scope: 'root', owner: PluginDetailProps }
  }
}
