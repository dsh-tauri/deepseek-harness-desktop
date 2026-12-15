export interface RemoteDeviceWindowTarget {
  scope: string
  deviceId: string
}

export function remoteDeviceWindowTargetOf(hash: string): RemoteDeviceWindowTarget | null {
  const parameters = new URLSearchParams(hash.replace(/^#/, ''))
  const scope = parameters.get('remoteDeviceScope')
  const deviceId = parameters.get('remoteDeviceId')
  if (!scope || !deviceId)
    return null
  return { scope, deviceId }
}
