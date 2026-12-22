import type { Page } from 'playwright'
import process from 'node:process'
import { beforeAll, describe, expect, it } from 'vitest'
import { ASSEMBLY_TIMEOUT_MS, completePreinstall, diagnose, invoke, SHELL_ROOT, shellAppScope, WINDOW_TIMEOUT_MS } from '../setup/shell'

const isDarwin = process.platform === 'darwin'
const app = isDarwin ? shellAppScope() : undefined

async function openSettings(page: Page): Promise<void> {
  const accountMenu = page.getByRole('button', { name: /账号菜单|Account menu/, exact: true })
  if (!await accountMenu.isVisible().catch(() => false))
    await page.getByTestId('dsh-navbar-sidebar-toggle').click({ timeout: WINDOW_TIMEOUT_MS })
  await accountMenu.click({ timeout: WINDOW_TIMEOUT_MS })
  await page.getByRole('menuitem', { name: /设置|Settings/, exact: true }).click({ timeout: 10_000 })
}

if (isDarwin) {
  beforeAll(async () => {
    try {
      await completePreinstall(app!.get().window.page, ASSEMBLY_TIMEOUT_MS)
    }
    catch (error) {
      console.error('[macos-settings-chrome] assembly failed', error)
      console.error(await diagnose(app!.get()))
      throw error
    }
  }, ASSEMBLY_TIMEOUT_MS + 120_000)
}

describe.runIf(isDarwin)('macOS settings page window chrome', () => {
  it('keeps the back entry below the native window control strip with its own hit area', async () => {
    const page = app!.get().window.page
    await page.locator(SHELL_ROOT).waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
    const info = await invoke<{ service_url: string }>(page, 'get_runtime_info')
    await expect.poll(() => new URL(page.url()).origin, { timeout: WINDOW_TIMEOUT_MS, message: '必须导航到真实 Harness 文档' }).toBe(new URL(info.service_url).origin)
    await page.locator('div[class$="_frame"]').waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
    await openSettings(page)
    const dialog = page.locator('[data-slot-sidebar="dsh-tauri-ui"]').first()
    await dialog.waitFor({ state: 'visible', timeout: 30_000 })
    await expect.poll(() => dialog.evaluate((element) => {
      const back = element.querySelector('button')
      return back === null ? false : element.getBoundingClientRect().width > 0
    }), { timeout: WINDOW_TIMEOUT_MS, message: '设置侧栏必须完成挂载' }).toBe(true)
    const layout = await page.evaluate(() => {
      const root = document.documentElement
      const dialog = document.querySelector('[data-slot-sidebar="dsh-tauri-ui"]') as HTMLElement
      const rail = dialog.firstElementChild as HTMLElement
      const back = rail.querySelector('button') as HTMLElement
      const rect = back.getBoundingClientRect()
      const hitPoints = [0.15, 0.5, 0.85].flatMap(fx => [0.2, 0.5, 0.8].map((fy) => {
        const x = rect.left + rect.width * fx
        const y = rect.top + rect.height * fy
        const hit = document.elementFromPoint(x, y)
        return hit === back || back.contains(hit)
      }))
      return {
        platform: root.dataset.platform ?? null,
        clearance: Number.parseFloat(getComputedStyle(root).getPropertyValue('--dsh-frame-top-clearance')),
        paddingTop: Number.parseFloat(getComputedStyle(rail).paddingTop),
        backTop: rect.top,
        backLeft: rect.left,
        backRight: rect.right,
        backBottom: rect.bottom,
        height: rect.height,
        viewport: { width: innerWidth, height: innerHeight },
        label: back.textContent ?? '',
        hitPoints,
      }
    })
    expect(layout.platform, '用例必须运行在真实 darwin 文档下').toBe('darwin')
    expect(layout.clearance, '上游 darwin 顶栏占位必须已发布').toBe(48)
    expect(layout.paddingTop, '设置侧栏必须为原生窗口控制按钮留出独立顶栏条带').toBeGreaterThanOrEqual(layout.clearance + 6)
    expect(layout.backTop, '「返回应用」必须完整落在窗口控制条带下方').toBeGreaterThanOrEqual(layout.clearance + 6)
    expect(layout.backLeft).toBeGreaterThanOrEqual(12)
    expect(layout.backRight).toBeLessThanOrEqual(layout.viewport.width)
    expect(layout.backBottom).toBeLessThanOrEqual(layout.viewport.height)
    expect(layout.height).toBeGreaterThanOrEqual(32)
    expect(layout.label).toMatch(/返回应用|Back to app/)
    expect(layout.hitPoints, '「返回应用」的可点击区域必须全部命中按钮自身').toEqual(Array.from({ length: 9 }).fill(true))
    const fallback = await page.evaluate((token) => {
      const dialog = document.querySelector('[data-slot-sidebar="dsh-tauri-ui"]') as HTMLElement
      const rail = dialog.firstElementChild as HTMLElement
      const measure = () => {
        const back = rail.querySelector('button') as HTMLElement
        return {
          paddingTop: Number.parseFloat(getComputedStyle(rail).paddingTop),
          backTop: back.getBoundingClientRect().top,
        }
      }
      const hadClass = rail.classList.contains(token)
      rail.classList.remove(token)
      const shellOnly = measure()
      rail.classList.add(token)
      let removedShellRule = false
      for (const style of document.querySelectorAll<HTMLStyleElement>('style[data-dsh-shell-drag-neutralizer]')) {
        const sheet = style.sheet
        if (sheet === null)
          continue
        for (let index = sheet.cssRules.length - 1; index >= 0; index--) {
          const rule = sheet.cssRules[index]
          if (rule instanceof CSSStyleRule && rule.selectorText.includes('data-platform="darwin"') && rule.style.paddingTop !== '') {
            sheet.deleteRule(index)
            removedShellRule = true
          }
        }
      }
      const pluginOnly = measure()
      return { hadClass, shellOnly, pluginOnly, removedShellRule }
    }, '[html[data-platform=darwin]_&]:pt-[calc(var(--dsh-frame-top-clearance,48px)_+_6px)]')
    expect(fallback.hadClass, '插件侧 darwin 顶距回退类必须保留').toBe(true)
    expect(fallback.removedShellRule, '用例必须成功移除壳层 darwin 顶距规则以模拟旧壳').toBe(true)
    expect(fallback.shellOnly, '旧插件配新壳时由壳层规则保持顶距与位置').toEqual({ paddingTop: 54, backTop: 54 })
    expect(fallback.pluginOnly, '旧壳配新插件时由插件类回退保持顶距与位置').toEqual({ paddingTop: 54, backTop: 54 })
    await page.mouse.click(layout.backLeft + 28, layout.backTop + layout.height / 2)
    await expect.poll(() => dialog.isVisible(), { timeout: 10_000, message: '点击「返回应用」必须关闭设置页' }).toBe(false)
  })
})
