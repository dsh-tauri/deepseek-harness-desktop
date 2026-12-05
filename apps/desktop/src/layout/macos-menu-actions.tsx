import type { DshViewCommand } from '@/hooks/use-dsh-shortcuts'
import type { ConfigTab } from '@/ui/dialog/config'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useTranslation } from 'react-i18next'
import { DSH_VIEW_COMMANDS } from '@/hooks/use-dsh-shortcuts'
import { useHelpActions } from '@/hooks/use-help-menu'
import { useListen } from '@/hooks/use-listen'
import { store } from '@/store'

export interface MacOSMenuActionsProps {
  onNewChat?: () => void
  onOpenFolder?: () => void
  onOpenShortcuts?: () => void
  onViewCommand?: (command: DshViewCommand) => void
  onOpenConfig: (tab?: ConfigTab) => void
  onOpenUpdateDialog: () => void
  onOpenRemoteSwitch?: () => void
  onRemoteLocal?: () => void
  onOpenRemoteMachines?: () => void
  onOpenSyncToRemote?: () => void
}

/** macOS 原生菜单项的接收端；没有壳层导航栏时菜单是这些动作的唯一入口。 */
export function MacOSMenuActions({
  onNewChat,
  onOpenFolder,
  onOpenShortcuts,
  onViewCommand,
  onOpenConfig,
  onOpenUpdateDialog,
  onOpenRemoteSwitch,
  onRemoteLocal,
  onOpenRemoteMachines,
  onOpenSyncToRemote,
}: MacOSMenuActionsProps) {
  const { t } = useTranslation()
  const windowLabel = getCurrentWindow().label
  const helpActions = useHelpActions(t, { openUpdateDialog: onOpenUpdateDialog })

  async function createWindow() {
    try {
      await invoke('create_app_window')
    }
    catch (error) {
      console.error('[Navbar] failed to create window:', error)
    }
  }

  useListen<string>('macos-menu-action', (event) => {
    const viewCommand = DSH_VIEW_COMMANDS.find(item => item.action === event.payload)
    if (viewCommand) {
      onViewCommand?.(viewCommand.command)
      return
    }
    switch (event.payload) {
      case 'desktop-zoom-in':
        store.setting.zoom('increase')
        break
      case 'desktop-zoom-out':
        store.setting.zoom('decrease')
        break
      case 'desktop-zoom-reset':
        store.setting.zoom('reset')
        break
      case 'desktop-reload-page':
        store.harness.reloadWebview()
        break
      case 'desktop-config':
        onOpenConfig('application')
        break
      case 'desktop-profiles':
        onOpenConfig('profiles')
        break
      case 'desktop-plugins':
        onOpenConfig('plugins')
        break
      case 'desktop-harness':
        onOpenConfig('harness')
        break
      case 'desktop-about':
        helpActions.run('about')
        break
      case 'desktop-toggle-devtools':
        helpActions.run('toggle-devtools')
        break
      case 'desktop-task-manager':
        helpActions.run('task-manager')
        break
      case 'desktop-copy-run-logs':
        helpActions.run('copy-run-logs')
        break
      case 'desktop-check-update':
        helpActions.run('check-update')
        break
      case 'desktop-restart':
        void store.harness.restart()
        break
      case 'desktop-documentation':
        helpActions.run('documentation')
        break
      case 'desktop-feedback':
        helpActions.run('desktop-feedback')
        break
      case 'desktop-harness-feedback':
        helpActions.run('harness-feedback')
        break
      case 'desktop-keyboard-shortcuts':
        onOpenShortcuts?.()
        break
      case 'desktop-new-window':
        void createWindow()
        break
      case 'desktop-new-chat':
        onNewChat?.()
        break
      case 'desktop-open-folder':
        onOpenFolder?.()
        break
      case 'desktop-remote-switch':
        onOpenRemoteSwitch?.()
        break
      case 'desktop-remote-local':
        onRemoteLocal?.()
        break
      case 'desktop-remote-machines':
        onOpenRemoteMachines?.()
        break
      case 'desktop-remote-sync':
        onOpenSyncToRemote?.()
        break
    }
  }, { target: { kind: 'Window', label: windowLabel } })

  return null
}
