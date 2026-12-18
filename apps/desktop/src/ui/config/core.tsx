import type { DependenciesRootPreview, DependenciesRootProgress, DependenciesRootStatus, HarnessCore } from '@/types'
import { ArrowRotateRight, ChevronRight, FolderOpen } from '@gravity-ui/icons'
import { Button, Chip, Description, Label, Spinner, Switch } from '@heroui/react'
import { useOverlay } from '@overlastic/react'
import { useToggle } from '@reause/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Fragment, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { Empty } from '@/components/empty'
import { Item } from '@/components/item'
import { Modal } from '@/components/modal'
import { Panel } from '@/components/panel'
import { PathValue } from '@/components/path-value'
import { queryKeys } from '@/config/query-keys'
import { useInvalidateOnSettingUpdated } from '@/hooks/use-invalidate-on-setting-updated'
import { useListen } from '@/hooks/use-listen'
import { store } from '@/store'
import { compareVersions, isCoreUnsupported, MIN_SUPPORTED_CORE_SERIES, MIN_SUPPORTED_CORE_VERSION } from '@/utils/core-version'
import { formatBytes } from '@/utils/format-bytes'
import { silence } from '@/utils/silence'
import { toast } from '@/utils/toast'

/** 迁移进度面板保留的日志行数 */
const PROGRESS_LOG_LIMIT = 8

export function ConfigCore() {
  const openDialog = useOverlay(Modal)

  const { t } = useTranslation()

  // —— 核心列表数据层 ——
  // 写操作（切换/下载/卸载/更新）落盘后后端会触发 `setting_updated`，这里监听该事件
  // 一并失效重拉，保证「核心被外部 CLI 更新后重开面板即最新」。
  const queryClient = useQueryClient()
  const { data: coreAsar, isPending: asarLoading } = useQuery({
    queryKey: queryKeys.coreAsar,
    queryFn: () => invoke<boolean>('get_core_asar'),
  })
  const { data: depsRoot } = useQuery({
    queryKey: queryKeys.dependenciesRoot,
    queryFn: () => invoke<DependenciesRootStatus>('get_dependencies_root_status'),
  })
  useInvalidateOnSettingUpdated(queryKeys.cores)
  useInvalidateOnSettingUpdated(queryKeys.coreAsar)
  useInvalidateOnSettingUpdated(queryKeys.dependenciesRoot)

  const [asarDraft, setAsarDraft] = useState<boolean | null>(null)
  const activeCoreAsar = asarDraft ?? coreAsar ?? true
  const [busyId, setBusyId] = useState<string | null>(null)

  function invalidate() {
    void queryClient.invalidateQueries({ queryKey: queryKeys.cores })
  }

  const activate = useMutation({
    mutationFn: (id: string) => invoke<HarnessCore>('set_active_core', { id }),
    onSuccess: invalidate,
  })
  const uninstall = useMutation({
    mutationFn: (id: string) => invoke<void>('remove_core', { id }),
    onSuccess: invalidate,
  })
  const updateLocal = useMutation({
    mutationFn: () => invoke<string>('update_local_core'),
    onSuccess: invalidate,
  })
  const setCoreAsar = useMutation({
    mutationFn: (enabled: boolean) => invoke<void>('set_core_asar', { enabled }),
    onSuccess: (_data, enabled) => {
      queryClient.setQueryData(queryKeys.coreAsar, enabled)
      setAsarDraft(null)
      invalidate()
    },
    onError: () => {
      // 失败时后端会回滚设置：重拉一次让开关回到真实值
      void queryClient.invalidateQueries({ queryKey: queryKeys.coreAsar })
    },
  })

  const busy = activate.isPending || uninstall.isPending || updateLocal.isPending || setCoreAsar.isPending || busyId !== null

  const { data: coreList, isLoading, error: coreError, refetch } = useQuery({
    queryKey: [...queryKeys.cores, activeCoreAsar],
    queryFn: () => invoke<HarnessCore[]>('get_cores', { coreAsar: activeCoreAsar }),
  })

  const cores = coreList ?? []
  const loading = isLoading
  const error = coreError ? String(coreError) : ''

  /** 「不兼容版本」分组是否展开：默认折叠，旧版本不参与首选 */
  const [showIncompatible, setShowIncompatible] = useState(false)
  const [refreshing, toggleRefreshing] = useToggle()
  const [advanced, toggleAdvanced] = useToggle()
  /** 依赖根迁移进度（事件推送；迁移结束由 onSuccess/onError 清空） */
  const [depsProgress, setDepsProgress] = useState<DependenciesRootProgress | null>(null)
  const [depsLogs, setDepsLogs] = useState<string[]>([])

  // 本地核心未检测到时不渲染 local 行（保留 local_missing_hint 提示）
  // 后端列表在部分缓存/旧版本返回路径中可能仍保持远程顺序，前端统一按版本从高到低排序。
  // 随包内核（离线包）固定置顶并标记「本地」，其后是本地核心与预打包核心。
  const rows = cores
    .filter(core => !(core.source === 'local' && !core.present))
    .sort((a, b) => {
      if (a.bundled !== b.bundled)
        return a.bundled ? -1 : 1
      if (a.source !== b.source)
        return a.source === 'local' ? -1 : 1
      if (a.source === 'local')
        return 0
      // 后端可能从历史 package.json 得到带 src-/dsh-src- 前缀的版本，
      // 排序时使用 tag 作为兜底，避免当前激活版本被排到末尾。
      return -compareVersions(a.version || a.tag, b.version || b.tag)
    })
  const localCore = cores.find(c => c.source === 'local')
  const currentRows = rows.filter(core => !core.orphaned)
  const orphanRows = rows.filter(core => core.orphaned)
  const orderedRows = [...currentRows, ...orphanRows]
  const incompatibleRows = orderedRows.filter(core => isUnsupportedCore(core))
  const displayRows = [...orderedRows.filter(core => !isUnsupportedCore(core)), ...incompatibleRows]
  /** 「已废弃」分组头锚点：取重排后的首个已废弃行，避免分组头落进折叠区里 */
  const firstOrphanRow = displayRows.find(core => core.orphaned)

  // 本地核心是否有新版可更新：仅当存在更新的预打包发布时才显示「更新本地核心」。
  // 版本行按 releases 最新在前，取第一个**非预览版** app 版本作为"当前最新可用
  // 版本"（预览版不参与更新判定；本地版本已是最新时不再展示更新入口，避免
  // "已最新仍提示更新"）。
  const localVersion = localCore?.version ?? ''
  // 随包内核永远是最新候选的首行，但它是安装包自带的那份，不代表远程已有更新。
  const latestVersion = cores.find(c => c.source === 'app' && !c.bundled && !c.preview)?.version ?? ''
  const hasLocalUpdate = !!(localCore?.present && localVersion && latestVersion && compareVersions(localVersion, latestVersion) < 0)

  /** 依赖根：查询未落地时不渲染该行，避免闪一个空路径 */
  const depsRootPath = depsRoot?.root ?? ''
  const depsRootMovable = depsRoot?.movable ?? false
  const depsProgressPercentage = depsProgress !== null && depsProgress.totalBytes > 0
    ? (depsProgress.copiedBytes / depsProgress.totalBytes) * 100
    : undefined

  const migrateDepsRoot = useMutation({
    mutationFn: async (path: string) => {
      // 阶段 A: 预检目标（体积 / 空间 / 合法性），不合格时不必搬
      const plan = await invoke<DependenciesRootPreview>('preview_dependencies_root_migration', { path })
      if (!plan.enoughSpace) {
        throw new Error(t('core.deps_root_no_space', {
          needed: formatBytes(plan.totalBytes),
          free: formatBytes(plan.targetFreeBytes),
        }))
      }
      // 阶段 B: 停服 + 复制校验 + 记录新根 + 旧根改名（后端命令内部完成）
      return invoke('migrate_dependencies_root', { path })
    },
    onSuccess: () => {
      setDepsProgress(null)
      setDepsLogs([])
      void queryClient.invalidateQueries({ queryKey: queryKeys.dependenciesRoot })
      invalidate()
      toast(t('core.deps_root_migrated_toast'), { variant: 'success' })
      void store.harness.restart()
    },
    onError: (err) => {
      setDepsProgress(null)
      setDepsLogs([])
      console.error('[ConfigCore] migrate dependencies root failed:', err)
      toast(t('core.deps_root_migrate_failed'), { variant: 'danger', description: String(err) })
    },
  })

  /** 把进度载荷翻成一行日志 */
  function describeDepsProgress(payload: DependenciesRootProgress): string {
    if (payload.phase === 'scan')
      return t('core.deps_root_phase_scan')
    if (payload.phase === 'copy')
      return t('core.deps_root_phase_copy', { files: payload.copiedFiles, total: payload.totalFiles, bytes: formatBytes(payload.copiedBytes) })
    if (payload.phase === 'verify')
      return t('core.deps_root_phase_verify')
    if (payload.phase === 'finalize')
      return t('core.deps_root_phase_finalize')
    return t('core.deps_root_phase_done')
  }

  useListen<DependenciesRootProgress>('deps-root://progress', (event) => {
    const payload = event.payload
    setDepsProgress(payload)
    setDepsLogs(prev => [...prev, describeDepsProgress(payload)].slice(-PROGRESS_LOG_LIMIT))
  })

  /** 选新目录 → 确认 → 迁移；取消或选目录失败都不改任何东西 */
  async function onDepsRootChange() {
    if (busy || migrateDepsRoot.isPending)
      return
    let picked: string | null = null
    try {
      picked = await invoke<string | null>('pick_dependencies_root')
    }
    catch (err) {
      console.error('[ConfigCore] pick dependencies root failed:', err)
      toast(t('core.deps_root_pick_failed'), { variant: 'danger', description: String(err) })
      return
    }
    if (picked === null)
      return
    try {
      await openDialog({
        status: 'warning',
        title: t('core.deps_root_confirm_title'),
        description: (
          <p>
            {t('core.deps_root_confirm_desc', { source: depsRootPath, target: picked })}
          </p>
        ),
        confirmText: t('core.deps_root_confirm'),
      })
    }
    catch (e) {
      silence(e, 'core deps root: dialog cancelled')
      return
    }
    setDepsProgress(null)
    setDepsLogs([])
    migrateDepsRoot.mutate(picked)
  }

  /** 包裹行内操作：全局单例守卫 + 该行 busy 标记 */
  async function runBusy(id: string, action: () => Promise<unknown>) {
    if (busy)
      return
    setBusyId(id)
    try {
      await action()
    }
    finally {
      setBusyId(null)
    }
  }

  async function onSwitch(core: HarnessCore) {
    if (core.active || busy || isUnavailableApp(core))
      return
    if (isUnsupportedLocal(core)) {
      toast(t('core.local_unsupported_toast'), {
        variant: 'warning',
        description: t('core.local_unsupported_hint', { series: MIN_SUPPORTED_CORE_SERIES, version: MIN_SUPPORTED_CORE_VERSION }),
        timeout: 10_000,
      })
      return
    }
    const needsInstall = !core.present
    const storedAsar = coreAsar ?? true
    const version = displayVersion(core)
    try {
      await openDialog({
        status: 'warning',
        title: t('core.switch_confirm_title'),
        description: t('core.switch_confirm_desc', { version }),
      })
    }
    catch (e) {
      silence(e, 'core switch: dialog cancelled')
      setAsarDraft(null)
      return
    }
    if (activeCoreAsar !== storedAsar) {
      try {
        await setCoreAsar.mutateAsync(activeCoreAsar)
        try {
          await store.setting.refresh()
        }
        catch (refreshError) {
          console.error('[ConfigCore] failed to refresh settings after core format change:', refreshError)
        }
      }
      catch (err) {
        console.error('[ConfigCore] switch core format failed:', err)
        setAsarDraft(null)
        toast(t('core.asar_switch_failed'), { variant: 'danger', description: String(err) })
        return
      }
    }
    try {
      await runBusy(core.id, async () => {
        if (needsInstall) {
          const identity = core.tag || version
          const installed = await store.coreDownload.start(core.tag, version, activeCoreAsar)
          if (!installed)
            throw new Error('CORE_DOWNLOAD_FAILED')
          const activated = await store.coreDownload.activate(identity)
          if (!activated)
            throw new Error('CORE_SWITCH_FAILED')
          return
        }
        await activate.mutateAsync(core.id)
        const key = toast(t('core.activate_toast', { version }), {
          variant: 'accent',
          description: t('core.switch_restart_hint'),
          timeout: 10_000,
        })
        try {
          await store.harness.restart()
          toast.close(key)
        }
        catch (e) {
          silence(e, 'core switch: restart failure already shown by app error state')
        }
      })
    }
    catch (err) {
      console.error('[ConfigCore] switch failed:', err)
      toast(t('core.switch_failed'), {})
    }
  }

  /** 打开核心所在目录（文件夹图标） */
  async function openCoreDir(core: HarnessCore) {
    if (!core.dir || busy)
      return
    try {
      await invoke('open_dir', { path: core.dir })
    }
    catch (err) {
      console.error('[ConfigCore] open dir failed:', err)
      toast(t('core.open_dir_failed'), {})
    }
  }

  async function onRemove(core: HarnessCore) {
    if (busy)
      return
    try {
      await openDialog({
        status: 'danger',
        title: t('core.remove_confirm_title'),
        description: (
          <p>
            {t('core.remove_confirm_desc', { version: displayVersion(core) })}
          </p>
        ),
        confirmText: t('core.uninstall'),
      })
    }
    catch (e) {
      silence(e, 'core switch: dialog cancelled')
      return
    }
    try {
      await runBusy(core.id, async () => {
        await uninstall.mutateAsync(core.id)
        await refetch()
      })
      toast(t('core.uninstalled_toast', { version: displayVersion(core) }), {})
    }
    catch (err) {
      console.error('[ConfigCore] remove failed:', err)
      toast(t('core.remove_failed'), {})
    }
  }

  async function onRefresh() {
    if (busy || refreshing)
      return
    toggleRefreshing(true)
    try {
      await refetch()
      toast(t('core.refreshed_toast'), {})
    }
    catch (err) {
      console.error('[ConfigCore] refresh failed:', err)
      toast(t('core.refresh_failed'), {})
    }
    finally {
      toggleRefreshing(false)
    }
  }

  async function onCoreAsarChange(enabled: boolean) {
    if (busy)
      return
    if (!enabled) {
      try {
        await openDialog({
          status: 'warning',
          title: t('core.asar_off_warning_title'),
          description: t('core.asar_off_warning_desc'),
        })
      }
      catch (e) {
        silence(e, 'core asar: warning cancelled')
        setAsarDraft(null)
        return
      }
    }
    setAsarDraft(enabled === (coreAsar ?? true) ? null : enabled)
  }

  function showLocalUpdateWarning() {
    toast(t('core.update_local_requires_app'), {
      variant: 'warning',
      description: t('core.update_local_requires_app_hint'),
      timeout: 10_000,
    })
  }

  async function onUpdateLocal() {
    if (busy)
      return
    if (localCore?.active) {
      showLocalUpdateWarning()
      return
    }
    setBusyId('local')
    try {
      const version = await updateLocal.mutateAsync()
      await refetch()
      toast(t('core.updated_toast', { version: version || '—' }), {
        variant: 'success',
        description: t('core.updated_switch_back_hint'),
        timeout: 10_000,
      })
    }
    catch (err) {
      const message = err instanceof Error ? err.message : String(err)
      if (message === 'CORE_LOCAL_UPDATE_REQUIRES_APP' || message.startsWith('CORE_LOCAL_UPDATE_REQUIRES_APP:')) {
        showLocalUpdateWarning()
        return
      }
      if (message.startsWith('CORE_UPDATE_TARGET_OLDER:')) {
        toast(t('core.update_local_downgrade'), { variant: 'warning', timeout: 10_000 })
        return
      }
      console.error('[ConfigCore] update local core failed:', err)
      toast(t('core.update_failed'), {})
    }
    finally {
      setBusyId(null)
    }
  }

  return (
    <div className="space-y-3">
      <Panel.Header
        title={t('core.title')}
        description={t('core.tooltip')}
        testId="dsh-config-panel-title"
        action={(
          <div className="flex shrink-0 items-center gap-3">
            <Switch
              size="sm"
              isSelected={advanced}
              onChange={() => toggleAdvanced()}
              aria-label={t('core.advanced_options')}
            >
              <Switch.Content className="gap-2">
                <Switch.Control>
                  <Switch.Thumb />
                </Switch.Control>
                <span className="text-xs font-medium text-muted">{t('core.advanced_options')}</span>
              </Switch.Content>
            </Switch>
            <Button
              size="sm"
              variant="tertiary"
              isDisabled={busy || refreshing}
              aria-label={t('core.refresh')}
              onPress={onRefresh}
            >
              <If cond={refreshing} then={<Spinner size="sm" color="current" />} else={<ArrowRotateRight className="size-3.5" />} />
              {t('core.refresh')}
            </Button>
          </div>
        )}
      />
      {/* 加载 / 失败 / 列表 */}
      <Panel.Loadable loading={loading} loadingLabel={t('core.loading')} error={error}>
        <div className="flex flex-col gap-4">
          {/* 高级选项：核心引擎的发行格式。开关只切换预览数据源，点「切换」确认后才落库 */}
          <If cond={advanced}>
            <div className="flex flex-col gap-1 px-1">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink">{t('core.asar')}</span>
                <Switch
                  size="sm"
                  isSelected={activeCoreAsar}
                  isDisabled={asarLoading || busy}
                  onChange={enabled => void onCoreAsarChange(enabled)}
                  aria-label={t('core.asar')}
                >
                  <Switch.Content>
                    <Switch.Control>
                      <Switch.Thumb />
                    </Switch.Control>
                  </Switch.Content>
                </Switch>
              </div>
              <Description className="text-[10px] text-muted/70">{t('core.asar_hint')}</Description>
              {/* 核心目录：与 ASAR 同一布局的一条设置，用分隔线断开 */}
              <If cond={depsRoot !== undefined}>
                <div className="mt-2 flex flex-col gap-1 border-t border-line/30 pt-2">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-medium text-ink">{t('core.deps_root')}</span>
                    <Button
                      size="sm"
                      variant="tertiary"
                      className="h-7 text-xs"
                      isDisabled={busy || migrateDepsRoot.isPending || !depsRootMovable}
                      aria-label={t('core.deps_root_change')}
                      onPress={onDepsRootChange}
                    >
                      <If cond={migrateDepsRoot.isPending} then={<Spinner size="sm" color="current" />} />
                      {t('core.deps_root_change')}
                    </Button>
                  </div>
                  <PathValue
                    path={depsRootPath}
                    className="font-mono text-[10px] text-muted/70"
                    data-testid="dsh-core-deps-root-path"
                  />
                  <If cond={!depsRootMovable}>
                    <Description className="text-[10px] text-muted/70">{t('core.deps_root_locked')}</Description>
                  </If>
                </div>
              </If>
              <If cond={depsProgress !== null}>
                <div className="mt-2">
                  <Panel.Progress percentage={depsProgressPercentage} logs={depsLogs} />
                </div>
              </If>
            </div>
          </If>
          {/* 本地核心提示：未检测到时说明如何安装。放在列表首位，先解释「为什么没有本地行」 */}
          <If cond={!localCore?.present}>
            <Empty size="sm">{t('core.local_missing_hint')}</Empty>
          </If>
          {displayRows.map(core => (
            <Fragment key={core.id}>
              {/* 「不兼容版本」分组头：默认折叠，点标题展开/收起 */}
              <If cond={core === incompatibleRows[0]}>
                <button
                  type="button"
                  className="flex items-center gap-1 px-1 pt-2 text-left text-xs font-medium text-muted"
                  aria-expanded={showIncompatible}
                  onClick={() => setShowIncompatible(value => !value)}
                >
                  <ChevronRight className={showIncompatible ? 'size-3.5 rotate-90' : 'size-3.5'} />
                  {t('core.incompatible_title', { count: incompatibleRows.length })}
                </button>
              </If>
              <If cond={core.orphaned && (core === firstOrphanRow)}>
                <div className="px-1 pt-2 text-xs font-medium text-muted">
                  {t('core.orphaned_title')}
                </div>
              </If>
              <Item
                className={!showIncompatible && isUnsupportedCore(core) ? 'hidden' : undefined}
                onClick={core.present && !core.active && !isUnavailableApp(core) ? () => void onSwitch(core) : undefined}
                footer={(
                  <If cond={core.source === 'app' && !!core.error}>
                    <Description className="text-xs text-danger">
                      {t(core.error === 'CORE_VERSION_LEGACY_DIRECTORY' || core.error?.startsWith('CORE_VERSION_LEGACY_DIRECTORY:') ? 'core.legacy_directory_hint' : 'core.unavailable_hint')}
                    </Description>
                  </If>
                )}
                left={(
                  <>
                    <Label className="min-w-0 truncate font-mono text-sm font-medium text-ink">
                      {displayVersion(core)}
                    </Label>
                    {/* 随包内核（离线包）与用户 CLI 安装的本地核心都标记「本地」 */}
                    <If cond={core.source === 'local' || core.bundled}>
                      <Chip size="sm" variant="soft" color="accent" className="shrink-0 font-medium">
                        {t('core.local')}
                      </Chip>
                    </If>
                    <If cond={core.orphaned}>
                      <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">
                        {t('core.orphaned')}
                      </Chip>
                    </If>
                    {/* 预览版标记：Pre-release label 或 tag 命名判定的预览版，可下载安装但不参与更新提示 */}
                    <If cond={core.preview}>
                      <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">
                        {t('core.preview')}
                      </Chip>
                    </If>
                    <If cond={isUnsupportedLocal(core)}>
                      <Chip size="sm" variant="soft" color="danger" className="shrink-0 font-medium">
                        {t('core.local_unsupported')}
                      </Chip>
                    </If>
                    {/* 已下载：Chip 右侧的文件夹图标，点击打开所在目录 */}
                    <If cond={core.present}>
                      <Button
                        size="sm"
                        variant="tertiary"
                        className="h-6 w-6 shrink-0 p-0"
                        isDisabled={busy}
                        aria-label={t('core.open_dir')}
                        onClick={(event) => {
                          event.stopPropagation()
                          openCoreDir(core)
                        }}
                      >
                        <FolderOpen className="size-3.5" />
                      </Button>
                    </If>
                    <If cond={!core.present && activeCoreAsar}>
                      <Description className="min-w-0 text-xs text-muted">
                        {t('core.not_downloaded')}
                      </Description>
                    </If>
                  </>
                )}
                right={(
                  <>
                    {/* 使用中：状态标记，不再提供切换入口 */}
                    <If cond={core.active}>
                      <Chip size="sm" variant="soft" color="success" className="shrink-0 font-medium">
                        {t('core.active')}
                      </Chip>
                    </If>
                    {/* 未使用中：一个「切换」动作；未下载的版本行先安装再激活（进度在右下角浮窗展示） */}
                    <If cond={!core.active}>
                      <Button
                        size="sm"
                        variant="tertiary"
                        className="h-7 text-xs"
                        isDisabled={busy || busyId !== null || isUnavailableApp(core)}
                        onClick={(event) => {
                          event.stopPropagation()
                          void onSwitch(core)
                        }}
                      >
                        <If cond={busyId === core.id} then={<Spinner size="sm" color="current" />} />
                        {t('core.switch')}
                      </Button>
                    </If>
                    {/* 已下载且非激活（app 版本）：卸载入口。随包内核随应用分发，就地安装的副本没有槽位目录，都不可卸载 */}
                    <If cond={core.present && !core.active && core.removable}>
                      <Button
                        size="sm"
                        variant="tertiary"
                        className="h-7 text-xs"
                        isDisabled={busy}
                        onClick={(event) => {
                          event.stopPropagation()
                          onRemove(core)
                        }}
                      >
                        <If cond={busyId === core.id && busy} then={<Spinner size="sm" color="current" />} />
                        {t('core.uninstall')}
                      </Button>
                    </If>
                    {/* 本地核心：已是最新时不显示；有新版时提供更新入口（与预打包行同栏，统一布局） */}
                    <If cond={core.source === 'local' && core.present && hasLocalUpdate}>
                      <Button
                        size="sm"
                        variant="tertiary"
                        className="h-7 text-xs"
                        isDisabled={busy}
                        onClick={(event) => {
                          event.stopPropagation()
                          onUpdateLocal()
                        }}
                      >
                        <If cond={busyId === core.id && busy} then={<Spinner size="sm" color="current" />} else={<ArrowRotateRight className="size-3.5" />} />
                        {t('core.update_local')}
                      </Button>
                    </If>
                  </>
                )}
              />
            </Fragment>
          ))}
        </div>
      </Panel.Loadable>
    </div>
  )
}

/** 版本展示：优先版本号，缺失回落来源 id */
function displayVersion(version: HarnessCore): string {
  return version.version || (version.source === 'local' ? 'local' : 'app')
}

function isUnavailableApp(core: HarnessCore): boolean {
  return core.source === 'app' && (!!core.error || isUnsupportedCore(core))
}

function isUnsupportedLocal(core: HarnessCore): boolean {
  return core.source === 'local' && core.present && isUnsupportedCore(core)
}

function isUnsupportedCore(core: HarnessCore): boolean {
  return isCoreUnsupported(core.version || core.tag)
}
