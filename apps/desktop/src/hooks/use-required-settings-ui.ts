import { useEffect, useState } from 'react'

export type SettingsUiState = 'ready' | 'fallback-only' | 'missing' | 'unknown'

export function readSettingsUiState(doc: Document = document): SettingsUiState {
  const frame = doc.querySelector('div[class$="_frame"]')
  if (frame === null || frame.childElementCount === 0)
    return 'unknown'
  if (doc.querySelector('[data-slot="sidebar"]') === null)
    return 'unknown'
  const slot = doc.querySelector<HTMLElement>('[data-slot="sidebar.settings"]')
  if (slot === null || slot.childElementCount === 0)
    return 'missing'
  return slot.getAttribute('data-plugin') === 'dsh-tauri-ui' ? 'fallback-only' : 'ready'
}

export function isRequiredSettingsUiMissing(state: SettingsUiState): boolean {
  return state === 'missing' || state === 'fallback-only'
}

export function useRequiredSettingsUiMissing(enabled: boolean): boolean {
  const [missing, setMissing] = useState(false)

  useEffect(() => {
    if (!enabled) {
      const reset = window.setTimeout(() => {
        setMissing(false)
      }, 0)
      return () => {
        window.clearTimeout(reset)
      }
    }
    let timer: number | undefined
    const check = () => {
      timer = undefined
      setMissing(isRequiredSettingsUiMissing(readSettingsUiState()))
    }
    const schedule = () => {
      if (timer === undefined)
        timer = window.setTimeout(check, 1000)
    }
    schedule()
    const observer = new MutationObserver(schedule)
    observer.observe(document.documentElement, { childList: true, subtree: true })
    return () => {
      if (timer !== undefined)
        window.clearTimeout(timer)
      observer.disconnect()
    }
  }, [enabled])

  return enabled && missing
}
