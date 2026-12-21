import type { HostContext, PiAiRequestHeaderContext } from '../types'

export const OPENCODE_SESSION_HEADER = 'x-deepseek-harness-session-id'

export function isOpenCodeRoute(provider: unknown, baseURL: unknown): boolean {
  if (typeof provider === 'string' && provider.toLowerCase().startsWith('opencode'))
    return true
  if (typeof baseURL !== 'string')
    return false
  try {
    const host = new URL(baseURL).hostname.toLowerCase()
    return host === 'opencode.ai' || host.endsWith('.opencode.ai')
  }
  catch {
    return false
  }
}

export function applyOpenCodeSessionHeader(request: PiAiRequestHeaderContext, headers: Headers): void {
  if (request.sessionId === undefined || !isOpenCodeRoute(request.provider, request.baseURL))
    return
  headers.set(OPENCODE_SESSION_HEADER, String(request.sessionId))
}

export function registerOpenCodeSessionHeader(ctx: Pick<HostContext, 'on'>): () => void {
  return ctx.on('llm-pi-ai/request-headers', (request, headers, next) => {
    applyOpenCodeSessionHeader(request, headers)
    return next()
  })
}
