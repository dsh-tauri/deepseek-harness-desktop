import type { DataDirEntry, DataDirProgress, DataDirStatus, MigrationBackup, MigrationOutcome, MigrationPlan } from '@/types'
import { Folder } from '@gravity-ui/icons'
import { Alert, Button, Description, Input, Spinner } from '@heroui/react'
import { useOverlay } from '@overlastic/react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { Modal } from '@/components/modal'
import { Panel } from '@/components/panel'
import { PathValue } from '@/components/path-value'
import { queryKeys } from '@/config/query-keys'
import { useInvalidateOnSettingUpdated } from '@/hooks/use-invalidate-on-setting-updated'
import { useListen } from '@/hooks/use-listen'
import { store } from '@/store'
import { formatBytes } from '@/utils/format-bytes'
import { silence } from '@/utils/silence'
import { toast } from '@/utils/toast'

/**
 * 目录名白名单：与 Rust 侧 join_leaf 的校验逐字对应。
 * 拒绝分隔符与绝对路径，否则用户填一个 \\?\D:\x 就能把数据目录建到没选过的地方。
 */
const LEAF_PATTERN = /^[\w .-]+$/

/** 进度面板保留的日志行数（Panel.Progress 只展示最后 5 行）。 */
const LOG_LIMIT = 8

/** 占用列表默认展示的条目上限 */
const ENTRY_PREVIEW_LIMIT = 6

/**
 * 预检结果的占位值：planKey 为空串，因此永远不满足「与当前输入一致」，
 * 这样预检卡片可以用 <If cond={planReady}> 渲染，不必在 JSX 里写三元或做非空断言。
 */
const EMPTY_PLAN: MigrationPlan = {
  source: '',
  target: '',
  totalFiles: 0,
  totalBytes: 0,
  links: 0,
  targetFreeBytes: 0,
  enoughSpace: false,
  parentExists: false,
  remembered: false,
}

/** 取路径最后一段（跨盘符时 \\ 与 / 都算分隔符）。 */
function basenameOf(path: string): string {
  const parts = path.split(/[\\/]/).filter(part => part !== '')
  return parts.length === 0 ? '' : parts[parts.length - 1]
}

/**
 * 数据目录面板（issue #871）。
 *
 * 数据目录的唯一真相是**用户级 DSH_HOME 环境变量**：这里既不改 app 配置、
 * 也不做联接/软链，只做「复制到新位置 → 校验 → 旧目录改名保底 → 改写变量」，
 * 因此面板只负责收集目标与展示预检，真正的搬家在 Rust 侧阻塞线程里跑。
 */
export function ConfigDataDir() {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const openDialog = useOverlay(Modal)

  const statusQuery = useQuery({
    queryKey: queryKeys.dataDir,
    queryFn: () => invoke<DataDirStatus>('get_data_dir_status'),
  })
  const entriesQuery = useQuery({
    queryKey: queryKeys.dataDirEntries,
    queryFn: () => invoke<DataDirEntry[]>('list_data_dir_entries'),
  })
  useInvalidateOnSettingUpdated(queryKeys.dataDir)
  useInvalidateOnSettingUpdated(queryKeys.dataDirEntries)

  const [parent, setParent] = useState('')
  const [leaf, setLeaf] = useState('')
  const [plan, setPlan] = useState<MigrationPlan>(EMPTY_PLAN)
  const [planKey, setPlanKey] = useState('')
  const [progress, setProgress] = useState<DataDirProgress | null>(null)
  const [logs, setLogs] = useState<string[]>([])
  const [showAllEntries, setShowAllEntries] = useState(false)

  const status = statusQuery.data ?? null
  const entries = entriesQuery.data ?? []
  const backups = status === null ? [] : status.backups
  const entriesError = entriesQuery.error ? String(entriesQuery.error) : ''
  const sortedEntries = [...entries].sort((a, b) => b.bytes - a.bytes)
  const visibleEntries = showAllEntries ? sortedEntries : sortedEntries.slice(0, ENTRY_PREVIEW_LIMIT)

  // 目录名留空时沿用当前目录的最后一段，用户改一次即可；不需要 effect 回填。
  const suggestedLeaf = status === null ? '' : basenameOf(status.dataDir)
  const effectiveLeaf = leaf === '' ? suggestedLeaf : leaf
  const leafHint = LEAF_PATTERN.test(effectiveLeaf.trim()) ? '' : t('data_dir.leaf_invalid')
  const targetKey = `${parent}::${effectiveLeaf}`
  const planReady = planKey !== '' && planKey === targetKey

  /** 把进度载荷翻成一行日志（回滚不发 copy/verify，只有 scan/finalize/done）。 */
  function describeProgress(payload: DataDirProgress): string {
    if (payload.phase === 'scan')
      return t('data_dir.phase_scan')
    if (payload.phase === 'copy')
      return t('data_dir.phase_copy', { files: payload.copiedFiles, total: payload.totalFiles, bytes: formatBytes(payload.copiedBytes) })
    if (payload.phase === 'verify')
      return t('data_dir.phase_verify')
    if (payload.phase === 'finalize')
      return t('data_dir.phase_finalize')
    return t('data_dir.phase_done')
  }

  useListen<DataDirProgress>('data-dir://progress', (event) => {
    const payload = event.payload
    setProgress(payload)
    setLogs(prev => [...prev, describeProgress(payload)].slice(-LOG_LIMIT))
  })

  function invalidate() {
    void queryClient.invalidateQueries({ queryKey: queryKeys.dataDir })
    void queryClient.invalidateQueries({ queryKey: queryKeys.dataDirEntries })
    // 运行信息里也带 data_dir，迁移后要一起刷新
    void queryClient.invalidateQueries({ queryKey: queryKeys.info })
  }

  const preview = useMutation({
    mutationFn: (vars: { parent: string, leaf: string }) => invoke<MigrationPlan>('preview_data_dir_migration', vars),
    onSuccess: (value, vars) => {
      setPlan(value)
      setPlanKey(`${vars.parent}::${vars.leaf}`)
    },
  })

  const migrate = useMutation({
    mutationFn: (vars: { parent: string, leaf: string }) => invoke<MigrationOutcome>('migrate_data_dir', vars),
    onSuccess: invalidate,
  })

  const rollback = useMutation({
    mutationFn: (backup: string) => invoke<MigrationOutcome>('rollback_data_dir', { backup }),
    onSuccess: invalidate,
  })

  const busy = preview.isPending || migrate.isPending || rollback.isPending
  const progressPercentage = progress !== null && progress.totalBytes > 0
    ? (progress.copiedBytes / progress.totalBytes) * 100
    : undefined

  async function handleReveal(path: string) {
    try {
      await invoke('reveal_in_folder', { path })
    }
    catch (err) {
      toast(String(err), { variant: 'danger' })
    }
  }

  async function handlePick() {
    try {
      const picked = await invoke<string | null>('pick_data_dir')
      if (picked != null) {
        setParent(picked)
        setPlanKey('')
      }
    }
    catch (err) {
      toast(`${t('data_dir.pick_failed')}: ${String(err)}`, { variant: 'danger' })
    }
  }

  async function handlePreview() {
    try {
      await preview.mutateAsync({ parent, leaf: effectiveLeaf })
    }
    catch (err) {
      toast(`${t('data_dir.preview_failed')}: ${String(err)}`, { variant: 'danger' })
    }
  }

  async function handleMigrate() {
    try {
      await openDialog({
        status: 'danger',
        title: t('data_dir.migrate_confirm_title'),
        description: (
          <p>
            {t('data_dir.migrate_confirm_desc', { source: plan.source, target: plan.target })}
          </p>
        ),
      })
    }
    catch (e) {
      silence(e, 'data-dir: migrate cancelled')
      return
    }
    setProgress(null)
    setLogs([])
    try {
      // 后端命令自己会取迁移锁并停掉 Harness，前端不再重复 shutdown
      const outcome = await migrate.mutateAsync({ parent, leaf: effectiveLeaf })
      setPlanKey('')
      invoke('launch_harness').catch((e) => {
        console.warn('[ConfigDataDir] launch_harness failed:', e)
      })
      const key = toast(t('data_dir.migrate_done_toast', { target: outcome.target, movedTo: outcome.movedTo }), {
        variant: 'accent',
        timeout: 10_000,
        actionProps: {
          children: t('app.restart'),
          onPress: () => {
            store.harness.restart()
            toast.close(key)
          },
        },
      })
    }
    catch (err) {
      console.error('[ConfigDataDir] migrate failed:', err)
      toast(`${t('data_dir.migrate_failed')}: ${String(err)}`, { variant: 'danger' })
    }
  }

  async function handleRollback(backup: MigrationBackup) {
    try {
      await openDialog({
        status: 'danger',
        title: t('data_dir.rollback_confirm_title'),
        description: (
          <p>
            {t('data_dir.rollback_confirm_desc', { backup: backup.path, current: status === null ? '' : status.dataDir })}
          </p>
        ),
      })
    }
    catch (e) {
      silence(e, 'data-dir: rollback cancelled')
      return
    }
    setProgress(null)
    setLogs([])
    try {
      const outcome = await rollback.mutateAsync(backup.path)
      invoke('launch_harness').catch((e) => {
        console.warn('[ConfigDataDir] launch_harness failed:', e)
      })
      const done = outcome.movedTo === ''
        ? t('data_dir.rollback_done_clean', { target: outcome.target })
        : t('data_dir.rollback_done_toast', { target: outcome.target, movedTo: outcome.movedTo })
      const key = toast(done, {
        variant: 'accent',
        timeout: 10_000,
        actionProps: {
          children: t('app.restart'),
          onPress: () => {
            store.harness.restart()
            toast.close(key)
          },
        },
      })
    }
    catch (err) {
      console.error('[ConfigDataDir] rollback failed:', err)
      toast(`${t('data_dir.rollback_failed')}: ${String(err)}`, { variant: 'danger' })
    }
  }

  return (
    <div className="space-y-3">
      <Panel.Header
        title={t('config.dataDir')}
        description={t('data_dir.description')}
        testId="dsh-config-panel-title"
        action={(
          <Button size="sm" variant="primary" className="h-8" onPress={() => handleReveal(status?.dataDir ?? '')}>
            <Folder className="size-3.5" />
            <span>{t('data_dir.reveal')}</span>
          </Button>
        )}
      />

      <div>
        <If cond={status !== null}>
          <div className="divide-y divide-line/50 px-1">
            <div className="flex items-center justify-between gap-4 py-3">
              <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.current')}</span>
              <PathValue path={status?.dataDir ?? ''} className="min-w-0 truncate text-right font-mono text-xs leading-4 text-muted" />
            </div>
            <div className="flex items-center justify-between gap-4 py-3">
              <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.default_dir')}</span>
              <PathValue path={status?.defaultDir ?? ''} className="min-w-0 truncate text-right font-mono text-xs leading-4 text-muted" />
            </div>
            <div className="flex items-center justify-between gap-4 py-3">
              <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.env_override')}</span>
              <If cond={(status?.envOverride ?? '') === ''} else={<PathValue path={status?.envOverride ?? ''} className="min-w-0 truncate text-right font-mono text-xs leading-4 text-muted" />}>
                <span className="min-w-0 truncate text-right text-xs leading-4 text-muted">{t('data_dir.env_unset')}</span>
              </If>
            </div>
          </div>
        </If>

        <If cond={status !== null && !status.supported}>
          <div className="mt-3 px-1">
            <Alert status="warning" className="gap-2">
              <Alert.Indicator />
              <Alert.Content>
                <Alert.Description data-testid="dsh-data-dir-unsupported">
                  <If cond={status?.debugBuild === true} else={t('data_dir.unsupported')}>
                    {t('data_dir.debug_hint')}
                  </If>
                </Alert.Description>
              </Alert.Content>
            </Alert>
          </div>
        </If>

        <If cond={status?.supported === true}>
          <div className="divide-y divide-line/50 border-t border-line/60 px-1">
            <div className="flex flex-col gap-0.5 py-3">
              <span className="text-[13px] font-medium leading-5 text-ink">{t('data_dir.migrate_title')}</span>
              <Description className="text-xs leading-4 text-muted">{t('data_dir.migrate_desc')}</Description>
            </div>
            <div className="flex items-center justify-between gap-4 py-3">
              <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.parent_label')}</span>
              <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5">
                <If cond={parent === ''} else={<PathValue path={parent} className="min-w-0 truncate text-right font-mono text-xs leading-4 text-muted" />}>
                  <span className="min-w-0 truncate text-right text-xs leading-4 text-muted">{t('data_dir.parent_unset')}</span>
                </If>
                <Button size="sm" variant="tertiary" className="h-8 shrink-0" isDisabled={busy} onPress={handlePick}>
                  <span>{t('data_dir.pick')}</span>
                </Button>
              </div>
            </div>
            <div className="py-3">
              <div className="flex items-center justify-between gap-4">
                <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.leaf_label')}</span>
                <Input
                  variant="secondary"
                  className="h-8 w-[220px]"
                  placeholder={t('data_dir.leaf_placeholder')}
                  value={effectiveLeaf}
                  onChange={(e) => {
                    setLeaf(e.target.value)
                    setPlanKey('')
                  }}
                  aria-label={t('data_dir.leaf_label')}
                />
              </div>
              <If cond={leafHint !== ''}>
                <Description className="mt-1 text-right text-xs leading-4 text-danger">{leafHint}</Description>
              </If>
            </div>
            <div className="flex items-center justify-end gap-2 py-3">
              <Button
                size="sm"
                variant="tertiary"
                className="h-8"
                isDisabled={busy || parent === '' || leafHint !== ''}
                onPress={handlePreview}
              >
                <If cond={preview.isPending}>
                  <Spinner size="sm" color="current" />
                </If>
                <span>{t('data_dir.preview')}</span>
              </Button>
              <Button
                size="sm"
                variant="primary"
                className="h-8"
                isDisabled={busy || !planReady || !plan.enoughSpace}
                onPress={handleMigrate}
              >
                <If cond={migrate.isPending}>
                  <Spinner size="sm" color="current" />
                </If>
                <span>{t('data_dir.migrate_action')}</span>
              </Button>
            </div>
            <If cond={planReady}>
              <div className="divide-y divide-line/50">
                <div className="flex items-center justify-between gap-4 py-3">
                  <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.plan_source')}</span>
                  <PathValue path={plan.source} className="min-w-0 truncate text-right font-mono text-xs leading-4 text-muted" />
                </div>
                <div className="flex items-center justify-between gap-4 py-3">
                  <span className="shrink-0 text-[13px] font-medium leading-5 text-ink">{t('data_dir.plan_target')}</span>
                  <PathValue path={plan.target} className="min-w-0 truncate text-right font-mono text-xs leading-4 text-muted" />
                </div>
                <div className="grid grid-cols-2 gap-x-6 gap-y-1.5 py-3">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs leading-4 text-muted">{t('data_dir.plan_size')}</span>
                    <span className="font-mono text-xs leading-4 tabular-nums text-ink">{formatBytes(plan.totalBytes)}</span>
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs leading-4 text-muted">{t('data_dir.plan_files')}</span>
                    <span className="font-mono text-xs leading-4 tabular-nums text-ink">{plan.totalFiles}</span>
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs leading-4 text-muted">{t('data_dir.plan_free')}</span>
                    <span className="font-mono text-xs leading-4 tabular-nums text-ink">{formatBytes(plan.targetFreeBytes)}</span>
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs leading-4 text-muted">{t('data_dir.plan_links')}</span>
                    <span className="font-mono text-xs leading-4 tabular-nums text-ink">{plan.links}</span>
                  </div>
                </div>
                <If cond={plan.remembered}>
                  <Description className="py-3 text-xs leading-4 text-muted">{t('data_dir.plan_remembered')}</Description>
                </If>
                <If cond={!plan.parentExists}>
                  <Description className="py-3 text-xs leading-4 text-muted">{t('data_dir.plan_parent_missing')}</Description>
                </If>
                <If cond={!plan.enoughSpace}>
                  <Description className="py-3 text-xs leading-4 text-danger">{t('data_dir.plan_no_space')}</Description>
                </If>
              </div>
            </If>
          </div>
        </If>
      </div>

      <If cond={progress !== null}>
        <div className="px-1">
          <Panel.Progress percentage={progressPercentage} logs={logs} />
        </div>
      </If>

      <div className={status?.supported === true ? 'border-t border-line/60' : undefined}>
        <div className="flex flex-col gap-0.5 px-1 py-3">
          <span className="text-[13px] font-medium leading-5 text-ink">{t('data_dir.usage_title')}</span>
          <Description className="text-xs leading-4 text-muted">{t('data_dir.usage_desc')}</Description>
        </div>
        <Panel.Loadable loading={entriesQuery.isLoading} loadingLabel={t('data_dir.usage_loading')} error={entriesError}>
          <If
            cond={sortedEntries.length === 0}
            else={(
              <div className="divide-y divide-line/50 border-t border-line/50 px-1">
                {visibleEntries.map(entry => (
                  <div key={entry.path} className="flex items-center justify-between gap-4 py-3">
                    <span className="min-w-0 truncate font-mono text-xs leading-4 text-muted">{entry.name}</span>
                    <Description className="shrink-0 font-mono text-xs leading-4 text-muted">
                      {formatBytes(entry.bytes)}
                      {' · '}
                      {t('data_dir.entry_files', { count: entry.files })}
                    </Description>
                  </div>
                ))}
                <If cond={sortedEntries.length > ENTRY_PREVIEW_LIMIT}>
                  <div className="flex items-center justify-end py-3">
                    <Button
                      size="sm"
                      variant="tertiary"
                      className="h-7"
                      onPress={() => setShowAllEntries(prev => !prev)}
                    >
                      <span>
                        {showAllEntries ? t('data_dir.show_less') : t('data_dir.show_all', { count: sortedEntries.length })}
                      </span>
                    </Button>
                  </div>
                </If>
              </div>
            )}
          >
            <div className="flex flex-col gap-0.5 border-t border-line/50 px-1 py-3">
              <span className="text-[13px] font-medium leading-5 text-ink">{t('data_dir.entries_empty')}</span>
              <Description className="text-xs leading-4 text-muted">{t('data_dir.entries_empty_desc')}</Description>
            </div>
          </If>
        </Panel.Loadable>
      </div>

      <If cond={status?.rollbackAvailable === true}>
        <div className="border-t border-line/60">
          <div className="flex flex-col gap-0.5 px-1 py-3">
            <span className="text-[13px] font-medium leading-5 text-ink">{t('data_dir.rollback_title')}</span>
            <Description className="text-xs leading-4 text-muted">{t('data_dir.rollback_desc')}</Description>
          </div>
          <div className="divide-y divide-line/50 border-t border-line/50 px-1">
            {backups.map(backup => (
              <div key={backup.path} className="flex items-center justify-between gap-4 py-3">
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <div className="flex min-w-0 items-center gap-2">
                    <span className="min-w-0 truncate font-mono text-xs leading-4 text-ink">{backup.stamp}</span>
                    <Description className="shrink-0 font-mono text-xs leading-4 text-muted">
                      {t('data_dir.backup_sessions', { count: backup.sessions })}
                    </Description>
                  </div>
                  <PathValue path={backup.path} className="min-w-0 truncate font-mono text-xs leading-4 text-muted" />
                  <If cond={backup.sessions === 0}>
                    <Description className="text-xs leading-4 text-danger">{t('data_dir.backup_no_sessions')}</Description>
                  </If>
                </div>
                <Button
                  size="sm"
                  variant="tertiary"
                  className="h-8 shrink-0"
                  isDisabled={busy}
                  onPress={() => handleRollback(backup)}
                >
                  <If cond={rollback.isPending}>
                    <Spinner size="sm" color="current" />
                  </If>
                  <span>{t('data_dir.rollback_action')}</span>
                </Button>
              </div>
            ))}
          </div>
        </div>
      </If>

    </div>
  )
}
