import { useEventListener, useToggle, useWatch } from '@reause/core'
import { useQuery } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { useState } from 'react'
import { queryKeys } from '@/config/query-keys'

interface Device {
  name: string
  url: string
  online: boolean
}

interface Directory {
  scope: string
  devices: Device[]
}

export interface RemoteSelection extends Device {
  workspace: string
}

export interface DeviceSwitch {
  current: RemoteSelection | null
  select: (device: RemoteSelection | null) => void
}

export function useRemoteDevices(visible: boolean, selection?: DeviceSwitch) {
  const [open, setOpen] = useToggle()
  const account = useQuery({
    queryKey: queryKeys.remoteAccount,
    enabled: visible && selection !== undefined,
    queryFn: async () => (await invoke<Directory | null>('get_remote_devices', { list: false }))?.scope ?? null,
    refetchInterval: 5000,
    retry: false,
    gcTime: 0,
  })
  const scope = account.data ?? null
  const [login, setLogin] = useState<{ scope: string, workspace: string } | null>(null)
  useWatch([scope], () => {
    setLogin(scope ? { scope, workspace: `ds-harness-remote:${crypto.randomUUID()}` } : null)
  }, { immediate: true })
  const session = login?.scope === scope ? login.workspace : ''
  const directory = useQuery({
    queryKey: queryKeys.remoteDevices(session),
    enabled: !!session,
    queryFn: async () => {
      const result = await invoke<Directory | null>('get_remote_devices', { list: true })
      return result?.scope === scope ? result.devices : []
    },
    refetchInterval: query => open || selection?.current || !query.state.data?.length ? 30000 : false,
    retry: false,
    gcTime: 0,
  })
  const devices = scope && directory.isSuccess ? directory.data : []
  const current = selection?.current
  useWatch([scope, session, directory.data, current], () => {
    if (!current)
      return
    const latest = directory.data?.find(device => device.url === current.url)
    if (!scope || session !== current.workspace || !latest)
      selection?.select(null)
    else if (latest.name !== current.name || latest.online !== current.online)
      selection?.select({ ...latest, workspace: session })
  })
  useEventListener('focus', () => {
    if (visible && selection && !document.hidden)
      void account.refetch({ cancelRefetch: false })
  })

  function onOpenChange(next: boolean) {
    setOpen(next)
    if (next && selection && !session)
      void account.refetch({ cancelRefetch: false })
    if (next && session)
      void directory.refetch({ cancelRefetch: false })
  }

  return { devices, session, onOpenChange }
}
