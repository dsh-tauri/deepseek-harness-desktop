import { beforeEach, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  toast: vi.fn(),
  launchAndWait: vi.fn(async () => {}),
  listenInstallProgress: vi.fn(async () => () => {}),
  prepareInstall: vi.fn(),
  fail: vi.fn(),
  setting: { core_asar: true },
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('i18next', () => ({
  default: { t: (key: string) => key },
  t: (key: string, options?: { tag?: string }) => options?.tag === undefined ? key : `${key}:${options.tag}`,
}))
vi.mock('@/utils/toast', () => ({ toast: Object.assign(mocks.toast, { clear: vi.fn() }) }))
vi.mock('../harness', () => ({
  harness: {
    $state: {},
    listenInstallProgress: mocks.listenInstallProgress,
    prepareInstall: mocks.prepareInstall,
    launchAndWait: mocks.launchAndWait,
    fail: mocks.fail,
    status: 'ready',
  },
}))
vi.mock('../setting', () => ({ setting: mocks.setting }))

const UPDATE = { version: '0.2.2-rc.3', core_asar: true }

let harnessUpdater: (typeof import('./store'))['harnessUpdater']

beforeEach(async () => {
  vi.resetModules()
  mocks.invoke.mockReset()
  mocks.toast.mockReset()
  mocks.setting.core_asar = true
  ;({ harnessUpdater } = await import('./store'))
})

it('keeps the discovered update so the shell can render a prompt', async () => {
  mocks.invoke.mockResolvedValue(UPDATE)
  await harnessUpdater.checkForUpdate()
  expect(mocks.invoke).toHaveBeenCalledExactlyOnceWith('check_dsh_update')
  expect(harnessUpdater.updateInfo).toEqual(UPDATE)
})

it('clears a stale prompt when the backend reports no update', async () => {
  harnessUpdater.updateInfo = UPDATE
  mocks.invoke.mockResolvedValue(null)
  await harnessUpdater.checkForUpdate()
  expect(harnessUpdater.updateInfo).toBeNull()
})

it('keeps the failed check observable instead of throwing into the caller', async () => {
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
  mocks.invoke.mockRejectedValue(new Error('DSH_ATOM: connection refused'))
  await expect(harnessUpdater.checkForUpdate()).resolves.toBeUndefined()
  expect(warn).toHaveBeenCalledWith('[Harness] update check skipped:', expect.any(Error))
  warn.mockRestore()
})

it('renders the prompt with the version and replays the update action', async () => {
  mocks.invoke.mockResolvedValue(UPDATE)
  await harnessUpdater.checkForUpdate()
  const onUpdate = vi.fn()
  harnessUpdater.showToast(onUpdate)
  expect(mocks.toast).toHaveBeenCalledTimes(1)
  const [message, options] = mocks.toast.mock.calls[0] as [string, { actionProps: { onPress: () => void }, description?: string }]
  expect(message).toBe('update.available:0.2.2-rc.3')
  expect(options.description).toBeUndefined()
  options.actionProps.onPress()
  expect(onUpdate).toHaveBeenCalledTimes(1)
})

it('keeps the prompt reference stable while the same version keeps coming back', async () => {
  mocks.invoke.mockResolvedValue(UPDATE)
  await harnessUpdater.checkForUpdate()
  const announced = harnessUpdater.updateInfo
  await harnessUpdater.checkForUpdate()
  harnessUpdater.showToast(() => {})
  await harnessUpdater.checkForUpdate()
  // 定时复查每轮都会拿到内容相同的新对象；引用不变，界面层才不会重复弹提示
  expect(harnessUpdater.updateInfo).toBe(announced)
  expect(mocks.toast).toHaveBeenCalledTimes(1)
})

it('surfaces a newer release after the announced one', async () => {
  mocks.invoke.mockResolvedValue(UPDATE)
  await harnessUpdater.checkForUpdate()
  const announced = harnessUpdater.updateInfo
  const newer = { version: '0.2.2-rc.4', core_asar: true }
  mocks.invoke.mockResolvedValue(newer)
  await harnessUpdater.checkForUpdate()
  expect(harnessUpdater.updateInfo).not.toBe(announced)
  expect(harnessUpdater.updateInfo).toEqual(newer)
})

it('discards a stale update prompt after the core channel changes', async () => {
  harnessUpdater.updateInfo = UPDATE
  mocks.setting.core_asar = false
  mocks.invoke.mockResolvedValueOnce(null)

  expect(await harnessUpdater.handleUpdate()).toBe(false)
  expect(mocks.invoke).toHaveBeenCalledWith('check_dsh_update')
  expect(mocks.invoke).not.toHaveBeenCalledWith('install_dependencies')
  expect(harnessUpdater.updateInfo).toBeNull()
})
