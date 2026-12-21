import type { RuntimeInfo } from '@/types'
import { ArrowRotateRight, ArrowsRotateRight, ArrowUpRightFromSquare, Copy, Link, Power } from '@gravity-ui/icons'
import { Button, Chip, Input, Spinner } from '@heroui/react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { Panel } from '@/components/panel'
import { queryKeys } from '@/config/query-keys'
import { useListen } from '@/hooks/use-listen'
import { useRemoteShellMachine } from '@/hooks/use-remote-shell'
import { store } from '@/store'
import { ApplicationPreferences } from '@/ui/config/components/application-preferences'
import { RemoteApplication } from '@/ui/config/components/remote-application'
import { toast } from '@/utils/toast'

/**
 * 监听地址只接受留空（默认 127.0.0.1）或具体 IPv4/IPv6 字面量。
 *
 * 通配地址会让核心一次监听全部网卡（核心自身也会拒绝），这里保持同一规则；
 * 真正的权威校验在 Rust 侧，输入框只做保存前的即时拦截。
 */
function isServiceHostValid(value: string): boolean {
  const host = value.trim()
  if (host === '')
    return true
  if (host === '0.0.0.0' || host === '::')
    return false
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(host)) {
    return host.split('.').every(octet => Number(octet) <= 255 && String(Number(octet)) === octet)
  }
  if (!host.includes(':') || host.includes('%'))
    return false
  try {
    const normalized = new URL(`http://[${host}]`).hostname.slice(1, -1)
    return normalized !== '::' && normalized !== '::ffff:0:0'
  }
  catch {
    return false
  }
}

/**
 * 「应用」面板：本机窗口描述本机核心，远端窗口描述那台机器上的实例。
 *
 * 两块内容互不相通——远端窗口里点本机的重启/停止动的是发起端的核心，正是
 * issue #1630 报的问题，所以这里按窗口归属分叉，不做「同一套按钮两处生效」。
 */
export function ConfigDebug() {
  const machineId = useRemoteShellMachine()
  // 窗口归属还没落地时先不渲染：按「本机」渲染会先闪一帧本机面板，
  // 并把 get_runtime_info / get_cli_link_status 真的发到发起端去。
  if (machineId === undefined)
    return null
  return machineId === null ? <LocalApplication /> : <RemoteApplication machineId={machineId} />
}

function LocalApplication() {
  const { t } = useTranslation()
  const { serviceRunning, busyAction } = useStore(store.harness)

  // 地址编辑态：用户尚未输入时为 undefined，展示值始终以 store 中已保存的值为准。
  // 初值不写入 state（避免渲染期副作用），用户一旦输入即以输入值为准。
  const [hostInput, setHostInput] = useState<string>()
  const [portInput, setPortInput] = useState<string>()

  const { data: info, refetch: refreshInfo } = useQuery({
    queryKey: queryKeys.info,
    queryFn: () => invoke<RuntimeInfo>('get_runtime_info'),
  })

  // 设置变更（如端口避让后服务地址变化）会让这份数据过期，重拉一次
  useListen('setting_updated', () => {
    void refreshInfo()
  })

  const { host: savedHost, port: savedPort } = useStore(store.setting)
  const host = hostInput ?? savedHost
  const portText = portInput ?? String(savedPort)
  const addressDirty = host.trim() !== savedHost || portText.trim() !== String(savedPort)

  const { mutate: onCopyServiceUrl } = useMutation({
    mutationFn: async () => {
      await invoke('copy_service_url')
      toast(t('messages.copy_success'))
    },
    onError: (err: unknown) => {
      console.error('[ConfigDebug] copy url failed:', err)
      toast(t('messages.copy_failed'), { variant: 'danger' })
    },
  })

  const { mutate: onCopyLoginLink, isPending: copyingLoginLink } = useMutation({
    mutationFn: async () => {
      await invoke('copy_login_link')
      toast(t('messages.login_link_copied'), {
        description: t('messages.login_link_warning'),
        timeout: 8_000,
      })
    },
    onError: (err: unknown) => {
      console.error('[ConfigDebug] copy login link failed:', err)
      toast(t('messages.login_link_failed'), { variant: 'danger' })
    },
  })

  const { mutate: onSaveAddress } = useMutation({
    mutationFn: async (address: { host: string, port: number }) => {
      const host = address.host.trim()
      if (!isServiceHostValid(host)) {
        throw new Error('HOST_INVALID')
      }
      // 保存前校验：必须是 1–65535 的整数（输入框可能被清空成 0 / 浮点 / NaN）
      if (!Number.isInteger(address.port) || address.port < 1 || address.port > 65535) {
        throw new Error('PORT_INVALID')
      }
      // 后端会同时记录 manual_port（端口避让后回落到用户选择，issue #91）
      await store.setting.update({ host, port: address.port })
      const key = toast(t('messages.address_changed'), {
        variant: 'accent',
        description: t('messages.port_restart_hint'),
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
      console.error('[ConfigDebug] save address failed:', err)
      if (String(err).includes('HOST_INVALID')) {
        toast(t('messages.host_invalid'), { variant: 'danger' })
      }
      else if (String(err).includes('PORT_INVALID')) {
        toast(t('messages.port_invalid'), { variant: 'danger' })
      }
      else {
        toast(t('messages.address_save_failed'), { variant: 'danger' })
      }
    },
  })

  return (
    <div className="space-y-3">
      <Panel.Header
        title={t('config.application')}
        testId="dsh-config-panel-title"
      />
      <div className="space-y-1.5">
        <div className="flex items-center justify-between">
          <span className="text-xs font-semibold uppercase tracking-wider text-muted">
            {t('ui.connection_status')}
          </span>
          <Chip
            size="sm"
            variant="soft"
            color={serviceRunning ? 'success' : 'danger'}
            className="font-medium"
          >
            {serviceRunning ? t('ui.running') : t('ui.stopped')}
          </Chip>
        </div>
        <div className="space-y-1.5">
          <div className="flex gap-1.5">
            <Input
              readOnly
              variant="secondary"
              value={info?.service_url ?? '-'}
              aria-label={t('ui.service_url')}
              className="font-mono text-xs flex-1"
            />
            <Button
              size="sm"
              variant="ghost"
              isIconOnly
              onPress={() => onCopyServiceUrl()}
              aria-label={t('buttons.copy')}
            >
              <Copy className="size-3.5" />
            </Button>
            <Button
              size="sm"
              variant="ghost"
              isIconOnly
              onPress={store.harness.openBrowser}
              isDisabled={busyAction !== null}
              aria-label={t('app.open_browser')}
            >
              <If cond={busyAction === 'openBrowser'} then={<Spinner size="sm" color="current" />} else={<ArrowUpRightFromSquare className="size-3.5" />} />
            </Button>
            <Button
              size="sm"
              variant="ghost"
              isIconOnly
              data-testid="dsh-config-reload-page"
              onPress={store.harness.reloadWebview}
              isDisabled={busyAction !== null || !serviceRunning}
              aria-label={t('app.reload_page')}
            >
              <ArrowsRotateRight className="size-3.5" />
            </Button>
          </div>
          <div className="flex items-center gap-1.5" data-testid="dsh-config-address-row">
            <Input
              type="text"
              autoComplete="off"
              spellCheck={false}
              variant="secondary"
              value={host}
              placeholder="127.0.0.1"
              onChange={e => setHostInput(e.target.value)}
              className="min-w-0 flex-1 h-8 font-mono text-xs"
              aria-label={t('ui.host')}
              data-testid="dsh-config-host"
            />
            <Input
              type="text"
              inputMode="numeric"
              autoComplete="off"
              spellCheck={false}
              variant="secondary"
              value={portText}
              placeholder="3080"
              onChange={e => setPortInput(e.target.value)}
              className="w-24 h-8 [appearance:textfield] [&::-webkit-outer-spin-button]:appearance-none [&::-webkit-inner-spin-button]:appearance-none"
              aria-label={t('ui.port')}
              data-testid="dsh-config-port"
            />
            <Button
              size="sm"
              variant="primary"
              className="h-8"
              onPress={() => onSaveAddress({ host, port: Number(portText) })}
              isDisabled={!addressDirty}
              data-testid="dsh-config-address-save"
            >
              {t('buttons.save')}
            </Button>
          </div>
          <Button
            size="sm"
            variant="tertiary"
            className="w-full h-8"
            onPress={() => onCopyLoginLink()}
            isDisabled={copyingLoginLink || busyAction !== null || !serviceRunning}
            data-testid="dsh-config-copy-login-link"
          >
            <If cond={copyingLoginLink} then={<Spinner size="sm" color="current" />} else={<Link className="size-3.5" />} />
            {t('app.copy_login_link')}
          </Button>
        </div>
      </div>
      <div className="flex items-center gap-2">
        <If cond={serviceRunning}>
          <Button
            size="sm"
            variant="tertiary"
            className="flex-1"
            onPress={store.harness.restart}
            isDisabled={busyAction !== null}
          >
            <If cond={busyAction === 'restart'} then={<Spinner size="sm" color="current" />} else={<ArrowRotateRight className="size-3.5" />} />
            {t('app.restart')}
          </Button>
          <Button
            size="sm"
            variant="danger"
            className="flex-1"
            onPress={store.harness.shutdown}
            isDisabled={busyAction !== null}
          >
            <If cond={busyAction === 'shutdown'} then={<Spinner size="sm" color="current" />} else={<Power className="size-3.5" />} />
            {t('app.shutdown')}
          </Button>
        </If>
      </div>
      <div className="border-t border-line/30" />
      <div className="space-y-1.5">
        <ApplicationPreferences />
      </div>
    </div>
  )
}
