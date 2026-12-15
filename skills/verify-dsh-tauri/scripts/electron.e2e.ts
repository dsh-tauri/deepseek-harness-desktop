import type { RuntimeInfo } from '../../../tests/e2e/setup/harness'
import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import process from 'node:process'
import { expect, it, vi } from 'vitest'
import { waitHealthy } from '../../../tests/e2e/setup/harness'
import { completePreinstall, CONFIG_DIALOG, CONFIG_DIALOG_CLOSE, invoke, MAIN_LABEL, NAVBAR_MENU_CONFIG, NAVBAR_MENU_POPOVER, pageErrors, ROOT, startShellApp, WINDOW_TIMEOUT_MS } from '../../../tests/e2e/setup/shell'

it('隔离 Electron 主窗口打开应用设置，关闭后仍停留在同一核心页面', async ({ onTestFinished }) => {
  const temp = path.join(ROOT, '.temp')
  await mkdir(temp, { recursive: true })
  expect(await realpath(temp), '禁止将临时目录重定向到仓库外').toBe(path.join(await realpath(ROOT), '.temp'))
  const out = await mkdtemp(path.join(temp, 'electron-'))
  console.log('Electron:', out)
  const cache = path.join(out, 'downloads')
  onTestFinished(async () => {
    vi.unstubAllEnvs()
    if (existsSync(cache)) {
      expect(await realpath(cache), '只清理本轮缓存').toBe(path.join(await realpath(temp), path.basename(out), 'downloads'))
      await rm(cache, { recursive: true, maxRetries: 5 })
    }
  })
  for (const key of ['TMP', 'TEMP', 'TMPDIR'])
    vi.stubEnv(key, out)
  for (const key of Object.keys(process.env)) {
    if (/^DSH_/i.test(key))
      vi.stubEnv(key, undefined)
  }
  for (const file of ['apps/desktop/dist/index.html', 'apps/desktop/dist.shell/shell.mjs'])
    expect(existsSync(path.join(ROOT, file)), `缺少 ${file}，不连接开发服务器`).toBe(true)
  const app = await startShellApp({
    prepareHome: async (home) => {
      expect(path.dirname(home), '启动前校验独占档案位置').toBe(out)
    },
    downloadCacheDir: cache,
  })
  const { page } = app.window
  try {
    expect(app.window.label, 'CDP 应命中主窗口').toBe(MAIN_LABEL)
    await completePreinstall(page)
    const health = await waitHealthy(page)
    const info = await invoke<RuntimeInfo>(page, 'get_runtime_info')
    expect(info.data_dir.startsWith(app.home + path.sep), '数据目录必须位于本轮档案').toBe(true)
    expect(info.service_url, 'IPC 必须指向本轮核心').toBe(health.service_url)
    const original = page.url()
    page.setDefaultTimeout(WINDOW_TIMEOUT_MS)
    if (process.platform === 'darwin') {
      await invoke(page, 'plugin:event|emit_to', { target: { kind: 'Window', label: MAIN_LABEL }, event: 'macos-menu-action', payload: 'desktop-config' })
    }
    else {
      await page.locator(NAVBAR_MENU_CONFIG).click()
      await page.locator(NAVBAR_MENU_POPOVER).waitFor()
      await page.getByTestId('dsh-navbar-item-application').click()
    }
    const dialog = page.locator(CONFIG_DIALOG)
    await dialog.waitFor()
    await expect.poll(() => page.getByTestId('dsh-config-nav-application').getAttribute('aria-current'), { message: '应用页应为当前页' }).toBe('true')
    await page.locator(CONFIG_DIALOG_CLOSE).click({ trial: true })
    await page.evaluate(() => document.fonts.ready.then(() => true))
    const geometry = await page.evaluate(() => ({ width: innerWidth, height: innerHeight, scale: devicePixelRatio, locale: navigator.language }))
    await page.screenshot({ path: path.join(out, 'application.png'), animations: 'disabled', caret: 'hide' })
    await page.locator(CONFIG_DIALOG_CLOSE).click()
    await dialog.waitFor({ state: 'hidden' })
    expect(page.url(), '设置关闭不应导航').toBe(original)
    expect(await pageErrors(page), '主窗口不应发生页面异常').toEqual([])
    await writeFile(path.join(out, 'result.json'), JSON.stringify({ source: 'Electron CDP', version: info.app_version, geometry }, null, 2))
  }
  finally {
    await app.stop()
    expect(existsSync(app.home), '测试档案必须已回收').toBe(false)
  }
})
