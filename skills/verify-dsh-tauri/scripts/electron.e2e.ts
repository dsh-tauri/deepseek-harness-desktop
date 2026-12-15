import type { RuntimeInfo } from '../../../tests/e2e/setup/harness'
import { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { existsSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, realpath, rm, stat, writeFile } from 'node:fs/promises'
import { createServer } from 'node:net'
import path from 'node:path'
import process from 'node:process'
import { expect, it, vi } from 'vitest'
import { waitHealthy } from '../../../tests/e2e/setup/harness'
import { ASSEMBLY_TIMEOUT_MS, CONFIG_DIALOG, CONFIG_DIALOG_CLOSE, HARNESS_READY, invoke, MAIN_LABEL, NAVBAR_MENU_CONFIG, NAVBAR_MENU_POPOVER, pageErrors, ROOT, SETUP_ERROR, SETUP_PREINSTALL_SKIP, startShellApp, WINDOW_TIMEOUT_MS } from '../../../tests/e2e/setup/shell'

const CACHE_LOCK_TIMEOUT_MS = 20 * 60_000
const CACHE_LOCK_STALE_MS = 60 * 60_000

function mainRoot(): string {
  try {
    const common = execFileSync('git', ['rev-parse', '--git-common-dir'], { cwd: ROOT, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
    const commonDir = path.resolve(ROOT, common)
    return path.basename(commonDir) === '.git' ? path.dirname(commonDir) : commonDir
  }
  catch {
    return ROOT
  }
}

function sharedDownloadCacheDir(): string {
  const override = process.env.VERIFY_DOWNLOAD_CACHE?.trim()
  if (override)
    return path.resolve(override)
  return path.join(mainRoot(), '.temp', 'verify-download-cache', process.platform, process.arch)
}

function processAlive(pid: number): boolean {
  try {
    process.kill(pid, 0)
    return true
  }
  catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM'
  }
}

async function acquireCacheLock(cache: string): Promise<() => Promise<void>> {
  if (process.env.VERIFY_CACHE_LOCK === '0')
    return async () => {}
  const lock = `${cache}.lock`
  await mkdir(path.dirname(cache), { recursive: true })
  const started = Date.now()
  let announced = false
  for (;;) {
    try {
      await mkdir(lock)
      await writeFile(path.join(lock, 'owner.json'), JSON.stringify({ pid: process.pid, startedAt: Date.now(), root: ROOT }))
      return async () => {
        try {
          const owner = JSON.parse(await readFile(path.join(lock, 'owner.json'), 'utf8')) as { pid?: number }
          if (owner.pid === process.pid)
            await rm(lock, { recursive: true, force: true, maxRetries: 5 })
        }
        catch {}
      }
    }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST')
        throw error
      let stale = false
      try {
        const owner = JSON.parse(await readFile(path.join(lock, 'owner.json'), 'utf8')) as { pid?: number, startedAt?: number }
        if (owner.pid !== undefined && !processAlive(owner.pid))
          stale = true
        if (owner.startedAt !== undefined && Date.now() - owner.startedAt > CACHE_LOCK_STALE_MS)
          stale = true
      }
      catch {
        const info = await stat(lock).catch(() => null)
        stale = info !== null && Date.now() - info.mtimeMs > 60_000
      }
      if (stale) {
        await rm(lock, { recursive: true, force: true, maxRetries: 5 }).catch(() => undefined)
        continue
      }
      if (Date.now() - started > CACHE_LOCK_TIMEOUT_MS)
        throw new Error(`等待共享下载缓存锁超时：${lock}`)
      if (!announced) {
        console.log('等待其他验证释放共享下载缓存锁:', lock)
        announced = true
      }
      await new Promise(resolve => setTimeout(resolve, 2000))
    }
  }
}

async function coreSnapshot(cache: string): Promise<{ size: number, mtimeMs: number } | null> {
  const info = await stat(path.join(cache, 'dependencies', 'dsh', 'core.asar')).catch(() => null)
  return info === null ? null : { size: info.size, mtimeMs: info.mtimeMs }
}

it('隔离 Electron 主窗口打开应用设置，关闭后仍停留在同一核心页面', async ({ onTestFinished }) => {
  const temp = path.join(ROOT, '.temp')
  await mkdir(temp, { recursive: true })
  expect(await realpath(temp), '禁止将临时目录重定向到仓库外').toBe(path.join(await realpath(ROOT), '.temp'))
  const out = await mkdtemp(path.join(temp, 'electron-'))
  console.log('Electron:', out)
  const localCore = process.env.VERIFY_LOCAL_CORE === '1'
  const cache = localCore ? path.join(out, 'downloads') : sharedDownloadCacheDir()
  console.log('Download cache:', cache)
  onTestFinished(async () => {
    vi.unstubAllEnvs()
    if (localCore && existsSync(cache)) {
      expect(await realpath(cache), '只清理本轮缓存').toBe(path.join(await realpath(temp), path.basename(out), 'downloads'))
      await rm(cache, { recursive: true, maxRetries: 5 })
    }
  })
  for (const key of ['TMP', 'TEMP', 'TMPDIR'])
    vi.stubEnv(key, temp)
  for (const key of Object.keys(process.env)) {
    if (/^DSH_/i.test(key))
      vi.stubEnv(key, undefined)
  }
  for (const file of ['apps/desktop/dist/index.html', 'apps/desktop/dist.shell/shell.mjs'])
    expect(existsSync(path.join(ROOT, file)), `缺少 ${file}，不连接开发服务器`).toBe(true)
  if (localCore) {
    const core = path.join(temp, 'fixture-core')
    expect(await realpath(path.join(core, 'core.asar')), '限用本次检出中准备的独立核心').toBe(path.join(core, 'core.asar'))
    await mkdir(cache)
    await writeFile(path.join(cache, 'dependencies.json'), JSON.stringify({ dsh: core, pnpm: null, git: null }))
  }
  else {
    expect(path.resolve(cache), '共享缓存不得落进本轮截图目录').not.toBe(path.join(out, 'downloads'))
    await mkdir(cache, { recursive: true })
  }
  const releaseCache = await acquireCacheLock(cache)
  onTestFinished(() => releaseCache())
  const cacheBefore = await coreSnapshot(cache)
  const server = createServer().listen(0, '127.0.0.1')
  await once(server, 'listening')
  const address = server.address()
  server.close()
  await once(server, 'close')
  if (!address || typeof address === 'string')
    throw new Error('无法分配测试端口')
  const port = address.port
  const app = await startShellApp({
    prepareHome: async (home) => {
      expect(path.dirname(home), '启动前校验独占档案位置').toBe(temp)
      const setting = { port, manual_port: port, installed: false, language: 'zh-CN', auto_start: true, auto_update: false, cli_link_enabled: false }
      await writeFile(path.join(home, 'app-data/.store.test.dat'), JSON.stringify({ setting }))
    },
    downloadCacheDir: cache,
  })
  const { page } = app.window
  try {
    expect(app.window.label, 'CDP 应命中主窗口').toBe(MAIN_LABEL)
    const ready = page.locator(HARNESS_READY)
    const error = page.locator(SETUP_ERROR)
    const skip = page.locator(SETUP_PREINSTALL_SKIP)
    await ready.or(error).or(skip).first().waitFor({ timeout: ASSEMBLY_TIMEOUT_MS })
    if (await skip.isVisible()) {
      await skip.click({ noWaitAfter: true })
      await ready.or(error).first().waitFor({ timeout: ASSEMBLY_TIMEOUT_MS })
    }
    if (await error.isVisible()) {
      await page.screenshot({ path: path.join(out, 'setup-error.png') })
      throw new Error('首次装配失败，检查本轮 setup-error.png，注意脱敏')
    }
    const health = await waitHealthy(page)
    const info = await invoke<RuntimeInfo>(page, 'get_runtime_info')
    expect(info.data_dir.startsWith(app.home + path.sep), '数据目录必须位于本轮档案').toBe(true)
    expect(info.service_url, 'IPC 必须指向本轮核心').toBe(health.service_url)
    expect(new URL(info.service_url).port, '本轮核心使用独立端口').toBe(String(port))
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
    await page.screenshot({ path: path.join(out, 'application.png') })
    await page.locator(CONFIG_DIALOG_CLOSE).click({ timeout: 10000 })
    await dialog.waitFor({ state: 'hidden' })
    expect(page.url(), '设置关闭不应导航').toBe(original)
    expect(await pageErrors(page), '主窗口不应发生页面异常').toEqual([])
    const cacheAfter = await coreSnapshot(cache)
    const reused = cacheBefore !== null && cacheAfter !== null && cacheBefore.size === cacheAfter.size && cacheBefore.mtimeMs === cacheAfter.mtimeMs
    await writeFile(path.join(out, 'result.json'), JSON.stringify({ source: 'Electron CDP', version: info.app_version, geometry, downloadCache: { dir: cache, coreReused: reused, before: cacheBefore, after: cacheAfter } }, null, 2))
  }
  finally {
    await app.stop()
    expect(existsSync(app.home), '测试档案必须已回收').toBe(false)
  }
})
