import type { DshShortcutRow, DshViewCommand } from '@/hooks/use-dsh-shortcuts'
import type { PluginDiagnosticsResult } from '@/store/modules/plugin-diagnostics'
import type { ConfigTab } from '@/ui/dialog/config'
import { useOverlay } from '@overlastic/react'
import { deepEqual, useEventListener, useMount, useWatch } from '@reause/core'
import { invoke } from '@tauri-apps/api/core'
import { emitTo } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { type } from '@tauri-apps/plugin-os'
import { useEffect, useRef, useState } from 'react'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { useAppearance } from '@/hooks/use-appearance'
import { useDarwinWindow } from '@/hooks/use-darwin-window'
import { DSH_VIEW_COMMANDS, shortcutHint, useDshShortcuts } from '@/hooks/use-dsh-shortcuts'
import { useDshStyle } from '@/hooks/use-dsh-style'
import { useListen } from '@/hooks/use-listen'
import { useNativeNotifications } from '@/hooks/use-native-notifications'
import { useNotificationAction } from '@/hooks/use-notification-action'
import { useNotificationClicked } from '@/hooks/use-notification-clicked'
import { useRequiredSettingsUiMissing } from '@/hooks/use-required-settings-ui'
import { store } from '@/store'
import { PLUGIN_DIAGNOSTICS_RESULT } from '@/store/modules/plugin-diagnostics'
import { ConfigDialog } from '@/ui/dialog/config'
import { DesktopUpdateDialog } from '@/ui/dialog/update'
import { Recovery } from '@/ui/plugin/recovery'
import { isDarwinDesktop } from '@/utils/window-frame'
import { isFullSidebarWindow, isHostedDocument, isHostedServiceDocument } from '@/utils/window-presentation'
import { HostedContent } from './harness/hosted-content'
import { MacOSMenuActions } from './macos-menu-actions'
import { FullSidebarNavbar } from './navbar/full-sidebar-navbar'
import { Navbar } from './navbar/navbar'
import { RemoteViewBridge } from './remote/view-bridge'
import { PreinstallSetup } from './startup/preinstall'
import { Setup } from './startup/setup'

const REMOTE_SECTION = 'dsh-tauri-remote'
const REMOTE_TAB_MACHINES = 'machines'
const REMOTE_TAB_SYNC = 'sync'

const FULL_SIDEBAR_REVEAL_MS = 15_000

/** 壳层窗口组合：导航栏 + 启动/预装/恢复/Harness 内容分支。 */
export function Shell() {
  // 1. 数据查询 (Queries)
  const { status, serviceHealthy, webviewSrc, restartPending, processGeneration } = useStore(store.harness)
  const { recovery } = useStore(store.recovery)
  const [dshStyle, setDshStyle] = useDshStyle()
  const [{ rows: shortcutRows }, setDshShortcuts] = useDshShortcuts()
  const { appearance } = useStore(store.setting)
  const sidebarOnly = Boolean(appearance?.sidebarOnly)
  const [hostedSidebar, setHostedSidebar] = useState(() => document.querySelector('[data-slot="sidebar"]') !== null)
  // keep:effect 仅在 sidebarOnly 模式下订阅宿主侧栏挂载状态
  useEffect(() => {
    if (!sidebarOnly)
      return
    let frame = 0
    const sync = () => setHostedSidebar(document.querySelector('[data-slot="sidebar"]') !== null)
    const schedule = () => {
      if (frame !== 0)
        return
      frame = requestAnimationFrame(() => {
        frame = 0
        sync()
      })
    }
    schedule()
    const observer = new MutationObserver(schedule)
    observer.observe(document.documentElement, { childList: true, subtree: true })
    return () => {
      if (frame !== 0)
        cancelAnimationFrame(frame)
      observer.disconnect()
    }
  }, [sidebarOnly])
  const openConfigDialog = useOverlay(ConfigDialog)
  const openUpdateDialog = useOverlay(DesktopUpdateDialog)

  // 2. 本地用户选择状态
  const [fullSidebarRevealed, setFullSidebarRevealed] = useState(false)
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false)
  const [activeTunnelUrl, setActiveTunnelUrl] = useState('')
  const [remoteSwitchOpen, setRemoteSwitchOpen] = useState(false)
  const pendingSettingsTabRef = useRef<string | null>(null)
  const navbarOpaque = sidebarOnly ? (!hostedSidebar || sidebarCollapsed) : false
  // 只让导航栏不透明；画布变量必须照常输出，否则启动期首屏拿不到 --color-canvas。
  const appearanceCss = useAppearance(false, navbarOpaque)

  // 3. 远程视图数据 Query
  const remoteMode = activeTunnelUrl !== ''
  const live = status === 'ready' && (remoteMode || serviceHealthy || isHostedServiceDocument())
  const notificationSource = isHostedServiceDocument() ? location.origin : activeTunnelUrl || webviewSrc
  const notifications = useNativeNotifications(notificationSource)

  useNotificationAction(notifications.handleAction)
  useNotificationClicked(notifications.handleClick)
  useMount(() => {
    if (isHostedServiceDocument())
      store.harness.markHostedReady()
  })
  useListen<Parameters<typeof setDshStyle>[0]>('dsh://style', ({ payload }) => setDshStyle(payload))
  useListen<{ tab?: unknown } | null>('dsh://desktop-settings:open', ({ payload }) => {
    openConfig(payload?.tab === 'plugins' ? 'plugins' : undefined)
  })
  useListen<{ action?: unknown }>('dsh://zoom-shortcut', ({ payload }) => {
    switch (payload.action) {
      case 'increase':
      case 'decrease':
      case 'reset':
        void store.setting.zoom(payload.action).catch(error => console.error('[Shell] zoom shortcut failed:', error))
    }
  })
  // F5 与「刷新页面」按钮同一条路径：只重载承载文档的页面，不重启核心。
  // 带修饰键的 F5 是平台强制重载，页内已消费的 F5 归页面，壳层都不抢。
  useEventListener('keydown', (event: KeyboardEvent) => {
    if (event.key !== 'F5' || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || event.repeat || event.defaultPrevented)
      return
    event.preventDefault()
    store.harness.reloadWebview()
  })

  // keep:effect 主窗口文档即 DSH：本机服务就绪后把当前 webview 导航到 DSH 页面。
  // `serviceHealthy` 在启动收尾阶段会反复翻转，重复导航会互相打断（ERR_ABORTED），
  // 因此只在「已轮到另一代内核」或目标真正变化时才导航。
  const hostedNavigationRef = useRef<{ generation: number, url: string } | null>(null)
  useEffect(() => {
    if (!isHostedDocument() || remoteMode)
      return
    if (status !== 'ready' || !serviceHealthy || !webviewSrc)
      return
    // 只按 origin 判等：同一核心每次启动都会重新生成时间戳，全等比较会把同一地址判成新地址，
    // 反复导航互相打断（ERR_UNEXPECTED）。真换了核心时 origin 必然不同。
    if (hostedNavigationRef.current !== null
      && hostedNavigationRef.current.generation === processGeneration
      && new URL(hostedNavigationRef.current.url).origin === new URL(webviewSrc).origin) {
      return
    }
    // 文档即 DSH 且自本文档挂载以来未换代：当前页面就是要导航的那个文档，
    // 再导航只会自我打断（页面重载会重建 store，因此基线恒为 0）。
    if (hostedNavigationRef.current === null && processGeneration === 0 && isHostedServiceDocument()
      && new URL(webviewSrc).origin === location.origin && !restartPending) {
      return
    }
    // 认证可能等上几十秒；等待期间内核可能已经换代，这时旧导航的拒绝与新一次的成败无关，
    // 拿它去 fail 会把已经就绪的新页面推进错误态。
    const navigation = { generation: processGeneration, url: webviewSrc }
    hostedNavigationRef.current = navigation
    void invoke('host_harness_document', { url: webviewSrc })
      .catch((error) => {
        if (hostedNavigationRef.current !== navigation || navigation.generation !== store.harness.processGeneration)
          return
        hostedNavigationRef.current = null
        console.error('[Shell] host document failed:', error)
        store.harness.fail(String(error), undefined, undefined, undefined, store.harness.serviceRunning)
      })
  }, [status, serviceHealthy, webviewSrc, remoteMode, restartPending, processGeneration])

  function syncViewMenu() {
    if (type() !== 'macos')
      return
    void invoke('sync_view_menu', {
      entries: DSH_VIEW_COMMANDS.map(item => ({
        id: item.action,
        enabled: live && shortcutRows.some(row => row.id === item.command && row.available === true),
        shortcut: shortcutHint(shortcutRows, item.command) ?? null,
      })),
    }).catch(error => console.error('[Shell] failed to sync View menu:', error))
  }

  useWatch([shortcutRows, live], syncViewMenu, { immediate: true })
  useWatch(activeTunnelUrl, () => setDshShortcuts({ rows: [] }))
  useWatch(live, (ready) => {
    if (!ready)
      setDshShortcuts({ rows: [] })
  })
  useListen('tauri://focus', syncViewMenu, { target: getCurrentWindow().label })
  useListen('macos-menu-rebuilt', syncViewMenu, { target: getCurrentWindow().label })
  useListen<{ collapsed?: unknown }>('dsh://sidebar:collapsed', ({ payload }) => {
    setSidebarCollapsed(Boolean(payload.collapsed))
  })
  useListen<{ rows?: unknown }>('dsh://shortcuts', ({ payload }) => {
    const rows = parseShortcutRows(payload.rows)
    setDshShortcuts(previous => deepEqual(previous.rows, rows) ? previous : { rows })
  })
  useListen<void>('dsh://full-sidebar:ready', () => setFullSidebarRevealed(true))
  useListen<void>('dsh://window:close', () => {
    void getCurrentWindow().close()
  })
  useListen<void>('dsh://appearance:ready', () => {
    const pending = pendingSettingsTabRef.current
    if (pending !== null) {
      pendingSettingsTabRef.current = null
      openSettingsTab(pending)
    }
  })
  useListen<PluginDiagnosticsResult>(PLUGIN_DIAGNOSTICS_RESULT, ({ payload }) => {
    store.pluginDiagnostics.accept(payload)
  })

  function handleRemoteChange(url: string) {
    setActiveTunnelUrl(url)
  }

  function handleRemoteLocal() {
    setRemoteSwitchOpen(false)
    void invoke('navigate_remote_harness', { machineId: null }).catch(error => console.error('[remote] local navigation failed:', error))
  }

  function openConfig(tab?: ConfigTab) {
    void openConfigDialog({ tab }).catch(() => {})
  }

  function openUpdate() {
    void openUpdateDialog().catch(() => {})
  }

  function openSettingsTab(tab: string) {
    void emitTo({ kind: 'Window', label: getCurrentWindow().label }, 'dsh://settings:open', { section: REMOTE_SECTION, tab })
  }

  // 远端视图下设置分区需先切回本机，等待插件就绪后再定位。
  function openLocalSettingsTab(tab: string) {
    if (remoteMode) {
      pendingSettingsTabRef.current = tab
      void invoke('navigate_remote_harness', { machineId: null }).catch(error => console.error('[remote] local settings navigation failed:', error))
      return
    }
    openSettingsTab(tab)
  }

  // 4. 派生数据提取
  const darwin = isDarwinDesktop()
  const fullSidebar = isFullSidebarWindow()
  const pluginRecoveryNeeded = useRequiredSettingsUiMissing(live && isHostedServiceDocument() && !remoteMode && !fullSidebar)
  useDarwinWindow()
  // IPC 失败此前完全静默（`void emitTo(...)` 丢弃了拒绝），界面上只剩「点了没反应」。
  // 统一走这里，失败时把事件名与原因打到控制台/日志，便于定位权限或目标错误。
  function broadcast(event: string, payload?: unknown) {
    void emitTo({ kind: 'Window', label: getCurrentWindow().label }, event, payload).catch((error) => {
      console.error(`[Shell] emit ${event} failed:`, error)
    })
  }
  const controls = live
    ? {
        onToggleSidebar: () => { broadcast('dsh://sidebar:toggle') },
        onNewChat: () => { broadcast('dsh://session:new') },
        onOpenFolder: () => { broadcast('dsh://workspace:add') },
        onOpenShortcuts: () => { broadcast('dsh://shortcuts:open') },
        onViewCommand: (command: DshViewCommand) => { broadcast('dsh://view:command', { command }) },
        onOpenMachineManager: () => openLocalSettingsTab(REMOTE_TAB_MACHINES),
        onOpenSyncToRemote: () => openLocalSettingsTab(REMOTE_TAB_SYNC),
      }
    : {}

  // keep:effect 全屏形态窗口先盖住内容区，兜底超时后强制揭开，避免插件未就位时露出半成品。
  useEffect(() => {
    if (!fullSidebar || fullSidebarRevealed)
      return
    const timer = window.setTimeout(setFullSidebarRevealed, FULL_SIDEBAR_REVEAL_MS, true)
    return () => window.clearTimeout(timer)
  }, [fullSidebar, fullSidebarRevealed])

  // 文档即 DSH 时壳层根元素必须保持透明：`dshStyle.frame` 是 DSH 自己那层的外框底色，
  // 铺到壳层根元素上会糊住背后的文档，表现为整窗一片纯色。
  const frameStyle = isHostedServiceDocument() ? undefined : (dshStyle.frame || {})

  const passThrough = isHostedServiceDocument() && status === 'ready'

  return (
    <main
      className={`relative flex flex-col min-h-0 flex-1 ${passThrough ? 'pointer-events-none' : 'pointer-events-auto'}`}
      style={frameStyle}
    >
      {/* 启动页、预装引导与恢复页共用外观变量 */}
      <style>{appearanceCss}</style>
      <If cond={darwin}>
        <MacOSMenuActions
          onNewChat={live ? () => { broadcast('dsh://session:new') } : undefined}
          onOpenFolder={live ? () => { broadcast('dsh://workspace:add') } : undefined}
          onOpenShortcuts={live ? () => { broadcast('dsh://shortcuts:open') } : undefined}
          onViewCommand={live ? (command) => { broadcast('dsh://view:command', { command }) } : undefined}
          onOpenConfig={openConfig}
          onOpenUpdateDialog={openUpdate}
          onOpenRemoteSwitch={() => setRemoteSwitchOpen(true)}
          onRemoteLocal={handleRemoteLocal}
          onOpenRemoteMachines={() => openLocalSettingsTab(REMOTE_TAB_MACHINES)}
          onOpenSyncToRemote={() => openLocalSettingsTab(REMOTE_TAB_SYNC)}
        />
      </If>
      <If cond={darwin}>
        <RemoteViewBridge
          onChange={handleRemoteChange}
          open={remoteSwitchOpen}
          onClose={() => setRemoteSwitchOpen(false)}
          onManage={() => {
            setRemoteSwitchOpen(false)
            openLocalSettingsTab(REMOTE_TAB_MACHINES)
          }}
          onSync={() => {
            setRemoteSwitchOpen(false)
            openLocalSettingsTab(REMOTE_TAB_SYNC)
          }}
        />
      </If>
      <If cond={!darwin}>
        <If
          cond={fullSidebar}
          then={<FullSidebarNavbar />}
          else={<Navbar onRemoteChange={handleRemoteChange} sidebarCollapsed={sidebarCollapsed} pluginRecoveryNeeded={pluginRecoveryNeeded} {...controls} />}
        />
      </If>
      <div className="relative flex min-h-0 flex-1">
        {/* 内容分支：恢复页 / 预装 / Harness */}
        <If
          cond={status === 'error' && recovery.required}
          then={<Recovery fullScreen />}
          else={(
            <If
              cond={status === 'preinstall'}
              then={<PreinstallSetup />}
              else={(
                <If
                  cond={status === 'ready'}
                  then={<HostedContent />}
                  else={<Setup />}
                />
              )}
            />
          )}
        />
        <If cond={fullSidebar && !fullSidebarRevealed && status === 'ready'}>
          <div className="absolute inset-0 z-10" data-testid="dsh-full-sidebar-cover" style={{ background: dshStyle.sidebar?.background }} />
        </If>
      </div>
    </main>
  )
}

function parseShortcutRows(rows: unknown): DshShortcutRow[] {
  if (!Array.isArray(rows))
    return []
  const out: DshShortcutRow[] = []
  for (const row of rows) {
    if (typeof row !== 'object' || row === null)
      continue
    const entry = row as { id?: unknown, label?: unknown, keys?: unknown, aria?: unknown, available?: unknown }
    if (typeof entry.id !== 'string' || typeof entry.label !== 'string')
      continue
    out.push({
      id: entry.id,
      label: entry.label,
      keys: Array.isArray(entry.keys) ? entry.keys.filter((key): key is string => typeof key === 'string') : [],
      ...typeof entry.aria === 'string' ? { aria: entry.aria } : {},
      available: entry.available === true,
    })
  }
  return out.sort((left, right) => left.id < right.id ? -1 : left.id > right.id ? 1 : 0)
}
