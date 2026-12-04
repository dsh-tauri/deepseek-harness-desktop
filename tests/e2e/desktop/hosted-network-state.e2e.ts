import type { Page } from 'playwright'
import { beforeAll, describe, expect, it } from 'vitest'
import { waitHealthy } from '../setup/harness'
import { ASSEMBLY_TIMEOUT_MS, collectPageErrors, completePreinstall, pageErrors, shellAppScope, WINDOW_TIMEOUT_MS } from '../setup/shell'

const app = shellAppScope()

beforeAll(async () => {
  await completePreinstall(app.get().window.page, ASSEMBLY_TIMEOUT_MS)
}, ASSEMBLY_TIMEOUT_MS)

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
    socket.on('framesreceived', ({ payload }) => {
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

/** 主框架被壳层覆写；子框架仍读宿主真实状态，用来证明确实模拟出了离线宿主。 */
function platformOnline(page: Page): Promise<boolean | undefined> {
  return page.evaluate(() => {
    const frame = document.createElement('iframe')
    frame.src = 'about:blank'
    frame.style.display = 'none'
    document.body.appendChild(frame)
    const value = frame.contentWindow?.navigator.onLine
    frame.remove()
    return value
  })
}

describe('hosted Harness network state', () => {
  it('establishes the first connection generation while the host reports offline', async () => {
    const shell = app.get()
    const page = shell.window.page
    await waitHealthy(page)
    await page.context().addInitScript(collectPageErrors)
    const cdp = await page.context().newCDPSession(page)
    try {
      // 只改页面看到的网络状态，不阻断真实网络：Host 仍可由本机回环连通（issue #1651）。
      await cdp.send('Network.enable')
      await cdp.send('Network.overrideNetworkState', {
        offline: true,
        latency: 0,
        downloadThroughput: -1,
        uploadThroughput: -1,
      })
      let generation = 0
      const traces = traceMuxSockets(page, () => generation)
      generation += 1
      await page.reload({ waitUntil: 'domcontentloaded' })
      await page.locator('div[class$="_frame"]').waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
      await expect.poll(() => page.evaluate(() => navigator.onLine), {
        timeout: WINDOW_TIMEOUT_MS,
        message: '127.0.0.1 的 Harness 文档必须由壳层覆写为在线，不能继承宿主的离线判定',
      }).toBe(true)
      expect(await platformOnline(page), '宿主环境必须仍处于离线，证明覆写只作用于 Harness 文档').toBe(false)
      await expect.poll(() => firstGenerationReady(traces, generation), {
        timeout: WINDOW_TIMEOUT_MS,
        message: '平台离线时连接循环仍须建立首个 $events 连接代际',
      }).toBe(true)
      expect(await pageErrors(page), '离线覆写后的 Harness 启动不应产生页面异常').toEqual([])
    }
    finally {
      await cdp.send('Network.overrideNetworkState', {
        offline: false,
        latency: 0,
        downloadThroughput: -1,
        uploadThroughput: -1,
      }).catch(() => undefined)
      await cdp.detach().catch(() => undefined)
    }
  })
})
