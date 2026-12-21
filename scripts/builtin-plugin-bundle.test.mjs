import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { readManifest } from './bundle-metadata.mjs'

const root = fileURLToPath(new URL('..', import.meta.url))

describe('内置插件清单', () => {
  it('将 unified model/provider 作为外部内置插件并移除 builtin-plugin-extension', () => {
    const manifest = readManifest(root)
    const builtins = manifest.plugins['built-in']
    expect(builtins).toEqual(expect.arrayContaining([
      expect.objectContaining({
        id: 'dsh-unified-model',
        spec: 'dsh-unified-model@latest',
        name: 'DSH Unified Model',
        repo: 'https://github.com/undsh/dsh-unified-model',
      }),
      expect.objectContaining({
        id: 'dsh-unified-provider',
        spec: 'dsh-unified-provider@latest',
        name: 'DSH Unified Provider',
        repo: 'https://github.com/undsh/dsh-unified-provider',
      }),
    ]))
    expect(builtins.some(entry => entry.id === 'dsh-tauri-extension' || entry.spec === 'dsh-tauri-extension')).toBe(false)

    const bundle = JSON.parse(readFileSync(new URL('../packages/builtin-plugin-bundle/package.json', import.meta.url), 'utf8'))
    expect(bundle.dependencies).toMatchObject({
      'dsh-unified-model': 'catalog:',
      'dsh-unified-provider': 'catalog:',
    })
    expect(bundle.dependencies).not.toHaveProperty('dsh-tauri-extension')
    expect(existsSync(new URL('../packages/builtin-plugin-extension/package.json', import.meta.url))).toBe(false)
  })
})
