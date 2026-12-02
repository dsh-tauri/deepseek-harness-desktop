import type { CoreProfileItem, CoreSlotState, CoreTarget, CoreTaskAccepted, CoreVersionItem, RemoteInstanceStatus } from '../../shared/core'
import type { MachineId, MachineProfile, RemoteSession } from '../types/index'
import type { RemoteCoreCopy } from './core.utils'
import { defineService } from 'dsh-tauri'
import semver from 'semver'
import { REMOTE_CORE_CAPABILITIES, REMOTE_CORE_PLATFORMS, remoteCoreTargetId } from '../../shared/core'
import { messageOf } from '../../shared/error'
import { clearCoreInstallTask, coreInstallTask, hostConfig, hostRuntimeGeneration, registerCoreInstallTask } from '../config/runtime'
import { readListenerState } from '../utils/instance'
import { assertSupportedDshVersion, listNpmDshVersions, MINIMUM_DSH_VERSION } from '../utils/version'
import { bootstrap } from './bootstrap'
import { buildCoreVersionInstallScript, createBootstrapLineDispatcher, describeExecFailure, parseBootstrapLine, safeProfileName, startCommandFor } from './bootstrap.utils'
import { buildCoreSwitchScript, parseRemoteCopies, remoteCopiesProbeCommand, switchFailureOf, switchStoppedOf } from './core.utils'
import { machine } from './machine'
import { tasks } from './tasks'

export const core = defineService({
  async listProfiles(machineId: MachineId): Promise<CoreProfileItem[]> {
    const configured = machine.profileName(machineId)
    const session = await machine.openSession(machineId)
    try {
      const result = await session.exec([
        'DIR="$HOME/.dsh/profiles"',
        '[ -d "$DIR" ] || exit 0',
        'if [ ! -r "$DIR" ] || [ ! -x "$DIR" ]; then',
        '  echo "REMOTE_PROFILES_UNREADABLE" >&2',
        '  exit 1',
        'fi',
        'if ! ls -A "$DIR" >/dev/null 2>&1; then',
        '  echo "REMOTE_PROFILES_UNREADABLE" >&2',
        '  exit 1',
        'fi',
        'for profile in "$DIR"/*; do',
        '  [ -d "$profile" ] || continue',
        '  basename "$profile"',
        'done',
      ].join('\n'))
      if (result.code !== 0)
        throw new Error(`REMOTE_CORE_PROFILES_UNREADABLE: ${describeExecFailure(result.code, result.stderr)}`)
      const names = result.stdout.split('\n')
        .map(name => name.trim())
        .filter(name => /^[\w-]+$/u.test(name))
      return [...new Set([configured, ...names])]
        .sort((left, right) => left.localeCompare(right))
        .map(name => ({ name, configured: name === configured }))
    }
    finally {
      await session.close().catch(() => undefined)
    }
  },

  /**
   * 只读发现某台机器端口上的实例状态（P3-0，issue #1600）。
   *
   * 期望值取机器条目配置的档案，仅用于 verdict 比对，不覆盖实例自报的 actual。
   * 不写远端；SSH / 快照失败收敛为 unknown，不向 UI 抛错。
   */
  async instanceStatus(machineId: MachineId): Promise<RemoteInstanceStatus> {
    const profile = machine.profile(machineId)
    const expected = safeProfileName(profile.profileName)
    const unknown = (): RemoteInstanceStatus => ({ verdict: 'unknown', expected, port: profile.remotePort })
    let session: Awaited<ReturnType<typeof machine.openSession>>
    try {
      session = await machine.openSession(machineId)
    }
    catch {
      // 只读发现：SSH 建连失败与快照读取失败一样收敛为 unknown，不向 UI 抛错。
      // 机器配置不存在（machine.profile 抛错）仍照常报错。
      return unknown()
    }
    try {
      return await readListenerState(session, profile.remotePort, expected)
    }
    finally {
      await session.close().catch(() => undefined)
    }
  },

  /** 可安装的核心版本：以 npm registry 为唯一真值，按版本号供 UI 选择。 */
  async listVersions(): Promise<CoreVersionItem[]> {
    const versions = await listNpmDshVersions()
    return versions
      .filter(version => semver.valid(version) !== null
        && semver.satisfies(version, `>=${MINIMUM_DSH_VERSION}`, { includePrerelease: true }))
      .sort(compareVersionsDesc)
      .map(version => ({ version, preview: semver.prerelease(version) !== null }))
  },

  async resolve(machineId: MachineId): Promise<CoreTarget> {
    const remoteProfile = machine.profileName(machineId)
    const base = {
      id: remoteCoreTargetId(machineId, remoteProfile),
      scope: 'remote' as const,
      machineId,
      remoteProfile,
      capabilities: [...REMOTE_CORE_CAPABILITIES],
      platforms: [...REMOTE_CORE_PLATFORMS],
    }
    const session = await machine.openSession(machineId)
    try {
      const copies = await readRemoteCopies(session)
      const active = copies.find(copy => copy.name === 'dsh')
      if (active !== undefined && active.unreadable !== undefined) {
        return {
          ...base,
          availability: 'unreadable',
          error: active.unreadable,
          ...active.entry === undefined ? {} : { path: active.entry },
          slots: [],
        }
      }
      if (copies.length === 0)
        return { ...base, availability: 'absent', slots: [] }
      return {
        ...base,
        availability: 'present',
        slots: copies.map(copy => slotOf(copy, copy.name === 'dsh')),
      }
    }
    catch (error) {
      return {
        ...base,
        availability: 'unreadable',
        error: `REMOTE_DSH_STATE_UNKNOWN: ${messageOf(error)}`,
        slots: [],
      }
    }
    finally {
      await session.close().catch(() => undefined)
    }
  },

  /** 用远端的 pnpm 把指定版本装进自己的槽位（不切换）。 */
  async installVersion(machineId: MachineId, version: string, options: { force?: boolean } = {}): Promise<CoreTaskAccepted> {
    assertSupportedDshVersion(version)
    if (machine.isSwitching(machineId))
      throw new Error('REMOTE_CORE_INSTALL_BUSY: 该机器正在切换核心，请等切换结束后再安装')
    const slot = versionSlotOf(version)
    const existing = coreInstallTask(machineId, slot)
    if (existing !== undefined)
      return { taskId: existing }
    const remoteProfile = machine.profileName(machineId)
    const accepted = tasks.create('installVersion', remoteCoreTargetId(machineId, remoteProfile))
    const generation = hostRuntimeGeneration()
    const abort = new AbortController()
    registerCoreInstallTask(machineId, slot, accepted.taskId, abort)
    void installVersionTask(machineId, version, slot, options.force === true, accepted.taskId, generation, abort)
    return accepted
  },

  /** 把某个已安装的版本换成远端当前使用的核心：停实例 → 换槽位 → 拉起。 */
  async switchVersion(machineId: MachineId, version: string): Promise<CoreTaskAccepted> {
    assertSupportedDshVersion(version)
    machine.beginSwitch(machineId)
    const remoteProfile = machine.profileName(machineId)
    const accepted = tasks.create('activate', remoteCoreTargetId(machineId, remoteProfile))
    void switchVersionTask(machineId, version, accepted.taskId)
      .catch((error) => {
        const reason = messageOf(error)
        tasks.append(accepted.taskId, 'failed', reason, { terminal: 'failed', reason })
      })
      .finally(() => machine.endSwitch(machineId))
    return accepted
  },
})

// --- internal ---

async function readRemoteCopies(session: RemoteSession): Promise<RemoteCoreCopy[]> {
  const result = await session.exec(remoteCopiesProbeCommand())
  if (result.code !== 0)
    throw new Error(`REMOTE_DSH_STATE_UNKNOWN: ${describeExecFailure(result.code, result.stderr)}`)
  return parseRemoteCopies(result.stdout)
}

function slotOf(copy: RemoteCoreCopy, isActive: boolean): CoreSlotState {
  const path = copy.entry === undefined ? {} : { path: copy.entry }
  if (copy.unreadable !== undefined) {
    return {
      kind: 'unreadable',
      slotKey: copy.name,
      ...isActive ? {} : { tag: copy.name },
      ...path,
      dir: copy.dir,
      error: copy.unreadable,
    }
  }
  const version = copy.version ?? ''
  try {
    assertSupportedDshVersion(version)
  }
  catch (error) {
    return {
      kind: 'unsupported',
      slotKey: copy.name,
      version,
      ...isActive ? {} : { tag: copy.name },
      ...path,
      dir: copy.dir,
      error: messageOf(error),
    }
  }
  return {
    kind: 'installed',
    slotKey: copy.name,
    version,
    ...isActive ? {} : { tag: copy.name },
    ...path,
    dir: copy.dir,
    active: isActive,
    removable: !isActive,
    preview: semver.prerelease(version) !== null,
  }
}

function compareVersionsDesc(left: string, right: string): number {
  const leftVersion = semver.parse(left)
  const rightVersion = semver.parse(right)
  if (leftVersion !== null && rightVersion !== null)
    return rightVersion.compare(leftVersion)
  return right.localeCompare(left)
}

/** 版本槽位目录名：入口探测只认 dsh / dsh-* / src-* 目录，因此槽位以版本号为后缀。 */
function versionSlotOf(version: string): string {
  return `dsh-${version.replace(/[^\w.-]/gu, '-')}`
}

async function installVersionTask(machineId: MachineId, version: string, slot: string, force: boolean, taskId: string, generation: number, abort: AbortController): Promise<void> {
  let session: RemoteSession | undefined
  const closeOnAbort = (): void => {
    void session?.close().catch(() => undefined)
  }
  abort.signal.addEventListener('abort', closeOnAbort, { once: true })
  try {
    if (generation !== hostRuntimeGeneration())
      throw new Error('REMOTE_CORE_INSTALL_CANCELLED: 运行时已重置')
    session = await machine.openSession(machineId, abort.signal)
    if (generation !== hostRuntimeGeneration())
      throw new Error('REMOTE_CORE_INSTALL_CANCELLED: 运行时已重置')
    try {
      tasks.append(taskId, 'probe', `准备安装核心版本 ${version}`)
      const dispatch = createBootstrapLineDispatcher((line) => {
        const parsed = parseBootstrapLine(line)
        tasks.append(taskId, parsed.stage, parsed.line)
      })
      const result = await session.exec(buildCoreVersionInstallScript(version, { slot, force }), {
        timeoutMs: hostConfig().installTimeoutMs ?? 1_800_000,
        onData: chunk => dispatch.push(chunk),
      })
      dispatch.flush()
      if (result.code !== 0) {
        const stream = result.stderr.trim() === '' ? result.stdout.trim() : result.stderr.trim()
        const tail = stream === '' ? '(无输出)' : stream.split('\n').slice(-5).join(' | ')
        throw new Error(`REMOTE_CORE_INSTALL_FAILED: 远端安装 ${version} 失败（exit ${result.code}）：${tail}`)
      }
      tasks.append(taskId, 'install', `已安装核心版本 ${version}`, { terminal: 'success' })
    }
    finally {
      await session.close().catch(() => undefined)
    }
  }
  catch (error) {
    const message = messageOf(error)
    tasks.append(taskId, 'failed', message, { terminal: 'failed', reason: message })
  }
  finally {
    abort.signal.removeEventListener('abort', closeOnAbort)
    await session?.close().catch(() => undefined)
    clearCoreInstallTask(machineId, slot, taskId)
  }
}

async function switchVersionTask(machineId: MachineId, version: string, taskId: string): Promise<void> {
  let session: RemoteSession | undefined
  try {
    session = await machine.openSession(machineId)
    const profile = machine.profile(machineId)
    tasks.append(taskId, 'probe', `检查核心版本 ${version}`)
    const copies = await readRemoteCopies(session)
    const active = copies.find(copy => copy.name === 'dsh')
    if (active === undefined)
      throw new Error('REMOTE_CORE_SWITCH_FAILED: 当前使用的核心副本不存在')
    if (active.unreadable !== undefined || active.version === undefined || active.entry === undefined)
      throw new Error('REMOTE_CORE_SWITCH_FAILED: 当前使用的核心副本不可读，无法切换')
    // 自定义启动命令可能拉起另一份核心：目录换了它也不跟着换，这种机器不能切。
    if (profile.startCommand !== undefined)
      throw new Error('REMOTE_CORE_SWITCH_FAILED: 该机器配置了自定义启动命令，无法保证切换到目标副本')
    const target = targetCopyOf(copies, version)
    if (target === undefined || target.version === undefined || target.entry === undefined)
      throw new Error(`REMOTE_CORE_SWITCH_FAILED: 核心版本 ${version} 尚未安装到远端`)
    assertSupportedDshVersion(target.version)
    const config = hostConfig()
    tasks.append(taskId, 'switch', `停止远端实例，切换至 ${version}`)
    const result = await session.exec(buildCoreSwitchScript({
      targetSlot: target.name,
      backupSlot: backupSlotOf(copies, active, target.name),
      runId: taskId,
      // 停实例用的档案名要与拉起时用的完全一致：拉起走的是 safeProfileName 规范化过的名字。
      profileName: safeProfileName(profile.profileName),
      remotePort: profile.remotePort,
      startCommand: startCommandFor(profile, undefined, activeEntryAfterSwitch(target)),
      healthPollAttempts: config.healthPollAttempts,
      healthPollIntervalMs: config.healthPollIntervalMs,
      activeVersion: active.version,
      targetVersion: target.version,
    }), { timeoutMs: Math.max(60_000, config.healthPollAttempts * config.healthPollIntervalMs + 60_000) })
    if (result.code === 0) {
      tasks.append(taskId, 'switch', `核心已切换至 ${version}`, { terminal: 'success' })
      return
    }
    const failure = switchFailureOf(result.stdout, result.stderr, result.code)
    let reason = failure.message
    // 目录已换回去、实例还停着：把旧核心重新拉起来，别把机器留在停服状态。
    if (failure.recovered && switchStoppedOf(result.stdout)) {
      tasks.append(taskId, 'rollback', '目录已换回切换前状态，重新拉起旧核心')
      const recovery = await restartInstance(session, profile, taskId)
      reason = recovery === ''
        ? `${failure.message}；旧版本已重新拉起`
        : `${failure.message}；旧版本拉起失败：${recovery}`
    }
    tasks.append(taskId, 'failed', reason, { terminal: 'failed', reason })
  }
  catch (error) {
    const message = messageOf(error)
    const reason = message.startsWith('REMOTE_CORE_SWITCH') || message.startsWith('REMOTE_DSH_VERSION_UNSUPPORTED')
      ? message
      : `REMOTE_CORE_SWITCH_FAILED: ${message}`
    tasks.append(taskId, 'failed', reason, { terminal: 'failed', reason })
  }
  finally {
    await session?.close().catch(() => undefined)
  }
}

/** 失败恢复：目录已经换了回去，按现有的重启原语把旧核心重新拉起并等就绪。 */
async function restartInstance(session: RemoteSession, profile: MachineProfile, taskId: string): Promise<string> {
  try {
    await bootstrap.restart(session, profile, {
      onEvent: (stage, line, options) => {
        // 恢复是切换任务的子步骤：只留进度，终态由切换任务自己写。
        if (options?.terminal === undefined)
          tasks.append(taskId, stage, line)
      },
    })
    return ''
  }
  catch (error) {
    return messageOf(error)
  }
}

/** 目标副本：优先精确命中的 dsh-<version>，否则取任意同版本副本。 */
function targetCopyOf(copies: RemoteCoreCopy[], version: string): RemoteCoreCopy | undefined {
  const candidates = copies.filter(copy => copy.name !== 'dsh'
    && copy.version === version
    && copy.unreadable === undefined
    && copy.entry !== undefined)
  return candidates.find(copy => copy.name === versionSlotOf(version)) ?? candidates[0]
}

/** 旧核心的落位槽位：优先按版本命名，被占用时顺延，避免把当前核心挪进别人的目录。 */
function backupSlotOf(copies: RemoteCoreCopy[], active: RemoteCoreCopy, targetSlot: string): string {
  const occupied = new Set(copies.map(copy => copy.name))
  const preferred = versionSlotOf(active.version ?? 'unknown')
  for (const candidate of [preferred, `${preferred}-previous`, `${preferred}-previous-2`]) {
    if (candidate === 'dsh' || candidate === targetSlot || occupied.has(candidate))
      continue
    return candidate
  }
  throw new Error('REMOTE_CORE_SWITCH_FAILED: 没有可用的备份槽位')
}

/** 目标副本换到活动目录后，启动入口要跟着换到 dependencies/dsh 下。 */
function activeEntryAfterSwitch(target: RemoteCoreCopy): string {
  const entry = target.entry ?? ''
  if (!entry.startsWith(`${target.dir}/`))
    throw new Error(`REMOTE_CORE_SLOT_INVALID: 目标核心入口路径与槽位不符 ${entry}`)
  const relative = entry.slice(target.dir.length + 1)
  if (!/^[\w@./-]+$/u.test(relative) || relative.includes('..'))
    throw new Error(`REMOTE_CORE_SLOT_INVALID: 非法核心入口路径 ${relative}`)
  return `"$ROOT/dependencies/dsh/${relative}"`
}
