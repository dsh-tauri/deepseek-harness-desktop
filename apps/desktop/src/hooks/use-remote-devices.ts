import { useEventListener, useToggle } from '@reause/core'
import { useMutation, useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useTranslation } from 'react-i18next'
import { queryKeys } from '@/config/query-keys'
import { store } from '@/store'
import { toast } from '@/utils/toast'
import { isHostedDocument } from '@/utils/window-presentation'

interface Directory {
  scope: string
  activeId: string | null
  devices: { id: string, name: string, online: boolean }[]
}

export function useRemoteDevices(visible: boolean, sshId: string | null, backToLocal: () => void) {
  const { t } = useTranslation()
  const [open, setOpen] = useToggle()
  const account = useQuery({
    queryKey: queryKeys.remoteAccount,
    enabled: visible,
    queryFn: () => invoke<Directory | null>('get_remote_devices', { list: false }),
    refetchInterval: 5000,
    retry: false,
    gcTime: 0,
  })
  const scope = account.data?.scope
  const activeId = account.data?.activeId ?? null
  const directory = useQuery({
    queryKey: queryKeys.remoteDevices(scope ?? ''),
    enabled: visible && !!scope,
    queryFn: async () => {
      const result = await invoke<Directory | null>('get_remote_devices', { list: true })
      return result && result.scope === scope ? result.devices : []
    },
    refetchInterval: query => open || activeId || !query.state.data?.length ? 30000 : false,
    retry: false,
    gcTime: 0,
  })
  const devices = scope ? directory.data ?? [] : []
  const current = sshId === null && activeId ? devices.find(item => item.id === activeId) : undefined
  const createWindow = useMutation({
    mutationFn: (deviceId: string) => invoke('open_remote_device_window', { deviceId }),
    onError: (error) => {
      if (String(error).includes('REMOTE_WINDOW_IN_USE'))
        toast(t('remote.window.in_use'), {})
      else
        toast(t('remote.open_window_failed'), { variant: 'danger' })
    },
    retry: false,
  })
  const change = useMutation({
    mutationFn: async (deviceId: string | null) => {
      if (deviceId !== activeId)
        await invoke('switch_remote_device', { scope, deviceId })
      if (sshId !== null && isHostedDocument())
        await invoke('navigate_remote_harness', { machineId: null })
      else if (sshId !== null)
        backToLocal()
      else
        store.harness.reloadWebview()
    },
    onError: (error) => {
      toast(t(String(error).includes('REMOTE_PROFILE_SHARED') ? 'remote.profile_shared' : 'remote.connect.failed_title'), { variant: 'danger' })
    },
    onSettled: () => { void account.refetch() },
    retry: false,
  })

  function select(deviceId: string | null) {
    if (change.isPending)
      return
    if (deviceId === null && !activeId)
      backToLocal()
    else if (scope && (deviceId !== activeId || sshId !== null))
      change.mutate(deviceId)
  }

  useEventListener('focus', () => {
    if (visible && !document.hidden)
      void account.refetch({ cancelRefetch: false })
  })

  function onOpenChange(next: boolean) {
    setOpen(next)
    if (next) {
      void account.refetch({ cancelRefetch: false })
      if (scope)
        void directory.refetch({ cancelRefetch: false })
    }
  }

  return { devices, current, activeId, pending: change.isPending, select, createWindow, onOpenChange }
}
