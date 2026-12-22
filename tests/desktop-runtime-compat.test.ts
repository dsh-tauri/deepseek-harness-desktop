import type { PatchOptions } from '@deepseek-ai/cordis-plugin-include'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { applyEntryPatches, entryListSchema } from '@deepseek-ai/cordis-plugin-include'
import { describe, expect, it } from 'vitest'

const yaml = createRequire(import.meta.resolve('@deepseek-ai/cordis-plugin-include'))('js-yaml') as {
  load: (content: string, options: { schema: typeof entryListSchema }) => PatchOptions[]
}

const RUNTIME_COMPAT_PATCH = readFileSync(
  new URL('../apps/desktop/src-tauri/src/service/plugin/runtime_compat.patch.yml', import.meta.url),
  'utf8',
)
const DS_BOT_PATCH = `
- insert:
    - id: bot
      name: ds-bot
      config:
        codeMode:
          enabled: false
    - id: web-search-auto
      name: ds-bot/web-search
- id: ui-settings-general
  disabled: true
`
const HMR_PATCH = `
- id: hmr
  name: '@deepseek-ai/dsh-hmr'
  config:
    base: file:///tmp/plugin
    root:
      - .
    debounce: 100
`

function parsePatch(content: string): PatchOptions[] {
  return yaml.load(content, { schema: entryListSchema })
}

function compose(layers: PatchOptions[][]) {
  return applyEntryPatches([
    { id: 'ui-settings-general', name: '@deepseek-ai/dsh-client-ui-settings-general' },
    {
      id: 'hmr',
      name: '@deepseek-ai/dsh-hmr',
      config: { base: 'file:///default', root: [], debounce: 100 },
    },
  ], layers.flat(), (message) => {
    throw new Error(message)
  })
}

describe('桌面运行时兼容补丁层', () => {
  it('启用 DS Bot 补丁禁用 ui-settings-general 后，兼容层仍保持官方设置启用', () => {
    const data = compose([parsePatch(DS_BOT_PATCH), parsePatch(RUNTIME_COMPAT_PATCH)])
    const general = data.find(entry => entry.id === 'ui-settings-general')
    expect(general?.disabled).toBe(false)
    expect(data.find(entry => entry.id === 'bot')?.name).toBe('ds-bot')
    expect(data.find(entry => entry.id === 'web-search-auto')?.name).toBe('ds-bot/web-search')
  })

  it('兼容层与 HMR overlay 共存，并完整保留 HMR 配置', () => {
    const data = compose([
      parsePatch(DS_BOT_PATCH),
      parsePatch(HMR_PATCH),
      parsePatch(RUNTIME_COMPAT_PATCH),
    ])
    const hmr = data.find(entry => entry.id === 'hmr')
    expect(hmr?.config).toEqual({ base: 'file:///tmp/plugin', root: ['.'], debounce: 100 })
    expect(data.find(entry => entry.id === 'ui-settings-general')?.disabled).toBe(false)
  })

  it('在用户层也禁用官方设置时，最高优先级的兼容层仍然重新启用', () => {
    const userLayer = parsePatch('- id: ui-settings-general\n  disabled: true\n')
    const data = compose([
      parsePatch(DS_BOT_PATCH),
      userLayer,
      parsePatch(HMR_PATCH),
      parsePatch(RUNTIME_COMPAT_PATCH),
    ])
    expect(data.find(entry => entry.id === 'ui-settings-general')?.disabled).toBe(false)
    expect(data.find(entry => entry.id === 'hmr')?.config).toEqual({
      base: 'file:///tmp/plugin',
      root: ['.'],
      debounce: 100,
    })
  })
})
