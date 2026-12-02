import type { RemoteExecOptions, RemoteExecResult, RemoteSession } from '../types/index'
import { spawn, spawnSync } from 'node:child_process'
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MachineId } from '../types/index'
import { core } from './core'
import { machine } from './machine'
import { tasks } from './tasks'

const listNpmDshVersions = vi.hoisted(() => vi.fn())
const bootstrapRestart = vi.hoisted(() => vi.fn(async () => 'host:3089'))
const beginSwitch = vi.hoisted(() => vi.fn())
const endSwitch = vi.hoisted(() => vi.fn())
const isSwitching = vi.hoisted(() => vi.fn(() => false))
const installTasks = vi.hoisted(() => new Map<string, string>())
const installAborts = vi.hoisted(() => new Map<string, AbortController>())
const runtimeGeneration = vi.hoisted(() => ({ value: 1 }))
const hostRuntimeGeneration = vi.hoisted(() => vi.fn(() => runtimeGeneration.value))
const coreInstallTask = vi.hoisted(() => vi.fn((machineId: string, slot: string) => installTasks.get(`${machineId}\0${slot}`)))
const registerCoreInstallTask = vi.hoisted(() => vi.fn((machineId: string, slot: string, taskId: string, abort: AbortController) => {
  const key = `${machineId}\0${slot}`
  installTasks.set(key, taskId)
  installAborts.set(key, abort)
}))
const clearCoreInstallTask = vi.hoisted(() => vi.fn((machineId: string, slot: string, taskId: string) => {
  const key = `${machineId}\0${slot}`
  if (installTasks.get(key) === taskId) {
    installTasks.delete(key)
    installAborts.delete(key)
  }
}))
const resetCoreInstallRuntime = vi.hoisted(() => vi.fn(() => {
  runtimeGeneration.value += 1
  for (const abort of installAborts.values())
    abort.abort()
  installTasks.clear()
  installAborts.clear()
}))

vi.mock('dsh-tauri', () => ({ defineService: <T>(service: T): T => service }))
vi.mock('../config/runtime', () => ({
  clearCoreInstallTask,
  coreInstallTask,
  hostConfig: () => ({ installRepo: undefined, installTimeoutMs: 1_800_000, healthPollAttempts: 30, healthPollIntervalMs: 1_000 }),
  hostRuntimeGeneration,
  registerCoreInstallTask,
}))
vi.mock('../utils/version', async importOriginal => ({
  ...await importOriginal<typeof import('../utils/version')>(),
  listNpmDshVersions,
}))
vi.mock('./bootstrap', () => ({ bootstrap: { restart: bootstrapRestart } }))
vi.mock('./machine', () => ({
  machine: {
    openSession: vi.fn(),
    profileName: vi.fn(),
    profile: vi.fn(),
    beginSwitch,
    endSwitch,
    isSwitching,
  },
}))

const machineId = MachineId('remote-core-test')
const canTestUnixDirectoryMode = process.platform !== 'win32'
  && (process.getuid?.() ?? 1) !== 0
const canRunRemoteShell = process.platform !== 'win32'
  && spawnSync('sh', ['-c', 'command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1']).status === 0
const entryPath = '/home/remote/.dsh-desktop/dependencies/dsh/node_modules/@deepseek-ai/dsh/lib/bin.js'

interface RemoteCopyFixture {
  name: string
  dir: string
  entry?: string
  pkg?: string
}

function copiesOutput(copies: RemoteCopyFixture[]): string {
  return copies.map(copy => [
    `__DSH_COPY__${copy.name}`,
    `__DSH_DIR__${copy.dir}`,
    `__DSH_ENTRY__${copy.entry ?? ''}`,
    '__DSH_PKG_BEGIN__',
    copy.pkg ?? '',
    '__DSH_PKG_END__',
  ].join('\n')).join('\n')
}

function copyOf(name: string, version: string): RemoteCopyFixture {
  const dir = `/home/remote/.dsh-desktop/dependencies/${name}`
  return {
    name,
    dir,
    entry: `${dir}/node_modules/@deepseek-ai/dsh/lib/bin.js`,
    pkg: JSON.stringify({ version }),
  }
}

function sessionWithRemote(copies: RemoteCopyFixture[], profilesResult: RemoteExecResult = { code: 0, stdout: '', stderr: '' }, extra?: (command: string) => RemoteExecResult | undefined): RemoteSession {
  return {
    exec: vi.fn(async (command: string, _options?: RemoteExecOptions): Promise<RemoteExecResult> => {
      if (command.includes('.dsh/profiles'))
        return profilesResult
      if (command.includes('for dir in "$DEPS"/*'))
        return { code: 0, stdout: copiesOutput(copies), stderr: '' }
      const extraResult = extra?.(command)
      if (extraResult !== undefined)
        return extraResult
      return { code: 0, stdout: '', stderr: '' }
    }),
    stream: vi.fn(),
    onClosed: vi.fn(),
    close: vi.fn(async () => {}),
  }
}

/** 远端核心任务：探测走 copies 输出，其余命令都交给 result 并记下脚本原文。 */
function sessionForScript(copies: RemoteCopyFixture[], result: RemoteExecResult): { session: RemoteSession, scripts: string[] } {
  const scripts: string[] = []
  const session: RemoteSession = {
    exec: vi.fn(async (command: string): Promise<RemoteExecResult> => {
      if (command.includes('for dir in "$DEPS"/*'))
        return { code: 0, stdout: copiesOutput(copies), stderr: '' }
      scripts.push(command)
      return result
    }),
    stream: vi.fn(),
    onClosed: vi.fn(),
    close: vi.fn(async () => {}),
  }
  return { session, scripts }
}

async function expectProfileDirectoryUnreadable(mode: number): Promise<void> {
  const home = mkdtempSync(join(tmpdir(), 'dsh-core-profiles-'))
  const profiles = join(home, '.dsh', 'profiles')
  mkdirSync(profiles, { recursive: true })
  const shellSession: RemoteSession = {
    exec: async (command) => {
      const result = spawnSync('sh', ['-c', command], {
        encoding: 'utf8',
        env: { ...process.env, HOME: home },
      })
      return { code: result.status, stdout: result.stdout, stderr: result.stderr }
    },
    stream: vi.fn(),
    onClosed: vi.fn(),
    close: vi.fn(async () => {}),
  }
  vi.mocked(machine.openSession).mockResolvedValue(shellSession)

  try {
    chmodSync(profiles, mode)
    await expect(core.listProfiles(machineId)).rejects.toThrow('REMOTE_CORE_PROFILES_UNREADABLE')
  }
  finally {
    chmodSync(profiles, 0o700)
    rmSync(home, { recursive: true, force: true })
  }
}

beforeEach(() => {
  vi.mocked(machine.profileName).mockReturnValue('remote')
  vi.mocked(machine.profile).mockReturnValue({ id: machineId, name: 'Remote core test', host: 'example.test', port: 22, user: 'tester', remotePort: 3089, profileName: 'remote' } as ReturnType<typeof machine.profile>)
  runtimeGeneration.value = 1
  installAborts.clear()
  installTasks.clear()
  listNpmDshVersions.mockResolvedValue([])
  isSwitching.mockReturnValue(false)
})

afterEach(() => {
  vi.clearAllMocks()
  vi.restoreAllMocks()
})

describe('remote instance status (P3-0)', () => {
  function snapshotOf(pid: string, profile: string): string {
    return `Linux\n${pid}\n/home/tester\n123:456\nyes\nnode\0/opt/dsh/lib/bin.js\0--profile\0${profile}\0`
  }

  it('reports the actual profile from argv, not the configured one', async () => {
    const session = sessionWithRemote([], { code: 0, stdout: '', stderr: '' }, command =>
      command.includes('REMOTE_DSH_LISTENER') ? { code: 0, stdout: snapshotOf('4321', 'other'), stderr: '' } : undefined)
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.instanceStatus(machineId)).resolves.toEqual({
      verdict: 'mismatch',
      actual: 'other',
      expected: 'remote',
      port: 3089,
      pid: '4321',
      createdByDesktop: true,
    })
    expect(session.close).toHaveBeenCalledOnce()
  })

  it('reports unknown without throwing when the listener cannot be read', async () => {
    const session = sessionWithRemote([], { code: 0, stdout: '', stderr: '' }, command =>
      command.includes('REMOTE_DSH_LISTENER') ? { code: 1, stdout: '', stderr: 'REMOTE_DSH_LISTENER_TOOLS_MISSING' } : undefined)
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.instanceStatus(machineId)).resolves.toEqual({
      verdict: 'unknown',
      expected: 'remote',
      port: 3089,
    })
  })

  it('reports unknown without throwing when the SSH session cannot be opened', async () => {
    vi.mocked(machine.openSession).mockRejectedValue(new Error('REMOTE_UNREACHABLE'))

    await expect(core.instanceStatus(machineId)).resolves.toEqual({
      verdict: 'unknown',
      expected: 'remote',
      port: 3089,
    })
  })
})

describe('remote core contract', () => {
  it('lists remote profiles and marks the configured profile', async () => {
    const session = sessionWithRemote([], { code: 0, stdout: 'web\nremote\ninvalid.name\nweb\n', stderr: '' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.listProfiles(machineId)).resolves.toEqual([
      { name: 'remote', configured: true },
      { name: 'web', configured: false },
    ])
    expect(session.close).toHaveBeenCalledOnce()
  })

  it('reports an unreadable profile directory instead of claiming no profiles', async () => {
    const session = sessionWithRemote([], { code: 1, stdout: '', stderr: 'permission denied' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.listProfiles(machineId)).rejects.toThrow('REMOTE_CORE_PROFILES_UNREADABLE')
    expect(session.close).toHaveBeenCalledOnce()
  })

  it.skipIf(!canTestUnixDirectoryMode)('reports a real profile directory without search access as unreadable', async () => {
    await expectProfileDirectoryUnreadable(0o400)
  })

  it.skipIf(!canTestUnixDirectoryMode)('reports a real profile directory without read access as unreadable', async () => {
    await expectProfileDirectoryUnreadable(0o300)
  })

  it('lists installable npm versions newest first, filtering unsupported and unparsable ones', async () => {
    listNpmDshVersions.mockResolvedValue(['0.2.1', '0.2.2', '0.2.2-rc.1', '0.2.3-beta.1', 'not-a-version'])

    await expect(core.listVersions()).resolves.toEqual([
      { version: '0.2.3-beta.1', preview: true },
      { version: '0.2.2', preview: false },
      { version: '0.2.2-rc.1', preview: true },
    ])
  })

  it('maps the installed remote package to the neutral core target', async () => {
    const session = sessionWithRemote([copyOf('dsh', '0.2.2-rc.1')])
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.resolve(machineId)).resolves.toEqual({
      id: 'remote:remote-core-test:remote',
      scope: 'remote',
      machineId,
      remoteProfile: 'remote',
      capabilities: ['listVersions', 'installVersion', 'activate'],
      platforms: ['linux-x64', 'linux-arm64', 'macos-x64'],
      availability: 'present',
      slots: [{
        kind: 'installed',
        slotKey: 'dsh',
        version: '0.2.2-rc.1',
        path: entryPath,
        dir: '/home/remote/.dsh-desktop/dependencies/dsh',
        active: true,
        removable: false,
        preview: true,
      }],
    })
    expect(session.close).toHaveBeenCalledOnce()
  })

  it('lists downloaded copies next to the one in use', async () => {
    const session = sessionWithRemote([copyOf('dsh', '0.2.2-rc.1'), copyOf('dsh-0.2.3', '0.2.3')])
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.resolve(machineId)).resolves.toMatchObject({
      availability: 'present',
      slots: [
        { kind: 'installed', slotKey: 'dsh', version: '0.2.2-rc.1', active: true, removable: false },
        {
          kind: 'installed',
          slotKey: 'dsh-0.2.3',
          tag: 'dsh-0.2.3',
          version: '0.2.3',
          dir: '/home/remote/.dsh-desktop/dependencies/dsh-0.2.3',
          active: false,
          removable: true,
          preview: false,
        },
      ],
    })
  })

  it('reports an installed version below the minimum without hiding the target', async () => {
    const session = sessionWithRemote([copyOf('dsh', '0.2.1')])
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.resolve(machineId)).resolves.toMatchObject({
      availability: 'present',
      slots: [{
        kind: 'unsupported',
        slotKey: 'dsh',
        version: '0.2.1',
        error: 'REMOTE_DSH_VERSION_UNSUPPORTED: DSH 0.2.1 不受支持，最低版本 0.2.2-rc.1；请先升级远端内核',
      }],
    })
  })

  it('reports unreadable package metadata instead of absent when the copy exists', async () => {
    const session = sessionWithRemote([{ name: 'dsh', dir: '/home/remote/.dsh-desktop/dependencies/dsh', entry: entryPath, pkg: 'not json' }])
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.resolve(machineId)).resolves.toMatchObject({
      availability: 'unreadable',
      path: entryPath,
      error: expect.stringContaining('REMOTE_DSH_PACKAGE_INVALID'),
      slots: [],
    })
  })

  it('returns absent only when the machine has no core copy at all', async () => {
    const session = sessionWithRemote([])
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.resolve(machineId)).resolves.toMatchObject({
      availability: 'absent',
      slots: [],
    })
  })

  it('reports an unknown state when the remote cannot be inspected', async () => {
    const session: RemoteSession = {
      exec: vi.fn(async (command: string): Promise<RemoteExecResult> =>
        command.includes('for dir in "$DEPS"/*')
          ? { code: 255, stdout: '', stderr: 'connection closed' }
          : { code: 0, stdout: '', stderr: '' }),
      stream: vi.fn(),
      onClosed: vi.fn(),
      close: vi.fn(async () => {}),
    }
    vi.mocked(machine.openSession).mockResolvedValue(session)

    await expect(core.resolve(machineId)).resolves.toMatchObject({
      availability: 'unreadable',
      error: expect.stringContaining('REMOTE_DSH_STATE_UNKNOWN'),
      slots: [],
    })
  })
})

describe('remote core version install', () => {
  it('installs a version into its own slot with pnpm and reports the task result', async () => {
    const { session, scripts } = sessionForScript([], { code: 0, stdout: '::dsh install dsh 安装完成 (registry https://registry.npmjs.org)\n', stderr: '' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.installVersion(machineId, '0.2.3')
    expect(accepted.taskId).toBeTypeOf('string')

    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'success')).toBe(true)
    })
    const events = tasks.since(accepted.taskId!).events
    expect(events.at(-1)?.line).toContain('已安装核心版本 0.2.3')
    const script = scripts.at(-1) ?? ''
    expect(script).toContain('SLOT="$ROOT/dependencies/dsh-0.2.3"')
    expect(script).toContain(`add '@deepseek-ai/dsh@0.2.3'`)
    expect(script).not.toContain('uname')
    expect(script).not.toContain('github.com')
  })

  it('refuses a version that is not a supported dsh release', async () => {
    await expect(core.installVersion(machineId, '../escape')).rejects.toThrow('REMOTE_DSH_VERSION_UNSUPPORTED')
    await expect(core.installVersion(machineId, '0.2.1')).rejects.toThrow('REMOTE_DSH_VERSION_UNSUPPORTED')
  })

  it('refuses to install while the machine is switching the core', async () => {
    isSwitching.mockReturnValue(true)

    await expect(core.installVersion(machineId, '0.2.3')).rejects.toThrow('REMOTE_CORE_INSTALL_BUSY')
  })

  it('reuses one in-flight install task for the same machine and version', async () => {
    let finishInstall!: () => void
    const installGate = new Promise<void>((resolve) => {
      finishInstall = resolve
    })
    let scripts = 0
    const session: RemoteSession = {
      exec: vi.fn(async (command: string): Promise<RemoteExecResult> => {
        if (command.includes('for dir in "$DEPS"/*'))
          return { code: 0, stdout: '', stderr: '' }
        scripts += 1
        await installGate
        return { code: 0, stdout: '', stderr: '' }
      }),
      stream: vi.fn(),
      onClosed: vi.fn(),
      close: vi.fn(async () => {}),
    }
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const first = await core.installVersion(machineId, '0.2.3')
    const second = await core.installVersion(machineId, '0.2.3')
    await vi.waitFor(() => expect(scripts).toBe(1))
    finishInstall()
    await vi.waitFor(() => {
      expect(tasks.since(first.taskId!).events.some(event => event.terminal === 'success')).toBe(true)
    })

    expect(second.taskId).toBe(first.taskId)
    expect(scripts).toBe(1)
  })

  it('aborts an in-flight install before the runtime reset leaves it running', async () => {
    let rejectInstall: ((error: Error) => void) | undefined
    const session: RemoteSession = {
      exec: vi.fn(async (command: string): Promise<RemoteExecResult> => {
        if (command.includes('for dir in "$DEPS"/*'))
          return { code: 0, stdout: '', stderr: '' }
        return await new Promise((_, reject) => {
          rejectInstall = reject
        })
      }),
      stream: vi.fn(),
      onClosed: vi.fn(),
      close: vi.fn(async () => {
        rejectInstall?.(new Error('session closed by runtime reset'))
      }),
    }
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.installVersion(machineId, '0.2.3')
    await vi.waitFor(() => expect(rejectInstall).toBeTypeOf('function'))
    resetCoreInstallRuntime()

    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    expect(session.close).toHaveBeenCalled()
  })

  it('cancels a reset install before it runs the install script', async () => {
    const session: RemoteSession = {
      exec: vi.fn(async (): Promise<RemoteExecResult> => ({ code: 0, stdout: '', stderr: '' })),
      stream: vi.fn(),
      onClosed: vi.fn(),
      close: vi.fn(async () => {}),
    }
    vi.mocked(machine.openSession).mockImplementation(async () => {
      // 重置发生在建连返回之后、读配置与下发脚本之前：旧任务不能拿着新配置继续装。
      resetCoreInstallRuntime()
      return session
    })

    const accepted = await core.installVersion(machineId, '0.2.3')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    expect(failed?.reason).toContain('REMOTE_CORE_INSTALL_CANCELLED')
    expect(session.exec).not.toHaveBeenCalled()
  })

  it('accepts a retry for the same version right after a runtime reset', async () => {
    let rejectInstall: ((error: Error) => void) | undefined
    const session: RemoteSession = {
      exec: vi.fn(async (command: string): Promise<RemoteExecResult> => {
        if (command.includes('for dir in "$DEPS"/*'))
          return { code: 0, stdout: '', stderr: '' }
        return await new Promise((_, reject) => {
          rejectInstall = reject
        })
      }),
      stream: vi.fn(),
      onClosed: vi.fn(),
      close: vi.fn(async () => {
        rejectInstall?.(new Error('session closed by runtime reset'))
      }),
    }
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const first = await core.installVersion(machineId, '0.2.3')
    await vi.waitFor(() => expect(rejectInstall).toBeTypeOf('function'))
    resetCoreInstallRuntime()
    await vi.waitFor(() => {
      expect(tasks.since(first.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })

    // 重置后立即重试：去重登记已清空，同一版本的重试应当被接受成独立任务。
    const second = await core.installVersion(machineId, '0.2.3')
    expect(second.taskId).not.toBe(first.taskId)
  })

  it('reports a failed install through the task events', async () => {
    const { session } = sessionForScript([], { code: 13, stdout: '', stderr: 'REMOTE_CORE_INSTALL_FAILED: pnpm add failed' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.installVersion(machineId, '0.2.3')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    expect(failed?.reason).toContain('REMOTE_CORE_INSTALL_FAILED')
    expect(failed?.reason).toContain('pnpm add failed')
  })

  it('reports a remote slot that is still busy as an explicit failure', async () => {
    const { session } = sessionForScript([], { code: 17, stdout: '', stderr: 'REMOTE_CORE_SLOT_BUSY: 该版本槽位已有安装正在进行（pid 4242），请等它结束后重试' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.installVersion(machineId, '0.2.3')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    // 槽位被占用时要能看到具体原因，不能只报一个笼统的安装失败。
    expect(failed?.reason).toContain('REMOTE_CORE_INSTALL_FAILED')
    expect(failed?.reason).toContain('REMOTE_CORE_SLOT_BUSY')
  })

  it.skipIf(!canRunRemoteShell)('keeps a slot busy while an earlier remote script is still running', async () => {
    // 远端脚本挂在一个停不下来的 node 上：它会一直占着槽位，
    // 这正是槽位锁要防的场景——重置后的重试不能和旧脚本并发发布同一个槽位。
    const home = mkdtempSync(join(tmpdir(), 'dsh-core-slot-'))
    const runtime = join(home, '.dsh-desktop', 'runtime', 'bin')
    const pnpm = join(home, '.dsh-desktop', 'dependencies', 'pnpm', 'bin')
    mkdirSync(runtime, { recursive: true })
    mkdirSync(pnpm, { recursive: true })
    writeFileSync(join(runtime, 'node'), '#!/bin/sh\nsleep 30\n')
    chmodSync(join(runtime, 'node'), 0o755)
    writeFileSync(join(pnpm, 'pnpm.cjs'), '')

    const children: ReturnType<typeof spawn>[] = []
    const pending: Array<(error: Error) => void> = []
    let scriptRuns = 0
    const session: RemoteSession = {
      exec: vi.fn(async (command: string): Promise<RemoteExecResult> => {
        if (command.includes('for dir in "$DEPS"/*'))
          return { code: 0, stdout: '', stderr: '' }
        scriptRuns += 1
        const child = spawn('sh', ['-c', command], { env: { ...process.env, HOME: home } })
        children.push(child)
        let stdout = ''
        let stderr = ''
        child.stdout.on('data', (chunk) => {
          stdout += String(chunk)
        })
        child.stderr.on('data', (chunk) => {
          stderr += String(chunk)
        })
        return await new Promise<RemoteExecResult>((resolve, reject) => {
          child.on('close', code => resolve({ code, stdout, stderr }))
          pending.push(reject)
        })
      }),
      stream: vi.fn(),
      onClosed: vi.fn(),
      close: vi.fn(async () => {
        // 本地会话关闭：本地任务放弃等待，但远端脚本不会因此结束，它还占着槽位。
        pending[0]?.(new Error('session closed by runtime reset'))
      }),
    }
    vi.mocked(machine.openSession).mockResolvedValue(session)

    try {
      const first = await core.installVersion(machineId, '0.2.3')
      const lockDir = join(home, '.dsh-desktop', 'tmp', 'slot-dsh-0.2.3.lock')
      await vi.waitFor(() => {
        expect(readdirSync(lockDir).some(name => name.startsWith('claim-'))).toBe(true)
      }, { timeout: 5000 })

      // 运行时重置后重试：去重登记清空，重试会另起一个远端脚本。
      resetCoreInstallRuntime()
      await vi.waitFor(() => {
        expect(tasks.since(first.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
      })

      const second = await core.installVersion(machineId, '0.2.3')
      await vi.waitFor(() => {
        expect(tasks.since(second.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
      }, { timeout: 10000 })
      const failed = tasks.since(second.taskId!).events.find(event => event.terminal === 'failed')
      // 旧脚本还在跑，重试必须明确失败，不能和旧脚本一起发布这个槽位。
      expect(failed?.reason).toContain('REMOTE_CORE_SLOT_BUSY')
      expect(scriptRuns).toBe(2)
    }
    finally {
      for (const child of children)
        child.kill()
      rmSync(home, { recursive: true, force: true })
    }
  })
})

describe('remote core switch', () => {
  function copiesOf(activeVersion: string, targetVersion: string): RemoteCopyFixture[] {
    return [copyOf('dsh', activeVersion), copyOf(`dsh-${targetVersion}`, targetVersion)]
  }

  it('stops the instance, swaps the slots and starts the downloaded version', async () => {
    const { session, scripts } = sessionForScript(copiesOf('0.2.4', '0.2.5-beta.1'), {
      code: 0,
      stdout: '::dsh switch 互换核心目录\nREMOTE_CORE_SWITCH_STOPPED\nREMOTE_CORE_SWITCH_READY\n',
      stderr: '',
    })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.switchVersion(machineId, '0.2.5-beta.1')

    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'success')).toBe(true)
    })
    expect(beginSwitch).toHaveBeenCalledWith(machineId)
    expect(endSwitch).toHaveBeenCalledWith(machineId)
    expect(bootstrapRestart).not.toHaveBeenCalled()
    const script = scripts.at(-1) ?? ''
    expect(script).toContain('TARGET="$DEPS/dsh-0.2.5-beta.1"')
    expect(script).toContain('BACKUP="$DEPS/dsh-0.2.4"')
    expect(script).toContain('DSH_BIN="$ROOT/dependencies/dsh/node_modules/@deepseek-ai/dsh/lib/bin.js"')
    expect(tasks.since(accepted.taskId!).events.at(-1)?.line).toContain('核心已切换至 0.2.5-beta.1')
  })

  it('fails when the requested version is not installed on the remote', async () => {
    const { session } = sessionForScript([copyOf('dsh', '0.2.4')], { code: 0, stdout: '', stderr: '' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.switchVersion(machineId, '0.2.6')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    expect(failed?.reason).toContain('REMOTE_CORE_SWITCH_FAILED')
    expect(failed?.reason).toContain('核心版本 0.2.6 尚未安装到远端')
  })

  it('refuses a machine that starts the core with a custom command', async () => {
    vi.mocked(machine.profile).mockReturnValue({ id: machineId, name: 'Remote core test', host: 'example.test', port: 22, user: 'tester', remotePort: 3089, profileName: 'remote', startCommand: 'my-own-dsh' } as ReturnType<typeof machine.profile>)
    const { session } = sessionForScript(copiesOf('0.2.4', '0.2.5'), { code: 0, stdout: '', stderr: '' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.switchVersion(machineId, '0.2.5')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    expect(failed?.reason).toContain('自定义启动命令')
  })

  it('restarts the old core when the script rolled the directories back', async () => {
    const { session } = sessionForScript(copiesOf('0.2.4', '0.2.5'), {
      code: 1,
      stdout: 'REMOTE_CORE_SWITCH_STOPPED\n',
      stderr: 'REMOTE_CORE_SWITCH_FAILED: 无法拉起远端核心实例\n',
    })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.switchVersion(machineId, '0.2.5')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    expect(bootstrapRestart).toHaveBeenCalledOnce()
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    expect(failed?.reason).toContain('REMOTE_CORE_SWITCH_FAILED: 无法拉起远端核心实例')
    expect(failed?.reason).toContain('旧版本已重新拉起')
  })

  it('keeps the unknown state when the switch script gives no conclusion', async () => {
    const { session } = sessionForScript(copiesOf('0.2.4', '0.2.5'), { code: 255, stdout: '', stderr: 'connection closed by peer' })
    vi.mocked(machine.openSession).mockResolvedValue(session)

    const accepted = await core.switchVersion(machineId, '0.2.5')
    await vi.waitFor(() => {
      expect(tasks.since(accepted.taskId!).events.some(event => event.terminal === 'failed')).toBe(true)
    })
    // 目录状态未知时不能按「没动过」去重连。
    expect(bootstrapRestart).not.toHaveBeenCalled()
    const failed = tasks.since(accepted.taskId!).events.find(event => event.terminal === 'failed')
    expect(failed?.reason).toContain('REMOTE_CORE_SWITCH_UNRECOVERED')
  })

  it('rejects an unsupported version before taking the machine over', async () => {
    await expect(core.switchVersion(machineId, '0.2.1')).rejects.toThrow('REMOTE_DSH_VERSION_UNSUPPORTED')
    expect(beginSwitch).not.toHaveBeenCalled()
  })

  it('propagates the machine being busy instead of starting a task', async () => {
    beginSwitch.mockImplementationOnce(() => {
      throw new Error('machine is already switching the core')
    })

    await expect(core.switchVersion(machineId, '0.2.5')).rejects.toThrow('machine is already switching the core')
    expect(endSwitch).not.toHaveBeenCalled()
  })
})
