import type { GetApiTauriRemoteMachinesResponse } from '@/apis/remote.types'
import { useEventListener, useUnmount, useWatch } from '@reause/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useRef, useState } from 'react'
import { getMachines, getMachinesEvents, postMachinesConnect, postMachinesDisconnect } from '@/apis/remote'
import { queryKeys } from '@/config/query-keys'
import { isHostedDocument, isHostedServiceDocument } from '@/utils/window-presentation'

type RemoteMachineListItem = NonNullable<GetApiTauriRemoteMachinesResponse['items']>[number]
type RemoteConnectionState = NonNullable<RemoteMachineListItem['state']>
type RemoteProgress = NonNullable<RemoteMachineListItem['progress']>
type RemoteProgressPhase = RemoteProgress['phase']

export type RemoteMachineRow = { id: string, name: string, state: RemoteConnectionState } & Pick<RemoteMachineListItem, 'color' | 'tintBorder' | 'host' | 'port' | 'user' | 'tunnelBaseUrl' | 'lastError' | 'nextRetryAt' | 'authMethod'> & { progress?: Pick<RemoteProgress, 'phase'> }

export async function loadRemoteMachines(): Promise<{ enabled: boolean, machines: RemoteMachineRow[] }> {
  try {
    return machineRowsOf(await getMachines())
  }
  catch (error) {
    if (String(error).startsWith('REMOTE_API_MISSING:'))
      return { enabled: false, machines: [] }
    throw error
  }
}

interface SwitcherTargets {
  activeId: string | null
  pendingId: string | null
  activeTunnelUrl: string
}

function initialMachineId(): string | null {
  if (!('__TAURI_INTERNALS__' in window))
    return null
  const parameters = new URLSearchParams(window.location.hash.slice(1))
  const machineId = parameters.get('remoteMachineId')
  if (machineId)
    return machineId
  if (isHostedServiceDocument())
    return location.origin
  const label = getCurrentWindow().label
  if (label.startsWith('remote-'))
    return label.slice('remote-'.length) || null
  return null
}

export function useRemote() {
  const queryClient = useQueryClient()
  const [targets, setTargets] = useState<SwitcherTargets>({ activeId: null, pendingId: null, activeTunnelUrl: '' })
  const [bootId, setBootId] = useState(initialMachineId)
  const [connectTrail, setConnectTrail] = useState<RemoteProgressPhase[]>([])
  const [connectDismissed, setConnectDismissed] = useState(false)
  const [attempt, setAttempt] = useState(0)
  const epochRef = useRef(0)
  const outageLoggedRef = useRef(false)
  const machinesQuery = useQuery({
    queryKey: queryKeys.remoteMachines,
    queryFn: loadRemoteMachines,
    refetchInterval: 2000,
  })
  const machines = machinesQuery.data?.enabled ? machinesQuery.data.machines : []
  const available = !machinesQuery.isError
  const enabled = machinesQuery.data?.enabled === true

  function refresh() {
    return machinesQuery.refetch({ cancelRefetch: false })
  }

  function invalidate() {
    return queryClient.invalidateQueries({ queryKey: queryKeys.remoteMachines })
  }

  const connect = useMutation({
    mutationFn: ({ id }: { id: string, epoch: number }) => postMachinesConnect({ machineId: id }),
    onSuccess: async (_link, variables) => {
      if (variables.epoch === epochRef.current)
        await invalidate()
    },
    onError: (_error, variables) => {
      if (variables.epoch !== epochRef.current)
        return
      setTargets(previous => ({ ...previous, pendingId: null }))
      setConnectDismissed(false)
      void invalidate()
    },
  })
  const disconnect = useMutation({
    mutationFn: (machineId: string) => postMachinesDisconnect({ machineId }),
    onSettled: invalidate,
  })
  const connectFailed = connect.isError && connect.variables.epoch === epochRef.current
    ? { id: connect.variables.id, error: connect.error instanceof Error ? connect.error.message : String(connect.error) }
    : null
  const trackedId = targets.pendingId ?? connectFailed?.id ?? null
  const events = useQuery({
    queryKey: [...queryKeys.remoteEvents, trackedId, attempt],
    enabled: trackedId !== null && !connectDismissed,
    queryFn: async () => {
      const key = [...queryKeys.remoteEvents, trackedId, attempt]
      const previous = queryClient.getQueryData<{ seq: number, line: string }[]>(key) ?? []
      const sinceSeq = previous.reduce((next, item) => Math.max(next, item.seq + 1), 0)
      const items = eventEntriesOf(await getMachinesEvents({ machineId: trackedId!, sinceSeq }))
      return [...previous, ...items.filter(item => item.seq >= sinceSeq)]
    },
    refetchInterval: 2000,
    gcTime: 0,
  })

  useWatch([machinesQuery.data], () => {
    if (machinesQuery.data === undefined)
      return
    if (!enabled) {
      epochRef.current += 1
      setTargets({ activeId: null, pendingId: null, activeTunnelUrl: '' })
      connect.reset()
      setConnectTrail([])
      return
    }
    setTargets(previous => reconcileSwitcher(previous, machines))
  }, { immediate: true })

  const navigationRef = useRef<string | null>(null)
  useWatch([targets.activeId, targets.activeTunnelUrl], () => {
    if (!isHostedDocument() || targets.activeId === null || !targets.activeTunnelUrl)
      return
    if (new URL(targets.activeTunnelUrl).origin === location.origin)
      return
    if (navigationRef.current === targets.activeTunnelUrl)
      return
    navigationRef.current = targets.activeTunnelUrl
    void invoke('navigate_remote_harness', { machineId: targets.activeId })
      .catch((error) => {
        navigationRef.current = null
        console.error('[remote] navigation failed:', error)
      })
  })

  const phase = machines.find(machine => machine.id === trackedId)?.progress?.phase
  useWatch([phase, trackedId], () => {
    if (phase !== undefined)
      setConnectTrail(previous => previous.at(-1) === phase ? previous : [...previous, phase])
    if (trackedId === null)
      setConnectTrail([])
  })

  useWatch([bootId, machinesQuery.data, available], () => {
    const target = machines.find(machine => machine.id === bootId || (machine.tunnelBaseUrl !== undefined && URL.canParse(machine.tunnelBaseUrl) && new URL(machine.tunnelBaseUrl).origin === bootId))?.id
    if (target !== undefined && available && enabled)
      switchTo(target)
  }, { immediate: true })

  useEventListener('focus', () => {
    if (!document.hidden)
      void refresh()
  })
  useWatch([machinesQuery.isError, machinesQuery.isSuccess], () => {
    // 失败查询在下一轮 2 秒轮询落回 error 前可能短暂经过 pending；这仍是同一次
    // 故障，只有真正成功的响应才能重新开放告警。若直接监听 `available = !isError`，
    // 本地服务尚未启动时就会每轮轮询都写一次相同警告。
    if (machinesQuery.isSuccess) {
      outageLoggedRef.current = false
    }
    else if (machinesQuery.isError && !outageLoggedRef.current && !String(machinesQuery.error).startsWith('HARNESS_NOT_READY:') && !String(machinesQuery.error).startsWith('HARNESS_NOT_OWNED:')) {
      outageLoggedRef.current = true
      console.warn('[remote] ssh api unreachable:', String(machinesQuery.error))
    }
  })
  useUnmount(() => {
    epochRef.current += 1
  })

  function switchTo(machineId: string) {
    setBootId(null)
    if (!available)
      return
    const machine = machines.find(item => item.id === machineId)
    if (machine === undefined)
      return
    epochRef.current += 1
    setAttempt(previous => previous + 1)
    connect.reset()
    setConnectTrail([])
    setConnectDismissed(false)
    if (machine.state === 'connected' && machine.tunnelBaseUrl !== undefined) {
      setTargets({ activeId: machineId, pendingId: null, activeTunnelUrl: machine.tunnelBaseUrl })
      return
    }
    setTargets(previous => ({ ...previous, pendingId: machineId }))
    if (machine.state === 'disconnected' || machine.state === 'given-up')
      connect.mutate({ id: machineId, epoch: epochRef.current })
  }

  function dismissConnect() {
    if (targets.pendingId === null)
      connect.reset()
    setConnectTrail([])
    setConnectDismissed(true)
    setAttempt(previous => previous + 1)
  }

  function backToLocal() {
    if (isHostedServiceDocument()) {
      void invoke<{ machineId: string } | null>('get_remote_shell_state').then((state) => {
        if (state !== null)
          return invoke('navigate_remote_harness', { machineId: null })
      }).catch(error => console.error('[remote] local navigation failed:', error))
    }
    epochRef.current += 1
    setBootId(null)
    setTargets({ activeId: null, pendingId: null, activeTunnelUrl: '' })
    connect.reset()
    dismissConnect()
  }

  function disconnectMachine(machineId: string) {
    if (targets.activeId === machineId || targets.pendingId === machineId)
      backToLocal()
    disconnect.mutate(machineId)
  }

  /**
   * 等这台机器连上再继续：未连接时先发连接请求，再轮询到 connected / given-up。
   *
   * 新窗口打开前用它兜底——否则新窗口自己发起连接、成功后整页刷新一次，
   * 用户会看到「先跳转再刷新」的两次闪动。
   */
  async function ensureConnected(machineId: string, timeoutMs = 180_000): Promise<boolean> {
    const current = machines.find(machine => machine.id === machineId)
    if (current?.state === 'connected' && current.tunnelBaseUrl !== undefined)
      return true
    try {
      await postMachinesConnect({ machineId })
    }
    catch {
      // 已在连接中时后端会拒绝重复请求，继续等现有连接的结果
    }
    const deadline = Date.now() + timeoutMs
    while (Date.now() < deadline) {
      const rows = machineRowsOf(await getMachines()).machines
      const row = rows.find(machine => machine.id === machineId)
      if (row?.state === 'connected' && row.tunnelBaseUrl !== undefined) {
        void invalidate()
        return true
      }
      if (row?.state === 'given-up')
        return false
      await new Promise(resolve => setTimeout(resolve, 1000))
    }
    return false
  }

  return {
    machines,
    enabled,
    available,
    ...targets,
    connectTrail,
    connectLog: connectDismissed ? [] : (events.data ?? []).map(item => item.line),
    connectFailed,
    connectDismissed,
    switchTo,
    backToLocal,
    disconnect: disconnectMachine,
    dismissConnect,
    refresh,
    ensureConnected,
  }
}

export type Remote = ReturnType<typeof useRemote>

/** 当前远端视图的地址与边框色调；没有活动机器时两者都为空。 */
export function remoteViewOf(remote: Pick<Remote, 'machines' | 'activeId' | 'activeTunnelUrl'>): { url: string, tint: string | null } {
  const activeMachine = remote.machines.find(machine => machine.id === remote.activeId)
  return {
    url: remote.activeTunnelUrl,
    tint: remote.activeTunnelUrl !== '' && activeMachine?.tintBorder ? activeMachine.color ?? null : null,
  }
}

export function dotClassOf(machine: Pick<RemoteMachineRow, 'color' | 'state'>): string {
  if (machine.color !== undefined)
    return ''
  switch (machine.state) {
    case 'connected':
      return 'bg-success'
    case 'reconnecting':
    case 'connecting':
    case 'testing':
      return 'bg-warning'
    case 'given-up':
      return 'bg-danger'
    default:
      return 'bg-line-strong'
  }
}

export function reconcileSwitcher(prev: SwitcherTargets, machines: readonly RemoteMachineRow[]): SwitcherTargets {
  let { activeId, pendingId, activeTunnelUrl } = prev
  const active = machines.find(machine => machine.id === activeId)
  if (active === undefined || active.state === 'disconnected' || active.state === 'given-up') {
    activeId = null
    activeTunnelUrl = ''
  }
  else if (active.state === 'connected' && active.tunnelBaseUrl !== undefined) {
    activeTunnelUrl = active.tunnelBaseUrl
  }
  const pending = machines.find(machine => machine.id === pendingId)
  if (pending === undefined || pending.state === 'given-up') {
    pendingId = null
  }
  else if (pending.state === 'connected' && pending.tunnelBaseUrl !== undefined) {
    activeId = pending.id
    activeTunnelUrl = pending.tunnelBaseUrl
    pendingId = null
  }
  return { activeId, pendingId, activeTunnelUrl }
}

export function machineRowsOf(value?: { enabled?: boolean, items?: readonly unknown[], discovered?: readonly unknown[] }): { enabled: boolean, machines: RemoteMachineRow[] } {
  const machines = [...(value?.items ?? []), ...(value?.discovered ?? [])]
    .map(machineRowOf)
    .filter((row): row is RemoteMachineRow => row !== undefined)
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
  return { enabled: value?.enabled === true, machines }
}

export function eventEntriesOf(value?: { items?: readonly unknown[] }): { seq: number, line: string }[] {
  return (value?.items ?? []).flatMap((raw) => {
    if (typeof raw !== 'object' || raw === null)
      return []
    const item = raw as Record<string, unknown>
    if (typeof item.seq !== 'number' || typeof item.line !== 'string')
      return []
    return [{ seq: item.seq, line: item.line }]
  })
}

function machineRowOf(raw: unknown): RemoteMachineRow | undefined {
  if (typeof raw !== 'object' || raw === null)
    return undefined
  const value = raw as Record<string, unknown>
  if (typeof value.id !== 'string' || value.id === '' || typeof value.name !== 'string' || value.name === '')
    return undefined
  if (!['disconnected', 'testing', 'connecting', 'connected', 'reconnecting', 'given-up'].includes(String(value.state)))
    return undefined
  return {
    id: value.id,
    name: value.name,
    ...typeof value.color === 'string' && value.color !== '' ? { color: value.color } : {},
    ...value.tintBorder === true ? { tintBorder: true } : {},
    ...typeof value.host === 'string' && value.host !== '' ? { host: value.host } : {},
    ...typeof value.port === 'number' ? { port: value.port } : {},
    ...typeof value.user === 'string' && value.user !== '' ? { user: value.user } : {},
    state: value.state as RemoteConnectionState,
    ...typeof value.tunnelBaseUrl === 'string' ? { tunnelBaseUrl: value.tunnelBaseUrl } : {},
    ...typeof value.lastError === 'string' ? { lastError: value.lastError } : {},
    ...typeof value.nextRetryAt === 'number' ? { nextRetryAt: value.nextRetryAt } : {},
    ...value.authMethod === 'agent' || value.authMethod === 'key' || value.authMethod === 'password' ? { authMethod: value.authMethod } : {},
    ...progressOf(value.progress),
  }
}

function progressOf(raw: unknown): { progress?: Pick<RemoteProgress, 'phase'> } {
  if (typeof raw !== 'object' || raw === null)
    return {}
  const value = raw as Record<string, unknown>
  if (!['handshake', 'installing', 'starting', 'probing', 'syncing'].includes(String(value.phase)))
    return {}
  return { progress: { phase: value.phase as RemoteProgressPhase } }
}
