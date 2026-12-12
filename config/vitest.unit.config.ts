import { fileURLToPath } from 'node:url'
import { defineProject } from 'vitest/config'
import { readManifest } from '../scripts/bundle-metadata.mjs'

const source = (path: string) => fileURLToPath(new URL(path, import.meta.url))
const dshMinimum = JSON.stringify(readManifest(source('..')).engines.dsh.minimum)

const alias = {
  '@': source('../apps/desktop/src'),
  'dsh-tauri/client': source('../packages/builtin-plugin-tauri/src/client/index.ts'),
  'dsh-tauri-ui/client': source('../packages/builtin-plugin-ui/src/client/index.ts'),
  'dsh-tauri': source('../packages/builtin-plugin-tauri/src/index.ts'),
  'dsh-tauri-ui': source('../packages/builtin-plugin-ui/src/index.ts'),
}

export default defineProject({
  root: source('..'),
  define: { __DSH_MINIMUM_VERSION__: dshMinimum, __REMOTE_DSH_MINIMUM__: dshMinimum },
  resolve: { alias },
  test: {
    name: 'unit',
    environment: 'node',
    setupFiles: [source('./vitest.unit.setup.ts')],
    server: { deps: { inline: ['@deepseek-ai/dsh-client-ui-primitives'] } },
    include: ['apps/desktop/src/**/*.test.{ts,tsx}', 'packages/**/src/**/*.test.ts', 'tests/**/*.test.{ts,tsx}', 'scripts/**/*.test.mjs'],
    exclude: ['**/node_modules/**', '**/dist/**', '**/target/**'],
    testTimeout: 30000,
    hookTimeout: 30000,
  },
})
