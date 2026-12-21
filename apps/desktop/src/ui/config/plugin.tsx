import type { Plugin, PluginProcess, PluginSearchProblem, PluginSearchResult } from '@/store/modules/plugins'
import { ChevronRight, CircleExclamation, FolderOpen, Rocket } from '@gravity-ui/icons'
import { Button, Chip, Description, Input, Spinner, Switch, Tooltip } from '@heroui/react'
import { useOverlay } from '@overlastic/react'
import { useToggle } from '@reause/core'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { tv } from 'tailwind-variants'
import { useStore } from 'valtio-define'
import { Ellipsis as TextEllipsis } from '@/components/ellipsis'
import { Empty } from '@/components/empty'
import { Item } from '@/components/item'
import { Modal } from '@/components/modal'
import { Panel } from '@/components/panel'
import { queryKeys } from '@/config/query-keys'
import { useDshPluginsManager } from '@/hooks/use-plugins-manager'
import { store } from '@/store'
import { silence } from '@/utils/silence'
import { toast } from '@/utils/toast'

/** 操作 chip 的样式变体：busy 时禁止点击并降低透明度，否则可点击。 */
const actionChip = tv({
  variants: {
    busy: {
      true: 'cursor-not-allowed opacity-50',
      false: 'cursor-pointer',
    },
  },
  defaultVariants: {
    busy: false,
  },
})

/** 队列里的进程类型 → 面板行内动作名（队列叫 upgrade/uninstall，按钮叫 update/remove） */
const QUEUED_ACTIONS: Record<PluginProcess['type'], string> = {
  install: 'install',
  upgrade: 'update',
  uninstall: 'remove',
  disable: 'disable',
  enable: 'enable',
}

/** 兼容性检查的问题码 → i18n key：管理器把宿主返回的 problem 原样透传给调用方 */
const searchProblemKeys: Record<PluginSearchProblem, string> = {
  'local-missing': 'plugins.search_local_missing',
  'not-found': 'plugins.search_not_found',
  'network': 'plugins.search_network',
  'unsupported': 'plugins.search_unsupported',
  'unknown': 'plugins.search_unknown',
}

function validExternalUrl(value: string): string | null {
  const url = value.trim()
  if (url === '')
    return null
  try {
    const parsed = new URL(url)
    return parsed.protocol === 'http:' || parsed.protocol === 'https:' ? parsed.href : null
  }
  catch {
    return null
  }
}

function npmPackageUrl(id: string): string | null {
  const name = id.trim()
  if (!/^(?:@[a-z0-9][a-z0-9._~-]*\/)?[a-z0-9][a-z0-9._~-]*$/.test(name))
    return null
  return `https://www.npmjs.com/package/${name}`
}

/**
 * 安装框文本 → spec 列表：默认按逗号/空白拆分（可一次装多个），但目录选择器回填的那
 * 一条要整体保留——路径里的空格属于路径本身，拆开只会得到两条都不存在的 spec。
 */
function splitRefs(value: string, picked: string | null): string[] {
  const trimmed = value.trim()
  if (trimmed === '')
    return []
  if (picked !== null && trimmed === picked)
    return [trimmed]
  return trimmed.split(/[\s,]+/).filter(Boolean)
}

/** 宿主 `get_local_plugin_hmr` 的返回：开关值、补丁层路径与当前真正被监听的源码目录。 */
interface LocalHmrStatus {
  enabled: boolean
  watching: boolean
  patchPath: string | null
  roots: string[]
}

/**
 * 「插件」面板：已安装插件的安装/升级/卸载/禁用/启用全部经 `useDshPluginsManager` 收口
 * （队列、授权、Toast、组结算重启由管理器统一负责），面板只保留确认对话框与行内 busy。
 */
export function ConfigPlugin() {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const manager = useDshPluginsManager()

  const plugins = manager.installed
  const internalPlugins = plugins.filter(plugin => plugin.internal)
  const managedPlugins = plugins.filter(plugin => !plugin.internal)

  const [showInternal, toggleShowInternal] = useToggle()
  const [advanced, toggleAdvanced] = useToggle()
  /** 行内动作标记 `<id>:<action>`：按行独立，某行的动作不阻塞其他行继续入队 */
  const [busy, setBusy] = useState<string[]>([])
  /** 安装输入的原始文本：支持逗号/空白分隔的多个 spec */
  const [installRef, setInstallRef] = useState('')
  /** 目录选择器回填的整条 spec：与输入框内容逐字相等时才按单条处理（见 {@link splitRefs}） */
  const [pickedSpec, setPickedSpec] = useState<string | null>(null)
  const [installing, setInstalling] = useState(false)
  /** 兼容性预检结果：安装前先经 manager.search 展示解析到的版本与兼容性 */
  const [searchResults, setSearchResults] = useState<PluginSearchResult[] | null>(null)
  const [upgradingAll, toggleUpgradingAll] = useToggle()
  const upgradable = managedPlugins.filter(plugin => (plugin.updateAvailable || plugin.error != null) && !rowBusy(plugin.id))
  const { plugin_registry: savedRegistry } = useStore(store.setting)
  const [registryInput, setRegistryInput] = useState<string>()
  const registry = registryInput ?? savedRegistry ?? ''

  const openDialog = useOverlay(Modal)

  /** 热重载状态只读展示：补丁层与被监听的源码目录都由后端按已挂载的本地插件算出来。 */
  const hmr = useQuery({
    queryKey: queryKeys.localPluginHmr,
    queryFn: () => invoke<LocalHmrStatus>('get_local_plugin_hmr'),
  })
  const setHmr = useMutation({
    mutationFn: (nextEnabled: boolean) => invoke<LocalHmrStatus>('set_local_plugin_hmr', { enabled: nextEnabled }),
    onSuccess: (status) => {
      queryClient.setQueryData(queryKeys.localPluginHmr, status)
      const key = toast(t('plugins.hmr_restart_hint'), {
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
    },
    onError: (error: unknown) => {
      console.error('[ConfigPlugin] local plugin hot reload update failed:', error)
      toast(t('plugins.hmr_save_failed'), { variant: 'danger' })
    },
  })

  const saveRegistry = useMutation({
    mutationFn: async (value: string) => {
      const next = value.trim()
      if (next) {
        let url: URL
        try {
          url = new URL(next)
        }
        catch {
          throw new Error('PLUGIN_REGISTRY_INVALID')
        }
        if (!['http:', 'https:'].includes(url.protocol) || !url.hostname || url.search || url.hash)
          throw new Error('PLUGIN_REGISTRY_INVALID')
      }
      await store.setting.update({ pluginRegistry: next })
      return next
    },
    onSuccess: (submitted) => {
      // 保存期间用户可能又改了输入：只在输入仍等于本次提交值时才收拢编辑态。
      setRegistryInput(current => (current !== undefined && current.trim() !== submitted ? current : undefined))
      toast(t('plugins.registry_saved'))
    },
    onError: (error: unknown) => {
      toast(t(String(error).includes('PLUGIN_REGISTRY_INVALID') ? 'plugins.registry_invalid' : 'plugins.registry_save_failed'), { variant: 'danger' })
    },
  })

  /**
   * 目录选择器只把选中的目录回填进安装框（`link:` spec），安装仍走与手打完全相同的链路：
   * 用户可以先核对路径再点安装，也能就地改掉。
   */
  async function onPickLocalDir() {
    if (installing)
      return
    setInstalling(true)
    try {
      const spec = await invoke<string | null>('pick_local_plugin_dir')
      if (spec == null)
        return
      setInstallRef(spec)
      setPickedSpec(spec)
      setSearchResults(null)
    }
    catch (e) {
      console.error('[ConfigPlugin] pick local plugin dir failed:', e)
      toast(t('plugins.local_dir_failed'), { variant: 'danger' })
    }
    finally {
      setInstalling(false)
    }
  }

  /** 该插件在管理器队列里的进程类型（不在队列里为 null）。 */
  function queuedType(id: string): PluginProcess['type'] | null {
    return manager.processes.find(process => process.name === id)?.type ?? null
  }

  /**
   * 管理器动作只等待组结算：授权等待期间的横幅与结果 Toast 都由管理器弹出，
   * 面板仅负责行内 busy 与「同一行不重复派发」。不同行的动作互不禁用，
   * 后续点击会作为新组进入管理器队列。
   *
   * 队列里已有该插件的同义动作时也算忙（升级 = 更新、卸载 = 移除）：Spinner 跟着队列走，
   * 不必等宿主返回；整行禁点由 [`rowBusy`](self) 负责。
   */
  function busyWith(id: string, action: string): boolean {
    if (busy.includes(`${id}:${action}`))
      return true
    const queued = queuedType(id)
    return queued !== null && QUEUED_ACTIONS[queued] === action
  }

  /** 队列里已有该插件的进程时整行禁点：再点只会把它作为新组塞进同一个队列。 */
  function rowBusy(id: string): boolean {
    return queuedType(id) !== null || busy.some(item => item.startsWith(`${id}:`))
  }

  function markBusy(id: string, action: string): void {
    setBusy(current => [...current, `${id}:${action}`])
  }

  function clearBusy(id: string, action: string): void {
    setBusy(current => current.filter(item => item !== `${id}:${action}`))
  }

  async function runAction(id: string, action: 'update' | 'remove' | 'disable' | 'enable', run: () => Promise<unknown>) {
    if (rowBusy(id))
      return
    markBusy(id, action)
    try {
      await run()
    }
    catch (e) {
      silence(e, 'plugin action: error already reported by the manager')
    }
    finally {
      clearBusy(id, action)
    }
  }

  async function onUpgrade(id: string, latest: string | null) {
    // 面板此刻显示着目标版本，把它一起交给管理器：宿主据此核验「装的到底是不是这个版本」，
    // 并在来源被钉死时用显式安装兜底（见 `update_dsh_plugins`）。
    const ref = latest === null ? id : { spec: id, version: latest }
    await runAction(id, 'update', () => manager.upgrade(ref))
  }

  async function onUpgradeAll() {
    if (upgradingAll || upgradable.length === 0)
      return
    toggleUpgradingAll(true)
    const targets = upgradable
    for (const plugin of targets)
      markBusy(plugin.id, 'update')
    try {
      await manager.upgrade(targets.map(plugin => (
        plugin.latest === null ? plugin.id : { spec: plugin.id, version: plugin.latest }
      )))
    }
    catch (e) {
      silence(e, 'plugin upgrade all: error already reported by the manager')
    }
    finally {
      for (const plugin of targets)
        clearBusy(plugin.id, 'update')
      toggleUpgradingAll(false)
    }
  }

  async function onRemove(id: string, name: string) {
    if (rowBusy(id))
      return
    try {
      await openDialog({
        status: 'danger',
        title: t('plugins.remove_confirm_title'),
        description: (
          <p>
            {t('plugins.remove_confirm_desc', { name })}
          </p>
        ),
        confirmText: t('plugins.uninstall'),
      })
    }
    catch (e) {
      silence(e, 'plugin remove: dialog cancelled')
      return
    }
    await runAction(id, 'remove', () => manager.uninstall(id))
  }

  /**
   * 新增安装入口：`manager.search` 只把解析到的版本与兼容性标记显示出来（只读，不改 Profile），
   * 安装本身一律交给 `manager.install`；不兼容由宿主拒绝后在管理器里弹授权气泡，面板不提前拦。
   */
  async function onInstall() {
    const refs = splitRefs(installRef, pickedSpec)
    if (refs.length === 0 || installing)
      return
    setInstalling(true)
    try {
      const results = await manager.search(refs)
      setSearchResults(results)
      setInstallRef('')
      setPickedSpec(null)
      await manager.install(refs)
    }
    catch (e) {
      silence(e, 'plugin install: error already reported by the manager')
    }
    finally {
      setInstalling(false)
    }
  }

  async function onDisable(id: string) {
    if (rowBusy(id))
      return
    const plugin = plugins.find(p => p.id === id)
    if (plugin?.internal) {
      try {
        await openDialog({
          status: 'warning',
          title: t('plugins.disable_builtin_confirm_title'),
          description: <p>{t('plugins.disable_builtin_confirm_desc', { name: plugin.name })}</p>,
          confirmText: t('plugins.disable'),
        })
      }
      catch (e) {
        silence(e, 'plugin disable: dialog cancelled')
        return
      }
    }
    await runAction(id, 'disable', () => manager.disable(id))
  }

  async function onEnable(id: string) {
    if (rowBusy(id))
      return
    await runAction(id, 'enable', () => manager.enable(id))
  }

  async function openPluginHome(plugin: Plugin) {
    const url = validExternalUrl(plugin.repoUrl) ?? npmPackageUrl(plugin.id)
    if (url !== null) {
      try {
        await invoke('open_external_url', { url })
        return
      }
      catch (e) {
        silence(e, 'plugin title: external link failed, falling back to local dir')
      }
    }
    const path = plugin.path.trim()
    if (path !== '') {
      try {
        await invoke('open_dir', { path })
        return
      }
      catch (e) {
        silence(e, 'plugin title: opening local plugin dir failed')
      }
    }
    toast(t('messages.open_link_failed'), { variant: 'danger' })
  }

  /** 插件行：可管理插件列表与「内置插件」折叠分组共用同一行结构 */
  function renderPluginRow(plugin: Plugin) {
    return (
      <Item
        key={plugin.id}
        left={(
          <div className="min-w-0">
            <div className="flex min-w-0 items-center gap-1">
              <If cond={plugin.error != null}>
                <Tooltip delay={0}>
                  <Button
                    isIconOnly
                    size="sm"
                    variant="ghost"
                    className="size-6 shrink-0 text-danger"
                    aria-label={t('plugins.abnormal_tooltip')}
                  >
                    <CircleExclamation />
                  </Button>
                  <Tooltip.Content className="max-w-[320px]">
                    <div className="space-y-1">
                      <p className="text-xs font-medium">
                        {t('plugins.abnormal_desc', { name: plugin.name })}
                      </p>
                      <p className="whitespace-pre-wrap break-all font-mono text-[11px] opacity-80">
                        {plugin.error?.message}
                      </p>
                    </div>
                  </Tooltip.Content>
                </Tooltip>
              </If>
              <button
                type="button"
                data-testid={`plugin-title-${plugin.id}`}
                className="min-w-0 cursor-pointer truncate border-0 bg-transparent p-0 text-left text-sm font-medium leading-5 text-ink hover:underline"
                onClick={(event) => {
                  event.stopPropagation()
                  void openPluginHome(plugin)
                }}
              >
                {plugin.name}
              </button>
              <If cond={plugin.version !== ''}>
                <code className="shrink-0 rounded bg-default px-1.5 py-0.5 font-mono text-[10px] leading-none text-muted">
                  {plugin.version}
                </code>
              </If>
              <If cond={!plugin.internal && plugin.recommended}>
                <Chip size="sm" variant="soft" color="success" className="shrink-0 font-medium leading-none">
                  {t('plugins.preset')}
                </Chip>
              </If>
              {/* 禁用态：patch 覆盖或 bundle 包被官方包级开关移出 bundles（issue #399） */}
              <If cond={plugin.disabled}>
                <Chip size="sm" variant="soft" color="default" className="leading-none">
                  {t('plugins.disabled_badge')}
                </Chip>
              </If>
              <If cond={plugin.internal}>
                <code className="shrink-0 rounded bg-default px-1.5 py-0.5 font-mono text-[10px] leading-none text-muted">
                  {t('plugins.builtin')}
                </code>
              </If>
            </div>
            <If cond={plugin.description !== ''}>
              <TextEllipsis lineClamp={2} className="text-xs text-muted">
                {plugin.description}
              </TextEllipsis>
            </If>
          </div>
        )}
        right={(
          <>
            {/* 升级入口仅在确有更新（updateAvailable）或插件异常（error，修复入口）时显示 */}
            <If cond={plugin.updateAvailable || plugin.error != null}>
              <Chip
                className={actionChip({ busy: rowBusy(plugin.id) })}
                variant="primary"
                color="accent"
                size="sm"
                onClick={() => onUpgrade(plugin.id, plugin.latest)}
              >
                <span className="flex items-center gap-1">
                  <If cond={busyWith(plugin.id, 'update')} then={<Spinner size="sm" color="current" />} />
                  {t('plugins.upgrade')}
                  <If cond={plugin.latest != null && plugin.error == null}>
                    <span className="font-mono text-[10px] opacity-80 max-w-[80px] truncate">
                      {plugin.latest && plugin.latest.length >= 40 ? `${plugin.latest.slice(0, 8)}…` : plugin.latest}
                    </span>
                  </If>
                </span>
              </Chip>
            </If>
            <If cond={plugin.disabled}>
              <Chip
                className={actionChip({ busy: rowBusy(plugin.id) })}
                variant="primary"
                color="accent"
                size="sm"
                onClick={() => onEnable(plugin.id)}
              >
                <span className="flex items-center gap-1">
                  <If cond={busyWith(plugin.id, 'enable')} then={<Spinner size="sm" color="current" />} />
                  {t('plugins.enable')}
                </span>
              </Chip>
            </If>
            <If cond={!plugin.disabled}>
              <Chip
                className={actionChip({ busy: rowBusy(plugin.id) })}
                size="sm"
                onClick={() => onDisable(plugin.id)}
              >
                <span className="flex items-center gap-1">
                  <If cond={busyWith(plugin.id, 'disable')} then={<Spinner size="sm" color="current" />} />
                  {t('plugins.disable')}
                </span>
              </Chip>
            </If>
            <If cond={!plugin.internal}>
              <Chip
                className={actionChip({ busy: rowBusy(plugin.id) })}
                variant="primary"
                color="danger"
                size="sm"
                onClick={() => onRemove(plugin.id, plugin.name)}
              >
                <span className="flex items-center gap-1">
                  <If cond={busyWith(plugin.id, 'remove')} then={<Spinner size="sm" color="current" />} />
                  {t('plugins.uninstall')}
                </span>
              </Chip>
            </If>
          </>
        )}
      />
    )
  }

  return (
    <div>
      <Panel.Header
        className="pb-3"
        title={t('plugins.title')}
        testId="dsh-config-panel-title"
        action={(
          <div className="flex shrink-0 items-center gap-3">
            <Switch
              size="sm"
              isSelected={advanced}
              onChange={() => toggleAdvanced()}
              aria-label={t('plugins.advanced_options')}
            >
              <Switch.Content className="gap-2">
                <Switch.Control>
                  <Switch.Thumb />
                </Switch.Control>
                <span className="text-xs font-medium text-muted">{t('plugins.advanced_options')}</span>
              </Switch.Content>
            </Switch>
            <If cond={upgradable.length}>
              <Tooltip delay={0}>
                <Button
                  size="sm"
                  variant="tertiary"
                  onPress={() => void onUpgradeAll()}
                  isDisabled={upgradingAll}
                >

                  <If cond={upgradingAll} then={<Spinner size="sm" color="current" />} else={<Rocket className="size-3.5" />} />
                  {t('plugins.upgrade_all')}
                </Button>
                <Tooltip.Content>
                  <p>
                    <If
                      cond={upgradable.length > 0}
                      then={t('plugins.upgrade_all_hint', { count: upgradable.length })}
                      else={t('plugins.upgrade_all_empty')}
                    />
                  </p>
                </Tooltip.Content>
              </Tooltip>
            </If>
            <Tooltip delay={0}>
              <Button
                size="sm"
                variant="primary"
                onPress={store.preinstall.open}
                isDisabled={store.preinstall.installing}
              >
                {t('preinstall.open_preset')}
              </Button>
              <Tooltip.Content>
                <p>{t('preinstall.settings_hint')}</p>
              </Tooltip.Content>
            </Tooltip>

          </div>
        )}
        description={t('plugins.panel_tooltip')}
      />

      <Panel.Loadable loading={manager.loading} error={manager.error}>
        <div className="flex flex-col gap-4">
          {/* 安装入口：接受 npm spec（可逗号/空白分隔多个），搜索结果只作展示，安装统一入队 */}
          <div className="flex flex-col gap-2">
            <div className="flex items-center gap-2">
              <Input
                variant="secondary"
                className="h-8 flex-1 font-mono text-xs"
                placeholder={t('plugins.install_placeholder')}
                aria-label={t('plugins.install_placeholder')}
                value={installRef}
                onChange={e => setInstallRef(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter')
                    void onInstall()
                }}
              />
              <Button
                size="sm"
                variant="tertiary"
                className="h-8 shrink-0"
                isDisabled={installRef.trim() === ''}
                onPress={() => void onInstall()}
              >
                <span className="flex items-center gap-1">
                  <If cond={installing} then={<Spinner size="sm" color="current" />} />
                  {t('plugins.install')}
                </span>
              </Button>
              <Tooltip delay={0}>
                <Button
                  isIconOnly
                  size="sm"
                  variant="tertiary"
                  className="size-8 shrink-0"
                  isDisabled={installing}
                  aria-label={t('plugins.local_dir')}
                  onPress={() => void onPickLocalDir()}
                >
                  <FolderOpen />
                </Button>
                <Tooltip.Content className="max-w-[320px]">
                  <p>{t('plugins.local_dir')}</p>
                </Tooltip.Content>
              </Tooltip>
            </div>
            <If cond={searchResults != null}>
              <div className="flex flex-col gap-1 px-1">
                {(searchResults ?? []).map((result) => {
                  const requirementText = Object.entries(result.requirements ?? {})
                    .map(([name, range]) => `${name} ${range}`)
                    .join(', ')
                  return (
                    <div key={result.spec} className="flex flex-col gap-0.5 text-[11px] text-muted">
                      <div className="flex items-center gap-2">
                        <span className="min-w-0 truncate font-mono">{result.spec}</span>
                        <If cond={result.version != null}>
                          <code className="shrink-0 rounded bg-default px-1.5 py-0.5 font-mono text-[10px]">
                            {result.version}
                          </code>
                        </If>
                        <If cond={result.compatible === false}>
                          <Chip size="sm" variant="soft" color="danger" className="shrink-0">
                            {t('plugins.search_incompatible_badge')}
                          </Chip>
                        </If>
                        <If cond={result.problem != null}>
                          <span className="shrink-0 text-danger">
                            {t(searchProblemKeys[result.problem ?? 'unknown'])}
                          </span>
                        </If>
                      </div>
                      <If cond={result.compatible === false && result.runtimeVersion != null}>
                        <span className="text-danger" data-testid="dsh-plugin-incompatible-detail">
                          <If cond={requirementText !== ''}>
                            {t('plugins.search_incompatible_detail', {
                              version: result.runtimeVersion,
                              requirements: requirementText,
                            })}
                          </If>
                          <If cond={requirementText === ''}>
                            {t('plugins.search_incompatible_runtime', {
                              version: result.runtimeVersion,
                            })}
                          </If>
                        </span>
                      </If>
                    </div>
                  )
                })}
              </div>
            </If>
          </div>

          <If cond={advanced}>
            <div className="flex flex-col gap-1 px-1">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-ink">{t('plugins.hmr')}</span>
                <Switch
                  size="sm"
                  isSelected={hmr.data?.enabled ?? false}
                  isDisabled={hmr.isFetching || setHmr.isPending}
                  onChange={enabled => setHmr.mutate(enabled)}
                  aria-label={t('plugins.hmr')}
                >
                  <Switch.Content>
                    <Switch.Control>
                      <Switch.Thumb />
                    </Switch.Control>
                  </Switch.Content>
                </Switch>
              </div>
              <Description className="text-[10px] text-muted/70">{t('plugins.hmr_hint')}</Description>
              <If cond={hmr.data != null && !hmr.data.watching}>
                <Description className="text-[10px] text-warning">{t('plugins.hmr_idle')}</Description>
              </If>
            </div>
            <div className="flex items-start justify-between gap-3 px-1 pt-3">
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="text-xs font-medium text-ink">{t('plugins.registry')}</span>
                <Description className="text-[10px] text-muted/70">{t('plugins.registry_hint')}</Description>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <Input
                  variant="secondary"
                  className="h-8 w-56 font-mono text-xs"
                  placeholder={t('plugins.registry_placeholder')}
                  aria-label={t('plugins.registry')}
                  value={registry}
                  onChange={e => setRegistryInput(e.target.value)}
                  data-testid="dsh-plugin-registry"
                />
                <Button
                  size="sm"
                  variant="primary"
                  className="h-8 shrink-0"
                  isDisabled={saveRegistry.isPending || registry.trim() === (savedRegistry ?? '')}
                  onPress={() => saveRegistry.mutate(registry)}
                  data-testid="dsh-plugin-registry-save"
                >
                  <span className="flex items-center gap-1">
                    <If cond={saveRegistry.isPending} then={<Spinner size="sm" color="current" />} />
                    {t('buttons.save')}
                  </span>
                </Button>
              </div>
            </div>
          </If>

          <If cond={managedPlugins.length > 0} else={<Empty>{t('plugins.empty')}</Empty>}>
            {managedPlugins.map(plugin => renderPluginRow(plugin))}
          </If>
          <If cond={internalPlugins.length > 0}>
            {/* 「内置插件」分组头：默认折叠，点标题展开/收起。内置插件由启动自愈维护，
                与可升级/可卸载的插件并列只会让用户误当作普通插件 */}
            <button
              type="button"
              className="flex items-center gap-1 px-1 pt-2 text-left text-xs font-medium text-muted"
              aria-expanded={showInternal}
              onClick={() => toggleShowInternal()}
            >
              <ChevronRight className={showInternal ? 'size-3.5 rotate-90' : 'size-3.5'} />
              {t('plugins.builtin_title', { count: internalPlugins.length })}
            </button>
            <If cond={showInternal}>
              {internalPlugins.map(plugin => renderPluginRow(plugin))}
            </If>
          </If>
        </div>
      </Panel.Loadable>

    </div>
  )
}
