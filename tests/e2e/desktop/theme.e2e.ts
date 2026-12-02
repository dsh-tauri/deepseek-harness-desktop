import { mkdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { expect, it } from 'vitest'
import { ASSEMBLY_TIMEOUT_MS, completePreinstall, diagnose, invoke, SHELL_ROOT, startShellApp, WINDOW_TIMEOUT_MS } from '../setup/shell'

declare global {
  interface Window {
    __dshThemeFrames: ThemeFrame[]
  }
}

interface ThemeFrame {
  background: string
  scheme: string
  source: string | undefined
  systemDark: boolean
}

function recordThemeFrames() {
  const frames: ThemeFrame[] = []
  Object.assign(window, { __dshThemeFrames: frames })
  function sample() {
    if (document.body) {
      const frame = {
        background: getComputedStyle(document.body).backgroundColor,
        scheme: getComputedStyle(document.documentElement).colorScheme,
        source: document.documentElement.dataset.dsThemeSource,
        systemDark: matchMedia('(prefers-color-scheme: dark)').matches,
      }
      if (JSON.stringify(frames.at(-1)) !== JSON.stringify(frame))
        frames.push(frame)
    }
    requestAnimationFrame(sample)
  }
  requestAnimationFrame(sample)
}

// 只跑 light 一个变体：两个变体走的是同一条水合路径，差别仅在配置文件里的偏好值
// 和期望画布色。各自都要冷启一整套应用，CI 上与 Rust lane 并发时这是最贵的一笔开销。
for (const preference of ['light'] as const) {
  // CEF 渲染进程没有 Node 也没有 electron 模块，系统主题改由 CDP 媒体模拟表达；
  // 保存偏好必须在相反系统主题下仍然决定启动画布色。
  const systemScheme = preference === 'light' ? 'dark' : 'light'

  it(`preserves saved ${preference} through native Harness hydration on the opposite system theme`, async () => {
    const app = await startShellApp({
      prepareHome: async (home) => {
        const profile = path.join(home, 'home', '.dsh.dev', 'profiles', 'desktop')
        await mkdir(profile, { recursive: true })
        await writeFile(path.join(profile, 'cordis.patch.yml'), `- id: ui-theme\n  config:\n    preference: ${preference}\n`)
      },
    })
    const page = app.window.page
    const themeTrace: object[] = []
    const runtimeErrors: string[] = []
    const settingsWrites: object[] = []
    const patchFile = path.join(app.home, 'home', '.dsh.dev', 'profiles', 'desktop', 'cordis.patch.yml')
    page.on('pageerror', error => runtimeErrors.push(error.message))
    page.on('console', (message) => {
      if (message.type() === 'error')
        runtimeErrors.push(message.text())
    })
    page.on('response', async (response) => {
      if (response.request().method() !== 'POST' || new URL(response.url()).pathname !== '/api/settings/mutate')
        return
      try {
        const request = response.request().postDataJSON() as { payload?: { args?: { ns?: string } } }
        if (request.payload?.args?.ns === 'ui-theme')
          settingsWrites.push({ request, status: response.status(), result: await response.json() })
      }
      catch (error) {
        settingsWrites.push({ status: response.status(), error: String(error) })
      }
    })
    async function captureTheme(stage: string) {
      themeTrace.push({
        stage,
        ...await page.evaluate(() => ({
          origin: location.origin,
          systemDark: matchMedia('(prefers-color-scheme: dark)').matches,
          shellTheme: (globalThis as typeof globalThis & { __DSH_SHELL_THEME__?: 'dark' | 'light' }).__DSH_SHELL_THEME__,
          source: document.documentElement.dataset.dsThemeSource,
          inlineScheme: document.documentElement.style.colorScheme,
          scheme: getComputedStyle(document.documentElement).colorScheme,
          inlineBackground: document.body.style.backgroundColor,
          background: getComputedStyle(document.body).backgroundColor,
          bootBackground: getComputedStyle(document.body).getPropertyValue('--dsh-boot-bg'),
          buttons: [...document.querySelectorAll('[role="dialog"] button[aria-pressed]')].map(button => ({ text: button.textContent, pressed: button.getAttribute('aria-pressed') })),
        })),
        patch: await readFile(patchFile, 'utf8'),
        savedPreference: await invoke(page, 'get_dsh_theme'),
        appConfig: await invoke<{ active_profile: string }>(page, 'get_app_config').then(config => ({ activeProfile: config.active_profile })),
        runtime: await invoke<{ data_dir: string }>(page, 'get_runtime_info').then(runtime => ({ dataDir: runtime.data_dir })),
      })
    }

    try {
      await page.locator(SHELL_ROOT).waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
      await page.context().addInitScript(recordThemeFrames)
      await page.emulateMedia({ colorScheme: systemScheme })
      await completePreinstall(page, ASSEMBLY_TIMEOUT_MS)
      const info = await invoke<{ service_url: string, data_dir: string }>(page, 'get_runtime_info')
      await expect.poll(() => new URL(page.url()).origin, { message: '产品必须自动导航到真实 Harness 文档' }).toBe(new URL(info.service_url).origin)
      await page.locator('div[class$="_frame"]').waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
      const background = preference === 'light' ? 'rgb(255, 255, 255)' : 'rgb(21, 21, 23)'
      await expect.poll(
        () => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches),
        { message: '进入 Harness 文档时系统主题必须仍是保存偏好的相反值' },
      ).toBe(systemScheme === 'dark')
      expect(await invoke(page, 'get_dsh_theme'), '应用设置接口必须读回保存的主题偏好').toBe(preference)
      expect(
        await page.evaluate(() => (globalThis as typeof globalThis & { __DSH_SHELL_THEME__?: 'dark' | 'light' }).__DSH_SHELL_THEME__),
        '壳层启动必须按保存偏好注入初始主题',
      ).toBe(preference)
      await expect.poll(
        () => page.evaluate(() => document.documentElement.dataset.dsThemeSource),
        { message: '宿主引导必须按保存偏好写入主题来源' },
      ).toBe(preference)
      const bootFrames = await page.evaluate(() => window.__dshThemeFrames)
      expect(bootFrames.length, '必须采集真实原生文档首帧').toBeGreaterThan(0)
      expect(bootFrames.filter(frame => frame.systemDark !== (systemScheme === 'dark')), '启动首帧必须在相反系统主题下采样').toEqual([])
      expect(bootFrames.filter(frame => frame.background !== background), '原生启动至DSH首屏不能出现相反画布帧').toEqual([])
      expect(bootFrames.filter(frame => frame.scheme !== preference), '启动全链路不能出现与持久主题相反的配色方案').toEqual([])
      const accountMenu = page.getByRole('button', { name: /账号菜单|Account menu/, exact: true })
      if (!await accountMenu.isVisible())
        await page.getByTestId('dsh-navbar-sidebar-toggle').click({ timeout: WINDOW_TIMEOUT_MS })
      await accountMenu.click()
      await page.getByRole('menuitem', { name: /设置|Settings/, exact: true }).click()
      const dialog = page.getByRole('dialog', { name: /设置|Settings/, exact: true })
      await dialog.getByRole('button', { name: preference === 'light' ? /浅色|Light/ : /深色|Dark/, exact: true }).waitFor({ timeout: WINDOW_TIMEOUT_MS })
      await expect.poll(() => dialog.getByRole('button', { name: preference === 'light' ? /浅色|Light/ : /深色|Dark/, exact: true }).getAttribute('aria-pressed'), { message: '设置面板必须完成持久主题水合' }).toBe('true')
      const frames = await page.evaluate(() => window.__dshThemeFrames)
      expect(frames.length, '必须采集真实原生文档首帧至就绪阶段').toBeGreaterThan(0)
      expect(frames.filter(frame => frame.background !== background), '启动全链路不能出现与持久主题相反的画布帧').toEqual([])
      await captureTheme('before-system')
      const systemButton = dialog.getByRole('button', { name: /跟随系统|System/, exact: true })
      await systemButton.click()
      await expect.poll(() => systemButton.getAttribute('aria-pressed'), { message: '系统主题按钮必须完成选中状态更新' }).toBe('true')
      await captureTheme('after-system')
      await expect.poll(() => readFile(patchFile, 'utf8'), { message: '跟随系统偏好必须先完成真实持久化' }).toContain('preference: system')
      await expect.poll(() => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches), { timeout: WINDOW_TIMEOUT_MS, message: '跟随系统必须在系统主题监控周期内解析为当前系统主题' }).toBe(systemScheme === 'dark')
      await expect.poll(() => page.evaluate(() => document.documentElement.dataset.dsThemeSource), { message: '初始化交接后必须允许用户选择跟随系统' }).toBe('system')
      await expect.poll(() => page.evaluate(() => getComputedStyle(document.body).backgroundColor), { timeout: WINDOW_TIMEOUT_MS, message: '用户切换跟随系统必须在系统主题监控周期内切换画布色' }).toBe(preference === 'light' ? 'rgb(21, 21, 23)' : 'rgb(255, 255, 255)')
      await captureTheme('before-opposite')
      const oppositeButton = dialog.getByRole('button', { name: preference === 'light' ? /深色|Dark/ : /浅色|Light/, exact: true })
      await oppositeButton.click()
      await expect.poll(() => oppositeButton.getAttribute('aria-pressed'), { message: '反色主题按钮必须完成选中状态更新' }).toBe('true')
      await captureTheme('after-opposite')
      // 从「跟随系统」切回具体主题同样要落盘，否则用户重启后选择就丢了。
      // 这里分开断言「有没有发出写入请求」和「请求有没有写进 patch」：前者说明前端
      // 根本没提交（UI 变了但没落盘），后者说明后端收了却没写，定位方向完全不同。
      await expect.poll(
        () => settingsWrites.filter(write => JSON.stringify(write).includes(`"value":"${preference === 'light' ? 'dark' : 'light'}"`)).length,
        { message: '切回具体主题必须提交一次 settings/mutate 写入' },
      ).toBeGreaterThan(0)
      await expect.poll(
        () => readFile(path.join(info.data_dir, 'profiles', 'desktop', 'cordis.patch.yml'), 'utf8'),
        { message: '真实用户主题修改必须持久化' },
      ).toContain(`preference: ${preference === 'light' ? 'dark' : 'light'}`)
    }
    catch (error) {
      await captureTheme('failure').catch(captureError => runtimeErrors.push(String(captureError)))
      console.error('NATIVE_THEME_DIAGNOSTICS', JSON.stringify({ preference, systemScheme, themeTrace, runtimeErrors, settingsWrites }))
      console.error(await diagnose(app))
      throw error
    }
    finally {
      await app.stop()
    }
  }, ASSEMBLY_TIMEOUT_MS)
}
