import type { Context } from '@deepseek-ai/cordis'
import type { ConnectionAuthentication } from '@deepseek-ai/dsh-client-connection'
import type { Middleware } from 'h3'
import type { IncomingMessage } from 'node:http'
import type { TLSSocket } from 'node:tls'
import type { ConnectionGate } from '../types'
import { getServerContext } from 'dsh-h3/utils'

const LOCALHOST_IPS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1'])
const MUTATION_METHODS = new Set(['POST', 'PUT', 'PATCH', 'DELETE'])
const INJECT_ERROR = 'without inject'

/** 插件上下文里可用的认证子服务；只在请求上下文的 admit 被 inject 检查拒绝后使用。 */
export interface GuardFallback {
  authenticate: ConnectionAuthentication['authenticate']
}

function isInjectError(error: unknown): boolean {
  return error instanceof Error && error.message.includes(INJECT_ERROR)
}

function makeGuard(fallback?: GuardFallback): Middleware {
  return async (event, next) => {
    const ctx = getServerContext(event)
    const req = event.runtime?.node?.req as IncomingMessage | undefined

    if (!req) {
      event.res.status = 403
      return { error: 'forbidden' }
    }

    const connection = ctx.connection as ConnectionGate | undefined
    const request = { headers: req.headers, socket: { destroyed: req.socket.destroyed } }
    let admission
    try {
      admission = connection?.admit(request)
    }
    catch (error) {
      // macOS 上 event.context.__host_instance 可能指向内核实例上下文，缺少 connection.authentication
      // 的 inject。admit 在抛错前已完成 Host/Origin 校验，因此这里直接复用认证子服务完成凭据校验；
      // Linux/Windows 仍走上面的请求上下文。
      if (fallback === undefined || !isInjectError(error))
        throw error
      admission = fallback.authenticate(request)
    }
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

export const guard: Middleware = makeGuard()

/**
 * 用插件上下文里的 `connection.authentication` 为请求上下文补一个认证兜底，避免
 * macOS 上 `event.context.__host_instance` 指向缺少该 inject 的内核上下文。
 *
 * @param ctx - 插件上下文，通过 `get` 读取认证子服务。
 * @returns 带兜底的请求守卫。
 */
export function createGuard(ctx: Pick<Context, 'get'>): Middleware {
  return makeGuard(ctx.get('connection.authentication') as GuardFallback | undefined)
}
