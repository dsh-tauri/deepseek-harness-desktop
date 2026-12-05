import type { Config } from './schema'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import process from 'node:process'
import { dirname, join } from 'pathe'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { clearHostRuntime, migrateLegacyState, mintAuthenticatedUrl, setCurrentHostInstance, setHostConfig } from './runtime'

let home = ''

function configOf(overrides: Partial<Config> = {}): Config {
  return {
    connectTimeoutMs: 15_000,
    healthCheckTimeoutMs: 3_000,
    healthPollIntervalMs: 1_000,
    healthPollAttempts: 30,
    keepaliveIntervalMs: 10_000,
    keepaliveCountMax: 3,
    reconnectInitialDelayMs: 1_000,
    reconnectMaxDelayMs: 20_000,
    reconnectMaxAttempts: 6,
    ...overrides,
  }
}

function writeJson(path: string, value: unknown): void {
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, JSON.stringify(value))
}

function readJson(path: string): unknown {
  return JSON.parse(readFileSync(path, 'utf8'))
}

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), 'dsh-remote-state-'))
  process.env.DSH_HOME = home
  setHostConfig(configOf())
})

afterEach(() => {
  clearHostRuntime()
  delete process.env.DSH_HOME
  rmSync(home, { recursive: true, force: true })
})

describe('migrateLegacyState', () => {
  it('把上一版 remote 目录里的状态文件与 bin 搬进 remote.ssh，并删掉腾空的 remote', () => {
    writeJson(join(home, 'remote', 'machines.json'), { machines: ['m1'] })
    writeJson(join(home, 'remote', 'known-hosts.json'), { records: ['r1'] })
    writeJson(join(home, 'remote', 'access.json'), { enabled: true })
    mkdirSync(join(home, 'remote', 'bin'), { recursive: true })
    writeFileSync(join(home, 'remote', 'bin', 'cloudflared'), 'binary')

    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['m1'] })
    expect(readJson(join(home, 'remote.ssh', 'known-hosts.json'))).toEqual({ records: ['r1'] })
    expect(readJson(join(home, 'remote.ssh', 'access.json'))).toEqual({ enabled: true })
    expect(readFileSync(join(home, 'remote.ssh', 'bin', 'cloudflared'), 'utf8')).toBe('binary')
    expect(existsSync(join(home, 'remote'))).toBe(false)
  })

  it('remote 里的他人条目原地不动，目录保留给 ds-harness-remote', () => {
    writeJson(join(home, 'remote', 'machines.json'), { machines: ['m1'] })
    writeJson(join(home, 'remote', 'servers', 'web.json'), { id: 'web' })

    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote', 'servers', 'web.json'))).toEqual({ id: 'web' })
    expect(existsSync(join(home, 'remote', 'machines.json'))).toBe(false)
    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['m1'] })
  })

  it('新目录已有同名条目时不覆盖，旧文件留在原处并给出告警', () => {
    writeJson(join(home, 'remote', 'access.json'), { enabled: false })
    writeJson(join(home, 'remote.ssh', 'access.json'), { enabled: true })

    expect(migrateLegacyState()).toContain('access.json')

    expect(readJson(join(home, 'remote.ssh', 'access.json'))).toEqual({ enabled: true })
    expect(readJson(join(home, 'remote', 'access.json'))).toEqual({ enabled: false })
  })

  it('最早的 ssh 目录只搬文档并保留旧文件', () => {
    writeJson(join(home, 'ssh', 'machines.json'), { machines: ['legacy'] })

    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['legacy'] })
    expect(readJson(join(home, 'ssh', 'machines.json'))).toEqual({ machines: ['legacy'] })
  })

  it('两份旧目录都有 machines.json 时以较新的 remote 为准', () => {
    writeJson(join(home, 'remote', 'machines.json'), { machines: ['new'] })
    writeJson(join(home, 'ssh', 'machines.json'), { machines: ['old'] })

    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['new'] })
  })

  it('同一进程内只搬一次，之后新出现的旧文件不再搬动', () => {
    writeJson(join(home, 'remote', 'machines.json'), { machines: ['m1'] })
    expect(migrateLegacyState()).toBeUndefined()

    writeJson(join(home, 'remote', 'access.json'), { enabled: true })
    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote', 'access.json'))).toEqual({ enabled: true })
  })

  it('没有旧目录时不创建新目录', () => {
    expect(migrateLegacyState()).toBeUndefined()

    expect(existsSync(join(home, 'remote.ssh'))).toBe(false)
  })
})

describe('mintAuthenticatedUrl', () => {
  interface Entry {
    label: string
    url: string
    open: boolean
  }

  function withHost(host: Record<string, unknown>): void {
    setCurrentHostInstance({
      webServer: {},
      effect: () => undefined,
      ...host,
    } as never)
  }

  it('rc.2–rc.5：connection.authenticatedUrl 可用时优先使用它', async () => {
    const authenticatedUrl = vi.fn((baseUrl: string) => `${baseUrl}?token=legacy`)
    withHost({ connection: { authenticatedUrl } })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=legacy')
    expect(authenticatedUrl).toHaveBeenCalledWith('http://127.0.0.1:3080/')
  })

  it('0.2.2-rc.2+：没有 authenticatedUrl 时从 webserver/entry-url 取启动令牌入口', async () => {
    const emit = vi.fn((_subject: unknown, _event: string, baseUrl: string, entries: Entry[]) => {
      entries.push({ label: 'dsh web', url: `${baseUrl}?token=launch`, open: true })
    })
    withHost({ webServer: { getOrigin: () => 'http://127.0.0.1:3080' }, emit })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=launch')
    expect(emit).toHaveBeenCalledOnce()
  })

  it('authenticatedUrl 抛错时回退到启动令牌入口', async () => {
    const authenticatedUrl = vi.fn(() => {
      throw new TypeError('connection.authenticatedUrl is not a function')
    })
    const emit = vi.fn((_subject: unknown, _event: string, baseUrl: string, entries: Entry[]) => {
      entries.push({ label: 'dsh web', url: `${baseUrl}?token=launch`, open: true })
    })
    withHost({ connection: { authenticatedUrl }, webServer: { getOrigin: () => 'http://127.0.0.1:3080' }, emit })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=launch')
  })

  it('两条路径都拿不到凭据时返回 undefined，不阻断转发', async () => {
    const emit = vi.fn()
    withHost({ webServer: { getOrigin: () => 'http://127.0.0.1:3080' }, emit })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBeUndefined()
  })

  it('多个带 token 的入口里只取本次派发的 origin', async () => {
    const emit = vi.fn((_subject: unknown, _event: string, baseUrl: string, entries: Entry[]) => {
      entries.push({ label: 'other', url: 'http://127.0.0.1:9999/?token=wrong', open: false })
      entries.push({ label: 'dsh web', url: `${baseUrl}?token=right`, open: true })
    })
    withHost({ webServer: { getOrigin: () => 'http://127.0.0.1:3080' }, emit })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=right')
  })

  it('入口 origin 与派发地址不一致时退回 dsh web label', async () => {
    const emit = vi.fn((_subject: unknown, _event: string, _baseUrl: string, entries: Entry[]) => {
      entries.push({ label: 'dsh web', url: 'http://localhost:3080/?token=right', open: true })
    })
    withHost({ webServer: { getOrigin: () => 'http://127.0.0.1:3080' }, emit })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=right')
  })

  it('只有其他服务的 token 入口时不取，避免串用凭据', async () => {
    const emit = vi.fn((_subject: unknown, _event: string, _baseUrl: string, entries: Entry[]) => {
      entries.push({ label: 'other', url: 'http://127.0.0.1:9999/?token=wrong', open: false })
    })
    withHost({ webServer: { getOrigin: () => 'http://127.0.0.1:3080' }, emit })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBeUndefined()
  })
})
