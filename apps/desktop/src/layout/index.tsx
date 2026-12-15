import type { DshPlugin } from '@/types'
import { useEventListener, useIntervalFn, useMount, useWatch } from '@reause/core'
import { useQueryClient } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { queryKeys } from '@/config/query-keys'
import { useListen } from '@/hooks/use-listen'
import { useRestartSettlement } from '@/hooks/use-restart-settlement'
import { useThemeAdaptive } from '@/hooks/use-theme-adaptive'
import { useWakelockRelease } from '@/hooks/use-wakelock-release'
import { useFrameChrome } from '@/hooks/use-window-chrome'
import { toast } from '@/utils/toast'
import { store } from '../store'
import { Recovery } from '../ui/plugin/recovery'
import { RemoteDeviceWindow } from './remote/device-window'
import { remoteDeviceWindowTargetOf } from './remote/device-window.utils'
import { Shell } from './shell'
import '../i18n'

const DESKTOP_UPDATE_POLL_INTERVAL = 10 * 60_000

/** 核心更新复查间隔：只在启动时查一次，长期运行的窗口会一直错过上游新发布 */
const CORE_UPDATE_POLL_INTERVAL = 30 * 60_000

interface DownloadFinishedPayload {
  url: string
  path: string | null
  success: boolean
}

export function App() {
  const queryClient = useQueryClient()
  const [remoteDeviceTarget] = useState(() => '__TAURI_INTERNALS__' in window
    ? remoteDeviceWindowTargetOf(window.location.hash)
    : null)
  useListen<DshPlugin[]>('dsh-plugins-updated', ({ payload }) => {
    queryClient.setQueryData(queryKeys.plugins, payload)
  })

  const { t } = useTranslation()
  const { status, serviceHealthy } = useStore(store.harness)
  const { hydrated: settingReady, auto_update: autoUpdate } = useStore(store.setting)
  const { updateInfo, updating } = useStore(store.harnessUpdater)

  useWakelockRelease()
  useRestartSettlement()
  useThemeAdaptive(status === 'preinstall' && !serviceHealthy)
  useFrameChrome()

  useEventListener('keydown', (event: KeyboardEvent) => {
    if (!import.meta.env.DEV)
      return
    if (!event.ctrlKey || !event.shiftKey)
      return
    if (event.code === 'Digit1') {
      event.preventDefault()
      store.recovery.setRuntimeRecovery({
        plugins: ['dsh-better-sidebar'],
        reason: 'slot_conflict',
        detail: 'sidebar',
        rawError: 'Preview: dsh-better-sidebar reported a UI slot conflict.',
      })
    }
    else if (event.code === 'Digit2') {
      event.preventDefault()
      store.harness.fail('Preview: plugin startup failure')
      store.recovery.setRuntimeRecovery({
        plugins: ['dsh-better-sidebar'],
        reason: 'duplicate_loader_entry',
        detail: 'dshSidebarApi',
        rawError: 'Preview: duplicate loader entry id: dshSidebarApi',
      })
    }
  })

  useMount(() => {
    store.harness.startup()
  })

  const autoCheckUpdate = settingReady && autoUpdate
  function checkDesktopUpdate() {
    if (!store.setting.hydrated || !store.setting.auto_update)
      return
    void store.desktopUpdater.check().catch(() => {})
  }
  useWatch([autoCheckUpdate], checkDesktopUpdate, { immediate: true })
  useIntervalFn(checkDesktopUpdate, DESKTOP_UPDATE_POLL_INTERVAL)

  const toastKeyRef = useRef<string | null>(null)
  useListen<DownloadFinishedPayload>('harness-download-finished', ({ payload }) => {
    if (status !== 'ready')
      return
    if (toastKeyRef.current)
      toast.close(toastKeyRef.current)
    const { success, path } = payload
    toastKeyRef.current = toast(success ? t('download.saved') : t('download.failed'), {
      description: success && path
        ? (
            <div className="truncate max-w-[300px]">
              {`${t('download.saved_to')}: ${path}`}
            </div>
          )
        : undefined,
      placement: 'bottom end',
      actionProps: success && path
        ? {
            children: t('download.show_in_folder'),
            variant: 'tertiary',
            onPress: () => {
              if (toastKeyRef.current)
                toast.close(toastKeyRef.current)
              void invoke('reveal_in_folder', { path }).catch((err) => {
                console.error('[Harness] reveal_in_folder failed:', err)
              })
            },
          }
        : undefined,
      onClose: () => {
        toastKeyRef.current = null
      },
    })
  })

  function checkCoreUpdate() {
    if (!store.setting.hydrated || !store.setting.installed)
      return
    void store.harnessUpdater.checkForUpdate()
  }
  useIntervalFn(checkCoreUpdate, CORE_UPDATE_POLL_INTERVAL)

  useWatch([updateInfo, updating], () => {
    if (!updateInfo || updating)
      return
    store.harnessUpdater.showToast(() => store.harnessUpdater.handleUpdate())
  }, { immediate: true })

  return (
    // 根容器铺满视口，自身不拦截点击：可交互性由 `Shell` 的内容容器按「DSH 主框架是否
    // 已渲染」决定——启动/预装/恢复页可点，文档即 DSH 时穿透给背后的页面。
    <div className="flex h-screen w-screen pointer-events-none" data-testid="dsh-shell-root">
      <WindowContent target={remoteDeviceTarget} />
      {}
      <If cond={status === 'ready'}>
        <Recovery />
      </If>
    </div>
  )
}

function WindowContent({ target }: { target: ReturnType<typeof remoteDeviceWindowTargetOf> }) {
  if (target !== null)
    return <RemoteDeviceWindow target={target} />
  return <Shell />
}
