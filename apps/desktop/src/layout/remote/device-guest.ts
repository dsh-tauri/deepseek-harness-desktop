import { invoke } from '@tauri-apps/api/core'

interface DeviceGrant {
  url: string
  browserGrant: string
  expiresAt: number
}

interface Guest extends HTMLElement {
  loadURL: (url: string, options: { baseURLForDataURL: string }) => Promise<void>
  executeJavaScript: (script: string) => Promise<void>
  stop: () => void
}

const bootstrap = `data:text/html,${encodeURIComponent(`<meta name="referrer" content="same-origin"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; form-action 'self'"><form method="post" action="/__remote/session"><input type="hidden" name="browserGrant"></form>`)}`

export function mountDeviceGuest(container: HTMLElement, onFailure: (code: string) => void) {
  const guest = document.createElement('webview') as Guest
  let lease: string | undefined
  let disposed = false
  let timeout = window.setTimeout(fail, 120000, 'RPC_TIMEOUT')

  function dispose() {
    if (disposed)
      return
    disposed = true
    clearTimeout(timeout)
    guest.remove()
    void invoke('close_remote_device_window').catch(() => {})
    if (lease)
      void invoke('release_browser_guest', { lease }).catch(() => {})
  }

  function fail(code = 'REMOTE_AUTH_FAILED') {
    if (!disposed) {
      dispose()
      onFailure(code)
    }
  }

  async function connect() {
    const reservation = await invoke<{ lease: string, partition: string }>('acquire_browser_guest', { workspace: crypto.randomUUID() })
    if (disposed)
      return invoke('release_browser_guest', { lease: reservation.lease })
    lease = reservation.lease
    guest.setAttribute('partition', reservation.partition)
    guest.setAttribute('src', `about:blank#${lease}`)
    guest.style.cssText = 'display:flex;width:100%;height:100%;visibility:hidden'
    guest.addEventListener('did-fail-load', (event) => {
      if ((event as Event & { isMainFrame: boolean }).isMainFrame)
        fail()
    })
    guest.addEventListener('render-process-gone', () => fail())
    const ready = new Promise<void>(resolve => guest.addEventListener('dom-ready', () => resolve(), { once: true }))
    container.append(guest)
    await ready
    if (disposed)
      return
    const grant = await invoke<DeviceGrant>('connect_remote_device_window')
    if (disposed)
      return
    const { origin } = new URL(grant.url)
    const base = `${origin}/__remote/session-bootstrap`
    await guest.loadURL(bootstrap, { baseURLForDataURL: base })
    if (disposed || grant.expiresAt <= Date.now())
      return fail()
    clearTimeout(timeout)
    timeout = window.setTimeout(fail, 30000, 'RPC_TIMEOUT')
    let entered = false
    const guard = (event: Event) => {
      const { isMainFrame, url } = event as Event & { isMainFrame: boolean, url: string }
      if (!disposed && isMainFrame && !url.startsWith(`${origin}/`)) {
        guest.stop()
        fail()
      }
    }
    guest.addEventListener('did-start-navigation', guard)
    guest.addEventListener('did-redirect-navigation', guard)
    guest.addEventListener('did-navigate', (event) => {
      if (disposed)
        return
      const { url, httpResponseCode } = event as Event & { url: string, httpResponseCode: number }
      if (!url.startsWith(`${origin}/`) || (!entered && (url !== `${origin}/` || httpResponseCode !== 200)))
        return fail()
      entered = true
      clearTimeout(timeout)
      guest.style.visibility = 'visible'
      guest.style.pointerEvents = 'auto'
    })
    await guest.executeJavaScript(`if (location.href === ${JSON.stringify(base)}) {
      document.forms[0].elements.browserGrant.value = ${JSON.stringify(grant.browserGrant)};
      document.forms[0].submit();
    }`)
  }

  void connect().catch(error => fail(typeof error === 'string' && /^[A-Z_]{1,50}$/.test(error) ? error : undefined))
  return dispose
}
