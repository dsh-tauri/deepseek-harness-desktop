import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { plugins } from './store'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('i18next', () => ({ default: { t: (key: string) => key } }))
vi.mock('@/utils/toast', () => ({ toast: Object.assign(vi.fn(), { close: vi.fn() }) }))

describe('plugin search payload mapping', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset()
  })

  it('forwards runtime version and unmet requirements from the host inspect payload', async () => {
    vi.mocked(invoke).mockResolvedValue([{
      spec: 'dsh-a@1.0.0',
      name: 'dsh-a',
      version: '1.0.0',
      compatible: false,
      runtimeVersion: '0.3.0-rc.4',
      requirements: { 'engines.dsh': '^0.4.0' },
    }])

    const results = await plugins.search(['dsh-a@1.0.0'])

    expect(invoke).toHaveBeenCalledWith('inspect_plugin_specs', { specs: ['dsh-a@1.0.0'], dsh: null })
    expect(results).toEqual([{
      spec: 'dsh-a@1.0.0',
      name: 'dsh-a',
      version: '1.0.0',
      compatible: false,
      runtimeVersion: '0.3.0-rc.4',
      requirements: { 'engines.dsh': '^0.4.0' },
    }])
  })

  it('keeps unknown compatibility as null when the host could not decide', async () => {
    vi.mocked(invoke).mockResolvedValue([{ spec: 'github:owner/repo' }])

    expect(await plugins.search(['github:owner/repo'])).toEqual([{ spec: 'github:owner/repo', compatible: null }])
  })
})
