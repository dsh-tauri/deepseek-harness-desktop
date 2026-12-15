import type { RemoteSelection } from '@/hooks/use-remote-devices'
import { promiseTimeout, useWatch } from '@reause/core'
import { invoke } from '@tauri-apps/api/core'
import { useEffect, useEffectEvent, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { If } from 'react-if-lite'
import { useDshStyle } from '@/hooks/use-dsh-style'
import { toast } from '@/utils/toast'
import { Loadable } from '../startup/loadable'

interface BrowserGuest extends HTMLElement {
  loadURL: (url: string) => Promise<void>
  executeJavaScript: (code: string) => Promise<unknown>
}

export function DeviceView({ device, onClose }: { device: RemoteSelection, onClose: () => void }) {
  const hostRef = useRef<HTMLDivElement>(null)
  const [{ colorScheme }] = useDshStyle()
  const { name, url, workspace } = device
  const target = useMemo(() => ({ url, workspace }), [url, workspace])
  const [loaded, setLoaded] = useState<typeof target | null>(null)
  const ready = loaded === target
  const sentThemeRef = useRef<string | undefined>(undefined)
  const { t } = useTranslation()
  const reportFailure = useEffectEvent(() => {
    onClose()
    toast(t('remote.connect_failed'), {})
  })
  async function syncTheme(guest: BrowserGuest) {
    const theme = (colorScheme ?? document.documentElement.dataset.theme) === 'light' ? 'light' : 'dark'
    if (sentThemeRef.current === theme)
      return
    sentThemeRef.current = theme
    const origin = JSON.stringify(new URL(url).origin)
    return guest.executeJavaScript(`
      if (location.origin === ${origin} && (location.pathname === '/app' || location.pathname.startsWith('/app/'))) {
        window.dispatchEvent(new StorageEvent('storage', { key: 'dsh.remote.theme', newValue: '${theme}' }))
      }
    `)
  }
  const initialTheme = useEffectEvent(syncTheme)
  const currentName = useEffectEvent(() => name)
  useWatch([name], () => hostRef.current?.firstElementChild?.setAttribute('aria-label', name))
  useWatch([ready, colorScheme], () => {
    const guest = hostRef.current?.querySelector<BrowserGuest>('webview')
    if (ready && guest)
      void syncTheme(guest).catch(() => {})
  })

  // keep:effect 绑定 Electron guest 的导航事件与分区租约，切换设备时一并释放。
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

    async function navigate() {
      if (!guest || disposed)
        return
      try {
        await guest.loadURL(target.url)
        if (disposed)
          return
        sentThemeRef.current = undefined
        await Promise.race([initialTheme(guest), promiseTimeout(1500)]).catch(() => {})
        if (!disposed)
          setLoaded(target)
      }
      catch {
        fail()
      }
    }

    async function attach() {
      const reservation = await invoke<{ lease: string, partition: string }>('acquire_browser_guest', { workspace: target.workspace })
      if (disposed || !hostRef.current)
        return release(reservation.lease)
      lease = reservation.lease
      guest = document.createElement('webview') as BrowserGuest
      guest.className = 'flex size-full'
      guest.setAttribute('aria-label', currentName())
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
  }, [target])

  return (
    <div className="pointer-events-auto absolute inset-0 z-10 bg-panel">
      <div ref={hostRef} className={ready ? 'size-full' : 'invisible size-full'} />
      <If cond={!ready}>
        <div className="absolute inset-0">
          <Loadable subtitle={t('remote.loading')} />
        </div>
      </If>
    </div>
  )
}
