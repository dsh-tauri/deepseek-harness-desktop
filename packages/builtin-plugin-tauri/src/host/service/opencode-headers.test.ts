import type { HostContext, PiAiRequestHeaderContext, PiAiRequestHeadersListener } from '../types'
import { describe, expect, it } from 'vitest'
import { applyOpenCodeSessionHeader, isOpenCodeRoute, OPENCODE_SESSION_HEADER, registerOpenCodeSessionHeader } from './opencode-headers'

function registered() {
  let listener: PiAiRequestHeadersListener | undefined
  const ctx = {
    on(event: string, candidate: PiAiRequestHeadersListener) {
      expect(event).toBe('llm-pi-ai/request-headers')
      listener = candidate
      return () => {
        listener = undefined
      }
    },
  } as unknown as Pick<HostContext, 'on'>
  const dispose = registerOpenCodeSessionHeader(ctx)
  return {
    prepare(request: PiAiRequestHeaderContext, configured: Record<string, string>) {
      const headers = new Headers()
      for (const [name, value] of Object.entries(configured))
        headers.set(name, value)
      let nextCalls = 0
      const result = listener!(Object.freeze({ ...request }), headers, () => {
        nextCalls += 1
        return headers
      })
      expect(nextCalls).toBe(1)
      return Object.fromEntries(result)
    },
    isRegistered: () => listener !== undefined,
    dispose,
  }
}

const openCodeGo: PiAiRequestHeaderContext = {
  provider: 'opencode-go',
  model: 'kimi-k2',
  baseURL: 'https://opencode.ai/zen/go/v1',
  sessionId: 'session-123',
}

describe('opencode 会话请求头适配', () => {
  it('按 provider id（含自定义网关）或官方 opencode.ai 主机识别 OpenCode 路由', () => {
    expect(isOpenCodeRoute('opencode-go', 'https://example.com')).toBe(true)
    expect(isOpenCodeRoute('OpenCode', undefined)).toBe(true)
    expect(isOpenCodeRoute('custom', 'https://opencode.ai/zen/go/v1')).toBe(true)
    expect(isOpenCodeRoute('custom', 'https://api.opencode.ai/v1')).toBe(true)
    expect(isOpenCodeRoute('deepseek', 'https://api.deepseek.com')).toBe(false)
    expect(isOpenCodeRoute('custom', 'https://opencode.ai.evil.com/v1')).toBe(false)
    expect(isOpenCodeRoute('custom', 'not a url')).toBe(false)
    expect(isOpenCodeRoute(undefined, undefined)).toBe(false)
  })

  it('相同 OpenCode 配置下注入稳定的会话头并保留配置头', () => {
    const flow = registered()
    const configured = {
      'Authorization': 'Bearer test-key',
      'X-Organization': 'team-a',
      'x-deepseek-harness-session-id': 'stale-session',
    }
    const first = flow.prepare(openCodeGo, configured)
    const second = flow.prepare(openCodeGo, configured)

    expect(first).toEqual({
      'authorization': 'Bearer test-key',
      'x-organization': 'team-a',
      [OPENCODE_SESSION_HEADER]: 'session-123',
    })
    expect(second).toEqual(first)
  })

  it('不向非 OpenCode 路由或缺少会话的请求注入会话头', () => {
    const flow = registered()
    const customHeaders = { 'x-deepseek-harness-session-id': 'configured-by-user' }

    expect(flow.prepare({ ...openCodeGo, provider: 'deepseek', baseURL: 'https://api.deepseek.com' }, customHeaders)).toEqual({
      [OPENCODE_SESSION_HEADER]: 'configured-by-user',
    })
    expect(flow.prepare({ ...openCodeGo, sessionId: undefined }, { 'X-Organization': 'team-a' })).toEqual({
      'x-organization': 'team-a',
    })
  })

  it('卸载插件时移除监听', () => {
    const flow = registered()
    expect(flow.isRegistered()).toBe(true)
    flow.dispose()
    expect(flow.isRegistered()).toBe(false)
  })

  it('直接调用适配函数只改写 OpenCode 请求的 Headers 副本', () => {
    const headers = new Headers({ 'X-Organization': 'team-a' })
    applyOpenCodeSessionHeader(openCodeGo, headers)
    expect(headers.get(OPENCODE_SESSION_HEADER)).toBe('session-123')

    const plain = new Headers({ 'X-Organization': 'team-a' })
    applyOpenCodeSessionHeader({ ...openCodeGo, baseURL: 'https://api.example.com', provider: 'example' }, plain)
    expect(plain.has(OPENCODE_SESSION_HEADER)).toBe(false)
  })
})
