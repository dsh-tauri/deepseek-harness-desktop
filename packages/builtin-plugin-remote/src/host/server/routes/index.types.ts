import type { CoreProfileItem, CoreTarget, CoreTaskEvent, CoreVersionItem, RemoteInstanceStatus } from '../../../shared/core'
import type { RemoteAuthMethod, RemoteConnectionState, RemoteProgress, RemoteTunnelMode } from '../../types/index'

export interface RemoteMachineListItem {
  id?: string
  name?: string
  host?: string
  port?: number
  user?: string
  hasPassword?: boolean
  hasPassphrase?: boolean
  remotePort?: number
  profileName?: string
  startCommand?: string
  color?: string
  tintBorder?: boolean
  state?: RemoteConnectionState
  tunnelBaseUrl?: string
  lastError?: string
  dshMissing?: boolean
  progress?: RemoteProgress
  nextRetryAt?: number
  authMethod?: RemoteAuthMethod
}

export interface RemoteSettingsBody {
  enabled?: boolean
}

export interface RemoteSettingsResponse {
  enabled?: boolean
  error?: string
}

export interface RemoteSessionRoleResponse {
  role?: string
  remote?: boolean
  origin?: string
  error?: string
}

export interface RemoteMachinesResponse {
  enabled?: boolean
  items?: RemoteMachineListItem[]
  discovered?: RemoteMachineListItem[]
  error?: string
}

export interface RemoteMachineRowBody {
  name?: string
  host?: string
  port?: number
  user?: string
  remotePort?: number
  profileName?: string
  startCommand?: string
  color?: string
  tintBorder?: boolean
}

export interface RemoteMachineSecretsBody {
  password?: string
  passphrase?: string
}

export interface RemoteMachineSaveBody {
  machineId?: string
  row?: RemoteMachineRowBody
  secrets?: RemoteMachineSecretsBody
}

export interface RemoteMachineIdBody {
  machineId?: string
}

export interface RemoteInstallRequestBody {
  machineId?: string
  reinstall?: boolean
  /** 用户已确认端口上实例档案不符、仍要强制重装（issue #1600 C 策略）。 */
  ackProfileMismatch?: boolean
}

export interface RemoteAccessTunnelBody {
  mode?: RemoteTunnelMode
  token?: string
  hostname?: string
}

export interface GetAccessQuery {
  sincePairingUseSeq?: number
}

export interface GetMachinesEventsQuery {
  machineId?: string
  sinceSeq?: number
}

export interface GetCoreCurrentQuery {
  machineId: string
}

export interface GetCoreProfilesQuery {
  machineId: string
}

export interface GetCoreInstanceQuery {
  machineId: string
}

export interface RemoteCoreCurrentResponse {
  item?: CoreTarget
  error?: string
}

export interface RemoteCoreProfilesResponse {
  items?: CoreProfileItem[]
  error?: string
}

export interface RemoteCoreInstanceResponse {
  item?: RemoteInstanceStatus
  error?: string
}

export interface RemoteCoreVersionsResponse {
  items?: CoreVersionItem[]
  error?: string
}

export interface RemoteMachineEventItem {
  seq?: number
  ts?: string
  machineId?: string
  stage?: string
  line?: string
  terminal?: string
  reason?: string
}

export interface RemoteMachineEventsResponse {
  items?: RemoteMachineEventItem[]
  nextSeq?: number
  error?: string
}

export interface RemoteTestResponse {
  ok?: boolean
  banner?: string
  message?: string
  error?: string
}

export interface RemoteConnectResponse {
  tunnelBaseUrl?: string
  error?: string
}

export interface RemoteInstallResponse {
  installed?: string[]
  dshRef?: string
  dshVersion?: string
  dshPath?: string
  credentialsCopied?: boolean
  credentialsError?: string
  error?: string
}

export interface RemoteActionResponse {
  error?: string
}

export interface SyncPreviewPluginItem {
  name?: string
  spec?: string
  syncable?: boolean
  reason?: string
}

export interface SyncPreviewSkillItem {
  name?: string
  root?: string
}

export interface SyncPreviewResponse {
  plugins?: SyncPreviewPluginItem[]
  skills?: SyncPreviewSkillItem[]
  error?: string
}

export interface SyncPluginRefBody {
  name?: string
  spec?: string
}

export interface SyncSkillRefBody {
  name?: string
  root?: string
}

export interface SyncApplyBody {
  machineId?: string
  plugins?: SyncPluginRefBody[]
  skills?: SyncSkillRefBody[]
}

export interface SyncApplyItemResult {
  kind?: string
  name?: string
  root?: string
  ok?: boolean
  error?: string
  log?: string
}

export interface SyncApplyResponse {
  items?: SyncApplyItemResult[]
  error?: string
}

export interface RemoteCoreInstallBody {
  machineId?: string
  version?: string
  force?: boolean
}

export interface RemoteCoreSwitchBody {
  machineId?: string
  version?: string
}

export interface RemoteCoreTaskAcceptedResponse {
  taskId?: string
  error?: string
}

export interface GetCoreTasksEventsQuery {
  taskId?: string
  sinceSeq?: string | number
}

export interface RemoteCoreTaskEventsResponse {
  items?: CoreTaskEvent[]
  nextSeq?: number
  error?: string
}
