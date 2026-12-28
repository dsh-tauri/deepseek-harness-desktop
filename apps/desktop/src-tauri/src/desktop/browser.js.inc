(() => {
  // issue #1651：无 NetworkManager 的宿主会让 Chromium 恒定回报离线且不再派发 online 事件，
  // 核心连接循环会永久等待。本机 Harness 由壳持有，浏览器的网络状态不代表它的可达性。
  if (typeof location !== 'undefined' && location.hostname === '127.0.0.1') {
    try { Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => true }) }
    catch {}
  }

  const ipc = window.__TAURI_INTERNALS__
  const TauriNotification = window.Notification
  if (typeof TauriNotification === 'function' && typeof TauriNotification.prototype?.close !== 'function') {
    // issue #1846：Tauri 只发不存 ID。各窗口随机起号，用负数避开内置会话通知的正数 ID。
    let nextId = crypto.getRandomValues(new Int32Array(1))[0]
    class DesktopNotification {
      #id = nextId++ | 0x80000000
      #plugin = window.__DSH_NOTIFICATIONS_AVAILABLE__ === true ? 'notifications' : 'notification'
      #delivery

      constructor(title, options) {
        this.#delivery = ipc.invoke(`plugin:${this.#plugin}|notify`, {
          options: { ...options, title, id: this.#id },
        }).catch((error) => {
          console.warn('Desktop notification failed', error)
          this.onerror?.(new Event('error'))
          return false
        })
      }

      close() {
        const delivery = this.#delivery
        if (!delivery) return
        this.#delivery = undefined
        delivery.then(async (sent) => {
          if (sent === false) return
          try {
            await ipc.invoke(`plugin:${this.#plugin}|remove_active`, { notifications: [{ id: this.#id }] })
          }
          catch (error) {
            this.#delivery = delivery
            console.warn('Desktop notification close failed', error)
            return
          }
          this.onclose?.(new Event('close'))
        })
      }
    }

    window.Notification = Object.setPrototypeOf(DesktopNotification, TauriNotification)
  }

  const listeners = new Map()
  let subscription

  function subscribe() {
    if (!subscription) {
      const handler = ipc.transformCallback(({ payload }) => {
        for (const listener of [...(listeners.get(payload.lease) ?? [])]) {
          try { listener(payload.url) }
          catch (error) { console.error('Desktop browser link handler failed', error) }
        }
      })
      subscription = ipc.invoke('plugin:event|listen', {
        event: 'dsh-browser-open-requested',
        target: { kind: 'Webview', label: ipc.metadata.currentWebview.label },
        handler,
      }).catch((error) => {
        ipc.unregisterCallback(handler)
        subscription = undefined
        throw error
      })
    }
    return subscription
  }


  // 上游 desktop 运行时的两座原生桥：键盘输入经 electron-rs 主进程捕获验证，
  // 偏好读写走同一个单写者协调器；未标记 data-platform 的文档停留在 web 运行时。
  function platformMarked() {
    return typeof document !== 'undefined' && Boolean(document.documentElement.dataset.platform)
  }

  function shortcutsBridge(ipc) {
    const webviewLabel = () => ipc.metadata.currentWebview.label
    function listen(event, dispatch) {
      const handler = ipc.transformCallback(({ payload }) => dispatch(payload))
      return ipc.invoke('plugin:event|listen', {
        event,
        target: { kind: 'Webview', label: webviewLabel() },
        handler,
      }).catch((error) => {
        ipc.unregisterCallback(handler)
        throw error
      })
    }
    const keyboardListeners = new Set()
    let keyboardReady
    function ensureKeyboard() {
      if (!keyboardReady) {
        keyboardReady = listen('dsh-shortcuts-input', (input) => {
          // 输入事件全局广播：只有焦点窗口的文档消费，等价于按窗口路由。
          if (!document.hasFocus()) return
          for (const listener of [...keyboardListeners]) {
            try { listener(input) }
            catch (error) { console.error('Desktop keyboard listener failed', error) }
          }
        })
      }
      return keyboardReady
    }
    const changeListeners = new Set()
    let changeReady
    function ensureChanged() {
      if (!changeReady) {
        changeReady = listen('dsh-shortcuts-changed', (snapshot) => {
          for (const listener of [...changeListeners]) {
            try { listener(snapshot) }
            catch (error) { console.error('Desktop shortcuts listener failed', error) }
          }
        })
      }
      return changeReady
    }
    return {
      keyboard: {
        subscribe(listener) {
          keyboardListeners.add(listener)
          void ensureKeyboard().catch(error => console.error('Desktop keyboard bridge unavailable', error))
          return () => keyboardListeners.delete(listener)
        },
        closeWindow(revision) {
          return ipc.invoke('shortcuts_close_window', { revision })
        },
      },
      shortcuts: {
        get(definitions) {
          return ipc.invoke('shortcuts_get', { definitions })
        },
        edit(edit, revision) {
          return ipc.invoke('shortcuts_edit', { edit, revision })
        },
        subscribe(listener) {
          changeListeners.add(listener)
          void ensureChanged().catch(error => console.error('Desktop shortcuts bridge unavailable', error))
          return () => changeListeners.delete(listener)
        },
        recording(active) {
          return ipc.invoke('shortcuts_recording', { active })
        },
      },
    }
  }

  // 文档未标记平台（Web / Windows / Linux 视图）时不暴露两个 namespace，
  // 让上游客户端继续走 web 运行时；判定发生在读取时，与初始化脚本顺序无关。
  function installShortcutNamespaces(target, ipc) {
    const api = shortcutsBridge(ipc)
    for (const name of ['keyboard', 'shortcuts']) {
      Object.defineProperty(target, name, {
        enumerable: true,
        configurable: true,
        get: () => (platformMarked() ? api[name] : undefined),
      })
    }
  }

  window.dshDesktop = {
    ...window.dshDesktop,
    protocolVersion: 1,
    deviceInfo: async () => navigator.userAgent,
    browser: {
      async acquire(workspace) {
        await subscribe()
        return ipc.invoke('acquire_browser_guest', { workspace })
      },
      async release(lease) {
        await ipc.invoke('release_browser_guest', { lease })
        listeners.delete(lease)
      },
      onOpenRequested(lease, listener) {
        let callbacks = listeners.get(lease)
        if (!callbacks) {
          callbacks = new Set()
          listeners.set(lease, callbacks)
        }
        callbacks.add(listener)
        return () => {
          callbacks.delete(listener)
          if (!callbacks.size && listeners.get(lease) === callbacks)
            listeners.delete(lease)
        }
      },
    },
  }

  installShortcutNamespaces(window.dshDesktop, ipc)
})()
