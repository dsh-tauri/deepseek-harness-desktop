import { useWatch } from '@reause/core'
import { remoteViewOf, useRemote } from '@/hooks/use-remote'
import { ConnectDialog } from './connect-dialog'
import { RemoteSwitchDialog } from './switch-dialog'

/** 无壳层导航栏时仍需把远端视图状态同步给壳层，并提供当前窗口切换入口。 */
export function RemoteViewBridge({ onChange, open, onClose, onManage, onSync }: {
  onChange: (url: string, tint: string | null) => void
  open: boolean
  onClose: () => void
  onManage: () => void
  onSync: () => void
}) {
  const remote = useRemote()
  const view = remoteViewOf(remote)
  useWatch([view.url, view.tint], () => onChange(view.url, view.tint), { immediate: true })
  return (
    <>
      <ConnectDialog remote={remote} />
      <RemoteSwitchDialog remote={remote} open={open} onClose={onClose} onManage={onManage} onSync={onSync} />
    </>
  )
}
