import { useWatch } from '@reause/core'
import { remoteViewOf, useRemote } from '@/hooks/use-remote'

/** 无壳层导航栏时仍需把远端视图状态同步给壳层。 */
export function RemoteViewBridge({ onChange }: { onChange: (url: string, tint: string | null) => void }) {
  const remote = useRemote()
  const view = remoteViewOf(remote)
  useWatch([view.url, view.tint], () => onChange(view.url, view.tint), { immediate: true })
  return null
}
