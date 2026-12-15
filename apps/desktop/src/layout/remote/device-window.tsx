import type { RemoteDeviceWindowTarget } from './device-window.utils'
import { useWatch } from '@reause/core'
import { useMutation } from '@tanstack/react-query'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useStore } from 'valtio-define'
import { button } from '@/components/primitives'
import { Loadable } from '@/layout/startup/loadable'
import { store } from '@/store'

export function RemoteDeviceWindow({ target }: { target: RemoteDeviceWindowTarget }) {
  const { t } = useTranslation()
  const { status, serviceHealthy, webviewSrc, errorMsg } = useStore(store.harness)
  const ready = status === 'ready' && serviceHealthy && webviewSrc !== ''
  const switchDevice = useMutation({
    mutationFn: async () => {
      await invoke('switch_remote_device_window', { scope: target.scope, deviceId: target.deviceId })
      await invoke('host_harness_document', { url: webviewSrc })
    },
    onError: (error) => {
      console.error('[remote] open device window failed:', error)
    },
    retry: false,
  })

  useWatch([ready], () => {
    if (ready && switchDevice.isIdle)
      switchDevice.mutate()
  }, { immediate: true })

  const failure = status === 'error'
    ? (errorMsg || t('remote.window.failed'))
    : switchDevice.isError ? t('remote.window.failed') : ''

  function retry() {
    switchDevice.reset()
    if (ready)
      switchDevice.mutate()
    else if (status === 'error')
      void store.harness.boot()
  }

  return (
    <main className="pointer-events-auto relative flex min-h-0 flex-1 flex-col">
      <Loadable
        subtitle={t('remote.loading')}
        errorMsg={failure === '' ? undefined : failure}
        onRetry={failure === '' ? undefined : retry}
        testId="dsh-remote-device-window"
      >
        <If cond={failure !== ''}>
          <button
            className={button({ tone: 'ghost', size: 'sm' })}
            onClick={() => {
              void getCurrentWindow().close()
            }}
          >
            {t('buttons.close')}
          </button>
        </If>
      </Loadable>
    </main>
  )
}
