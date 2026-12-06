import type { IncomingMessage, Server } from 'node:http'
import { once } from 'node:events'
import { createServer } from 'node:http'
import { H3 } from 'h3'
import { toNodeHandler } from 'h3/node'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { inject } from '../../index'
import { guard } from './request'

let listener: Server | undefined
let origin = ''

beforeEach(async () => {
  const connection = {
    requestRejection(request: IncomingMessage) {
      if (request.headers.origin === 'https://untrusted.example')
        return 403
      if (request.headers.origin === 'https://unavailable.example')
        return 503
      return request.headers.cookie === 'dsh-auth-test=session' ? undefined : 401
    },
  }
  const legacyContext = { connection }
  const modernContext = { connection: {} }
  const app = new H3()
  app.use((event) => {
    const modern = String(event.req.url).includes('modern=1')
    Object.assign(event.context, { __host_instance: { context: modern ? modernContext : legacyContext } })
  })
  app.use(guard)
  app.get('/api/known', () => 'authorized route')
  app.post('/api/mutation', () => 'mutation route')
  listener = createServer(toNodeHandler(app))
  const listening = once(listener, 'listening')
  listener.listen(0, '127.0.0.1')
  await listening
  const address = listener.address()
  if (!address || typeof address === 'string')
    throw new Error('test listener did not bind a TCP port')
  origin = `http://127.0.0.1:${String(address.port)}`
})

afterEach(async () => {
  vi.unstubAllEnvs()
  if (listener !== undefined) {
    const current = listener
    listener = undefined
    await new Promise<void>((resolve, reject) => {
      current.close(error => error ? reject(error) : resolve())
    })
  }
})

describe('desktop carrier request authorization', () => {
  it('requires the legacy connection gate without the nested authentication service', () => {
    expect(inject).toContain('connection')
    expect(inject).not.toContain('connection.authentication')
  })

  it('preserves a legacy 401 rejection', async () => {
    const response = await fetch(`${origin}/api/known`)
    expect(response.status).toBe(401)
    expect(await response.json()).toEqual({ error: 'unauthorized' })
  })

  it('forwards a legacy authentication-unavailable 503 rejection', async () => {
    const response = await fetch(`${origin}/api/known`, { headers: { origin: 'https://unavailable.example' } })
    expect(response.status).toBe(503)
    expect(await response.json()).toEqual({ error: 'unavailable' })
  })

  it('preserves a legacy cross-origin 403 rejection', async () => {
    const response = await fetch(`${origin}/api/known`, { headers: { origin: 'https://untrusted.example' } })
    expect(response.status).toBe(403)
    expect(await response.json()).toEqual({ error: 'forbidden' })
  })

  it('serves a request authorized by the legacy gate', async () => {
    const response = await fetch(`${origin}/api/known`, { headers: { cookie: 'dsh-auth-test=session' } })
    expect(response.status).toBe(200)
    expect(await response.text()).toBe('authorized route')
  })

  it('defers to the host route authorization when the core exposes no legacy gate', async () => {
    const response = await fetch(`${origin}/api/known?modern=1`)
    expect(response.status).toBe(200)
    expect(await response.text()).toBe('authorized route')
  })

  it('allows an authenticated same-origin POST', async () => {
    const response = await fetch(`${origin}/api/mutation`, { method: 'POST', headers: { origin, cookie: 'dsh-auth-test=session' } })
    expect(response.status).toBe(200)
    expect(await response.text()).toBe('mutation route')
  })

  it('rejects an authenticated cross-origin POST', async () => {
    const response = await fetch(`${origin}/api/mutation`, { method: 'POST', headers: { origin: 'https://mutating.example', cookie: 'dsh-auth-test=session' } })
    expect(response.status).toBe(403)
    expect(await response.json()).toEqual({ error: 'cross-origin-request' })
  })

  it('returns 404 for an authenticated unmounted route', async () => {
    const response = await fetch(`${origin}/api/missing`, { headers: { cookie: 'dsh-auth-test=session' } })
    expect(response.status).toBe(404)
  })
})
