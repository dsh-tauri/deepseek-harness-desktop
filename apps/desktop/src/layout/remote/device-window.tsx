import { Button, Spinner } from '@heroui/react'
import { useMount } from '@reause/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useFrameChrome } from '@/hooks/use-window-chrome'
import { FullSidebarNavbar } from '../navbar/full-sidebar-navbar'
import { mountDeviceGuest } from './device-guest'

function failureMessage(code: string) {
  if (code === 'WINDOW_ALREADY_OPEN')
    return 'remote.window.in_use'
  if (['METHOD_NOT_FOUND', 'FEATURE_NOT_SUPPORTED', 'PARALLEL_CONNECTIONS_UNSUPPORTED'].includes(code))
    return 'remote.window.unsupported'
  return 'remote.window.failed'
}

export function DeviceWindow() {
  const { t } = useTranslation()
  const contentRef = useRef<HTMLDivElement>(null)
  const [failure, setFailure] = useState('')
  useFrameChrome()
  useMount(() => {
    const dispose = mountDeviceGuest(contentRef.current!, setFailure)
    window.addEventListener('pagehide', dispose, { once: true })
    return () => {
      window.removeEventListener('pagehide', dispose)
      dispose()
    }
  })
  return (
    <main className="pointer-events-auto relative flex size-full flex-col bg-panel">
      <FullSidebarNavbar />
      <div className="relative flex min-h-0 flex-1 items-center justify-center">
        <div className="flex flex-col items-center gap-3 text-sm">
          <If
            cond={!!failure}
            then={(
              <div role="alert" className="text-center">
                <p>{t(failureMessage(failure))}</p>
                <p className="mt-1 text-xs text-muted" dir="ltr">{failure}</p>
              </div>
            )}
            else={<Spinner aria-label={t('remote.connect.working')} />}
          />
          <Button size="sm" variant="secondary" onPress={() => { void getCurrentWindow().close() }}>
            {t(failure ? 'buttons.close' : 'remote.connect.cancel')}
          </Button>
        </div>
        <div ref={contentRef} className="pointer-events-none absolute inset-0" />
      </div>
    </main>
  )
}
