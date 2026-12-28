import type { HeapLimitInfo, RuntimeInfo, ToolchainStatus, ToolchainToolInfo, ToolSource } from '@/types'
import { CircleInfo, Copy, TriangleExclamation } from '@gravity-ui/icons'
import { Button, Description, Input, InputGroup, ListBox, Select, Spinner, Switch, Tooltip } from '@heroui/react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { Info } from '@/components/info'
import { Panel } from '@/components/panel'
import { PathValue } from '@/components/path-value'
import { queryKeys } from '@/config/query-keys'
import { useListen } from '@/hooks/use-listen'
import { store } from '@/store'
import { HARNESS_HEAP_MAX_MB, HARNESS_HEAP_MIN_MB } from '@/store/modules/setting'
import { writeClipboardText } from '@/utils/clipboard'
import { isSocksProxy } from '@/utils/proxy'
import { toast } from '@/utils/toast'

export interface CliLinkStatus {
  enabled: boolean
  shim_exists: boolean
  path_registered: boolean
  user_dsh_preserved: boolean
  bin_dir: string
  shim_path: string
}

export interface ProxyTestResult {
  ok: boolean
  reason: 'invalid' | 'timeout' | 'connect' | 'request' | 'status' | null
  status: number | null
  latency_ms: number
}

const PROXY_TEST_MESSAGE: Record<string, string> = {
  timeout: 'network.test_timeout',
  connect: 'network.test_connect',
  status: 'network.test_status',
}

const TOOL_LABEL_KEY: Record<'node' | 'npm' | 'pnpm', string> = {
  node: 'ui.toolchain_node',
  npm: 'ui.toolchain_npm',
  pnpm: 'ui.toolchain_pnpm',
}

const TOOL_ORDER: Array<'node' | 'npm' | 'pnpm'> = ['node', 'npm', 'pnpm']

const TOOLCHAIN_MODES: Array<{ id: string, labelKey: string }> = [
  { id: 'auto', labelKey: 'ui.toolchain_mode_auto' },
  { id: 'dsh_only_bundled', labelKey: 'ui.toolchain_mode_dsh_only' },
  { id: 'always_bundled', labelKey: 'ui.toolchain_mode_always' },
]

const PACKAGE_MANAGERS: Array<{ id: string, labelKey: string }> = [
  { id: 'auto', labelKey: 'ui.package_manager_auto' },
  { id: 'npm', labelKey: 'ui.package_manager_npm' },
  { id: 'pnpm', labelKey: 'ui.package_manager_pnpm' },
]

const SOURCE_KEY: Record<ToolSource, string> = {
  override: 'ui.toolchain_source_override',
  user_env: 'ui.toolchain_source_user_env',
  user_selected: 'ui.toolchain_source_user_selected',
  bundled: 'ui.toolchain_source_bundled',
  missing: 'ui.toolchain_source_missing',
}

function toolCompatibleKey(info: ToolchainToolInfo | undefined): string {
  return info?.compatible ? 'ui.toolchain_compatible' : 'ui.toolchain_incompatible'
}

function toolSourceKey(info: ToolchainToolInfo | undefined): string {
  return SOURCE_KEY[info?.source ?? 'missing'] ?? 'ui.toolchain_source_missing'
}

/** 「环境」面板：版本环境信息，以及代理、内存上限与命令行集成 */
export function ConfigEnvironment() {
  const { t } = useTranslation()
  const queryClient = useQueryClient()
  const [proxyInput, setProxyInput] = useState<string>()
  const [heapInput, setHeapInput] = useState<string>()

  // 1. 数据查询 (Queries)
  const { data: info } = useQuery({
    queryKey: queryKeys.info,
    queryFn: () => invoke<RuntimeInfo>('get_runtime_info'),
  })

  const { data: heapLimit, refetch: refreshHeapLimit } = useQuery({
    queryKey: queryKeys.heapLimit,
    queryFn: () => invoke<HeapLimitInfo>('get_heap_limit_info').catch(() => null),
  })

  const { data: cliStatus, refetch: refreshCliStatus } = useQuery({
    queryKey: queryKeys.cliStatus,
    queryFn: () => invoke<CliLinkStatus>('get_cli_link_status'),
  })

  const { data: toolchain, refetch: refreshToolchain } = useQuery({
    queryKey: queryKeys.toolchainStatus,
    queryFn: () => invoke<ToolchainStatus>('get_toolchain_status', { scope: null }).catch(() => null),
  })

  // 设置变更（如端口避让后服务地址变化、内存上限改动）会让这些数据过期，重拉一次
  useListen('setting_updated', () => {
    void refreshHeapLimit()
    void refreshCliStatus()
    void refreshToolchain()
  })

  // 4. 派生数据提取与 Map 索引构造
  const { proxy_url: savedProxy, harness_max_heap_mb: savedHeapMb } = useStore(store.setting)
  const proxy = proxyInput ?? savedProxy
  // SOCKS 只有桌面端认：核心侧拒绝该协议并直连，设置页必须如实说明，不能让「代理测试通过」误导
  const proxyIsSocks = isSocksProxy(proxy)
  const heapValue = heapInput ?? String(savedHeapMb ?? '')
  /** 空输入代表自动值（null），其余按数字解析，非法值交给保存前的整数校验拦下 */
  const parsedHeap = heapValue.trim() === '' ? null : Number(heapValue)
  /** 运行时实测上限；探测失败时退回设置允许的绝对上限，保持原有范围 */
  const runtimeMaxMb = heapLimit?.runtime_max_mb ?? HARNESS_HEAP_MAX_MB
  const takeoverTools = TOOL_ORDER.map(tool => ({
    tool,
    info: toolchain?.[tool],
    labelKey: TOOL_LABEL_KEY[tool],
  }))

  // 5. 使用 useMutation 封装各提交流程
  const { mutate: onCopyEnvironment, isPending: copyingEnvironment } = useMutation({
    mutationFn: async () => {
      if (!info)
        return
      await writeClipboardText([
        `${t('ui.current_version')}: ${info.app_version}`,
        `${t('ui.dsh_version')}: ${info.dsh_version ?? '-'}`,
        `${t('ui.node_version')}: ${info.node_version ? `v${info.node_version}` : '-'}`,
        `${t('ui.platform')}: ${info.platform} / ${info.arch}`,
      ].join('\n'), t('messages.environment_copied'))
    },
    onError: (err: unknown) => {
      console.error('[ConfigEnvironment] copy environment info failed:', err)
    },
  })

  const { mutate: onSaveProxy, isPending: savingProxy } = useMutation({
    mutationFn: async (value: string) => {
      const proxyUrl = value.trim()
      if (proxyUrl) {
        let url: URL
        try {
          url = new URL(proxyUrl)
        }
        catch {
          throw new Error('PROXY_INVALID')
        }
        if (!proxyUrl.includes('://') || /\s/.test(proxyUrl)
          || !['http:', 'https:', 'socks5:', 'socks5h:'].includes(url.protocol)
          || !url.hostname || url.port === '0' || !['', '/'].includes(url.pathname)
          || url.search || url.hash) {
          throw new Error('PROXY_INVALID')
        }
      }
      await store.setting.update({ proxyUrl })
      return proxyUrl
    },
    onSuccess: (submitted) => {
      // 保存期间用户可能又改了输入：只在输入仍等于本次提交值时才收拢编辑态，
      // 否则会把在途的新输入抹掉。
      setProxyInput(current => (current !== undefined && current.trim() !== submitted ? current : undefined))
      toast(t('network.saved'))
    },
    onError: (error: unknown) => {
      toast(t(String(error).includes('PROXY_INVALID') ? 'network.invalid' : 'network.save_failed'), { variant: 'danger' })
    },
  })

  const { mutate: runProxyTest, isPending: testingProxy } = useMutation({
    mutationFn: (tested: { socks: boolean }) =>
      invoke<ProxyTestResult>('test_proxy').then(result => ({ result, socks: tested.socks })),
    onSuccess: ({ result, socks }) => {
      if (result.ok) {
        toast(t('network.test_ok', { ms: result.latency_ms }), {
          variant: 'success',
          ...(socks ? { description: t('network.test_scope') } : {}),
        })
        return
      }
      const key = PROXY_TEST_MESSAGE[result.reason ?? ''] ?? 'network.test_failed'
      toast(t(key, { status: result.status ?? '' }), { variant: 'danger' })
    },
    onError: () => {
      toast(t('network.test_failed'), { variant: 'danger' })
    },
  })

  const { mutate: onSaveHeap } = useMutation({
    mutationFn: async (mb: number | null) => {
      // 首次探测未返回时 runtimeMaxMb 只是绝对上限回退值，此时落库可能存进运行时给不了的数
      if (heapLimit === undefined) {
        throw new Error('HEAP_PROBE_PENDING')
      }
      // 空输入 = 交回自动值；Rust 侧把 0 归一化为 None（物理内存一半，见 workflow/heap.rs）
      if (mb !== null && (!Number.isInteger(mb) || mb < HARNESS_HEAP_MIN_MB || mb > runtimeMaxMb)) {
        throw new Error('HEAP_INVALID')
      }
      await store.setting.update({ harnessMaxHeapMb: mb ?? 0 })
      void refreshHeapLimit()
      const key = toast(t('messages.heap_changed'), {
        variant: 'accent',
        description: t('messages.heap_restart_hint'),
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
    onError: (err: unknown) => {
      console.error('[ConfigEnvironment] save heap limit failed:', err)
      if (String(err).includes('HEAP_INVALID')) {
        toast(t('messages.heap_invalid', { max: runtimeMaxMb }), { variant: 'danger' })
      }
      else {
        toast(t('messages.heap_save_failed'), { variant: 'danger' })
      }
    },
  })

  const { mutate: onToggleCliLink } = useMutation({
    mutationFn: async (enabled: boolean) => {
      // 命令会先建/删 shim 与 PATH 再落盘，前端只改 store 不会产生这些副作用
      await store.setting.update({ cliLinkEnabled: enabled })
      await refreshCliStatus()
    },
    onError: (err: unknown) => {
      console.error('[ConfigEnvironment] toggle cli link failed:', err)
      toast(t('messages.cli_link_failed'), { variant: 'danger' })
    },
  })

  const { mutate: onToggleToolTakeover, isPending: togglingTool } = useMutation({
    mutationFn: (payload: { tool: 'node' | 'npm' | 'pnpm', enabled: boolean }) =>
      invoke<ToolchainStatus>('set_tool_takeover', payload),
    onSuccess: (status) => {
      queryClient.setQueryData(queryKeys.toolchainStatus, status)
    },
    onError: (err: unknown) => {
      console.error('[ConfigEnvironment] toggle tool takeover failed:', err)
      toast(t('messages.toolchain_update_failed'), { variant: 'danger' })
    },
  })

  const { mutate: onSetToolchainMode, isPending: settingMode } = useMutation({
    mutationFn: (mode: string) => invoke<ToolchainStatus>('set_toolchain_mode', { mode }),
    onSuccess: (status) => {
      queryClient.setQueryData(queryKeys.toolchainStatus, status)
      toast(t('messages.toolchain_mode_saved'))
    },
    onError: (err: unknown) => {
      console.error('[ConfigEnvironment] set toolchain mode failed:', err)
      toast(t('messages.toolchain_update_failed'), { variant: 'danger' })
    },
  })

  const { mutate: onSetPackageManager, isPending: settingPackageManager } = useMutation({
    mutationFn: (packageManager: string) => invoke<ToolchainStatus>('set_package_manager', { packageManager }),
    onSuccess: (status) => {
      queryClient.setQueryData(queryKeys.toolchainStatus, status)
      toast(t('messages.package_manager_saved'))
    },
    onError: (err: unknown) => {
      console.error('[ConfigEnvironment] set package manager failed:', err)
      toast(t('messages.package_manager_update_failed'), { variant: 'danger' })
    },
  })

  return (
    <div className="space-y-3">
      <Panel.Header
        title={t('config.environment')}
        testId="dsh-config-panel-title"
        action={(
          <Button
            size="sm"
            variant="tertiary"
            isDisabled={!info || copyingEnvironment}
            onPress={() => onCopyEnvironment()}
            data-testid="dsh-config-copy-environment"
          >
            <If cond={copyingEnvironment} then={<Spinner size="sm" color="current" />} else={<Copy className="size-3.5" />} />
            {t('buttons.copy_environment')}
          </Button>
        )}
      />
      <div>
        <div className="space-y-0.5 px-1 pb-3" data-testid="dsh-config-environment">
          <Info term={t('ui.current_version')} className="py-0.5 text-[13px] leading-5">{info?.app_version ?? '-'}</Info>
          <Info term={t('ui.dsh_version')} className="py-0.5 text-[13px] leading-5">{info?.dsh_version ?? '-'}</Info>
          <Info term={t('ui.node_version')} className="py-0.5 text-[13px] leading-5">{info?.node_version ? `v${info.node_version}` : '-'}</Info>
          <Info term={t('ui.platform')} className="py-0.5 text-[13px] leading-5">
            {info ? `${info.platform} / ${info.arch}` : '-'}
          </Info>
        </div>
        <div className="border-t border-line/60" data-testid="dsh-config-environment-divider" />
        <div className="divide-y divide-line/50 px-1">
          <div className="py-3">
            <div className="flex items-center justify-between gap-4">
              <span className="flex shrink-0 items-center gap-1 text-[13px] font-medium leading-5 text-ink">
                {t('network.proxy_url')}
                <Tooltip delay={0}>
                  <Button isIconOnly size="sm" variant="ghost" className="inline-flex size-5 min-h-0! min-w-0! shrink-0 translate-y-px items-center justify-center p-0! text-muted" aria-label={t('network.description')}>
                    <CircleInfo className="block size-3.5" />
                  </Button>
                  <Tooltip.Content className="max-w-[320px]">{`${t('network.description')} ${t('network.formats')}`}</Tooltip.Content>
                </Tooltip>
              </span>
              <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5">
                <Input
                  type="text"
                  autoComplete="off"
                  spellCheck={false}
                  variant="secondary"
                  value={proxy}
                  placeholder="http://127.0.0.1:7897"
                  onChange={e => setProxyInput(e.target.value)}
                  className="h-8 min-w-0 max-w-[320px] flex-1 font-mono text-xs"
                  aria-label={t('network.proxy_url')}
                  data-testid="dsh-proxy-url"
                />
                <Tooltip delay={0}>
                  <Button
                    size="sm"
                    variant="secondary"
                    className="h-8 shrink-0"
                    onPress={() => {
                      // 测试只针对已保存的配置：输入框里有未保存的修改时先保存，避免测到旧值。
                      // SOCKS 的判定跟着本次被测的那份地址走，不能跟当前输入走：请求回来之前
                      // 用户可能又改了输入框，那时说明就会与本次测试对不上。
                      const socks = isSocksProxy(proxy)
                      if (proxy === savedProxy) {
                        runProxyTest({ socks })
                        return
                      }
                      onSaveProxy(proxy, { onSuccess: () => runProxyTest({ socks }) })
                    }}
                    isDisabled={testingProxy || savingProxy || proxy.trim() === ''}
                    data-testid="dsh-proxy-test"
                  >
                    <If cond={testingProxy} then={<Spinner size="sm" color="current" />} else={t('network.test')} />
                  </Button>
                  <Tooltip.Content className="max-w-[320px]">{t('network.test_hint')}</Tooltip.Content>
                </Tooltip>
                <Button
                  size="sm"
                  variant="primary"
                  className="h-8 shrink-0"
                  onPress={() => onSaveProxy(proxy)}
                  isDisabled={proxy === savedProxy}
                  data-testid="dsh-proxy-save"
                >
                  {t('buttons.save')}
                </Button>
              </div>
            </div>
            <If cond={proxyIsSocks}>
              <div
                className="mt-2 flex items-start gap-2 rounded-lg border border-warning/35 bg-warning/10 px-3 py-2"
                data-testid="dsh-proxy-socks-warning"
              >
                <TriangleExclamation className="mt-0.5 size-3.5 shrink-0 text-warning" />
                <span className="text-xs leading-5 text-warning">{t('network.socks_warning')}</span>
              </div>
            </If>
          </div>
          <div className="flex items-center justify-between gap-4 py-3">
            <div className="flex min-w-0 flex-col gap-0.5">
              <span className="text-[13px] font-medium leading-5 text-ink">{t('ui.heap_limit')}</span>
              <If cond={heapLimit?.runtime_max_mb != null}>
                <div data-testid="dsh-config-heap-runtime">
                  <Description className="text-xs leading-4 text-muted">
                    <If
                      cond={heapLimit?.clamped === true}
                      then={t('ui.heap_limit_clamped', { max: runtimeMaxMb, effective: heapLimit?.effective_mb })}
                      else={t('ui.heap_limit_runtime', { max: runtimeMaxMb })}
                    />
                  </Description>
                </div>
              </If>
            </div>
            <div className="flex shrink-0 items-center gap-1.5">
              <InputGroup variant="secondary" className="h-8 min-h-8! w-28">
                <InputGroup.Input
                  type="number"
                  value={heapValue}
                  min={HARNESS_HEAP_MIN_MB}
                  max={runtimeMaxMb}
                  placeholder={t('ui.heap_limit_auto')}
                  onChange={e => setHeapInput(e.target.value)}
                  className="min-w-0 py-0 text-right tabular-nums [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none"
                  aria-label={t('ui.heap_limit')}
                  data-testid="dsh-config-heap-input"
                />
                <InputGroup.Suffix className="px-1.5" data-testid="dsh-config-heap-unit">MB</InputGroup.Suffix>
              </InputGroup>
              <Button
                size="sm"
                variant="primary"
                className="h-8 shrink-0"
                onPress={() => onSaveHeap(parsedHeap)}
                isDisabled={heapLimit === undefined}
                data-testid="dsh-config-heap-save"
              >
                {t('buttons.save')}
              </Button>
            </div>
          </div>
          <div className="flex items-center justify-between gap-4 py-3">
            <div className="flex min-w-0 flex-1 flex-col gap-0.5">
              <span className="flex items-center gap-1 text-[13px] font-medium leading-5 text-ink">
                {t('ui.cli_link_enabled')}
                <Tooltip delay={0}>
                  <Button isIconOnly size="sm" variant="ghost" className="inline-flex size-5 min-h-0! min-w-0! shrink-0 translate-y-px items-center justify-center p-0! text-muted" aria-label={t('ui.cli_link_hint')}>
                    <CircleInfo className="block size-3.5" />
                  </Button>
                  <Tooltip.Content>{t('ui.cli_link_hint')}</Tooltip.Content>
                </Tooltip>
              </span>
              <If cond={cliStatus != null}>
                <If
                  cond={!cliStatus?.user_dsh_preserved}
                  else={<Description className="text-xs leading-4 text-muted">{t('ui.cli_link_user_dsh_preserved')}</Description>}
                >
                  <PathValue
                    path={cliStatus?.bin_dir ?? ''}
                    size="sm"
                    className="text-muted"
                    data-testid="dsh-cli-bin-path"
                  />
                </If>
              </If>
            </div>
            <Switch
              className="shrink-0"
              isSelected={cliStatus?.enabled ?? false}
              onChange={onToggleCliLink}
              aria-label={t('ui.cli_link_enabled')}
            >
              <Switch.Content>
                <Switch.Control>
                  <Switch.Thumb />
                </Switch.Control>
              </Switch.Content>
            </Switch>
          </div>
          <div className="divide-y divide-line/50" data-testid="dsh-tool-takeover-list">
            {takeoverTools.map(({ tool, info, labelKey }) => {
              const systemTakeover = info?.user_detected === true
              return (
                <div key={tool} className="flex items-center justify-between gap-4 py-3" data-testid={`dsh-tool-takeover-${tool}`}>
                  <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <span className="flex min-w-0 items-center gap-1.5 text-[13px] font-medium leading-5 text-ink">
                      {t(labelKey)}
                      <If cond={systemTakeover}>
                        <span className="text-xs font-normal text-muted" data-testid={`dsh-tool-takeover-${tool}-system`}>{t('ui.toolchain_system_takeover')}</span>
                      </If>
                      <If cond={info?.version != null}>
                        <span className="font-mono text-xs font-normal text-muted">{`v${info?.version ?? ''}`}</span>
                      </If>
                    </span>
                    <Description
                      className="flex min-w-0 items-center gap-1.5 text-xs leading-4 text-muted"
                      title={info?.path ?? undefined}
                      data-testid={`dsh-tool-takeover-${tool}-detail`}
                    >
                      <If
                        cond={info != null}
                        else={<span data-testid={`dsh-tool-takeover-${tool}-missing`}>{t('ui.toolchain_unavailable')}</span>}
                      >
                        <If
                          cond={Boolean(info?.path)}
                          else={(
                            <span
                              data-testid={`dsh-tool-takeover-${tool}-path`}
                              className="min-w-0 truncate font-mono text-xs leading-4 text-muted"
                            >
                              {t('ui.toolchain_missing')}
                            </span>
                          )}
                        >
                          <PathValue
                            path={info?.path ?? ''}
                            size="sm"
                            data-testid={`dsh-tool-takeover-${tool}-path`}
                            className="min-w-0 text-muted"
                          />
                        </If>
                        <span aria-hidden="true" className="shrink-0 text-muted/50">·</span>
                        <span className="shrink-0" data-testid={`dsh-tool-takeover-${tool}-source`}>{t(toolSourceKey(info))}</span>
                        <span aria-hidden="true" className="shrink-0 text-muted/50">·</span>
                        <span className={`shrink-0 ${info?.compatible ? '' : 'text-danger'}`} data-testid={`dsh-tool-takeover-${tool}-compat`}>{t(toolCompatibleKey(info))}</span>
                      </If>
                    </Description>
                  </div>
                  <Switch
                    className="shrink-0"
                    isSelected={systemTakeover ? false : (info?.takeover_enabled ?? false)}
                    isDisabled={systemTakeover || togglingTool}
                    onChange={enabled => onToggleToolTakeover({ tool, enabled })}
                    aria-label={t(labelKey)}
                    data-testid={`dsh-tool-takeover-${tool}-switch`}
                  >
                    <Switch.Content>
                      <Switch.Control>
                        <Switch.Thumb />
                      </Switch.Control>
                    </Switch.Content>
                  </Switch>
                </div>
              )
            })}
          </div>
          <div className="flex items-center justify-between gap-4 py-3">
            <span className="text-[13px] font-medium leading-5 text-ink">{t('ui.toolchain_mode')}</span>
            <Select
              variant="secondary"
              aria-label={t('ui.toolchain_mode')}
              selectedKey={toolchain?.mode ?? 'auto'}
              onSelectionChange={(key) => {
                if (typeof key === 'string' && key !== toolchain?.mode) {
                  onSetToolchainMode(key)
                }
              }}
              isDisabled={settingMode || toolchain == null}
              className="w-[240px]"
            >
              <Select.Trigger data-testid="dsh-toolchain-mode" className="min-h-8! h-8 py-0 items-center">
                <Select.Value />
                <Select.Indicator />
              </Select.Trigger>
              <Select.Popover>
                <ListBox>
                  {TOOLCHAIN_MODES.map(mode => (
                    <ListBox.Item
                      key={mode.id}
                      id={mode.id}
                      textValue={t(mode.labelKey)}
                      className="min-h-8!"
                      data-testid={`dsh-toolchain-mode-${mode.id}`}
                    >
                      {t(mode.labelKey)}
                    </ListBox.Item>
                  ))}
                </ListBox>
              </Select.Popover>
            </Select>
          </div>
          <div className="flex items-center justify-between gap-4 py-3">
            <div className="flex min-w-0 flex-1 flex-col gap-0.5">
              <span className="text-[13px] font-medium leading-5 text-ink">{t('ui.package_manager')}</span>
              <Description className="text-xs leading-4 text-muted" data-testid="dsh-package-manager-hint">{t('ui.package_manager_hint')}</Description>
            </div>
            <Select
              variant="secondary"
              aria-label={t('ui.package_manager')}
              selectedKey={toolchain?.package_manager ?? 'auto'}
              onSelectionChange={(key) => {
                if (typeof key === 'string' && key !== toolchain?.package_manager) {
                  onSetPackageManager(key)
                }
              }}
              isDisabled={settingPackageManager || toolchain == null}
              className="w-[220px] shrink-0"
            >
              <Select.Trigger data-testid="dsh-package-manager" className="min-h-8! h-8 py-0 items-center">
                <Select.Value />
                <Select.Indicator />
              </Select.Trigger>
              <Select.Popover>
                <ListBox>
                  {PACKAGE_MANAGERS.map(manager => (
                    <ListBox.Item
                      key={manager.id}
                      id={manager.id}
                      textValue={t(manager.labelKey)}
                      className="min-h-8!"
                      data-testid={`dsh-package-manager-${manager.id}`}
                    >
                      {t(manager.labelKey)}
                    </ListBox.Item>
                  ))}
                </ListBox>
              </Select.Popover>
            </Select>
          </div>
        </div>
      </div>
    </div>
  )
}
