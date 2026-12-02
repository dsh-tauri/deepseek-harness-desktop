import type { Middleware } from 'h3'
import type { IncomingMessage } from 'node:http'
import type { TLSSocket } from 'node:tls'
import type { ConnectionGate } from '../types'

const LOCALHOST_IPS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1'])
const MUTATION_METHODS = new Set(['POST', 'PUT', 'PATCH', 'DELETE'])

/** 守卫只依赖连接服务与日志，宿主插件把自己的 ctx 传进来，避免使用内核 WebServer 实例上下文。 */
export interface GuardHost {
  readonly connection?: ConnectionGate
  readonly logger?: { error: (message: string) => void }
}

export function createGuard(ctx: GuardHost): Middleware {
  return async (event, next) => {
    const req = event.runtime?.node?.req as IncomingMessage | undefined

    if (!req) {
      event.res.status = 403
      return { error: 'forbidden' }
    }

    const connection = ctx.connection
    const admission = connection?.admit({ headers: req.headers, socket: { destroyed: req.socket.destroyed } })
    if (admission !== undefined && 'rejection' in admission) {
      event.res.status = admission.rejection
      return { error: admission.rejection === 401 ? 'unauthorized' : admission.rejection === 503 ? 'unavailable' : 'forbidden' }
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
}
