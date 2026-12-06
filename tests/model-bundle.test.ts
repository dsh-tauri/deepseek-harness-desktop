import type { PatchOptions } from '@deepseek-ai/cordis-plugin-include'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { Context } from '@deepseek-ai/cordis'
import { applyEntryPatches, entryListSchema } from '@deepseek-ai/cordis-plugin-include'
import Loader from '@deepseek-ai/cordis-plugin-loader'
import { expect, it, onTestFinished } from 'vitest'

const yaml = createRequire(import.meta.resolve('@deepseek-ai/cordis-plugin-include'))('js-yaml') as {
  load: (content: string, options: { schema: typeof entryListSchema }) => PatchOptions[]
}

const IDS = ['ui-settings-models', 'dsh-tauri-model']
const OFFICIAL = [{ id: 'ui-settings-models', name: 'cordis:ui-settings-models' }]
const BUNDLE_PATCH = readFileSync(new URL('../packages/builtin-plugin-model/cordis.patch.yml', import.meta.url), 'utf8')

async function createModelLoader(provideProfile = false) {
  const ctx = new Context()
  onTestFinished(() => ctx.fiber.dispose())
  if (provideProfile) {
    ctx.provide('profileContext', { name: 'web' })
  }
  await ctx.plugin(Loader, { baseUrl: import.meta.url }).await()
  const active = [0, 0]
  for (const [index, id] of IDS.entries()) {
    ctx.loader.builtins[id] = {
      apply(scope: Context) {
        scope.effect(() => {
          active[index]++
          return () => {
            active[index]--
          }
        }, 'model test activation')
      },
    }
  }
  ctx.loader.builtins['dsh-taiwind'] = { apply() {} }
  const applyPatch = async (patch: PatchOptions[]) => {
    const entries = applyEntryPatches(
      OFFICIAL,
      [...yaml.load(BUNDLE_PATCH, { schema: entryListSchema }), ...patch],
      (message) => { throw new Error(message) },
    )
    await ctx.loader.root.update(entries.map(entry => ({ ...entry, name: `cordis:${entry.id}` })))
    await ctx.loader.await()
  }
  return { ctx, active, applyPatch }
}

it.each([
  { state: 'default', patch: '[]', expected: [0, 1] },
  { state: 'the desktop editor is enabled', patch: '- id: dsh-tauri-model\n  disabled: false', expected: [0, 1] },
  { state: 'the desktop editor is disabled', patch: '- id: dsh-tauri-model\n  disabled: true', expected: [1, 0] },
  { state: 'the desktop editor is conditionally disabled', patch: '- id: dsh-tauri-model\n  disabled: !!js "ctx.get(\'profileContext\').name === \'web\'"', expected: [1, 0] },
  { state: 'the official page is explicitly enabled', patch: '- id: ui-settings-models\n  disabled: false', expected: [1, 1] },
  { state: 'both are explicitly disabled', patch: '- id: dsh-tauri-model\n  disabled: true\n- id: ui-settings-models\n  disabled: true', expected: [0, 0] },
])('model bundle restores the official settings page while the desktop editor is off when $state', async ({ patch, expected }) => {
  const { ctx, active, applyPatch } = await createModelLoader(true)
  await applyPatch(yaml.load(patch, { schema: entryListSchema }))
  expect(IDS.map(id => ctx.loader.resolve(id).disabled === true)).toEqual(expected.map(count => count === 0))
  expect(active).toEqual(expected)
})

it('model bundle restores the default stack after an override is removed', async () => {
  const userPatch = yaml.load('- id: dsh-tauri-model\n  disabled: true', { schema: entryListSchema })
  const { ctx, active, applyPatch } = await createModelLoader()

  for (const [patch, expected] of [[userPatch, [1, 0]], [[] as PatchOptions[], [0, 1]], [userPatch, [1, 0]]] as const) {
    await applyPatch(patch)
    expect(active).toEqual(expected)
  }

  await ctx.fiber.dispose()
  expect(active).toEqual([0, 0])
})
