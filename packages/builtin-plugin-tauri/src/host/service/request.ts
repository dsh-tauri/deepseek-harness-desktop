import type { Middleware } from 'h3'
import type { IncomingMessage } from 'node:http'
import type { TLSSocket } from 'node:tls'
import { getServerContext } from 'dsh-h3/utils'

const LOCALHOST_IPS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1'])
const MUTATION_METHODS = new Set(['POST', 'PUT', 'PATCH', 'DELETE'])

/**
 * 旧内核 connection 暴露的请求闸门。
 *
 * 0.2.3-alpha.3 起 webServer 在注册路由时按 `auth`（缺省 `required`）统一鉴权，请求到达中间件前
 * 已由内核 connection 插件判定；旧内核没有这套机制，仍提供 `requestRejection`。
 */
interface LegacyConnectionGate {
  requestRejection?: (request: IncomingMessage) => number | undefined
}

function rejectionPayload(rejection: number): { error: string } {
  return { error: rejection === 401 ? 'unauthorized' : rejection === 503 ? 'unavailable' : 'forbidden' }
}

/**
 * 路由守卫：转发旧内核的鉴权结论，并拒绝跨源/非本机的写操作。
 *
 * 这里只调用 `requestRejection`，不碰 `connection.admit`：admit 会读取嵌套服务
 * `connection.authentication`，从插件侧请求上下文调用时会被 cordis 的 inject 检查拒绝，
 * 把已经由宿主鉴权通过的路由打成 500。
 */
export const guard: Middleware = async (event, next) => {
  const ctx = getServerContext(event)
  const req = event.runtime?.node?.req as IncomingMessage | undefined

  if (!req) {
    event.res.status = 403
    return { error: 'forbidden' }
  }

  const connection = (ctx as unknown as { connection?: LegacyConnectionGate }).connection
  const rejection = connection?.requestRejection?.(req)
  if (rejection !== undefined) {
    event.res.status = rejection
    return rejectionPayload(rejection)
  }

  if (MUTATION_METHODS.has(event.req.method)) {
    if (!LOCALHOST_IPS.has(req.socket.remoteAddress ?? '')) {
      event.res.status = 403
      return { error: 'Change operation is limited to local machine (127.0.0.1) calls only' }
    }
    if (req.headers.origin !== undefined) {
      const origin = URL.parse(req.headers.origin)
      const localOrigin = URL.parse(`${(req.socket as TLSSocket).encrypted ? 'https' : 'http'}://${req.headers.host}`)
      if (!origin || !req.headers.host || origin.origin !== localOrigin?.origin) {
        event.res.status = 403
        return { error: 'cross-origin-request' }
      }
    }
  }

  try {
    return await next()
  }
  catch (error) {
    ctx.logger?.error(`[dsh-tauri] Routing processing failed: ${error instanceof Error ? error.stack ?? error.message : String(error)}`)
    throw error
  }
}
