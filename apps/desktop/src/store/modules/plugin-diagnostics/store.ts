import type { PluginDiagnosticsResult, PluginDiagnosticsSuccess } from './types'
import { emitTo } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { defineStore } from 'valtio-define'
import { isPluginDiagnosticsResult, PLUGIN_DIAGNOSTICS_REQUEST } from './types'

const REQUEST_TIMEOUT_MS = 5000

let requestSeq = 0
let timeout: ReturnType<typeof setTimeout> | undefined

function clearTimeoutRef(): void {
  if (timeout !== undefined) {
    clearTimeout(timeout)
    timeout = undefined
  }
}

export const pluginDiagnostics = defineStore({
  state: () => ({
    pending: false,
    requestId: '',
    snapshot: null as PluginDiagnosticsSuccess | null,
    error: '',
  }),
  actions: {
    request() {
      clearTimeoutRef()
      const requestId = `plugin-diagnostics-${Date.now()}-${++requestSeq}`
      this.requestId = requestId
      this.pending = true
      this.error = ''
      this.snapshot = null
      timeout = setTimeout(() => {
        timeout = undefined
        if (this.requestId !== requestId || !this.pending)
          return
        this.pending = false
        this.error = 'timeout'
      }, REQUEST_TIMEOUT_MS)
      void emitTo({ kind: 'Window', label: getCurrentWindow().label }, PLUGIN_DIAGNOSTICS_REQUEST, { requestId }).catch((error: unknown) => {
        if (this.requestId !== requestId)
          return
        clearTimeoutRef()
        this.pending = false
        this.error = error instanceof Error ? error.message : String(error)
      })
    },
    accept(payload: unknown) {
      if (!isPluginDiagnosticsResult(payload) || payload.requestId !== this.requestId)
        return
      clearTimeoutRef()
      this.pending = false
      this.error = payload.ok ? '' : payload.error
      this.snapshot = payload.ok ? payload : null
    },
  },
})

export type PluginDiagnosticsStore = typeof pluginDiagnostics
export type { PluginDiagnosticsResult }
