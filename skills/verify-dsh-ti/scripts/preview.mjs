import assert from 'node:assert/strict'
import { copyFile, mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import process from 'node:process'
import { fileURLToPath, pathToFileURL } from 'node:url'

const repo = fileURLToPath(new URL('../../../', import.meta.url))
const temp = path.join(repo, '.temp')
await mkdir(temp, { recursive: true })
assert.equal(await realpath(temp), path.join(await realpath(repo), '.temp'))
const base = path.join(temp, 'verify-deps')
assert.equal(await realpath(base), path.join(await realpath(temp), 'verify-deps'))
const run = await mkdtemp(path.join(base, 'preview-'))
const work = path.join(run, 'work')
await mkdir(work)
console.log('Chromium 组件预览 + IPC 回放，非完整桌面集成截图:', run)

try {
  const desktop = path.join(repo, 'apps/desktop')
  for (const file of [
    'tailwind.config.js',
    'src/styles/main.css',
    'src/styles/components/scrollbar.css',
    'src/i18n/locales/zh-CN.json',
    'src/ui/dialog/task-manager.tsx',
    'src/config/query-keys.ts',
    'src/components/logs.tsx',
    'src/components/logs.utils.ts',
  ]) {
    await mkdir(path.dirname(path.join(work, file)), { recursive: true })
    await copyFile(path.join(desktop, file), path.join(work, file))
  }
  await copyFile(new URL('preview.jsx', import.meta.url), path.join(work, 'preview.jsx'))
  await writeFile(path.join(work, 'index.html'), '<!doctype html><html lang="zh-CN" data-theme="light" class="light"><meta charset="utf-8"><div id="root"></div><script type="module" src="/preview.jsx"></script></html>')
  await writeFile(path.join(work, 'fixtures.js'), `
    export const store = { harness: { busyAction: null } }
    export function useStore(value) { return value }
    export function toast(message) { throw new Error(message) }
  `)
  await writeFile(path.join(work, 'build.mjs'), `
    import { build } from 'vite'
    import tailwind from '@tailwindcss/vite'
    import { chromium } from 'playwright'
    export { build, tailwind, chromium }
  `)
  const { build, tailwind, chromium } = await import(pathToFileURL(path.join(work, 'build.mjs')))
  const fixture = path.join(work, 'fixtures.js')
  await build({
    root: work,
    configFile: false,
    envFile: false,
    logLevel: 'error',
    plugins: [tailwind()],
    esbuild: { jsx: 'automatic' },
    build: { target: 'esnext' },
    resolve: { alias: { '@/store': fixture, 'valtio-define': fixture, '@/utils/toast': fixture, '@': path.join(work, 'src') } },
  })
  const context = await chromium.launchPersistentContext(path.join(work, 'browser'), {
    channel: process.env.VERIFY_CHANNEL || undefined,
    chromiumSandbox: true,
    headless: true,
    locale: 'zh-CN',
    colorScheme: 'light',
    viewport: { width: 1400, height: 900 },
    deviceScaleFactor: 1,
    serviceWorkers: 'block',
    timeout: 30000,
  })
  try {
    const errors = []
    const page = context.pages()[0]
    page.setDefaultTimeout(10000)
    page.on('pageerror', error => errors.push(error.message))
    page.on('console', (entry) => {
      if (entry.type() === 'error')
        errors.push(entry.text())
    })
    await context.route('**/*', async (route) => {
      const url = new URL(route.request().url())
      if (url.origin !== 'https://preview.invalid' || !/^\/(?:index\.html|assets\/[\w.-]+\.(?:js|css))$/.test(url.pathname))
        return route.abort()
      await route.fulfill({ path: path.join(work, 'dist', url.pathname) })
    })
    await page.goto('https://preview.invalid/index.html')
    await page.getByTestId('preview-open').click()
    const toggle = page.getByTestId('dsh-task-manager-toggle-10')
    const table = page.getByTestId('dsh-task-manager-processes')
    const states = {}
    for (const [state, expected] of [['collapsed', ['10']], ['expanded', ['10', '40', '20', '30']], ['filtered', ['10', '30']]]) {
      if (state === 'expanded')
        await toggle.click()
      if (state === 'filtered')
        await page.getByTestId('dsh-task-manager-search').fill('30')
      await toggle.waitFor()
      assert.equal(await toggle.getAttribute('aria-expanded'), String(state !== 'collapsed'), state)
      states[state] = await table.getByRole('row').evaluateAll(rows => rows.slice(1).map(row => row.cells[1].textContent))
      assert.deepEqual(states[state], expected, `任务管理器 ${state} 的 PID 顺序`)
      await toggle.click({ trial: true })
      await page.waitForFunction((node) => {
        return node.checkVisibility({ opacityProperty: true, visibilityProperty: true })
          && document.fonts.status === 'loaded'
          && document.getAnimations().every(animation => animation.playState !== 'running')
      }, await table.elementHandle())
      await page.screenshot({ path: path.join(run, `${state}.png`), animations: 'disabled', caret: 'hide' })
    }
    const calls = await page.evaluate(() => window.calls)
    assert.deepEqual([...new Set(calls)], ['get_task_manager_processes'])
    assert.deepEqual(errors, [], '组件异常')
    const result = { source: 'Chromium component preview + IPC replay', browser: context.browser()?.version(), states, calls, errors }
    await writeFile(path.join(run, 'result.json'), JSON.stringify(result, null, 2))
    console.log(result)
  }
  finally {
    await context.close()
  }
}
finally {
  assert.equal(await realpath(work), path.join(await realpath(run), 'work'))
  await rm(work, { recursive: true, maxRetries: 5 })
}
