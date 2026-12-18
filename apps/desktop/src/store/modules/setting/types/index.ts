import type { Appearance } from '../../../../../../../packages/builtin-plugin-tauri/src/shared/appearance'

export interface AppSettingUpdate {
  proxyUrl?: string
  appearance?: Appearance
  port?: number
  host?: string
  zoomFactor?: number
  harnessMaxHeapMb?: number
  autoStart?: boolean
  autoUpdate?: boolean
  cliLinkEnabled?: boolean
  closeAction?: string
  backupRetentionCount?: number
  backupIncludeCredentials?: boolean
  pluginRegistry?: string | null
  coreNpmRegistry?: string | null
}

export type ZoomAction = 'increase' | 'decrease' | 'reset'
