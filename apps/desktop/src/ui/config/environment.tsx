import type { HeapLimitInfo, RuntimeInfo } from '@/types'
import { CircleInfo, Copy, TriangleExclamation } from '@gravity-ui/icons'
import { Button, Description, Input, InputGroup, Spinner, Switch, Tooltip } from '@heroui/react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { Info } from '@/components/info'
import { Panel } from '@/components/panel'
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

/** 「环境」面板：版本环境信息，以及代理、内存上限与命令行集成 */
export function ConfigEnvironment() {
  const { t } = useTranslation()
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

  // 设置变更（如端口避让后服务地址变化、内存上限改动）会让这两份数据过期，重拉一次
  useListen('setting_updated', () => {
    void refreshHeapLimit()
    void refreshCliStatus()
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
      <div className="space-y-1" data-testid="dsh-config-environment">
        <Info term={t('ui.current_version')}>{info?.app_version ?? '-'}</Info>
        <Info term={t('ui.dsh_version')}>{info?.dsh_version ?? '-'}</Info>
        <Info term={t('ui.node_version')}>{info?.node_version ? `v${info.node_version}` : '-'}</Info>
        <Info term={t('ui.platform')}>
          {info ? `${info.platform} / ${info.arch}` : '-'}
        </Info>
      </div>
      <div className="border-t border-line/60" data-testid="dsh-config-environment-divider" />
      <div className="space-y-1.5">
        <div>
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1 text-xs font-medium text-ink">
              {t('ui.cli_link_enabled')}
              <Tooltip delay={0}>
                <Button isIconOnly size="sm" variant="ghost" className="size-5 text-muted" aria-label={t('ui.cli_link_hint')}>
                  <CircleInfo className="size-3.5" />
                </Button>
                <Tooltip.Content>{t('ui.cli_link_hint')}</Tooltip.Content>
              </Tooltip>
            </span>
            <Switch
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
          <If cond={cliStatus != null}>
            <div className="flex flex-col">
              <If
                cond={!cliStatus?.user_dsh_preserved}
                else={<Description className="text-[10px] text-muted/70">{t('ui.cli_link_user_dsh_preserved')}</Description>}
              >
                <Description className="text-[10px] text-muted/70">{cliStatus?.bin_dir}</Description>
              </If>
            </div>
          </If>
        </div>
        <div className="border-t border-line/60" />
        <div className="flex items-center justify-between gap-2">
          <span className="flex items-center gap-1 text-xs font-medium text-ink">
            {t('network.proxy_url')}
            <Tooltip delay={0}>
              <Button isIconOnly size="sm" variant="ghost" className="size-5 text-muted" aria-label={t('network.description')}>
                <CircleInfo className="size-3.5" />
              </Button>
              <Tooltip.Content className="max-w-[320px]">{`${t('network.description')} ${t('network.formats')}`}</Tooltip.Content>
            </Tooltip>
          </span>
          <div className="flex items-center gap-1.5">
            <Input
              type="text"
              autoComplete="off"
              spellCheck={false}
              variant="secondary"
              value={proxy}
              placeholder="http://127.0.0.1:7897"
              onChange={e => setProxyInput(e.target.value)}
              className="w-52 h-8"
              aria-label={t('network.proxy_url')}
              data-testid="dsh-proxy-url"
            />
            <Tooltip delay={0}>
              <Button
                size="sm"
                variant="secondary"
                className="h-8"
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
              className="h-8"
              onPress={() => onSaveProxy(proxy)}
              isDisabled={proxy === savedProxy}
              data-testid="dsh-proxy-save"
            >
              {t('buttons.save')}
            </Button>
          </div>
        </div>
        {proxyIsSocks && (
          <div
            className="flex items-start gap-1.5 rounded-lg border border-warning/40 px-2.5 py-2"
            data-testid="dsh-proxy-socks-warning"
          >
            <TriangleExclamation className="mt-0.5 size-3.5 shrink-0 text-warning" />
            <span className="text-[11px] leading-4 text-warning">{t('network.socks_warning')}</span>
          </div>
        )}
        <div className="space-y-1">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-ink">{t('ui.heap_limit')}</span>
            <div className="flex items-center gap-1.5">
              <InputGroup variant="secondary" className="w-24 h-8 min-h-8!">
                <InputGroup.Input
                  type="number"
                  value={heapValue}
                  min={HARNESS_HEAP_MIN_MB}
                  max={runtimeMaxMb}
                  placeholder={t('ui.heap_limit_auto')}
                  onChange={e => setHeapInput(e.target.value)}
                  className="min-w-0 py-0 [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none"
                  aria-label={t('ui.heap_limit')}
                  data-testid="dsh-config-heap-input"
                />
                <InputGroup.Suffix className="px-1.5" data-testid="dsh-config-heap-unit">MB</InputGroup.Suffix>
              </InputGroup>
              <Button
                size="sm"
                variant="primary"
                className="h-8"
                onPress={() => onSaveHeap(parsedHeap)}
                isDisabled={heapLimit === undefined}
                data-testid="dsh-config-heap-save"
              >
                {t('buttons.save')}
              </Button>
            </div>
          </div>
          <If cond={heapLimit?.runtime_max_mb != null}>
            <div className="text-right" data-testid="dsh-config-heap-runtime">
              <Description className="text-[10px] text-muted/70">
                <If
                  cond={heapLimit?.clamped === true}
                  then={t('ui.heap_limit_clamped', { max: runtimeMaxMb, effective: heapLimit?.effective_mb })}
                  else={t('ui.heap_limit_runtime', { max: runtimeMaxMb })}
                />
              </Description>
            </div>
          </If>
        </div>
      </div>
    </div>
  )
}
