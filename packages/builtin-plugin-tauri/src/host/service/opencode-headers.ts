import type { HostContext, PiAiRequestHeaderContext } from '../types'

export const OPENCODE_SESSION_HEADER = 'x-deepseek-harness-session-id'

export function isOpenCodeRoute(provider: unknown, baseURL: unknown): boolean {
  // pi-ai 按 provider id 选择 OpenCode 适配；opencode-go 配置自定义网关/代理时仍属于该提供方，
  // 所以 provider 前缀是主判据，再以官方 opencode.ai 主机兜底覆盖自定义 provider id 指向官方网关的配置。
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
