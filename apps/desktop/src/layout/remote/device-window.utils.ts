export interface RemoteDeviceWindowTarget {
  deviceId: string
}

export function remoteDeviceWindowTargetOf(hash: string): RemoteDeviceWindowTarget | null {
  const parameters = new URLSearchParams(hash.replace(/^#/, ''))
  const deviceId = parameters.get('remoteDeviceId')
  if (!deviceId)
    return null
  return { deviceId }
}
