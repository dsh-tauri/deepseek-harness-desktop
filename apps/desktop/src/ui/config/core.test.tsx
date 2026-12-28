// @vitest-environment jsdom
import type { DependenciesRootPreview, DependenciesRootStatus, HarnessCore, PackageManagerStatus } from '@/types'
import { OverlaysProvider } from '@overlastic/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { createInstance } from 'i18next'
import { I18nextProvider } from 'react-i18next'
import semver from 'semver'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import enUS from '@/i18n/locales/en-US.json'
import { readManifest } from '../../../../../scripts/bundle-metadata.mjs'
import { ConfigCore } from './core'

const minimum = readManifest().engines.dsh.minimum
const baseline = new semver.SemVer(minimum)
const series = `${baseline.major}.${baseline.minor}`
const stable = `${series}.${baseline.patch + 2}`
const nextPatch = `${series}.${baseline.patch + 1}`
const previousSeries = `${baseline.major}.${baseline.minor - 1}.0`
const belowMinimum = `${series}.${baseline.patch}-0`
const nextSeries = `${baseline.major}.${baseline.minor + 1}.0`

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  restart: vi.fn(),
  toast: Object.assign(vi.fn(), { close: vi.fn(), update: vi.fn() }),
  coreStart: vi.fn(async () => true),
  coreActivate: vi.fn(async () => true),
  settingRefresh: vi.fn(async () => {}),
  listeners: {} as Record<string, (event: { payload: any }) => void>,
  loadRemoteMachines: vi.fn(),
  getCoreCurrent: vi.fn(),
  getCoreProfiles: vi.fn(),
  getCoreVersions: vi.fn(),
  getCoreTasksEvents: vi.fn(),
  postCoreInstall: vi.fn(),
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@/store', () => ({
  store: {
    harness: { restart: mocks.restart },
    coreDownload: { start: mocks.coreStart, activate: mocks.coreActivate },
    setting: { refresh: mocks.settingRefresh },
  },
}))
vi.mock('@/utils/toast', () => ({ toast: mocks.toast }))
vi.mock('@/hooks/use-listen', () => ({
  useListen: (name: string, handler: (event: { payload: any }) => void) => {
    mocks.listeners[name] = handler
  },
}))
vi.mock('@/hooks/use-remote', () => ({
  dotClassOf: () => 'bg-success',
  loadRemoteMachines: mocks.loadRemoteMachines,
}))
vi.mock('@/apis/remote', () => ({
  getCoreCurrent: mocks.getCoreCurrent,
  getCoreProfiles: mocks.getCoreProfiles,
  getCoreVersions: mocks.getCoreVersions,
  getCoreTasksEvents: mocks.getCoreTasksEvents,
  postCoreInstall: mocks.postCoreInstall,
}))

const localFixture: HarnessCore = {
  id: 'local',
  source: 'local',
  version: minimum,
  tag: '',
  path: '/fixture/local/bin.js',
  dir: '/fixture/local',
  present: true,
  active: false,
  removable: false,
  preview: false,
  orphaned: false,
  bundled: false,
}
const managedFixture: HarnessCore = {
  id: `app-dsh-${nextPatch}-41234040595`,
  source: 'app',
  version: nextPatch,
  tag: `dsh-${nextPatch}-41234040595`,
  path: '/fixture/managed',
  dir: '/fixture/managed',
  present: true,
  active: true,
  removable: false,
  preview: false,
  orphaned: false,
  bundled: false,
}
const clients = new Set<QueryClient>()
let cores: HarnessCore[]
let translations = createInstance()
let updateVersion: string
let updateError: string | Error | null
let coreAsar: boolean
let coreAsarError: string | Error | null
let asarWait: Promise<void> | null
let depsRoot: DependenciesRootStatus
let depsPreview: DependenciesRootPreview
let depsPick: string | null
let depsMigrateError: string | Error | null
let packageManagerStatus: PackageManagerStatus
let switchLocalPnpmError: string | Error | null

function makeTool(name: 'npm' | 'pnpm', path: string, version: string, extra: Record<string, unknown> = {}) {
  return {
    tool: name,
    path,
    node_path: '/opt/node/bin/node',
    version,
    source: 'bundled',
    compatible: true,
    reason: null,
    user_detected: false,
    user_path: null,
    native: false,
    takeover_enabled: true,
    takeover_available: true,
    takeover_disabled: false,
    takeover_reason: null,
    candidates_checked: [],
    stderr: null,
    last_effective_at: null,
    ...extra,
  } as PackageManagerStatus['pnpm']
}

function makePackageManagerStatus(overrides: Partial<PackageManagerStatus> = {}): PackageManagerStatus {
  return {
    preference: 'auto',
    npm: makeTool('npm', 'C:/DSH/npm/npm-cli.js', '10.9.4'),
    pnpm: makeTool('pnpm', 'C:/DSH/pnpm/pnpm.cjs', '11.7.0'),
    diagnostics: {},
    ...overrides,
  }
}

let dialogsOpened = 0

/** 打开确认框；登记次数好让 afterEach 知道要等 overlastic 的消失延迟落定 */
function findDialog() {
  dialogsOpened += 1
  return screen.findByRole('alertdialog')
}

function renderCore() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  clients.add(client)
  return {
    client,
    ...render(
      <I18nextProvider i18n={translations}>
        <QueryClientProvider client={client}>
          <OverlaysProvider>
            <ConfigCore />
          </OverlaysProvider>
        </QueryClientProvider>
      </I18nextProvider>,
    ),
  }
}

function expectNoCoreOrProfileSwitch() {
  const commands = mocks.invoke.mock.calls.map(([command]) => command)
  expect(commands).not.toContain('set_active_core')
  expect(commands).not.toContain('create_profile')
  expect(commands).not.toContain('set_active_profile')
  expect(mocks.restart).not.toHaveBeenCalled()
}

function expectManagedWarning() {
  expect(mocks.toast).toHaveBeenCalledWith('Switch to a managed core before updating', {
    variant: 'warning',
    description: 'The package manager chooses the target version. Switch to a downloaded managed core first, update, then switch back manually.',
    timeout: 10_000,
  })
}

beforeEach(async () => {
  vi.clearAllMocks()
  cores = [{ ...localFixture }, { ...managedFixture }]
  updateVersion = nextPatch
  updateError = null
  coreAsar = true
  coreAsarError = null
  asarWait = null
  depsRoot = {
    root: 'C:\\Users\\me\\AppData\\Roaming\\dsh-tauri\\dependencies',
    defaultRoot: 'C:\\Users\\me\\AppData\\Roaming\\dsh-tauri\\dependencies',
    custom: false,
    movable: true,
  }
  depsPreview = {
    source: depsRoot.root,
    target: 'D:\\DSH deps',
    totalFiles: 120,
    totalBytes: 1024 * 1024 * 1024,
    targetFreeBytes: 200 * 1024 * 1024 * 1024,
    enoughSpace: true,
  }
  depsPick = 'D:\\DSH deps'
  depsMigrateError = null
  packageManagerStatus = makePackageManagerStatus()
  switchLocalPnpmError = null
  translations = createInstance()
  await translations.init({
    lng: 'en-US',
    fallbackLng: 'en-US',
    resources: { 'en-US': { translation: enUS } },
    interpolation: { escapeValue: false },
  })
  mocks.restart.mockResolvedValue(undefined)
  mocks.loadRemoteMachines.mockResolvedValue({ enabled: false, machines: [] })
  mocks.getCoreCurrent.mockResolvedValue({ item: undefined, error: 'REMOTE_CORE_UNAVAILABLE' })
  mocks.getCoreProfiles.mockResolvedValue({ items: [] })
  mocks.getCoreVersions.mockResolvedValue({ items: [] })
  mocks.getCoreTasksEvents.mockResolvedValue({ items: [] })
  mocks.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command === 'get_cores')
      return cores.map(core => ({ ...core }))
    if (command === 'get_core_asar')
      return coreAsar
    if (command === 'get_package_manager_status')
      return { ...packageManagerStatus }
    if (command === 'set_package_manager') {
      packageManagerStatus = {
        ...packageManagerStatus,
        preference: args?.packageManager as PackageManagerStatus['preference'],
      }
      return { ...packageManagerStatus }
    }
    if (command === 'switch_to_local_pnpm_core') {
      if (switchLocalPnpmError)
        throw switchLocalPnpmError
      cores = cores.map(core => ({ ...core, active: core.source === 'local' && core.packageManager === 'pnpm' }))
      return { ...cores.find(core => core.active) }
    }
    if (command === 'get_dependencies_root_status')
      return { ...depsRoot }
    if (command === 'pick_dependencies_root')
      return depsPick
    if (command === 'preview_dependencies_root_migration')
      return { ...depsPreview }
    if (command === 'migrate_dependencies_root') {
      if (depsMigrateError)
        throw depsMigrateError
      depsRoot = { ...depsRoot, root: args?.path as string, custom: true }
      return { source: depsPreview.source, target: args?.path, movedTo: '', files: 120, bytes: 2048 }
    }
    if (command === 'set_core_asar') {
      if (coreAsarError)
        throw coreAsarError
      if (asarWait)
        await asarWait
      coreAsar = args?.enabled === true
      return undefined
    }
    if (command === 'set_active_core')
      return { ...managedFixture, active: true }
    if (command === 'update_local_core') {
      if (updateError)
        throw updateError
      cores[0] = { ...cores[0], version: updateVersion }
      return updateVersion
    }
    if (command === 'get_profiles')
      return [{ id: 'core-0.2.1', name: 'Core-0.2.1', active: true }]
    throw new Error(`Unexpected command: ${command}`)
  })
})

afterEach(async () => {
  // overlastic 关闭对话框后有 300ms 消失延迟，定时器必须在本文件的 jsdom 环境销毁前
  // 落定，否则它的 setState 会在下一个测试文件里执行并撞上 window 未定义（CI 上
  // 稳定复现，本地因时序恰好不触发）。只有真正开过对话框的用例才付这份等待。
  if (dialogsOpened > 0)
    await new Promise<void>(resolve => setTimeout(resolve, 400))
  dialogsOpened = 0
  cleanup()
  for (const client of clients)
    client.clear()
  clients.clear()
  vi.restoreAllMocks()
})

it('核心版本列表加载时只显示核心加载提示，列表就绪后移除提示', async () => {
  renderCore()

  expect(screen.getByText('Loading core').textContent).toBe('Loading core')
  expect(screen.queryByText('Loading plugins…')).toBeNull()
  await screen.findByRole('checkbox', { name: nextPatch })
  expect(screen.queryByText('Loading core')).toBeNull()
})

it('本地核心缺失提示使用共享 Empty 的小尺寸变体', async () => {
  cores = [{ ...managedFixture }]
  renderCore()

  const hint = await screen.findByText('No local core detected. Install @deepseek-ai/dsh globally via npm/pnpm and the desktop will prefer it automatically.')
  expect(hint.className).toContain('px-2.5')
  expect(hint.className).toContain('py-1.5')
  expect(hint.className).toContain('text-[11px]')
  expect(hint.className).toContain('leading-4')
  expect(hint.className).not.toContain('p-3')
})

describe('核心激活兼容性', () => {
  it.each([
    ['CORE_VERSION_LEGACY_DIRECTORY', 'This core uses an unsupported directory format. Download a current core.'],
    ['CORE_VERSION_LEGACY_DIRECTORY: directory cores are unsupported', 'This core uses an unsupported directory format. Download a current core.'],
    ['CORE_VERSION_INVALID_ASAR: invalid archive', 'This core is unavailable. Download it again.'],
    ['CORE_VERSION_LEGACY_DIRECTORY_EXTRA: other failure', 'This core is unavailable. Download it again.'],
  ])('有错误的 app 行不可通过复选框或行点击激活：%s', async (error, hint) => {
    cores = [{ ...managedFixture, active: false, removable: true, orphaned: true, error }]
    renderCore()

    const checkbox = await screen.findByRole('checkbox', { name: nextPatch })
    expect((checkbox as HTMLInputElement).disabled).toBe(true)
    expect(screen.getByText(hint).textContent).toBe(hint)
    fireEvent.click(checkbox)
    fireEvent.click(screen.getByText(nextPatch))

    expect(screen.queryByRole('alertdialog')).toBeNull()
    expectNoCoreOrProfileSwitch()
    expect((screen.getByRole('button', { name: 'Uninstall' }) as HTMLButtonElement).disabled).toBe(false)
    expect((screen.getByRole('button', { name: 'Open folder' }) as HTMLButtonElement).disabled).toBe(false)
  })

  it.each([previousSeries, belowMinimum, nextSeries])('范围外的 app 版本不能激活：%s', async (version) => {
    cores = [{ ...managedFixture, version, active: false }]
    renderCore()
    fireEvent.click(await screen.findByRole('button', { name: 'Incompatible versions (1)' }))

    const checkbox = screen.getByRole('checkbox', { name: version })
    expect((checkbox as HTMLInputElement).disabled).toBe(true)
    fireEvent.click(checkbox)
    fireEvent.click(screen.getByText(version))

    expect(screen.queryByRole('alertdialog')).toBeNull()
    expectNoCoreOrProfileSwitch()
  })

  it.each([minimum, nextPatch])('清单基线和同系列更高补丁直接显示且可激活：%s', async (version) => {
    cores = [{ ...managedFixture, id: `app-dsh-${version}-1`, version, tag: `dsh-${version}-1`, active: false }]
    renderCore()

    const checkbox = await screen.findByRole('checkbox', { name: version })
    expect((checkbox as HTMLInputElement).disabled).toBe(false)
    expect(screen.queryByRole('button', { name: 'Incompatible versions (1)' })).toBeNull()
    fireEvent.click(checkbox)

    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_active_core', { id: `app-dsh-${version}-1` }))
    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
  })

  it.each(['row', 'checkbox'])('远程已移除但无错误的 orphaned asar 核心仍可通过 %s 激活', async (target) => {
    cores = [{ ...managedFixture, path: '/fixture/managed/core.asar', active: false, orphaned: true, error: null }]
    renderCore()

    const checkbox = await screen.findByRole('checkbox', { name: nextPatch })
    expect((checkbox as HTMLInputElement).disabled).toBe(false)
    fireEvent.click(target === 'row' ? screen.getByText(nextPatch) : checkbox)

    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_active_core', { id: managedFixture.id }))
    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
  })
})

describe('本地核心更新档案安全', () => {
  it('不再提供远端机器选择器，核心页只管理本机', async () => {
    mocks.loadRemoteMachines.mockResolvedValue({
      enabled: true,
      machines: [{ id: 'build', name: 'Build box', state: 'connected' }],
    })
    renderCore()

    expect(await screen.findByText(minimum)).toBeTruthy()
    expect(screen.queryByTestId('dsh-config-core-target')).toBeNull()
    expect(screen.queryByTestId('dsh-core-remote-list')).toBeNull()
  })

  it('在用本地核心不可原地更新，提示先切受管核心且不发送更新命令', async () => {
    cores[0].active = true
    cores[1].active = false
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: 'Update Local Core' }))

    await waitFor(expectManagedWarning)
    expect(mocks.invoke).not.toHaveBeenCalledWith('update_local_core')
    expectNoCoreOrProfileSwitch()
  })

  it('未在用的本地核心可更新至包管理器实际版本，保持受管核心并提示手动切回', async () => {
    updateVersion = nextSeries
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: 'Update Local Core' }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(`Local core updated: ${nextSeries}`, {
      variant: 'success',
      description: 'The desktop will keep using the current managed core. Switch back to the local core manually.',
      timeout: 10_000,
    }))
    expect(mocks.invoke).toHaveBeenCalledWith('update_local_core')
    expect((screen.getByRole('checkbox', { name: nextPatch }) as HTMLInputElement).checked).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: 'Incompatible versions (1)' }))
    const updatedLocal = screen.getByRole('checkbox', { name: nextSeries })
    expect((updatedLocal as HTMLInputElement).checked).toBe(false)
    fireEvent.click(updatedLocal)
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(mocks.toast).toHaveBeenLastCalledWith('Local core version is unsupported', {
      variant: 'warning',
      description: `This desktop supports only dsh ${series}, starting from ${minimum}. Install a supported local version before switching back.`,
      timeout: 10_000,
    })
    expectNoCoreOrProfileSwitch()
  })

  it('旧本地核心已回退受管核心时仍可更新，不把低于下限误当在用', async () => {
    cores[0].version = '0.1.6'
    renderCore()
    fireEvent.click(await screen.findByRole('button', { name: 'Incompatible versions (1)' }))

    fireEvent.click(screen.getByRole('button', { name: 'Update Local Core' }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(`Local core updated: ${nextPatch}`, {
      variant: 'success',
      description: 'The desktop will keep using the current managed core. Switch back to the local core manually.',
      timeout: 10_000,
    }))
    expect(mocks.invoke).toHaveBeenCalledWith('update_local_core')
    expectNoCoreOrProfileSwitch()
  })

  it.each([
    'CORE_LOCAL_UPDATE_REQUIRES_APP',
    new Error('CORE_LOCAL_UPDATE_REQUIRES_APP'),
    'CORE_LOCAL_UPDATE_REQUIRES_APP: switch to a supported managed core before updating the local core',
    new Error('CORE_LOCAL_UPDATE_REQUIRES_APP: switch to a supported managed core before updating the local core'),
    'CORE_LOCAL_UPDATE_REQUIRES_APP: a supported managed core must be installed before updating the local core',
    new Error('CORE_LOCAL_UPDATE_REQUIRES_APP: a supported managed core must be installed before updating the local core'),
  ])('列表过期但 Native 拒绝在用本地更新时映射可操作警告，不改档案或重启（%s）', async (error) => {
    updateError = error
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: 'Update Local Core' }))

    await waitFor(expectManagedWarning)
    expect(mocks.invoke).toHaveBeenCalledWith('update_local_core')
    expect(mocks.toast).toHaveBeenCalledTimes(1)
    expectNoCoreOrProfileSwitch()
    expect((screen.getByRole('button', { name: 'Update Local Core' }) as HTMLButtonElement).disabled).toBe(false)
  })

  it.each([
    'npm exited with code 1',
    new Error('npm exited with code 1'),
    'CORE_LOCAL_UPDATE_REQUIRES_APPENDED: unrelated failure',
    new Error('CORE_LOCAL_UPDATE_REQUIRES_APPENDED: unrelated failure'),
    'npm failed: CORE_LOCAL_UPDATE_REQUIRES_APP',
    new Error('npm failed: CORE_LOCAL_UPDATE_REQUIRES_APP'),
  ])('非契约错误保持原核心及档案，保留通用失败提示和重试状态（%s）', async (error) => {
    updateError = error
    const errorLog = vi.spyOn(console, 'error').mockImplementation(() => {})
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: 'Update Local Core' }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Failed to update the local core', {}))
    expect(errorLog).toHaveBeenCalledWith('[ConfigCore] update local core failed:', error)
    expectNoCoreOrProfileSwitch()
    expect((screen.getByRole('checkbox', { name: minimum }) as HTMLInputElement).checked).toBe(false)
    expect((screen.getByRole('button', { name: 'Update Local Core' }) as HTMLButtonElement).disabled).toBe(false)
  })

  it('更新为受支持的本地版本后手动切回只显示普通确认，取消不切核心', async () => {
    updateVersion = stable
    renderCore()
    fireEvent.click(await screen.findByRole('button', { name: 'Update Local Core' }))
    const updatedLocal = await screen.findByRole('checkbox', { name: stable })
    fireEvent.click(updatedLocal)

    const dialog = await findDialog()
    expect(within(dialog).queryByRole('textbox')).toBeNull()
    expect(within(dialog).getByRole('heading').textContent).toBe('Switch version')
    expectNoCoreOrProfileSwitch()

    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expectNoCoreOrProfileSwitch()
  })
})

describe('核心格式（ASAR）开关', () => {
  async function openAdvanced() {
    renderCore()
    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))
    const toggle = await screen.findByRole('switch', { name: 'ASAR' })
    await waitFor(() => expect((toggle as HTMLButtonElement).disabled).toBe(false))
    return toggle
  }

  it('高级选项默认收起，展开后显示默认开启的 ASAR 开关', async () => {
    renderCore()
    expect(screen.queryByRole('switch', { name: 'ASAR' })).toBeNull()

    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))

    const toggle = await screen.findByRole('switch', { name: 'ASAR' })
    await waitFor(() => expect((toggle as HTMLInputElement).checked).toBe(true))
    const hint = enUS['core.asar_hint']
    expect(screen.getByText(hint).textContent).toBe(hint)
  })

  it('关闭 ASAR 先警告，选择非 ASAR 核心并确认后才切换和重启', async () => {
    const toggle = await openAdvanced()
    fireEvent.click(toggle)

    const dialog = await findDialog()
    expect(within(dialog).getByRole('heading').textContent).toBe(enUS['core.asar_confirm_title'])
    const description = enUS['core.asar_confirm_desc']
    expect(within(dialog).getByText(description).textContent).toBe(description)
    expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())

    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())
    expect(mocks.restart).not.toHaveBeenCalled()
    expect((toggle as HTMLInputElement).checked).toBe(false)

    fireEvent.click(await screen.findByRole('button', { name: `Switch ${nextPatch}` }))
    const confirm = await findDialog()
    expect(within(confirm).getByRole('heading').textContent).toBe(enUS['core.switch_confirm_title'])
    const confirmDescription = enUS['core.asar_switch_confirm_desc'].replace('{{version}}', nextPatch)
    expect(within(confirm).getByText(confirmDescription).textContent).toBe(confirmDescription)
    expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())

    fireEvent.click(within(confirm).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_core_asar', {
      enabled: false,
      tag: managedFixture.tag,
    }))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(`Downloading and switching to core ${nextPatch}…`, {
      variant: 'accent',
      timeout: 0,
    }))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Switched to the directory core', {
      variant: 'accent',
      description: 'Core switched — restarting the service…',
      timeout: 10_000,
    }))
    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
    expect((toggle as HTMLInputElement).checked).toBe(false)
  })

  it('取消确认框不切换格式、不重启', async () => {
    const toggle = await openAdvanced()
    fireEvent.click(toggle)

    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(mocks.invoke).not.toHaveBeenCalledWith('set_core_asar', expect.anything())
    expect(mocks.restart).not.toHaveBeenCalled()
    expect((toggle as HTMLInputElement).checked).toBe(true)
  })

  it('切换期间通过 toast 展示下载进度', async () => {
    let release!: () => void
    asarWait = new Promise<void>((resolve) => {
      release = resolve
    })
    const toggle = await openAdvanced()
    fireEvent.click(toggle)
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    fireEvent.click(await screen.findByRole('button', { name: `Switch ${nextPatch}` }))
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_core_asar', {
      enabled: false,
      tag: managedFixture.tag,
    }))
    mocks.listeners['install-progress']?.({ payload: {
      title: '',
      detail: 'Extracting 50%',
      log: '',
      type: 'extract',
      percentage: 50,
      progress: 50,
    } })
    await waitFor(() => expect(mocks.toast.update).toHaveBeenCalledWith(undefined, {
      title: `Downloading and switching to core ${nextPatch}…`,
      description: '50% · Extracting 50%',
    }))
    release()
    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
  })

  it('随包内核构建禁用 ASAR 开关', async () => {
    cores = [{ ...managedFixture, id: 'app-bundled', bundled: true }]
    renderCore()
    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))

    const toggle = await screen.findByRole('switch', { name: 'ASAR' })
    expect((toggle as HTMLButtonElement).disabled).toBe(true)
  })

  it('本地核心生效时禁用 ASAR 开关', async () => {
    cores = [{ ...localFixture, active: true }, { ...managedFixture, active: false }]
    renderCore()
    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))
    expect((await screen.findByRole('switch', { name: 'ASAR' }) as HTMLInputElement).disabled).toBe(true)
  })

  it('切换失败时提示失败并保留原格式', async () => {
    coreAsarError = 'CORE_ASAR_SWITCH_FAILED: download unavailable'
    const errorLog = vi.spyOn(console, 'error').mockImplementation(() => {})
    const toggle = await openAdvanced()
    fireEvent.click(toggle)
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    fireEvent.click(await screen.findByRole('button', { name: `Switch ${nextPatch}` }))
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Failed to switch the core format', { variant: 'danger', description: coreAsarError }))
    expect(errorLog).toHaveBeenCalledWith('[ConfigCore] switch core format failed:', coreAsarError)
    expect(mocks.restart).not.toHaveBeenCalled()
    expect((toggle as HTMLInputElement).checked).toBe(true)
  })
})

describe('核心目录（依赖根）迁移', () => {
  async function openAdvanced(): Promise<HTMLButtonElement> {
    renderCore()
    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))
    const change = await screen.findByRole('button', { name: enUS['core.deps_root_change'] }) as HTMLButtonElement
    await waitFor(() => expect(change.disabled).toBe(false))
    return change
  }

  it('高级选项里显示当前核心目录与「更改路径」入口', async () => {
    renderCore()
    expect(screen.queryByRole('button', { name: enUS['core.deps_root_change'] })).toBeNull()

    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))

    expect(await screen.findByText(depsRoot.root)).toBeTruthy()
    expect(screen.getByText(enUS['core.deps_root'])).toBeTruthy()
  })

  it('确认后迁移核心目录、提示成功并重启服务', async () => {
    const change = await openAdvanced()
    fireEvent.click(change)

    const dialog = await findDialog()
    expect(within(dialog).getByRole('heading').textContent).toBe(enUS['core.deps_root_confirm_title'])
    expect(mocks.invoke).not.toHaveBeenCalledWith('migrate_dependencies_root', expect.anything())

    fireEvent.click(within(dialog).getByRole('button', { name: enUS['core.deps_root_confirm'] }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('preview_dependencies_root_migration', { path: depsPick }))
    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('migrate_dependencies_root', { path: depsPick }))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.deps_root_migrated_toast'], { variant: 'success' }))
    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
  })

  it('取消确认框不迁移也不重启', async () => {
    const change = await openAdvanced()
    fireEvent.click(change)

    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Cancel' }))

    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull())
    expect(mocks.invoke).not.toHaveBeenCalledWith('migrate_dependencies_root', expect.anything())
    expect(mocks.restart).not.toHaveBeenCalled()
  })

  it('选目录被取消时不弹确认框、不迁移', async () => {
    depsPick = null
    const change = await openAdvanced()
    fireEvent.click(change)

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('pick_dependencies_root'))
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(mocks.invoke).not.toHaveBeenCalledWith('migrate_dependencies_root', expect.anything())
    expect(mocks.restart).not.toHaveBeenCalled()
  })

  it('目标磁盘空间不足时拒绝迁移并说明缺口', async () => {
    depsPreview = { ...depsPreview, enoughSpace: false, targetFreeBytes: 1024 }
    const errorLog = vi.spyOn(console, 'error').mockImplementation(() => {})
    const change = await openAdvanced()
    fireEvent.click(change)
    fireEvent.click(within(await findDialog()).getByRole('button', { name: enUS['core.deps_root_confirm'] }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.deps_root_migrate_failed'], expect.objectContaining({ variant: 'danger' })))
    expect(mocks.invoke).not.toHaveBeenCalledWith('migrate_dependencies_root', expect.anything())
    expect(mocks.restart).not.toHaveBeenCalled()
    expect(errorLog).toHaveBeenCalled()
  })

  it('迁移失败时提示失败且不重启', async () => {
    depsMigrateError = 'DEPS_ROOT_RETIRE_RENAME: locked'
    const errorLog = vi.spyOn(console, 'error').mockImplementation(() => {})
    const change = await openAdvanced()
    fireEvent.click(change)
    fireEvent.click(within(await findDialog()).getByRole('button', { name: enUS['core.deps_root_confirm'] }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.deps_root_migrate_failed'], {
      variant: 'danger',
      description: depsMigrateError,
    }))
    expect(errorLog).toHaveBeenCalledWith('[ConfigCore] migrate dependencies root failed:', depsMigrateError)
    expect(mocks.restart).not.toHaveBeenCalled()
  })

  it('由安装包或包管理器管理的核心目录不可迁移', async () => {
    depsRoot = { ...depsRoot, movable: false }
    renderCore()
    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))

    const change = await screen.findByRole('button', { name: enUS['core.deps_root_change'] }) as HTMLButtonElement
    expect(change.disabled).toBe(true)
    expect(screen.getByText(enUS['core.deps_root_locked'])).toBeTruthy()
  })
})

describe('面板头部控件顺序', () => {
  it('头部只保留高级选项开关与刷新，不再有机器选择器', async () => {
    renderCore()

    expect(await screen.findByRole('switch', { name: 'Advanced options' })).toBeTruthy()
    expect(screen.queryByTestId('dsh-config-core-target')).toBeNull()
  })
})

describe('aSAR 开启保持基线交互', () => {
  it('已下载行是原 Checkbox、未下载行是原下载按钮，不渲染切换按钮或当前使用标签', async () => {
    cores = [
      { ...managedFixture, active: true },
      { ...managedFixture, id: `app-dsh-${stable}-999`, version: stable, tag: `dsh-${stable}-999`, active: false, present: false, removable: false },
    ]
    renderCore()

    expect(await screen.findByRole('checkbox', { name: nextPatch })).toBeTruthy()
    expect(screen.getByRole('button', { name: enUS['core.download'] })).toBeTruthy()
    expect(screen.queryByRole('button', { name: enUS['core.switch'] })).toBeNull()
    expect(screen.queryByText(enUS['core.active'])).toBeNull()
    expect(mocks.invoke).toHaveBeenCalledWith('get_cores')
  })
})

describe('npm 渠道（ASAR 关闭）的新交互', () => {
  it('显示 npm 版本列表与切换/当前使用，不渲染基线 Checkbox', async () => {
    coreAsar = false
    cores = [
      { ...managedFixture, id: `app-${nextPatch}`, version: nextPatch, tag: '', active: true, present: true, removable: false },
      { ...managedFixture, id: `app-${previousSeries}`, version: previousSeries, tag: '', active: false, present: false, removable: false },
      { ...localFixture, active: false },
    ]
    renderCore()

    expect(await screen.findByText(enUS['core.active'])).toBeTruthy()
    expect(screen.getAllByRole('button', { name: enUS['core.switch'] }).length).toBeGreaterThan(0)
    expect(screen.queryByRole('checkbox')).toBeNull()
    expect(screen.queryByRole('button', { name: enUS['core.download'] })).toBeNull()
    expect(mocks.invoke).toHaveBeenCalledWith('get_cores', { coreAsar: false })
  })

  it('未下载的 npm 版本行点「切换」先安装再激活', async () => {
    coreAsar = false
    cores = [{ ...managedFixture, id: `app-${nextPatch}`, version: nextPatch, tag: '', present: false, active: false, removable: false }]
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: enUS['core.switch'] }))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.coreStart).toHaveBeenCalledWith('', nextPatch, false))
    await waitFor(() => expect(mocks.coreActivate).toHaveBeenCalledWith(nextPatch))
    expect(mocks.invoke).not.toHaveBeenCalledWith('set_active_core', expect.anything())
  })

  it('npm 安装返回失败时不再调用激活并提示切换失败', async () => {
    coreAsar = false
    cores = [{ ...managedFixture, id: `app-${nextPatch}`, version: nextPatch, tag: '', present: false, active: false, removable: false }]
    mocks.coreStart.mockResolvedValueOnce(false)
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: enUS['core.switch'] }))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.coreStart).toHaveBeenCalledWith('', nextPatch, false))
    expect(mocks.coreActivate).not.toHaveBeenCalled()
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.switch_failed'], {}))
  })

  it('已安装的 npm 行点「切换」走普通激活与重启，不调用安装', async () => {
    coreAsar = false
    cores = [{ ...managedFixture, id: `app-${nextPatch}`, version: nextPatch, tag: '', active: false, present: true, removable: true }]
    renderCore()

    fireEvent.click(await screen.findByRole('button', { name: enUS['core.switch'] }))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_active_core', { id: `app-${nextPatch}` }))
    expect(mocks.coreStart).not.toHaveBeenCalled()
  })
})

describe('包管理器偏好与本地 pnpm 核心切换', () => {
  async function renderCoreWithAdvanced() {
    const result = renderCore()
    fireEvent.click(await screen.findByRole('switch', { name: 'Advanced options' }))
    await screen.findByTestId('dsh-core-package-manager')
    return result
  }

  it('高级选项关闭时保持旧布局且不显示偏好，开启后显示包管理器偏好与切换入口', async () => {
    cores = [
      { ...localFixture, packageManager: 'pnpm', active: false },
      { ...managedFixture, active: true },
    ]
    renderCore()
    expect(await screen.findByRole('checkbox', { name: nextPatch })).toBeTruthy()
    expect(screen.queryByTestId('dsh-core-package-manager')).toBeNull()
    expect(screen.queryByTestId('dsh-core-package-manager-select')).toBeNull()
    expect(screen.queryByTestId('dsh-core-local-pnpm-switch')).toBeNull()
    expect(screen.queryByText(enUS['core.package_manager'])).toBeNull()
    expect(screen.getByRole('switch', { name: 'Advanced options' })).toBeTruthy()
    expect(screen.getByRole('button', { name: enUS['core.refresh'] })).toBeTruthy()

    fireEvent.click(screen.getByRole('switch', { name: 'Advanced options' }))
    expect(await screen.findByTestId('dsh-core-package-manager')).toBeTruthy()
    expect(screen.getByTestId('dsh-core-package-manager-select')).toBeTruthy()
    expect(await screen.findByTestId('dsh-core-local-pnpm-switch')).toBeTruthy()
    expect(screen.getByText(enUS['core.package_manager'])).toBeTruthy()
    expect(screen.getByRole('switch', { name: 'ASAR' })).toBeTruthy()
  })

  it('默认显示自动偏好，切换为 pnpm 时调用 set_package_manager 并展示系统 pnpm 状态', async () => {
    await renderCoreWithAdvanced()

    const trigger = await screen.findByTestId('dsh-core-package-manager-select')
    const select = trigger.closest('[data-slot="select"]')!.querySelector('select')! as HTMLSelectElement
    await waitFor(() => expect(select.disabled).toBe(false))
    expect(select.value).toBe('auto')

    packageManagerStatus = makePackageManagerStatus({
      preference: 'pnpm',
      diagnostics: { pnpm_preference: 'user' },
      pnpm: makeTool('pnpm', '/usr/local/bin/pnpm', '11.7.0', {
        source: 'user_env',
        user_detected: true,
        user_path: '/usr/local/bin/pnpm',
      }),
    })
    fireEvent.change(select, { target: { value: 'pnpm' } })

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('set_package_manager', { packageManager: 'pnpm' }))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.package_manager_saved'], { variant: 'success' }))
    await waitFor(() => expect(screen.getByTestId('dsh-core-pnpm-status').textContent).toBe('Using system pnpm v11.7.0.'))
  })

  it('pnpm 偏好下系统 pnpm 不兼容时提示回退到自带 pnpm', async () => {
    packageManagerStatus = makePackageManagerStatus({
      preference: 'pnpm',
      diagnostics: { pnpm_preference: 'bundled_fallback_incompatible' },
      pnpm: makeTool('pnpm', 'C:/DSH/pnpm/pnpm.cjs', '11.7.0', {
        source: 'bundled',
        user_detected: true,
        user_path: 'C:/Users/me/AppData/Roaming/npm/pnpm.cmd',
      }),
    })
    await renderCoreWithAdvanced()

    await waitFor(() => expect(screen.getByTestId('dsh-core-pnpm-status').textContent).toBe('The system pnpm version is incompatible (requires 10+); falling back to the bundled pnpm v11.7.0.'))
    expect(screen.getByTestId('dsh-core-pnpm-status').className).toContain('text-warning')
  })

  it('pnpm 偏好下没有可用 pnpm 时提示缺失错误', async () => {
    packageManagerStatus = makePackageManagerStatus({
      preference: 'pnpm',
      diagnostics: { pnpm_preference: 'missing' },
      pnpm: makeTool('pnpm', 'C:/DSH/pnpm/pnpm.cjs', '', {
        path: null,
        version: null,
        source: 'missing',
        compatible: false,
        reason: 'no compatible runtime found',
      }),
    })
    await renderCoreWithAdvanced()

    await waitFor(() => expect(screen.getByTestId('dsh-core-pnpm-status').textContent).toBe('No usable pnpm found (requires 10+). Install pnpm or switch back to Auto to use the bundled runtime.'))
    expect(screen.getByTestId('dsh-core-pnpm-status').className).toContain('text-danger')
  })

  it('工具链模式要求内置运行时但系统 pnpm 可用时提示内置策略而非版本不兼容', async () => {
    packageManagerStatus = makePackageManagerStatus({
      preference: 'pnpm',
      diagnostics: { pnpm_preference: 'bundled_policy' },
      pnpm: makeTool('pnpm', 'C:/DSH/pnpm/pnpm.cjs', '11.7.0', {
        source: 'bundled',
        user_detected: true,
        user_path: '/usr/local/bin/pnpm',
      }),
    })
    await renderCoreWithAdvanced()

    await waitFor(() => expect(screen.getByTestId('dsh-core-pnpm-status').textContent).toBe('The current toolchain mode requires the bundled runtime; using the bundled pnpm v11.7.0.'))
    expect(screen.getByTestId('dsh-core-pnpm-status').className).toContain('text-warning')
  })

  it('切换偏好导致活动本地核心入口变化时自动重启服务', async () => {
    await renderCoreWithAdvanced()

    const trigger = await screen.findByTestId('dsh-core-package-manager-select')
    const select = trigger.closest('[data-slot="select"]')!.querySelector('select')! as HTMLSelectElement
    await waitFor(() => expect(select.disabled).toBe(false))
    const fallback = mocks.invoke.getMockImplementation()!
    mocks.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === 'set_package_manager') {
        packageManagerStatus = {
          ...packageManagerStatus,
          preference: args?.packageManager as PackageManagerStatus['preference'],
          diagnostics: { pnpm_preference: 'user' },
        }
        return { ...packageManagerStatus, restartRequired: true }
      }
      return fallback(command, args)
    })
    fireEvent.change(select, { target: { value: 'pnpm' } })

    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.package_manager_restart_hint'], {
      variant: 'accent',
      description: enUS['core.switch_restart_hint'],
      timeout: 10_000,
    }))
  })

  it('其他档案仍在使用核心时提示先关闭其他档案窗口', async () => {
    await renderCoreWithAdvanced()

    const trigger = await screen.findByTestId('dsh-core-package-manager-select')
    const select = trigger.closest('[data-slot="select"]')!.querySelector('select')! as HTMLSelectElement
    await waitFor(() => expect(select.disabled).toBe(false))
    const fallback = mocks.invoke.getMockImplementation()!
    mocks.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === 'set_package_manager')
        throw new Error('CORE_IN_USE: close windows using other profiles before changing shared core or data files')
      return fallback(command, args)
    })
    fireEvent.change(select, { target: { value: 'pnpm' } })

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.package_manager_save_failed'], {
      variant: 'danger',
      description: enUS['core.package_manager_in_use'],
    }))
  })

  it('检测到本地 pnpm 核心且使用托管核心时显示切换入口，确认后切换并重启', async () => {
    cores = [
      { ...localFixture, packageManager: 'pnpm', active: false },
      { ...managedFixture, active: true },
    ]
    await renderCoreWithAdvanced()

    const banner = await screen.findByTestId('dsh-core-local-pnpm-switch')
    expect(banner.textContent).toContain(enUS['core.switch_local_pnpm_hint'].replace('{{version}}', minimum))
    fireEvent.click(screen.getByTestId('dsh-core-switch-local-pnpm'))

    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: enUS['core.switch_local_pnpm'] }))

    await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith('switch_to_local_pnpm_core', {
      expectedVersion: minimum,
      expectedDir: '/fixture/local',
    }))
    await waitFor(() => expect(mocks.settingRefresh).toHaveBeenCalled())
    await waitFor(() => expect(mocks.restart).toHaveBeenCalledTimes(1))
    expect(mocks.invoke).not.toHaveBeenCalledWith('set_active_core', expect.anything())
    expect(mocks.invoke).not.toHaveBeenCalledWith('update_local_core')
  })

  it('本地核心不是 pnpm 安装或已经是当前核心时不显示切换入口', async () => {
    cores = [
      { ...localFixture, packageManager: 'npm', active: false },
      { ...managedFixture, active: true },
    ]
    const { unmount } = await renderCoreWithAdvanced()
    await screen.findByRole('checkbox', { name: nextPatch })
    expect(screen.queryByTestId('dsh-core-local-pnpm-switch')).toBeNull()
    unmount()

    cores = [
      { ...localFixture, packageManager: 'pnpm', active: true },
      { ...managedFixture, active: false },
    ]
    await renderCoreWithAdvanced()
    await screen.findByText(enUS['core.package_manager'])
    expect(screen.queryByTestId('dsh-core-local-pnpm-switch')).toBeNull()
  })

  it('切换失败且后端未找到本地 pnpm 核心时提示安装指引', async () => {
    cores = [
      { ...localFixture, packageManager: 'pnpm', active: false },
      { ...managedFixture, active: true },
    ]
    switchLocalPnpmError = 'CORE_LOCAL_PNPM_NOT_FOUND: no pnpm-installed local core detected'
    await renderCoreWithAdvanced()

    fireEvent.click(await screen.findByTestId('dsh-core-switch-local-pnpm'))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: enUS['core.switch_local_pnpm'] }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.local_pnpm_not_found'], {
      variant: 'warning',
      description: enUS['core.local_pnpm_not_found_hint'],
      timeout: 10_000,
    }))
    expect(mocks.restart).not.toHaveBeenCalled()
  })

  it('切换后刷新命令行 shim 失败时提示已恢复原设置', async () => {
    cores = [
      { ...localFixture, packageManager: 'pnpm', active: false },
      { ...managedFixture, active: true },
    ]
    switchLocalPnpmError = 'CORE_SWITCH_SHIM_SYNC_FAILED: access denied'
    await renderCoreWithAdvanced()

    fireEvent.click(await screen.findByTestId('dsh-core-switch-local-pnpm'))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: enUS['core.switch_local_pnpm'] }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.switch_local_pnpm_shim_failed'], {
      variant: 'danger',
      description: 'CORE_SWITCH_SHIM_SYNC_FAILED: access denied',
      timeout: 10_000,
    }))
    expect(mocks.restart).not.toHaveBeenCalled()
  })

  it('确认期间本地 pnpm 核心变化时提示刷新并重试', async () => {
    cores = [
      { ...localFixture, packageManager: 'pnpm', active: false },
      { ...managedFixture, active: true },
    ]
    switchLocalPnpmError = `CORE_SWITCH_CHANGED: expected local pnpm core ${minimum}, found ${nextPatch}`
    await renderCoreWithAdvanced()

    fireEvent.click(await screen.findByTestId('dsh-core-switch-local-pnpm'))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: enUS['core.switch_local_pnpm'] }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith(enUS['core.switch_local_pnpm_changed'], {
      variant: 'warning',
      timeout: 10_000,
    }))
    expect(mocks.restart).not.toHaveBeenCalled()
  })
})
