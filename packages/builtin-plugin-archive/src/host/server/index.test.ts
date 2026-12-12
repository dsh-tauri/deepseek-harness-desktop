import { expect, it, vi } from 'vitest'
import { server } from './index'

it('归档清理及其他归档路由必须由宿主鉴权', () => {
  const register = vi.fn((_route: { path: string, auth?: string }) => () => {})
  const dispose = server({ webServer: { register } } as unknown as Parameters<typeof server>[0])
  try {
    const routes = register.mock.calls.map(([route]) => route)
    expect(routes.map(route => route.path)).toContain('/api/tauri/archive/session/archive/clear')
    for (const route of routes)
      expect(route.auth, route.path).toBe('required')
  }
  finally {
    dispose()
  }
})
