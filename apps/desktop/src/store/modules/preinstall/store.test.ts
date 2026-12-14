import { invoke } from '@tauri-apps/api/core'
import { type as osType } from '@tauri-apps/plugin-os'
import { afterEach, expect, it, vi } from 'vitest'
import { preinstall } from './store'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/plugin-os', () => ({ type: vi.fn() }))
vi.mock('../harness', () => ({ harness: {} }))
vi.mock('../harness-updater', () => ({ harnessUpdater: {} }))

afterEach(() => {
  preinstall.plugins = []
  preinstall.loadError = ''
  vi.resetAllMocks()
})

it.each([
  ['macos', ['dsh-better-sidebar']],
  ['windows', ['dsh-better-sidebar', 'dsh-ops']],
  ['linux', ['dsh-better-sidebar', 'dsh-ops']],
] as const)('%s 加载预设时仅在 macOS 排除 OPS，不将已安装的 OPS 纳入卸载比较', async (platform, expected) => {
  vi.mocked(osType).mockReturnValue(platform)
  vi.mocked(invoke).mockResolvedValue([
    { id: 'dsh-better-sidebar', defaultUnchecked: false },
    { id: 'dsh-ops', defaultUnchecked: true, installed: true },
  ])
  await preinstall.load()
  expect(preinstall.plugins.map(p => p.id)).toEqual(expected)
})

it('按清单顺序把未默认勾选的预设排在后面，NearToken 例外', async () => {
  vi.mocked(osType).mockReturnValue('windows')
  vi.mocked(invoke).mockResolvedValue([
    { id: 'dsh-neartoken', defaultUnchecked: true },
    { id: 'dsh-better-sidebar', defaultUnchecked: false },
    { id: 'ds-bot', defaultUnchecked: true, installed: true },
    { id: 'ds-harness-remote', defaultUnchecked: true },
    { id: 'dsh-rewind-plugin', defaultUnchecked: false },
    { id: 'dsh-office-kit', defaultUnchecked: true },
  ])
  const plugins = await preinstall.load()
  expect(plugins.map(p => p.id)).toEqual([
    'dsh-neartoken',
    'dsh-better-sidebar',
    'dsh-rewind-plugin',
    'ds-bot',
    'ds-harness-remote',
    'dsh-office-kit',
  ])
})
