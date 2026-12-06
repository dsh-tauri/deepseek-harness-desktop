import type { Buffer } from 'node:buffer'
import type { Page } from 'playwright'
import { beforeAll, describe, expect, it } from 'vitest'
import { waitHealthy } from '../setup/harness'
import { ASSEMBLY_TIMEOUT_MS, collectPageErrors, completePreinstall, pageErrors, shellAppScope, WINDOW_TIMEOUT_MS } from '../setup/shell'

const app = shellAppScope()

beforeAll(async () => {
  await completePreinstall(app.get().window.page, ASSEMBLY_TIMEOUT_MS)
}, ASSEMBLY_TIMEOUT_MS + 120_000)

interface MuxFrame {
  type?: string
  streamId?: string
  endpoint?: string
  value?: { type?: string }
}

interface MuxSocketTrace {
  generation: number
  sent: MuxFrame[]
  received: MuxFrame[]
}

function parseFrame(payload: string | Buffer): MuxFrame | undefined {
  try {
    return JSON.parse(typeof payload === 'string' ? payload : payload.toString('utf8')) as MuxFrame
  }
  catch {
    return undefined
  }
}

/** 只观察 reload 之后新建的 WebSocket，避免把旧文档的帧算进本轮代际。 */
function traceMuxSockets(page: Page, generation: () => number): MuxSocketTrace[] {
  const traces: MuxSocketTrace[] = []
  page.on('websocket', (socket) => {
    const trace: MuxSocketTrace = { generation: generation(), sent: [], received: [] }
    traces.push(trace)
    socket.on('framesent', ({ payload }) => {
      const frame = parseFrame(payload)
      if (frame)
        trace.sent.push(frame)
    })
    socket.on('framereceived', ({ payload }) => {
      const frame = parseFrame(payload)
      if (frame)
        trace.received.push(frame)
    })
  })
  return traces
}

/** `$events` 的 ready 回帧是 Host 连接代际真正建立的唯一凭证。 */
function firstGenerationReady(traces: MuxSocketTrace[], generation: number): boolean {
  return traces.some((trace) => {
    if (trace.generation !== generation)
      return false
    const open = trace.sent.find(frame => frame.type === 'open' && frame.endpoint === '$events')
    if (open?.streamId === undefined)
      return false
    return trace.received.some(frame => frame.type === 'item' && frame.streamId === open.streamId && frame.value?.type === 'ready')
  })
}

/** 模拟无网络探测能力的宿主：平台级 `navigator.onLine` 恒为 false，且不发 online 事件。 */
function simulateOfflinePlatform(): void {
  try {
    Object.defineProperty(Navigator.prototype, 'onLine', {
      configurable: true,
      get: () => false,
    })
  }
  catch {}
}

function probeNetworkState(): { own: boolean, online: boolean, prototypeOnline: boolean | undefined } {
  const descriptor = Object.getOwnPropertyDescriptor(Navigator.prototype, 'onLine')
  let prototypeOnline: boolean | undefined
  try {
    prototypeOnline = descriptor?.get?.call(navigator)
  }
  catch {}
  return {
    own: Object.hasOwn(navigator, 'onLine'),
    online: navigator.onLine,
    prototypeOnline,
  }
}

describe('hosted Harness network state', () => {
  it('establishes the first connection generation while the host reports offline', async () => {
    const shell = app.get()
    const page = shell.window.page
    await waitHealthy(page)
    await page.context().addInitScript(collectPageErrors)
    await page.context().addInitScript(simulateOfflinePlatform)
    let generation = 0
    const traces = traceMuxSockets(page, () => generation)
    generation += 1
    await page.reload({ waitUntil: 'domcontentloaded' })
    await page.locator('div[class$="_frame"]').waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
    const network = await page.evaluate(probeNetworkState)
    expect(network.online, '127.0.0.1 的 Harness 文档必须由壳层覆写为在线').toBe(true)
    expect(network.own, '壳层覆写必须定义在 navigator 实例上').toBe(true)
    expect(network.prototypeOnline, '宿主平台必须仍报告离线，证明本轮确实在离线环境下启动').toBe(false)
    const childOwn = await page.evaluate(() => {
      const frame = document.createElement('iframe')
      frame.src = 'about:blank'
      document.body.appendChild(frame)
      const own = frame.contentWindow === null ? true : Object.hasOwn(frame.contentWindow.navigator, 'onLine')
      frame.remove()
      return own
    })
    expect(childOwn, '实例覆写不能被其它 frame 继承').toBe(false)
    await expect.poll(() => firstGenerationReady(traces, generation), {
      timeout: WINDOW_TIMEOUT_MS,
      message: '平台离线时连接循环仍须建立首个 $events 连接代际',
    }).toBe(true)
    expect(await pageErrors(page), '离线覆写后的 Harness 启动不应产生页面异常').toEqual([])
  })
})
