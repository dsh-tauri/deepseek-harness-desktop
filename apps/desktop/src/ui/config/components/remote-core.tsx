import type { RemoteCoreRow, RemoteCoreTarget } from './remote-core.rows'
import type { GetApiTauriRemoteCoreProfilesResponse } from '@/apis/remote.types'
import { ArrowRotateRight, ChevronRight, Copy } from '@gravity-ui/icons'
import { Button, Chip, Description, Label, Spinner } from '@heroui/react'
import { useOverlay } from '@overlastic/react'
import { useToggle } from '@reause/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { getCoreCurrent, getCoreProfiles, getCoreTasksEvents, getCoreVersions, postCoreInstall, postCoreSwitch } from '@/apis/remote'
import { Empty } from '@/components/empty'
import { Item } from '@/components/item'
import { Modal } from '@/components/modal'
import { Panel } from '@/components/panel'
import { queryKeys } from '@/config/query-keys'
import { loadRemoteMachines } from '@/hooks/use-remote'
import { writeClipboardText } from '@/utils/clipboard'
import { silence } from '@/utils/silence'
import { toast } from '@/utils/toast'
import { buildRemoteCoreRows } from './remote-core.rows'

type CoreProfile = NonNullable<GetApiTauriRemoteCoreProfilesResponse['items']>[number]

const TASK_POLL_INTERVAL_MS = 1500
const TASK_POLL_LIMIT = 1200

function sleep(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms))
}

/** 跟踪远端核心任务到终态，成功返回、失败抛出任务里的原因 */
async function waitForCoreTask(taskId: string, onProgress: (line: string | undefined) => void, failure: string): Promise<void> {
  for (let attempt = 0; attempt < TASK_POLL_LIMIT; attempt++) {
    const events = await getCoreTasksEvents({ taskId })
    if (events.error !== undefined)
      throw new Error(events.error)
    const items = events.items ?? []
    onProgress(items.at(-1)?.line)
    const finished = items.find(item => item.terminal !== undefined)
    if (finished !== undefined) {
      if (finished.terminal === 'failed')
        throw new Error(finished.reason ?? finished.line)
      return
    }
    await sleep(TASK_POLL_INTERVAL_MS)
  }
  throw new Error(failure)
}

interface RemoteSwitch {
  machineId: string
  id: string
  version: string
}

export function RemoteCoreList({ machineId }: { machineId: string }) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const openDialog = useOverlay(Modal)

  const versionsQuery = useQuery({
    queryKey: queryKeys.remoteCoreVersions,
    queryFn: async () => {
      const response = await getCoreVersions()
      if (response.error !== undefined)
        throw new Error(response.error)
      return response.items ?? []
    },
  })
  const targetQuery = useQuery({
    queryKey: queryKeys.remoteCoreTarget(machineId),
    queryFn: async (): Promise<RemoteCoreTarget> => {
      const response = await getCoreCurrent({ machineId })
      if (response.item === undefined)
        throw new Error(response.error ?? t('core.remote_unavailable'))
      return response.item
    },
  })
  const profilesQuery = useQuery({
    queryKey: queryKeys.remoteCoreProfiles(machineId),
    queryFn: async (): Promise<CoreProfile[]> => {
      const response = await getCoreProfiles({ machineId })
      if (response.error !== undefined)
        throw new Error(response.error)
      return response.items ?? []
    },
  })
  const machinesQuery = useQuery({ queryKey: queryKeys.remoteMachines, queryFn: loadRemoteMachines })
  const machine = machinesQuery.data?.machines.find(item => item.id === machineId)

  const [switching, setSwitching] = useState<RemoteSwitch>()
  const [progress, setProgress] = useState<string>()

  const switchMutation = useMutation({
    mutationFn: async (input: RemoteSwitch & { present: boolean }) => {
      if (!input.present) {
        const installed = await postCoreInstall({ machineId: input.machineId, version: input.version })
        if (installed.taskId === undefined)
          throw new Error(installed.error ?? t('core.download_failed'))
        await waitForCoreTask(installed.taskId, setProgress, t('core.download_failed'))
      }
      const switched = await postCoreSwitch({ machineId: input.machineId, version: input.version })
      if (switched.taskId === undefined)
        throw new Error(switched.error ?? t('core.switch_failed'))
      await waitForCoreTask(switched.taskId, setProgress, t('core.switch_failed'))
      return input.version
    },
    onSuccess: (version, input) => {
      toast(t('core.activate_toast', { version }), {
        variant: 'accent',
        description: t('core.switch_restart_hint'),
        timeout: 10_000,
      })
      setSwitching(current => current?.machineId === input.machineId ? undefined : current)
      setProgress(undefined)
      void queryClient.invalidateQueries({ queryKey: queryKeys.remoteCoreTarget(input.machineId) })
      void queryClient.invalidateQueries({ queryKey: queryKeys.remoteMachines })
    },
    onError: (error, input) => {
      toast(t('core.switch_failed'), { variant: 'danger', description: error instanceof Error ? error.message : String(error) })
      setSwitching(current => current?.machineId === input.machineId ? undefined : current)
      setProgress(undefined)
      void queryClient.invalidateQueries({ queryKey: queryKeys.remoteCoreTarget(input.machineId) })
      void queryClient.invalidateQueries({ queryKey: queryKeys.remoteMachines })
    },
  })

  async function onSwitch(row: RemoteCoreRow) {
    if (row.active || switchMutation.isPending)
      return
    try {
      await openDialog({
        status: 'warning',
        title: t('core.switch_confirm_title'),
        description: (
          <p>
            {t('core.remote_switch_confirm_desc', { version: row.version })}
          </p>
        ),
      })
    }
    catch (error) {
      silence(error, 'remote core switch: dialog cancelled')
      return
    }
    setSwitching({ machineId, id: row.id, version: row.version })
    switchMutation.mutate({ machineId, id: row.id, version: row.version, present: row.present })
  }

  const targetError = targetQuery.error === null ? '' : String(targetQuery.error)
  const profilesError = profilesQuery.error === null ? '' : String(profilesQuery.error)
  const versionsError = versionsQuery.error === null ? '' : String(versionsQuery.error)
  const target = targetQuery.data
  const targetSlots = target?.availability === 'present' ? target.slots : []
  const capabilities = target?.capabilities ?? []
  const canInstall = capabilities.includes('installVersion')
  const canActivate = capabilities.includes('activate')
  const versions = versionsQuery.data ?? []
  const rows = buildRemoteCoreRows(targetSlots, versions)
  const activeSwitching = switching?.machineId === machineId ? switching : undefined

  return (
    <div className="space-y-2" data-testid="dsh-core-remote-list">
      <Panel.Loadable loading={targetQuery.isPending || profilesQuery.isPending} error={targetError || profilesError}>
        <If cond={machine !== undefined}>
          <div className="flex items-center gap-1.5 px-1">
            <Label className="min-w-0 truncate text-sm font-medium text-ink">{machine?.name}</Label>
            <Chip size="sm" variant="soft" color="default">{t(`remote.state.${machine?.state}`)}</Chip>
            <If cond={target?.remoteProfile !== undefined}>
              <Description className="text-xs text-muted">
                {t('core.remote_profile', { profile: target?.remoteProfile })}
              </Description>
            </If>
          </div>
        </If>
        <Panel.Loadable loading={profilesQuery.isPending} error={profilesError}>
          <If cond={(profilesQuery.data?.length ?? 0) > 0}>
            <div className="flex flex-wrap items-center gap-1.5 px-1">
              <span className="text-xs text-muted">{t('core.remote_profiles')}</span>
              {profilesQuery.data?.map(profile => (
                <Chip key={profile.name} size="sm" variant="soft" color={profile.configured ? 'accent' : 'default'}>
                  {profile.name}
                </Chip>
              ))}
            </div>
          </If>
        </Panel.Loadable>
        <Panel.Loadable loading={versionsQuery.isPending} error={versionsError}>
          <If cond={target !== undefined && target.availability !== 'unreadable' && targetSlots.length === 0}>
            <Empty>{t('core.remote_missing')}</Empty>
          </If>
          <If cond={target?.availability === 'unreadable'}>
            <Item
              left={<Label className="text-sm font-medium text-danger">{t('core.remote_unavailable')}</Label>}
              footer={<Description className="break-all text-xs text-danger">{unreadableErrorOf(target)}</Description>}
            />
          </If>
          <If cond={target?.availability === 'present' || target?.availability === 'absent'}>
            <RemoteCoreRows
              rows={rows}
              switching={activeSwitching}
              progress={activeSwitching === undefined ? undefined : progress}
              busy={switchMutation.isPending}
              canInstall={canInstall}
              canActivate={canActivate}
              onSwitch={row => void onSwitch(row)}
            />
          </If>
        </Panel.Loadable>
      </Panel.Loadable>
    </div>
  )
}

/** 远端机器上的核心面板：窗口挂在远端 SSH 时替代本机核心面板 */
export function RemoteCoreSection({ machineId }: { machineId: string }) {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const [refreshing, toggleRefreshing] = useToggle()

  async function onRefresh() {
    if (refreshing)
      return
    toggleRefreshing(true)
    try {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.remoteCoreTarget(machineId) }),
        queryClient.invalidateQueries({ queryKey: queryKeys.remoteCoreProfiles(machineId) }),
        queryClient.invalidateQueries({ queryKey: queryKeys.remoteCoreVersions }),
      ])
      toast(t('core.refreshed_toast'), {})
    }
    catch (err) {
      console.error('[RemoteCoreSection] refresh failed:', err)
      toast(t('core.refresh_failed'), {})
    }
    finally {
      toggleRefreshing(false)
    }
  }

  return (
    <div className="space-y-3" data-testid="dsh-core-remote-section">
      <Panel.Header
        title={t('core.title')}
        description={t('core.remote_tooltip')}
        testId="dsh-config-panel-title"
        action={(
          <Button
            size="sm"
            variant="tertiary"
            isDisabled={refreshing}
            aria-label={t('core.refresh')}
            onPress={onRefresh}
          >
            <If cond={refreshing} then={<Spinner size="sm" color="current" />} else={<ArrowRotateRight className="size-3.5" />} />
            {t('core.refresh')}
          </Button>
        )}
      />
      <RemoteCoreList machineId={machineId} />
    </div>
  )
}

function RemoteCoreRows({ rows, switching, progress, busy, canInstall, canActivate, onSwitch }: {
  rows: RemoteCoreRow[]
  switching?: RemoteSwitch
  progress?: string
  busy: boolean
  canInstall: boolean
  canActivate: boolean
  onSwitch: (row: RemoteCoreRow) => void
}) {
  const { t } = useTranslation()
  const [showIncompatible, toggleIncompatible] = useToggle(false)
  const currentRows = rows.filter(row => !row.orphaned)
  const orphanRows = rows.filter(row => row.orphaned)
  const orderedRows = [...currentRows, ...orphanRows]
  const incompatibleRows = orderedRows.filter(row => row.unsupported)
  const displayRows = [...orderedRows.filter(row => !row.unsupported), ...incompatibleRows]
  const firstOrphanRow = displayRows.find(row => row.orphaned)

  const canSwitch = (row: RemoteCoreRow): boolean => {
    if (row.active || row.unsupported || row.error !== undefined)
      return false
    return row.present ? canActivate : canInstall && canActivate
  }

  return (
    <>
      {displayRows.map(row => (
        <div key={row.id}>
          <If cond={row === incompatibleRows[0]}>
            <button
              type="button"
              className="flex items-center gap-1 px-1 pt-2 text-left text-xs font-medium text-muted"
              aria-expanded={showIncompatible}
              onClick={() => toggleIncompatible()}
            >
              <ChevronRight className={showIncompatible ? 'size-3.5 rotate-90' : 'size-3.5'} />
              {t('core.incompatible_title', { count: incompatibleRows.length })}
            </button>
          </If>
          <If cond={row.orphaned && row === firstOrphanRow}>
            <div className="px-1 pt-2 text-xs font-medium text-muted">
              {t('core.remote_orphaned_title')}
            </div>
          </If>
          <RemoteCoreRowView
            row={row}
            hidden={!showIncompatible && row.unsupported}
            switching={switching?.id === row.id}
            busy={busy}
            progress={switching?.id === row.id ? progress : undefined}
            switchable={canSwitch(row)}
            onSwitch={() => onSwitch(row)}
          />
        </div>
      ))}
    </>
  )
}

function RemoteCoreRowView({ row, hidden, switching, busy, progress, switchable, onSwitch }: {
  row: RemoteCoreRow
  hidden: boolean
  switching: boolean
  busy: boolean
  progress?: string
  switchable: boolean
  onSwitch: () => void
}) {
  const { t } = useTranslation()

  return (
    <div className={hidden ? 'hidden' : undefined} data-testid={`dsh-core-remote-row-${row.id}`}>
      <Item
        onClick={switchable && !busy && row.present ? onSwitch : undefined}
        left={(
          <>
            <Label className="min-w-0 truncate font-mono text-sm font-medium text-ink">{row.version}</Label>
            <Chip size="sm" variant="soft" color="accent" className="shrink-0 font-medium">{t('core.remote')}</Chip>
            <If cond={row.preview}>
              <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">{t('core.preview')}</Chip>
            </If>
            <If cond={row.orphaned}>
              <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">{t('core.orphaned')}</Chip>
            </If>
            <If cond={row.unsupported}>
              <Chip size="sm" variant="soft" color="danger" className="shrink-0 font-medium">{t('core.remote_unsupported')}</Chip>
            </If>
            <If cond={row.present && row.dir !== undefined}>
              <Button
                size="sm"
                variant="tertiary"
                className="h-6 w-6 shrink-0 p-0"
                aria-label={t('core.remote_copy_path')}
                onClick={(event) => {
                  event.stopPropagation()
                  void writeClipboardText(row.dir!)
                }}
              >
                <Copy className="size-3.5" />
              </Button>
            </If>
            <If cond={!row.present}>
              <Description className="min-w-0 text-xs text-muted">{t('core.not_downloaded')}</Description>
            </If>
          </>
        )}
        right={(
          <>
            <If cond={row.active}>
              <Chip size="sm" variant="soft" color="success" className="shrink-0 font-medium">{t('core.active')}</Chip>
            </If>
            <If cond={!row.active && switchable}>
              <Button
                size="sm"
                variant="tertiary"
                className="h-7 text-xs"
                isDisabled={busy}
                onClick={(event) => {
                  event.stopPropagation()
                  onSwitch()
                }}
              >
                <If cond={switching} then={<Spinner size="sm" color="current" />} />
                {t('core.switch')}
              </Button>
            </If>
          </>
        )}
        footer={(
          <>
            <If cond={row.error !== undefined}>
              <Description className="break-all text-xs text-danger">{row.error}</Description>
            </If>
            <If cond={progress !== undefined}>
              <Description className="break-all text-xs text-muted">{progress}</Description>
            </If>
          </>
        )}
      />
    </div>
  )
}

function unreadableErrorOf(target: RemoteCoreTarget | undefined): string | undefined {
  if (target?.availability === 'unreadable')
    return target.error
  return undefined
}
