import type { Config } from './schema'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import process from 'node:process'
import { dirname, join } from 'pathe'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { captureLaunchToken, clearHostRuntime, migrateLegacyState, mintAuthenticatedUrl, setCurrentHostInstance, setHostConfig } from './runtime'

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
  it('把上一版 remote 目录里的状态文件与 bin 搬进 remote.ssh，删掉废弃的 access.json 并腾空 remote', () => {
    writeJson(join(home, 'remote', 'machines.json'), { machines: ['m1'] })
    writeJson(join(home, 'remote', 'known-hosts.json'), { records: ['r1'] })
    writeJson(join(home, 'remote', 'access.json'), { enabled: true })
    mkdirSync(join(home, 'remote', 'bin'), { recursive: true })
    writeFileSync(join(home, 'remote', 'bin', 'cloudflared'), 'binary')

    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['m1'] })
    expect(readJson(join(home, 'remote.ssh', 'known-hosts.json'))).toEqual({ records: ['r1'] })
    expect(existsSync(join(home, 'remote.ssh', 'access.json'))).toBe(false)
    expect(readFileSync(join(home, 'remote.ssh', 'bin', 'cloudflared'), 'utf8')).toBe('binary')
    expect(existsSync(join(home, 'remote'))).toBe(false)
  })

  it('删除当前状态目录里已下线的 access.json，机器配置保持不动', () => {
    writeJson(join(home, 'remote.ssh', 'access.json'), { enabled: true })
    writeJson(join(home, 'remote.ssh', 'machines.json'), { machines: ['m1'] })

    expect(migrateLegacyState()).toBeUndefined()

    expect(existsSync(join(home, 'remote.ssh', 'access.json'))).toBe(false)
    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['m1'] })
  })

  it('自定义状态文档指向 access.json 时保留该文件', () => {
    const custom = join(home, 'remote.ssh', 'access.json')
    setHostConfig(configOf({ statePath: custom }))
    writeJson(custom, { machines: ['m1'] })

    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(custom)).toEqual({ machines: ['m1'] })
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
    writeJson(join(home, 'remote', 'machines.json'), { machines: ['old'] })
    writeJson(join(home, 'remote.ssh', 'machines.json'), { machines: ['new'] })

    expect(migrateLegacyState()).toContain('machines.json')

    expect(readJson(join(home, 'remote.ssh', 'machines.json'))).toEqual({ machines: ['new'] })
    expect(readJson(join(home, 'remote', 'machines.json'))).toEqual({ machines: ['old'] })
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

    writeJson(join(home, 'remote', 'machines.json'), { machines: ['late'] })
    expect(migrateLegacyState()).toBeUndefined()

    expect(readJson(join(home, 'remote', 'machines.json'))).toEqual({ machines: ['late'] })
  })

  it('没有旧目录时不创建新目录', () => {
    expect(migrateLegacyState()).toBeUndefined()

    expect(existsSync(join(home, 'remote.ssh'))).toBe(false)
  })
})

describe('mintAuthenticatedUrl', () => {
  beforeEach(() => {
    setCurrentHostInstance({
      webServer: { register: () => () => {} },
      effect: () => {},
    })
  })

  it('captures the process token from an entry URL and stamps it on the mint URL', async () => {
    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBeUndefined()

    captureLaunchToken([{ url: 'http://127.0.0.1:3080/?token=launch-token' }])

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=launch-token')
  })

  it('ignores tokenless entries and keeps the first captured token', async () => {
    captureLaunchToken([{ url: 'http://127.0.0.1:3080/' }])
    captureLaunchToken([{ url: 'http://127.0.0.1:3080/?token=first' }, { url: 'http://127.0.0.1:3080/?token=second' }])

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=first')
  })

  it('prefers the legacy connection.authenticatedUrl when an older core still exposes it', async () => {
    setCurrentHostInstance({
      webServer: { register: () => () => {} },
      effect: () => {},
      connection: { authenticatedUrl: () => 'http://127.0.0.1:3080/?token=legacy' } as never,
    })

    await expect(mintAuthenticatedUrl('127.0.0.1:3080')).resolves.toBe('http://127.0.0.1:3080/?token=legacy')
  })
})
