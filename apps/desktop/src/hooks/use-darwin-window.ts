import { getCurrentWindow } from '@tauri-apps/api/window'
import { useEffect } from 'react'
import { isDarwinDesktop } from '@/utils/window-frame'

/**
 * macOS 壳层不渲染导航栏，窗口行为要自己接管：
 * - 文档的 `[data-window-drag]` 行提供拖拽几何，带 4pt 阈值后再交原生拖拽；
 * - 双击拖拽区按系统「双击标题栏」偏好缩放/最小化（官方由原生标题栏承担）；
 * - 原生外观跟随文档 `data-theme`，否则暗色侧栏叠亮色磨砂会洗成一片灰。
 */
export function useDarwinWindow(): void {
  // macOS 不渲染壳层导航栏，拖拽几何只剩文档自己的 chrome 行（`[data-window-drag]`）。
  // 壳层按同一份几何接管两件事：
  // 1) 悬在 drag 区域的按住拖动 → 交原生拖拽；带 4pt 阈值，避免把单击/双击吞掉。
  // 2) 双击顶栏 → 按系统「双击标题栏」偏好执行缩放/最小化（官方是原生标题栏在做）。
  useEffect(() => {
    if (!isDarwinDesktop())
      return
    const regionOf = (event: Event): string => {
      for (const node of event.composedPath()) {
        if (!(node instanceof Element))
          continue
        const value = getComputedStyle(node).getPropertyValue('-webkit-app-region').trim()
        if (value === 'drag' || value === 'no-drag')
          return value
      }
      return ''
    }
    let origin: { x: number, y: number } | null = null
    const stopTracking = (): void => {
      origin = null
      document.removeEventListener('pointermove', onPointerMove, true)
      document.removeEventListener('pointerup', stopTracking, true)
      document.removeEventListener('pointercancel', stopTracking, true)
    }
    function onPointerMove(event: PointerEvent): void {
      if (origin === null)
        return
      if (event.buttons === 0) {
        stopTracking()
        return
      }
      if (Math.hypot(event.clientX - origin.x, event.clientY - origin.y) < 4)
        return
      stopTracking()
      void getCurrentWindow().startDragging().catch(() => {})
    }
    const onPointerDown = (event: PointerEvent): void => {
      stopTracking()
      if (event.button !== 0 || regionOf(event) !== 'drag')
        return
      origin = { x: event.clientX, y: event.clientY }
      document.addEventListener('pointermove', onPointerMove, true)
      document.addEventListener('pointerup', stopTracking, true)
      document.addEventListener('pointercancel', stopTracking, true)
    }
    const onDoubleClick = (event: MouseEvent): void => {
      if (regionOf(event) !== 'drag')
        return
      const action = (window as unknown as { __DSH_DOUBLE_CLICK_ACTION__?: string }).__DSH_DOUBLE_CLICK_ACTION__ ?? 'maximize'
      if (action === 'none')
        return
      event.preventDefault()
      const current = getCurrentWindow()
      void (action === 'minimize' ? current.minimize() : current.toggleMaximize()).catch(() => {})
    }
    document.addEventListener('pointerdown', onPointerDown, true)
    document.addEventListener('dblclick', onDoubleClick, true)
    return () => {
      stopTracking()
      document.removeEventListener('pointerdown', onPointerDown, true)
      document.removeEventListener('dblclick', onDoubleClick, true)
    }
  }, [])

  // 磨砂材质跟随原生窗口外观，而 DSH 文档的亮/暗由它自己的 `data-theme` 决定。
  // 两者不同源就会出现「暗色侧栏叠在亮色磨砂上，洗成一片灰」。这里把文档主题同步到
  // 原生外观（官方客户端由 nativeTheme 承担这件事）。
  useEffect(() => {
    if (!isDarwinDesktop())
      return
    let applied: string | null = null
    const sync = (): void => {
      const theme = document.documentElement.dataset.theme
      if (theme !== 'light' && theme !== 'dark')
        return
      if (theme === applied)
        return
      applied = theme
      void getCurrentWindow().setTheme(theme).catch(() => {
        applied = null
      })
    }
    sync()
    // DSH 文档可能在壳层挂载之后才写入 data-theme，前几秒补一次轮询兜底。
    const timer = window.setInterval(sync, 300)
    const stop = window.setTimeout(() => window.clearInterval(timer), 6000)
    const observer = new MutationObserver(sync)
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    return () => {
      window.clearInterval(timer)
      window.clearTimeout(stop)
      observer.disconnect()
    }
  }, [])
}
