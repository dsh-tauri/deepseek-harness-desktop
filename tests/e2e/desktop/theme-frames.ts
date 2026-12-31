import { expect } from 'vitest'

export interface ThemeFrame {
  /** 文档画布色：body 不透明时取 body；darwin 的透明 frame 形态取中间列，插件装载完成前取 boot 页自绘底色。 */
  canvas: string
  /** 壳层 host 的 data-theme 与启动配色；启动/预装屏由壳层自己画，画布色取不到。 */
  hostTheme: string | null
  startup: string
  /** body 自身的背景色；darwin 下它按设计是透明的（见 recordThemeFrames 注释）。 */
  body: string
  scheme: string
  source: string | undefined
  /** 采样发生在哪个文档：壳层引导页与 DSH 文档的区别只能靠它分辨。 */
  url: string
  ready: string
}

declare global {
  interface Window {
    __dshThemeFrames: ThemeFrame[]
  }
}

/**
 * 主题帧采样器。
 *
 * 整段必须自包含：`page.addInitScript(fn)` 只把 fn 自身序列化进页面，
 * 任何外部辅助函数在页面里都是未定义的（曾因此让采样循环首帧即抛、录到 0 帧）。
 *
 * 画布色取「视口中心实际叠出来的那一层」：darwin 桌面形态下 DSH 把 frame 画成
 * 透明让窗口 vibrancy 透到侧栏，中间列自己涂 --dsw-alias-bg-base
 * （ui-layout/AppFrame.module.css）。插件装载完成前上游 BootPage 在 #root 下
 * 铺满视口，用 --dsw-alias-bg-base / --dsh-boot-bg 画同一画布底色，
 * 因此 body 透明时先取中间列，未挂载时取 `[data-dsh-boot]`，不能把装载期误判成空画布。
 */
export function recordThemeFrames(): void {
  const doc = window.document
  const frames: ThemeFrame[] = []
  Object.assign(window, { __dshThemeFrames: frames })

  function opaque(color: string): boolean {
    if (!color || color === 'transparent')
      return false
    const match = /^rgba?\(([^)]+)\)$/u.exec(color)
    if (!match)
      return true
    const parts = match[1].split(',').map(part => part.trim())
    return parts.length < 4 || Number(parts[3]) > 0
  }

  function collect(): ThemeFrame {
    const body = doc.body
    const bodyColor = body ? window.getComputedStyle(body).backgroundColor : ''
    let canvas = ''
    if (bodyColor && opaque(bodyColor)) {
      canvas = bodyColor
    }
    else {
      const center = doc.querySelector('[class*="centerCol"]')
      const layer = center ?? doc.querySelector('[data-dsh-boot]')
      canvas = layer ? window.getComputedStyle(layer).backgroundColor : ''
    }
    const host = doc.querySelector('[data-dsh-shell-host]')
    return {
      canvas,
      body: bodyColor,
      hostTheme: host?.getAttribute('data-theme') ?? null,
      startup: host ? window.getComputedStyle(host).getPropertyValue('--color-startup').trim() : '',
      scheme: window.getComputedStyle(doc.documentElement).colorScheme,
      source: doc.documentElement.dataset.dsThemeSource,
      url: window.location.href,
      ready: doc.readyState,
    }
  }

  function sample(): void {
    try {
      if (doc.body) {
        const frame = collect()
        if (JSON.stringify(frames.at(-1)) !== JSON.stringify(frame))
          frames.push(frame)
      }
    }
    catch (error) {
      console.error('[theme-frames] sample failed', error)
    }
    finally {
      requestAnimationFrame(sample)
    }
  }

  requestAnimationFrame(sample)
}

/**
 * 校验采集到的画布帧。
 *
 * - 任何一帧只要画出了实色画布，就必须是持久主题色：既拦反色闪屏，也拦其它错色；
 * - 空串表示该帧尚未建立可采样的画布层（body 透明且没有中间列或 boot 页），
 *   因此只允许出现在"未落定"的帧里；
 * - 文档进入 complete 之后必须已经画出持久主题色（含插件装载期的 boot 页底色）。
 */
/**
 * 页面侧读画布色：与采样器同一套规则（body 不透明取 body，darwin 的透明
 * frame 形态取中间列，插件装载完成前取 boot 页）。必须自包含，会被 page.evaluate 序列化进页面。
 */
export function readCanvas(): string {
  const doc = window.document
  const body = doc.body
  const bodyColor = body ? window.getComputedStyle(body).backgroundColor : ''
  const opaque = (color: string): boolean => {
    if (!color || color === 'transparent')
      return false
    const match = /^rgba?\(([^)]+)\)$/u.exec(color)
    if (!match)
      return true
    const parts = match[1].split(',').map(part => part.trim())
    return parts.length < 4 || Number(parts[3]) > 0
  }
  if (bodyColor && opaque(bodyColor))
    return bodyColor
  const center = doc.querySelector('[class*="centerCol"]')
  if (center)
    return window.getComputedStyle(center).backgroundColor
  const boot = doc.querySelector('[data-dsh-boot]')
  return boot ? window.getComputedStyle(boot).backgroundColor : ''
}

export function expectThemeCanvas(frames: ThemeFrame[], expected: string, label: string): void {
  const painted = frames.filter(frame => frame.canvas !== '' && frame.canvas !== expected)
  expect(painted, `${label}不能出现非持久主题的画布帧；异常帧=${JSON.stringify(painted)}`).toEqual([])
  const settled = frames.filter(frame => frame.ready === 'complete')
  expect(settled.length, `${label}必须采集到文档加载完成后的画布帧`).toBeGreaterThan(0)
  expect(
    settled.filter(frame => frame.canvas !== expected),
    `${label}落定后画布必须是持久主题色；异常帧=${JSON.stringify(settled.filter(frame => frame.canvas !== expected))}`,
  ).toEqual([])
}
