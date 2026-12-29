import { invoke } from '@tauri-apps/api/core'
import { afterEach, expect, it, vi } from 'vitest'
import { preinstall } from './store'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('../harness', () => ({ harness: {} }))
vi.mock('../harness-updater', () => ({ harnessUpdater: {} }))

afterEach(() => {
  preinstall.plugins = []
  preinstall.loadError = ''
  vi.resetAllMocks()
})

it('按清单顺序把未默认勾选的预设排在后面，NearToken 例外', async () => {
  vi.mocked(invoke).mockResolvedValue([
    { id: 'dsh-neartoken', defaultUnchecked: true },
    { id: 'dsh-better-sidebar', defaultUnchecked: false },
    { id: 'ds-bot', defaultUnchecked: true, installed: true },
    { id: 'ds-harness-remote', defaultUnchecked: true },
    { id: 'dsh-rewind-plugin', defaultUnchecked: false },
    { id: 'dsh-office-kit', defaultUnchecked: true },
    { id: 'dsh-free-search', defaultUnchecked: true },
  ])
  const plugins = await preinstall.load()
  expect(plugins.map(p => p.id)).toEqual([
    'dsh-neartoken',
    'dsh-better-sidebar',
    'dsh-rewind-plugin',
    'ds-bot',
    'ds-harness-remote',
    'dsh-office-kit',
    'dsh-free-search',
  ])
})
