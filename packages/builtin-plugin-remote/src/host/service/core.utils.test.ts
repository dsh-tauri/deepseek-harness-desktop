import type { AddressInfo } from 'node:net'
import type { RemoteExecResult } from '../types/index'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { buildCoreSwitchScript, parseRemoteCopies, remoteCopiesProbeCommand, switchFailureOf, switchStoppedOf } from './core.utils'

const homes: string[] = []

const canPollPort = spawnSync('sh', ['-c', 'command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1']).status === 0

async function freePort(): Promise<number> {
  const server = createServer()
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve))
  const port = (server.address() as AddressInfo).port
  await new Promise<void>(resolve => server.close(() => resolve()))
  return port
}

function fixtureHome(): { home: string, deps: string } {
  const home = mkdtempSync(join(tmpdir(), 'dsh-core-copies-'))
  homes.push(home)
  const deps = join(home, '.dsh-desktop', 'dependencies')
  mkdirSync(deps, { recursive: true })
  return { home, deps }
}

function completeCopy(deps: string, name: string, version: string): void {
  const dir = join(deps, name)
  mkdirSync(join(dir, 'node_modules/@deepseek-ai/dsh/lib'), { recursive: true })
  writeFileSync(join(dir, 'node_modules/@deepseek-ai/dsh/lib/bin.js'), '')
  writeFileSync(join(dir, 'node_modules/@deepseek-ai/dsh/package.json'), JSON.stringify({ version }))
}

function versionOf(deps: string, name: string): string | undefined {
  const file = join(deps, name, 'node_modules/@deepseek-ai/dsh/package.json')
  if (!existsSync(file))
    return undefined
  return (JSON.parse(readFileSync(file, 'utf8')) as { version?: string }).version
}

function runSwitch(home: string, script: string): RemoteExecResult {
  const result = spawnSync('sh', ['-c', script], {
    encoding: 'utf8',
    env: { ...process.env, HOME: home },
    timeout: 60_000,
  })
  return { code: result.status, stdout: result.stdout, stderr: result.stderr }
}

afterEach(() => {
  for (const home of homes.splice(0))
    rmSync(home, { recursive: true, force: true })
})

describe('remote core copy probe', () => {
  it('skips staging directories and directories without a core entry', () => {
    const { home, deps } = fixtureHome()
    completeCopy(deps, 'dsh', '0.2.2-rc.1')
    completeCopy(deps, 'dsh-0.2.3-1.new', '0.2.3')
    // 安装脚本的暂存与就绪目录带运行级后缀，同样不能被当成一个副本。
    completeCopy(deps, 'dsh-0.2.3-1.new.4242', '0.2.3')
    completeCopy(deps, 'dsh-0.2.3-1.ready.4242', '0.2.3')
    mkdirSync(join(deps, 'dsh-broken'))

    const result = spawnSync('sh', ['-c', remoteCopiesProbeCommand()], {
      encoding: 'utf8',
      env: { ...process.env, HOME: home },
    })

    expect(result.status).toBe(0)
    expect(parseRemoteCopies(result.stdout).map(copy => copy.name)).toEqual(['dsh'])
  })
})

describe('remote core switch script', () => {
  function scriptOf(overrides: Partial<Parameters<typeof buildCoreSwitchScript>[0]> = {}): string {
    return buildCoreSwitchScript({
      targetSlot: 'dsh-0.2.5',
      backupSlot: 'dsh-0.2.4',
      runId: 'task-1',
      profileName: 'remote',
      remotePort: 41990,
      startCommand: 'echo start-core',
      healthPollAttempts: 1,
      healthPollIntervalMs: 200,
      activeVersion: '0.2.4',
      targetVersion: '0.2.5',
      ...overrides,
    })
  }

  it('在一个脚本里停止实例、互换槽位、拉起新核心并等端口就绪', () => {
    const script = scriptOf()

    expect(script).toContain('TARGET="$DEPS/dsh-0.2.5"')
    expect(script).toContain('BACKUP="$DEPS/dsh-0.2.4"')
    expect(script).toContain('log switch "停止远端核心实例"')
    expect(script).toContain('mv "$DEPS/dsh" "$BACKUP"')
    expect(script).toContain('mv "$TARGET" "$DEPS/dsh"')
    expect(script).toContain('echo start-core')
    expect(script).toContain('http://127.0.0.1:41990/')
    expect(script).toContain('REMOTE_CORE_SWITCH_STOPPED')
    expect(script).toContain('REMOTE_CORE_SWITCH_READY')
    // 停、换、起必须同属一次远端操作：中间没有交给别处的空档。
    expect(script.indexOf('stop_instance')).toBeLessThan(script.indexOf('mv "$DEPS/dsh" "$BACKUP"'))
    expect(script.indexOf('mv "$TARGET" "$DEPS/dsh"')).toBeLessThan(script.indexOf('echo start-core'))
  })

  it('同时占住当前、目标与备份三个槽位，与安装和另一次切换互斥', () => {
    const script = scriptOf()

    expect(script).toContain('LOCKDIR_ACTIVE="$ROOT/tmp/slot-dsh.lock"')
    expect(script).toContain('LOCKDIR_TARGET="$ROOT/tmp/slot-dsh-0.2.5.lock"')
    expect(script).toContain('LOCKDIR_BACKUP="$ROOT/tmp/slot-dsh-0.2.4.lock"')
    expect(script).toContain('REMOTE_CORE_SLOT_BUSY:active')
    expect(script).toContain('REMOTE_CORE_SLOT_BUSY:target')
    expect(script).toContain('REMOTE_CORE_SLOT_BUSY:backup')
    // 备份槽位被别人占了就直接失败，绝不把当前核心挪进别人的目录。
    expect(script).toContain('[ ! -e "$BACKUP" ] || fail "备份槽位已被占用，请重试"')
  })

  it('占槽之后核对两份副本还是探测时看到的那一份', () => {
    const script = scriptOf()

    expect(script).toContain('_ver="$(dsh_version_of "$DEPS/dsh" || true)"')
    expect(script).toContain(`[ "$_ver" = '0.2.4' ] || fail "核心副本已变化，请重新尝试"`)
    expect(script).toContain(`[ "$_ver" = '0.2.5' ] || fail "核心副本已变化，请重新尝试"`)
  })

  it('拒绝非法槽位名与空启动命令', () => {
    expect(() => scriptOf({ targetSlot: '../escape' })).toThrow('REMOTE_CORE_SLOT_INVALID')
    expect(() => scriptOf({ backupSlot: 'dsh-0.2.5' })).toThrow('REMOTE_CORE_SWITCH_FAILED')
    expect(() => scriptOf({ startCommand: '   ' })).toThrow('REMOTE_CORE_SWITCH_FAILED')
  })

  it.skipIf(!canPollPort)('互换两个槽位并把新核心拉起来', async () => {
    const { home, deps } = fixtureHome()
    completeCopy(deps, 'dsh', '0.2.4')
    completeCopy(deps, 'dsh-0.2.5', '0.2.5')
    const port = await freePort()
    const script = scriptOf({
      remotePort: port,
      startCommand: `node -e "const s=require('http').createServer((q,r)=>r.end('ok'));s.listen(${port});setTimeout(()=>process.exit(0), 8000)" >/dev/null 2>&1 &`,
      // 就绪探测要覆盖 node 冷启动：1 次 × 200ms 在 CI 上必然踩空。
      healthPollAttempts: 15,
      healthPollIntervalMs: 500,
    })

    const result = runSwitch(home, script)

    expect(result.code, result.stderr).toBe(0)
    expect(result.stdout).toContain('REMOTE_CORE_SWITCH_READY')
    expect(versionOf(deps, 'dsh')).toBe('0.2.5')
    expect(versionOf(deps, 'dsh-0.2.4')).toBe('0.2.4')
    expect(existsSync(join(deps, 'dsh-0.2.5'))).toBe(false)
    // 当前核心的身份由目录 + 包版本决定，不额外写激活指针。
    expect(existsSync(join(deps, '.active-tag'))).toBe(false)
  })

  it.skipIf(!canPollPort)('拉不起来时把目录换回去，并报告已回滚', async () => {
    const { home, deps } = fixtureHome()
    completeCopy(deps, 'dsh', '0.2.4')
    completeCopy(deps, 'dsh-0.2.5', '0.2.5')
    const script = scriptOf({ remotePort: await freePort(), startCommand: 'false' })

    const result = runSwitch(home, script)

    expect(result.code).not.toBe(0)
    expect(result.stderr).toContain('REMOTE_CORE_SWITCH_FAILED')
    expect(result.stderr).not.toContain('REMOTE_CORE_SWITCH_UNRECOVERED')
    expect(switchStoppedOf(result.stdout)).toBe(true)
    expect(versionOf(deps, 'dsh')).toBe('0.2.4')
    expect(versionOf(deps, 'dsh-0.2.5')).toBe('0.2.5')
    expect(existsSync(join(deps, 'dsh-0.2.4'))).toBe(false)
    expect(switchFailureOf(result.stdout, result.stderr, result.code)).toMatchObject({ recovered: true, unknown: false })
  })

  it.skipIf(!canPollPort)('备份槽位已被占用时不动当前核心', async () => {
    const { home, deps } = fixtureHome()
    completeCopy(deps, 'dsh', '0.2.4')
    completeCopy(deps, 'dsh-0.2.5', '0.2.5')
    completeCopy(deps, 'dsh-0.2.4', '0.2.4')
    const script = scriptOf({ remotePort: await freePort() })

    const result = runSwitch(home, script)

    expect(result.code).not.toBe(0)
    expect(result.stderr).toContain('备份槽位已被占用')
    expect(switchStoppedOf(result.stdout)).toBe(false)
    expect(versionOf(deps, 'dsh')).toBe('0.2.4')
    expect(versionOf(deps, 'dsh-0.2.5')).toBe('0.2.5')
  })
})

describe('switch script conclusions', () => {
  it('recognises the stop marker once the script has stopped the instance', () => {
    expect(switchStoppedOf('::dsh switch 停实例\nREMOTE_CORE_SWITCH_STOPPED\n')).toBe(true)
    expect(switchStoppedOf('::dsh switch 停实例\n')).toBe(false)
  })

  it('treats a rolled-back failure as recoverable and an unrecovered one as unknown', () => {
    expect(switchFailureOf('REMOTE_CORE_SWITCH_STOPPED\n', 'REMOTE_CORE_SWITCH_FAILED: 无法启用目标核心副本\n', 1))
      .toEqual({ message: 'REMOTE_CORE_SWITCH_FAILED: 无法启用目标核心副本', recovered: true, unknown: false })
    expect(switchFailureOf('', 'REMOTE_CORE_SWITCH_UNRECOVERED: 回滚失败\n', 1))
      .toMatchObject({ recovered: false, unknown: false })
  })

  it('keeps a busy slot as a definite failure that touched nothing', () => {
    const failure = switchFailureOf('', '::dsh failed REMOTE_CORE_SLOT_BUSY:target: 目标核心槽位正在被其它操作占用（pid 4242），请等它结束后重试\n', 17)
    expect(failure.recovered).toBe(false)
    expect(failure.unknown).toBe(false)
    expect(failure.message).toContain('REMOTE_CORE_SLOT_BUSY:target')
  })

  it('reports a missing conclusion as unknown instead of assuming nothing changed', () => {
    const failure = switchFailureOf('', 'connection closed by peer', 255)
    expect(failure.unknown).toBe(true)
    expect(failure.message).toContain('REMOTE_CORE_SWITCH_UNRECOVERED')
    expect(failure.message).toContain('exit 255')
  })
})
