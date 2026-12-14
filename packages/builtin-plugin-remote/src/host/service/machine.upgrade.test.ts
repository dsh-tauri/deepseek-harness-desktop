import type { Config } from '../config/schema'
import type { RemoteMachineStatus, RemoteSession } from '../types/index'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { clearHostRuntime, setHostConfig, setMachineDeps } from '../config/runtime'
import { MachineId } from '../types/index'
import { listGithubAssets } from '../utils/version'
import { events } from './events'
import { machine } from './machine'

vi.mock('dsh-tauri', () => ({ defineService: <T>(service: T): T => service }))
vi.mock('../utils/plugins-sync', () => ({ syncBundledPlugins: async () => false }))
vi.mock('../utils/version', async importOriginal => ({
  ...await importOriginal<typeof import('../utils/version')>(),
  listGithubReleases: async () => [{ tag: 'dsh-0.3.0-alpha.1-100', prerelease: false }],
  listGithubAssets: vi.fn(async () => [{ name: 'deepseek-harness-pkg-linux.zip', url: 'https://example.invalid/dsh.zip' }]),
  npmDistMetadata: async () => ({ url: 'https://example.invalid/dsh.tgz', mirrorUrl: 'https://example.invalid/mirror.tgz' }),
}))

const id = MachineId('build')
const old = '0.2.2-rc.5'
const supported = '0.3.0-alpha.1'
const config: Config = {
  connectTimeoutMs: 1000,
  healthCheckTimeoutMs: 1000,
  healthPollIntervalMs: 1,
  healthPollAttempts: 2,
  keepaliveIntervalMs: 1000,
  keepaliveCountMax: 1,
  reconnectInitialDelayMs: 1000,
  reconnectMaxDelayMs: 1000,
  reconnectMaxAttempts: 3,
}

let home: string
beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), 'dsh-ssh-upgrade-'))
  vi.stubEnv('DSH_HOME', home)
  setHostConfig(config)
})

afterEach(async () => {
  await machine.dispose()
  clearHostRuntime()
  vi.unstubAllEnvs()
  vi.useRealTimers()
  vi.restoreAllMocks()
  rmSync(home, { recursive: true, force: true })
})

function remote(options: {
  listening?: string
  installed?: string
  afterInstall?: string
  afterLaunch?: string
  installError?: string
  profile?: string
  startCommand?: string
  platform?: string
  authRequired?: boolean
} = {}) {
  let listening = options.listening
  let installed = options.installed ?? old
  const actions: string[] = []
  const statuses: RemoteMachineStatus[] = []
  const session: RemoteSession = {
    async exec(command, hooks) {
      const ok = (stdout: string) => ({ code: 0, stdout, stderr: '' })
      if (command === 'uname -srm')
        return ok(options.platform ?? 'Linux 6.8 x86_64')
      if (command.includes('tmp/bootstrap.')) {
        actions.push('install')
        expect(command).toContain('REINSTALL=1')
        expect(command).toContain('REMOTE_INSTANCE_STOP_FAILED')
        expect(command).toContain('slot-dsh.lock')
        hooks?.onData?.('::dsh download dsh 0.3.0-alpha.1\n')
        if (options.installError !== undefined)
          return { code: 10, stdout: '', stderr: options.installError }
        installed = options.afterInstall ?? supported
        listening = undefined
        return ok('')
      }
      if (command.includes('REMOTE_DSH_PACKAGE=')) {
        actions.push(`package:${installed}`)
        return ok(JSON.stringify({ name: '@deepseek-ai/dsh', version: installed }))
      }
      if (command.includes('REMOTE_DSH_LISTENER_ENTRY='))
        return ok(JSON.stringify({ name: '@deepseek-ai/dsh', version: listening }))
      if (command.includes('REMOTE_DSH_LISTENER_PID=')) {
        if (listening === undefined)
          return { code: 1, stdout: '', stderr: 'REMOTE_DSH_LISTENER_PID_MISSING_OR_MULTIPLE' }
        return ok(`Linux\n4321\n/home/test\n8:88\nyes\nnode\0/home/test/.dsh-desktop/dependencies/dsh/lib/bin.js\0--profile\0${options.profile ?? 'remote'}\0`)
      }
      if (command.includes('DSH_WEB_PORT=')) {
        actions.push('launch')
        listening = options.afterLaunch ?? installed
        return ok('')
      }
      if (command.includes('client.js'))
        return ok('export default {}\n200')
      if (command.includes('http://127.0.0.1:3080/')) {
        if (listening === undefined)
          return { code: 7, stdout: '', stderr: 'connection refused' }
        actions.push(`listener:${listening}`)
        if (options.authRequired)
          return ok(command.includes('http_code') ? '401' : 'Unauthorized')
        return ok(`<script>globalThis['__DSH_BOOT__'] = {"release":{"version":"${listening}"},"entries":[{"url":"/plugins/ui/client.js"}]}</script>`)
      }
      if (command.startsWith('test -f '))
        return ok('/home/test/.dsh-desktop/dependencies/dsh/node_modules/@deepseek-ai/dsh/lib/bin.js')
      return ok('')
    },
    async stream() {
      actions.push('tunnel')
      return { localPort: 43210, close: async () => {} }
    },
    onClosed: vi.fn(),
    close: vi.fn(async () => {}),
  }
  const connect = vi.fn(async () => session)
  setMachineDeps({
    transport: { resolve: () => ({ capabilities: { exec: true, stream: true }, connect }) },
    emitStatus: (_, status) => statuses.push(status),
    localAllowlist: () => ({ allowBuilds: {}, onlyBuiltDependencies: [] }),
  })
  machine.refreshProfiles(new Map([[id, {
    id,
    name: 'build',
    host: 'build.example',
    user: 'dev',
    port: 22,
    remotePort: 3080,
    ...options.startCommand === undefined ? {} : { startCommand: options.startCommand },
  }]]))
  return { actions, statuses, connect, session }
}

describe('远端 SSH 版本恢复 #1764', () => {
  it('规划升级期间断开立即关闭 SSH，迟到的下载计划不再触发停机重装', async () => {
    const { actions, session } = remote()
    const planning = Promise.withResolvers<void>()
    const resume = Promise.withResolvers<void>()
    vi.mocked(listGithubAssets).mockImplementationOnce(async () => {
      planning.resolve()
      await resume.promise
      return [{ name: 'deepseek-harness-pkg-linux.zip', url: 'https://example.invalid/dsh.zip' }]
    })
    const attempt = machine.connect(id)
    await planning.promise
    await machine.disconnect(id)
    const closed = vi.mocked(session.close).mock.calls.length
    const cursor = events.since(id).nextSeq
    resume.resolve()
    await expect(attempt).rejects.toThrow('connection cancelled by disconnect')
    expect(actions).toEqual([`package:${old}`])
    expect(closed).toBe(1)
    expect(session.close).toHaveBeenCalledOnce()
    expect(machine.status(id)).toEqual({ machineId: id, state: 'disconnected' })
    expect(events.since(id, cursor - 1).events).toEqual([])
  })

  it('升级后复核包版本时断开，迟到的成功结果不再拉起实例', async () => {
    const { actions, session } = remote()
    const verifying = Promise.withResolvers<void>()
    const resume = Promise.withResolvers<void>()
    const exec = session.exec
    session.exec = async (command, hooks) => {
      const result = await exec(command, hooks)
      if (actions.at(-1) === `package:${supported}`) {
        verifying.resolve()
        await resume.promise
      }
      return result
    }
    const attempt = machine.connect(id)
    await verifying.promise
    await machine.disconnect(id)
    resume.resolve()
    await expect(attempt).rejects.toThrow('connection cancelled by disconnect')
    expect(actions).toEqual([`package:${old}`, 'install', `package:${supported}`])
    expect(session.close).toHaveBeenCalledOnce()
    expect(machine.status(id)).toEqual({ machineId: id, state: 'disconnected' })
  })

  it.each(['Linux 6.8 x86_64', 'Linux 6.8 aarch64'])('%s 的闲置旧内核即使组件齐全也升级，验证实际进程后才建隧道', async (platform) => {
    const { actions, statuses } = remote({ platform })
    await machine.connect(id)
    expect(actions).toEqual([`package:${old}`, 'install', `package:${supported}`, 'launch', `listener:${supported}`, 'tunnel'])
    expect(statuses.some(status => status.progress?.phase === 'installing' && status.progress.log?.includes('升级'))).toBe(true)
    expect(statuses.map(status => status.progress)).toContainEqual({ phase: 'installing', item: supported, log: '::dsh download dsh 0.3.0-alpha.1\n' })
    expect(events.since(id).events.filter(event => event.stage === 'download').map(event => event.line)).toEqual(['dsh 0.3.0-alpha.1'])
    expect(machine.status(id).state).toBe('connected')
  })

  it.each([false, true])('监听实例低于最低版本时升级并重启（HTTP 401：%s）', async (authRequired) => {
    const { actions } = remote({ listening: old, authRequired })
    await machine.connect(id)
    expect(actions.filter(action => ['install', 'launch', 'tunnel'].includes(action))).toEqual(['install', 'launch', 'tunnel'])
    expect(actions).toContain(`listener:${supported}`)
  })

  it('已有受支持的实例时直接连接，不替换磁盘上的包', async () => {
    const { actions } = remote({ listening: supported })
    await machine.connect(id)
    expect(actions).toEqual([`listener:${supported}`, 'tunnel'])
  })

  it('版本格式无法确认时不覆盖受管目录', async () => {
    const { actions } = remote({ installed: 'invalid' })
    await expect(machine.connect(id)).rejects.toThrow('REMOTE_DSH_VERSION_UNSUPPORTED')
    expect(actions).toEqual(['package:invalid'])
    expect(machine.status(id).state).toBe('given-up')
  })

  it('旧包不阻塞手动重装，返回磁盘实际版本并自动恢复连接', async () => {
    const { actions } = remote({ listening: old, afterInstall: '0.3.0-rc.1' })
    await expect(machine.install(id, { force: true })).resolves.toMatchObject({ dshVersion: '0.3.0-rc.1' })
    await vi.waitFor(() => expect(machine.status(id).state).toBe('connected'))
    expect(actions[0]).toBe('install')
    expect(actions.filter(action => action === 'install')).toHaveLength(1)
    expect(actions.at(-1)).toBe('tunnel')
  })

  it('重装后包仍旧时拒绝上报成功', async () => {
    const { actions } = remote({ afterInstall: old })
    await expect(machine.install(id, { force: true })).rejects.toThrow('REMOTE_DSH_VERSION_UNSUPPORTED')
    expect(actions).toEqual(['install', `package:${old}`])
  })

  it('磁盘升级成功但启动实例仍旧时停止重试并提示重装', async () => {
    const { actions, connect } = remote({ afterLaunch: old })
    await expect(machine.connect(id)).rejects.toThrow(/REMOTE_DSH_VERSION_UNSUPPORTED.*重装 DSH/)
    expect(actions).toEqual([`package:${old}`, 'install', `package:${supported}`, 'launch', `listener:${old}`])
    expect(connect).toHaveBeenCalledOnce()
    expect(machine.status(id).state).toBe('given-up')
    expect(machine.status(id).nextRetryAt).toBeUndefined()
  })

  it('普通网络重连时升级失败，保留具体原因与恢复步骤，不再重装', async () => {
    vi.useFakeTimers()
    const { actions, connect } = remote({ installError: 'disk full' })
    connect.mockRejectedValueOnce(new Error('SSH timeout'))
    await expect(machine.connect(id)).rejects.toThrow('SSH timeout')
    expect(machine.status(id).state).toBe('reconnecting')
    await vi.advanceTimersByTimeAsync(10_000)
    expect(machine.status(id)).toMatchObject({ state: 'given-up', lastError: expect.stringMatching(/disk full.*重装 DSH/) })
    expect(actions).toEqual([`package:${old}`, 'install'])
    expect(connect).toHaveBeenCalledTimes(2)
  })

  it('旧版实例的档案不符时不自动停机，也不绕过手动重装确认', async () => {
    const { actions } = remote({ listening: old, profile: 'other' })
    await expect(machine.connect(id)).rejects.toThrow('REMOTE_INSTANCE_PROFILE_MISMATCH')
    await expect(machine.install(id, { force: true })).rejects.toThrow('REMOTE_PROFILE_MISMATCH_CONFIRM_REQUIRED')
    expect(actions).not.toContain('install')
  })

  it('自定义命令指向旧实例时提示更改命令而不是覆盖受管目录', async () => {
    const { actions } = remote({ listening: old, startCommand: 'custom-dsh web' })
    await expect(machine.connect(id)).rejects.toThrow(/REMOTE_DSH_VERSION_UNSUPPORTED.*自定义启动命令/)
    expect(machine.status(id).state).toBe('given-up')
    expect(actions).toEqual([`listener:${old}`])
  })

  it('不受支持的 Windows 远端拒绝执行 POSIX 安装脚本', async () => {
    const { actions } = remote({ platform: 'Windows_NT 10 amd64' })
    await expect(machine.connect(id)).rejects.toThrow('REMOTE_PLATFORM_UNSUPPORTED')
    expect(machine.status(id).state).toBe('given-up')
    expect(actions).not.toContain('install')
  })
})
