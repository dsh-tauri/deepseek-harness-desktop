import type { RemoteSelection } from '@/hooks/use-remote-devices'
import { invoke } from '@tauri-apps/api/core'
import { useEffect, useEffectEvent, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from '@/utils/toast'

interface BrowserGuest extends HTMLElement {
  loadURL: (url: string) => Promise<void>
}

export function DeviceView({ device, onClose }: { device: RemoteSelection, onClose: () => void }) {
  const hostRef = useRef<HTMLDivElement>(null)
  const { t } = useTranslation()
  const reportFailure = useEffectEvent(() => {
    onClose()
    toast(t('remote.connect_failed'), {})
  })
  const { name, url, workspace } = device

  useEffect(() => {
    let disposed = false
    let guest: BrowserGuest | undefined
    let lease: string | undefined

    function release(id: string) {
      void invoke('release_browser_guest', { lease: id }).catch(() => {})
    }

    function fail() {
      if (disposed)
        return
      reportFailure()
    }

    function navigate() {
      void guest?.loadURL(url).catch(fail)
    }

    async function attach() {
      const reservation = await invoke<{ lease: string, partition: string }>('acquire_browser_guest', { workspace })
      if (disposed || !hostRef.current)
        return release(reservation.lease)
      lease = reservation.lease
      guest = document.createElement('webview') as BrowserGuest
      guest.className = 'flex size-full'
      guest.setAttribute('aria-label', name)
      guest.setAttribute('partition', reservation.partition)
      guest.setAttribute('src', `about:blank#${lease}`)
      guest.addEventListener('dom-ready', navigate, { once: true })
      guest.addEventListener('render-process-gone', fail)
      hostRef.current.append(guest)
    }

    void attach().catch(fail)
    return () => {
      disposed = true
      guest?.removeEventListener('dom-ready', navigate)
      guest?.removeEventListener('render-process-gone', fail)
      guest?.remove()
      if (lease)
        release(lease)
    }
  }, [name, url, workspace])

  return <div ref={hostRef} className="pointer-events-auto absolute inset-0 z-10 bg-panel" />
}
