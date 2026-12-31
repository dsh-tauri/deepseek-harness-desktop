import type { InstallProgress } from '@/store/modules/harness'
import type { DependenciesRootPreview, DependenciesRootProgress, DependenciesRootStatus, HarnessCore } from '@/types'
import { ArrowRotateRight, ChevronRight, CircleArrowDown as DownloadIcon, FolderOpen } from '@gravity-ui/icons'
import { Button, Checkbox, Chip, Description, Label, Spinner, Switch } from '@heroui/react'
import { useOverlay } from '@overlastic/react'
import { useToggle } from '@reause/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { Fragment, useRef, useState } from 'react'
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
  const [asarDraft, setAsarDraft] = useState<boolean | null>(null)
  const [busyId, setBusyId] = useState<string | null>(null)
  const { data: coreAsar, isPending: asarLoading } = useQuery({
    queryKey: queryKeys.coreAsar,
    queryFn: () => invoke<boolean>('get_core_asar'),
  })
  const activeCoreAsar = asarDraft ?? coreAsar ?? true
  const storedCoreAsar = coreAsar ?? true
  const formatDraftPending = activeCoreAsar !== storedCoreAsar
  const showAsarList = storedCoreAsar || activeCoreAsar
  const { data: coreList, isLoading, error: coreError, refetch } = useQuery({
    queryKey: [...queryKeys.cores, showAsarList ? 'asar' : 'npm'],
    queryFn: () => showAsarList ? invoke<HarnessCore[]>('get_cores') : invoke<HarnessCore[]>('get_cores', { coreAsar: false }),
  })
  const { data: depsRoot } = useQuery({
    queryKey: queryKeys.dependenciesRoot,
    queryFn: () => invoke<DependenciesRootStatus>('get_dependencies_root_status'),
  })
  useInvalidateOnSettingUpdated(queryKeys.cores)
  useInvalidateOnSettingUpdated(queryKeys.coreAsar)
  useInvalidateOnSettingUpdated(queryKeys.dependenciesRoot)
  const formatSwitchToastRef = useRef<{ key: string, version: string } | null>(null)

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
    mutationFn: (payload: { enabled: boolean, tag?: string }) => invoke<void>('set_core_asar', payload),
    onSuccess: (_data, payload) => {
      queryClient.setQueryData(queryKeys.coreAsar, payload.enabled)
      setAsarDraft(null)
      invalidate()
    },
    onError: () => {
      setAsarDraft(null)
      // 失败时后端会回滚设置：重拉一次让开关回到真实值
      void queryClient.invalidateQueries({ queryKey: queryKeys.coreAsar })
    },
  })

  const cores = coreList ?? []
  const loading = isLoading
  const error = coreError ? String(coreError) : ''
  /** 操作进行中标记（任一写操作 pending） */
  const busy = activate.isPending || uninstall.isPending || updateLocal.isPending || setCoreAsar.isPending || busyId !== null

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
    .filter(core => !(core.source === 'local' && !core.present && !core.error))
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
  /** 随包内核随安装包分发、无法重下：这类构建不允许切换核心格式 */
  const bundledBuild = cores.some(core => core.bundled)
  const localCoreActive = cores.some(core => core.active && core.source === 'local')
  const currentRows = rows.filter(core => !core.orphaned)
  const orphanRows = rows.filter(core => core.orphaned)
  const orderedRows = [...currentRows, ...orphanRows]
  const incompatibleRows = orderedRows.filter(core => isUnsupportedCore(core))
  const displayRows = [...orderedRows.filter(core => !isUnsupportedCore(core)), ...incompatibleRows]
  const displayGroups = displayRows.reduce<Array<{ key: string, rows: HarnessCore[] }>>((groups, core) => {
    const groupable = !core.bundled && !!core.version
    const existing = groupable
      ? groups.find(group =>
          group.rows.length === 1
          && group.rows[0].version === core.version
          && !group.rows[0].bundled
          && group.rows[0].source !== core.source)
      : undefined
    if (existing) {
      existing.rows.push(core)
    }
    else {
      groups.push({ key: `single:${core.id}`, rows: [core] })
    }
    return groups
  }, [])
  const incompatibleGroups = displayGroups.filter(group => isUnsupportedCore(group.rows[0]))
  /** 「已废弃」分组头锚点：取重排后的首个已废弃行，避免分组头落进折叠区里 */
  const firstOrphanGroup = displayGroups.find(group => group.rows.every(core => core.orphaned))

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
  useListen<InstallProgress>('install-progress', (event) => {
    const active = formatSwitchToastRef.current
    if (!active)
      return
    const { percentage, detail } = event.payload
    toast.update(active.key, {
      title: t('core.asar_switching_toast', { version: active.version }),
      description: `${Math.round(percentage)}%${detail ? ` · ${detail}` : ''}`,
    })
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

  async function onActivate(core: HarnessCore) {
    if (core.active || busy || !core.present || isUnavailableApp(core))
      return
    if (core.source === 'local' && core.error) {
      showLocalUnavailableWarning()
      return
    }
    if (isUnsupportedLocal(core)) {
      showLocalUnsupportedWarning()
      return
    }
    try {
      await openDialog({
        status: 'warning',
        title: t('core.switch_confirm_title'),
        description: (
          <div className="space-y-1">
            <p>{t('core.switch_confirm_desc', { version: displayVersion(core) })}</p>
            <If cond={core.source === 'local'}>
              <p>{t('core.switch_local_confirm_hint')}</p>
            </If>
          </div>
        ),
      })
    }
    catch (e) {
      silence(e, 'core switch: dialog cancelled')
      return
    }
    try {
      // 激活后由 restart 完成时统一失效核心查询；这里不等待联网列表重拉，
      // 避免 setting 已切换但旧服务仍运行期间人为扩大竞态窗口。
      await runBusy(core.id, () => activate.mutateAsync(core.id))
      const key = toast(t('core.activate_toast', { version: displayVersion(core) }), {
        variant: 'accent',
        description: t('core.switch_restart_hint'),
        timeout: 10_000,
      })
      // 需求 5：切换核心后自动重启服务；等待重启完成后再收起提示 toast，
      // 避免切换请求返回后旧 webview 与新核心启动流程并发运行。
      try {
        await store.harness.restart()
        toast.close(key)
      }
      catch (e) {
        silence(e, 'core switch: restart failure already shown by app error state')
      }
    }
    catch (err) {
      handleSwitchError(err)
    }
  }

  function onDownload(core: HarnessCore) {
    if (busy)
      return
    void store.coreDownload.start(core.tag, displayVersion(core))
  }

  async function onSwitchNpm(core: HarnessCore) {
    if (core.active || busy || busyId !== null || isUnavailableApp(core))
      return
    if (core.source === 'local' && (!core.present || core.error)) {
      showLocalUnavailableWarning()
      return
    }
    if (isUnsupportedLocal(core)) {
      showLocalUnsupportedWarning()
      return
    }
    const needsInstall = !core.present
    const version = displayVersion(core)
    try {
      await openDialog({
        status: 'warning',
        title: t('core.switch_confirm_title'),
        description: (
          <div className="space-y-1">
            <p>{t('core.switch_confirm_desc', { version })}</p>
            <If cond={core.source === 'local'}>
              <p>{t('core.switch_local_confirm_hint')}</p>
            </If>
          </div>
        ),
      })
    }
    catch (e) {
      silence(e, 'core switch: dialog cancelled')
      return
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
      handleSwitchError(err)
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

  /** ASAR 开关只进入格式草稿；实际下载与切换在用户选择版本并确认后开始。 */
  async function onCoreAsarChange(enabled: boolean) {
    if (busy)
      return
    if (!enabled) {
      try {
        await openDialog({
          status: 'warning',
          title: t('core.asar_confirm_title'),
          description: <p>{t('core.asar_confirm_desc')}</p>,
        })
      }
      catch (e) {
        silence(e, 'core asar: warning cancelled')
        return
      }
    }
    setAsarDraft(enabled === (coreAsar ?? true) ? null : enabled)
  }

  /** 用户选定版本后，才下载目标格式的核心、切换并重启服务。 */
  async function onFormatSwitch(core: HarnessCore) {
    if (busy || core.source !== 'app' || core.bundled || core.orphaned || isUnavailableApp(core))
      return
    const targetAsar = activeCoreAsar
    const version = displayVersion(core)
    try {
      await openDialog({
        status: 'warning',
        title: t('core.switch_confirm_title'),
        description: <p>{t('core.asar_switch_confirm_desc', { version })}</p>,
      })
    }
    catch (e) {
      silence(e, 'core switch: dialog cancelled')
      return
    }
    const progressKey = toast(t('core.asar_switching_toast', { version }), {
      variant: 'accent',
      timeout: 0,
    })
    formatSwitchToastRef.current = { key: progressKey, version }
    setBusyId(core.id)
    try {
      await setCoreAsar.mutateAsync({
        enabled: targetAsar,
        ...(core.tag ? { tag: core.tag } : {}),
      })
      try {
        await store.setting.refresh()
      }
      catch (refreshError) {
        console.error('[ConfigCore] failed to refresh settings after core format change:', refreshError)
      }
      formatSwitchToastRef.current = null
      toast.close(progressKey)
      const key = toast(t(targetAsar ? 'core.asar_enabled_toast' : 'core.asar_disabled_toast'), {
        variant: 'accent',
        description: t('core.switch_restart_hint'),
        timeout: 10_000,
      })
      try {
        await store.harness.restart()
        toast.close(key)
      }
      catch (e) {
        silence(e, 'core asar: restart failure already shown by app error state')
      }
    }
    catch (err) {
      formatSwitchToastRef.current = null
      toast.close(progressKey)
      console.error('[ConfigCore] switch core format failed:', err)
      toast(t('core.asar_switch_failed'), { variant: 'danger', description: String(err) })
    }
    finally {
      setBusyId(null)
    }
  }

  function showLocalUpdateWarning() {
    toast(t('core.update_local_requires_app'), {
      variant: 'warning',
      description: t('core.update_local_requires_app_hint'),
      timeout: 10_000,
    })
  }

  function showLocalUnsupportedWarning() {
    toast(t('core.local_unsupported_toast'), {
      variant: 'warning',
      description: t('core.local_unsupported_hint', { series: MIN_SUPPORTED_CORE_SERIES, version: MIN_SUPPORTED_CORE_VERSION }),
      timeout: 10_000,
    })
  }

  function showLocalUnavailableWarning() {
    toast(t('core.local_unavailable_toast'), {
      variant: 'warning',
      description: t('core.local_unavailable_hint'),
      timeout: 10_000,
    })
  }

  function handleSwitchError(err: unknown) {
    const message = errorMessage(err)
    if (message.includes('CORE_LOCAL_UNSUPPORTED')) {
      showLocalUnsupportedWarning()
      return
    }
    if (message.includes('CORE_LOCAL_NOT_FOUND')) {
      showLocalUnavailableWarning()
      return
    }
    console.error('[ConfigCore] switch failed:', err)
    toast(t('core.switch_failed'), {})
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

  function renderCoreActions(core: HarnessCore, sourceLabel?: string) {
    const checkboxLabel = sourceLabel ? `${sourceLabel} ${core.version || core.id}` : (core.version || core.id)
    const switchLabel = sourceLabel ? `${t('core.switch')} ${sourceLabel}` : undefined
    return (
      <>
        <If cond={showAsarList}>
          <Fragment>
            <If cond={formatDraftPending && core.source === 'app' && !core.bundled && !core.orphaned && !isUnavailableApp(core)}>
              <Button
                size="sm"
                variant="primary"
                className="h-7 text-xs"
                isDisabled={busy}
                aria-label={`${t('core.switch')} ${displayVersion(core)}`}
                onClick={(event) => {
                  event.stopPropagation()
                  void onFormatSwitch(core)
                }}
              >
                <If cond={busyId === core.id && busy} then={<Spinner size="sm" color="current" />} />
                {t('core.switch')}
              </Button>
            </If>
            <If cond={!formatDraftPending && core.present}>
              <Checkbox
                isSelected={core.active}
                isDisabled={busy || isUnavailableApp(core)}
                onChange={() => onActivate(core)}
                aria-label={checkboxLabel}
                className="shrink-0"
              >
                <Checkbox.Content>
                  <Checkbox.Control>
                    <Checkbox.Indicator />
                  </Checkbox.Control>
                </Checkbox.Content>
              </Checkbox>
            </If>
            <If cond={!formatDraftPending && !core.present && core.source === 'app'}>
              <Button
                size="sm"
                variant="tertiary"
                className="h-7 text-xs"
                isDisabled={busy}
                onClick={(event) => {
                  event.stopPropagation()
                  onDownload(core)
                }}
              >
                <DownloadIcon className="size-3.5" />
                {t('core.download')}
              </Button>
            </If>
            <If cond={!formatDraftPending && core.present && !core.active && core.removable}>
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
            <If cond={!formatDraftPending && core.source === 'local' && core.present && hasLocalUpdate}>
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
          </Fragment>
        </If>
        <If cond={!showAsarList}>
          <Fragment>
            <If cond={core.active}>
              <Chip size="sm" variant="soft" color="success" className="shrink-0 font-medium">
                {t('core.active')}
              </Chip>
            </If>
            <If cond={!core.active}>
              <Button
                size="sm"
                variant="tertiary"
                className="h-7 text-xs"
                isDisabled={busy || busyId !== null || isUnavailableApp(core)}
                aria-label={switchLabel}
                onClick={(event) => {
                  event.stopPropagation()
                  void onSwitchNpm(core)
                }}
              >
                <If cond={busyId === core.id} then={<Spinner size="sm" color="current" />} />
                {t('core.switch')}
              </Button>
            </If>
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
          </Fragment>
        </If>
      </>
    )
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
          {/* 高级选项：核心引擎的发行格式。开关只进入格式草稿，选版本确认后才下载切换 */}
          <If cond={advanced}>
            <div className="flex flex-col gap-1 px-1">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink">{t('core.asar')}</span>
                <Switch
                  size="sm"
                  isSelected={activeCoreAsar}
                  isDisabled={asarLoading || busy || bundledBuild || localCoreActive}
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
          <If cond={!localCore?.present && !localCore?.error}>
            <Empty size="sm">{t('core.local_missing_hint')}</Empty>
          </If>
          {displayGroups.map((group) => {
            const core = group.rows[0]
            const grouped = group.rows.length > 1
            const groupIncompatible = isUnsupportedCore(core)
            const groupOrphaned = group.rows.every(row => row.orphaned)
            return (
              <Fragment key={group.key}>
                <If cond={group === incompatibleGroups[0]}>
                  <button
                    type="button"
                    className="flex items-center gap-1 px-1 pt-2 text-left text-xs font-medium text-muted"
                    aria-expanded={showIncompatible}
                    onClick={() => setShowIncompatible(value => !value)}
                  >
                    <ChevronRight className={showIncompatible ? 'size-3.5 rotate-90' : 'size-3.5'} />
                    {t('core.incompatible_title', { count: incompatibleGroups.length })}
                  </button>
                </If>
                <If cond={groupOrphaned && group === firstOrphanGroup}>
                  <div className="px-1 pt-2 text-xs font-medium text-muted">
                    {t('core.orphaned_title')}
                  </div>
                </If>
                <If cond={!grouped}>
                  <Item
                    className={!showIncompatible && groupIncompatible ? 'hidden' : undefined}
                    onClick={showAsarList
                      ? (!formatDraftPending && core.present && !core.active && !isUnavailableApp(core) ? () => onActivate(core) : undefined)
                      : (core.present && !core.active && !isUnavailableApp(core) ? () => void onSwitchNpm(core) : undefined)}
                    footer={(
                      <If cond={!!core.error}>
                        <Description className="text-xs text-danger">
                          {core.source === 'local' ? t('core.local_unavailable_hint') : t(core.error === 'CORE_VERSION_LEGACY_DIRECTORY' || core.error?.startsWith('CORE_VERSION_LEGACY_DIRECTORY:') ? 'core.legacy_directory_hint' : 'core.unavailable_hint')}
                        </Description>
                      </If>
                    )}
                    left={(
                      <>
                        <Label className="min-w-0 truncate font-mono text-sm font-medium text-ink">
                          {core.source === 'local' && !core.present ? t('core.local_core') : displayVersion(core)}
                        </Label>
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
                        <If cond={showAsarList && !core.present && core.source === 'app' && !formatDraftPending}>
                          <Description className="min-w-0 text-xs text-muted">
                            {t('core.not_downloaded')}
                          </Description>
                        </If>
                      </>
                    )}
                    right={renderCoreActions(core)}
                  />
                </If>
                <If cond={grouped}>
                  <Item
                    className={!showIncompatible && groupIncompatible ? 'hidden' : undefined}
                    left={(
                      <>
                        <Label className="min-w-0 truncate font-mono text-sm font-medium text-ink">
                          {displayVersion(core)}
                        </Label>
                        <If cond={group.rows.some(row => row.orphaned)}>
                          <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">
                            {t('core.orphaned')}
                          </Chip>
                        </If>
                        <If cond={group.rows.some(row => row.preview)}>
                          <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">
                            {t('core.preview')}
                          </Chip>
                        </If>
                      </>
                    )}
                    footer={(
                      <div className="flex flex-col gap-1.5" data-testid="dsh-core-source-list">
                        {group.rows.map((row) => {
                          const label = row.source === 'local' ? t('core.local') : t('core.managed')
                          return (
                            <div key={row.id} className="flex items-center justify-between gap-2 rounded-md bg-panel/50 px-2 py-1.5" data-testid={`dsh-core-source-${row.source}`}>
                              <div className="flex min-w-0 items-center gap-1">
                                <Chip size="sm" variant="soft" color={row.source === 'local' ? 'accent' : 'default'} className="shrink-0 font-medium">
                                  {label}
                                </Chip>
                                <If cond={isUnsupportedLocal(row)}>
                                  <Chip size="sm" variant="soft" color="danger" className="shrink-0 font-medium">
                                    {t('core.local_unsupported')}
                                  </Chip>
                                </If>
                                <If cond={row.orphaned && !groupOrphaned}>
                                  <Chip size="sm" variant="soft" color="warning" className="shrink-0 font-medium">
                                    {t('core.orphaned')}
                                  </Chip>
                                </If>
                                <If cond={row.present}>
                                  <Button
                                    size="sm"
                                    variant="tertiary"
                                    className="h-6 w-6 shrink-0 p-0"
                                    isDisabled={busy}
                                    aria-label={`${t('core.open_dir')} ${label}`}
                                    onClick={(event) => {
                                      event.stopPropagation()
                                      openCoreDir(row)
                                    }}
                                  >
                                    <FolderOpen className="size-3.5" />
                                  </Button>
                                </If>
                                <If cond={showAsarList && !row.present && row.source === 'app' && !formatDraftPending}>
                                  <Description className="min-w-0 text-xs text-muted">
                                    {t('core.not_downloaded')}
                                  </Description>
                                </If>
                                <If cond={row.source === 'app' && !!row.error}>
                                  <Description className="text-xs text-danger">
                                    {t(row.error === 'CORE_VERSION_LEGACY_DIRECTORY' || row.error?.startsWith('CORE_VERSION_LEGACY_DIRECTORY:') ? 'core.legacy_directory_hint' : 'core.unavailable_hint')}
                                  </Description>
                                </If>
                              </div>
                              <div className="flex shrink-0 items-center gap-1.5">
                                {renderCoreActions(row, label)}
                              </div>
                            </div>
                          )
                        })}
                      </div>
                    )}
                  />
                </If>
              </Fragment>
            )
          })}
        </div>
      </Panel.Loadable>
    </div>
  )
}

/** 版本展示：优先版本号，缺失回落来源 id */
function displayVersion(version: HarnessCore): string {
  return version.version || (version.source === 'local' ? 'local' : 'app')
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err)
}

function isUnavailableApp(core: HarnessCore): boolean {
  return core.source === 'app' && (!!core.error || isUnsupportedCore(core))
}

function isUnsupportedLocal(core: HarnessCore): boolean {
  return core.source === 'local' && core.present && isUnsupportedCore(core)
}

function isUnsupportedCore(core: HarnessCore): boolean {
  if (core.source === 'local' && !core.present)
    return false
  return isCoreUnsupported(core.version || core.tag)
}
