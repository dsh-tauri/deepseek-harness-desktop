import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vite'
import { readManifest } from '../../scripts/bundle-metadata.mjs'

const manifest = readManifest(fileURLToPath(new URL('../..', import.meta.url)))

export default defineConfig({
  root: fileURLToPath(new URL('.', import.meta.url)),
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  define: {
    __DSH_MINIMUM_VERSION__: JSON.stringify(manifest.engines.dsh.minimum),
  },
  build: {
    rollupOptions: {
      input: {
        main: '/index.html',
      },
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
})
