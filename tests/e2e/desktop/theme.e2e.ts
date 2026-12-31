import { mkdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { expect, it } from 'vitest'
import { ASSEMBLY_TIMEOUT_MS, completePreinstall, diagnose, invoke, SHELL_ROOT, startShellApp, WINDOW_TIMEOUT_MS } from '../setup/shell'
import { expectThemeCanvas, readCanvas, recordThemeFrames } from './theme-frames'

async function nativeSystemTheme(output: string, dark?: boolean) {
  const endpoint = output.split('Debugger listening on ')[1]?.split(String.fromCharCode(13))[0]?.split(String.fromCharCode(10))[0]
  expect(endpoint, '隔离 Electron 必须开放动态本机主进程调试端点').toBeTruthy()
  const socket = new WebSocket(endpoint!)
  try {
    await new Promise<void>((resolve, reject) => {
      socket.addEventListener('open', () => resolve(), { once: true })
      socket.addEventListener('error', () => reject(new Error('Electron 主进程调试连接失败')), { once: true })
    })
    const result = new Promise<{ result?: { result?: { value?: { dark: boolean, source: string, contents: { url: string, attached: boolean }[] } }, exceptionDetails?: object } }>((resolve, reject) => {
      socket.addEventListener('message', (event) => {
        const response = JSON.parse(String(event.data))
        if (response.id === 1)
          resolve(response)
      })
      socket.addEventListener('error', () => reject(new Error('Electron 主进程主题设置失败')), { once: true })
    })
    socket.send(JSON.stringify({
      id: 1,
      method: 'Runtime.evaluate',
      params: {
        expression: `(() => { const electron = process.getBuiltinModule('module').createRequire(process.cwd() + '/theme-test.cjs')('electron'); ${dark === undefined ? '' : `electron.nativeTheme.themeSource = '${dark ? 'dark' : 'light'}';`} return {dark: electron.nativeTheme.shouldUseDarkColors, source: electron.nativeTheme.themeSource, contents: electron.webContents.getAllWebContents().map(contents => ({url: contents.getURL().split('?')[0], attached: contents.debugger.isAttached()}))}; })()`,
        returnByValue: true,
      },
    }))
    const response = await result
    expect(response.result?.exceptionDetails, '真实原生主题设置不能发生异常').toBeUndefined()
    if (dark !== undefined)
      expect(response.result?.result?.value?.dark, '隔离 Electron 原生系统主题必须与保存偏好相反').toBe(dark)
    return response.result?.result?.value
  }
  finally {
    socket.close()
  }
}

// 只跑 light 一个变体：两个变体走的是同一条水合路径，差别仅在配置文件里的偏好值
// 和期望画布色。各自都要冷启一整套应用，CI 上与 Rust lane 并发时这是最贵的一笔开销。
for (const preference of ['light'] as const) {
  it(`preserves saved ${preference} through native Harness hydration on the opposite system theme`, async () => {
    const app = await startShellApp({
      electronArgs: ['--inspect=127.0.0.1:0'],
      prepareHome: async (home) => {
        const profile = path.join(home, 'home', '.dsh.dev', 'profiles', 'desktop')
        await mkdir(profile, { recursive: true })
        await writeFile(path.join(profile, 'cordis.patch.yml'), `- id: ui-theme\n  config:\n    preference: ${preference}\n`)
      },
    })
    const page = app.window.page
    const themeTrace: object[] = []
    const runtimeErrors: string[] = []
    const consoleLogs: string[] = []
    const apiCalls: object[] = []
    const settingsWrites: object[] = []
    const patchFile = path.join(app.home, 'home', '.dsh.dev', 'profiles', 'desktop', 'cordis.patch.yml')
    page.on('pageerror', error => runtimeErrors.push(error.message))
    page.on('console', (message) => {
      if (message.type() === 'error')
        runtimeErrors.push(message.text())
      if (consoleLogs.length < 200)
        consoleLogs.push(`[${message.type()}] ${message.text()}`)
    })
    page.on('request', (request) => {
      const pathname = new URL(request.url()).pathname
      if (request.method() !== 'POST' || !pathname.startsWith('/api'))
        return
      const body = request.postData() ?? ''
      if (body.includes('ui-theme'))
        settingsWrites.push({ path: pathname, body: body.slice(0, 1000) })
    })
    page.on('response', (response) => {
      const request = response.request()
      const pathname = new URL(response.url()).pathname
      const requestBody = request.postData() ?? ''
      // 只留设置相关的 RPC 回包，避免把无关会话数据写进 CI 日志。
      if (request.method() !== 'POST' || !pathname.startsWith('/api') || !/settings|ui-theme/.test(requestBody))
        return
      void response.text().then((body) => {
        if (apiCalls.length < 40)
          apiCalls.push({ path: pathname, status: response.status(), body: body.slice(0, 1500) })
      }).catch(() => {})
    })
    page.on('requestfailed', (request) => {
      const pathname = new URL(request.url()).pathname
      if (!pathname.startsWith('/api'))
        return
      if (apiCalls.length < 40)
        apiCalls.push({ method: request.method(), path: pathname, failure: request.failure()?.errorText ?? '' })
    })
    async function captureTheme(stage: string) {
      themeTrace.push({
        stage,
        ...await page.evaluate(() => ({
          origin: location.origin,
          systemDark: matchMedia('(prefers-color-scheme: dark)').matches,
          source: document.documentElement.dataset.dsThemeSource,
          inlineScheme: document.documentElement.style.colorScheme,
          scheme: getComputedStyle(document.documentElement).colorScheme,
          inlineBackground: document.body.style.backgroundColor,
          background: getComputedStyle(document.body).backgroundColor,
          bootBackground: getComputedStyle(document.body).getPropertyValue('--dsh-boot-bg'),
          buttons: [...document.querySelectorAll('[role="dialog"] button[aria-pressed]')].map(button => ({ text: button.textContent, pressed: button.getAttribute('aria-pressed') })),
        })),
        patch: await readFile(patchFile, 'utf8'),
        nativeTheme: await invoke(page, 'get_dsh_theme'),
        nativeAppearance: await nativeSystemTheme(app.output()),
        appConfig: await invoke<{ active_profile: string }>(page, 'get_app_config').then(config => ({ activeProfile: config.active_profile })),
        runtime: await invoke<{ data_dir: string }>(page, 'get_runtime_info').then(runtime => ({ dataDir: runtime.data_dir })),
      })
    }
    try {
      await page.locator(SHELL_ROOT).waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
      await page.context().addInitScript(recordThemeFrames)
      await page.emulateMedia({ colorScheme: null })
      await nativeSystemTheme(app.output(), preference === 'light')
      await completePreinstall(page, ASSEMBLY_TIMEOUT_MS)
      const info = await invoke<{ service_url: string, data_dir: string }>(page, 'get_runtime_info')
      await expect.poll(() => new URL(page.url()).origin, { message: '产品必须自动导航到真实 Harness 文档' }).toBe(new URL(info.service_url).origin)
      await page.locator('div[class$="_frame"]').waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
      const background = preference === 'light' ? 'rgb(255, 255, 255)' : 'rgb(21, 21, 23)'
      const bootFrames = await page.evaluate(() => window.__dshThemeFrames)
      expect(bootFrames.length, '必须采集真实原生文档首帧').toBeGreaterThan(0)
      expectThemeCanvas(bootFrames, background, '原生启动至DSH首屏')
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
      expectThemeCanvas(frames, background, '启动全链路')
      await captureTheme('before-system')
      const systemButton = dialog.getByRole('button', { name: /跟随系统|System/, exact: true })
      await systemButton.click()
      await expect.poll(() => systemButton.getAttribute('aria-pressed'), { message: '系统主题按钮必须完成选中状态更新' }).toBe('true')
      await captureTheme('after-system')
      await expect.poll(() => readFile(patchFile, 'utf8'), { timeout: WINDOW_TIMEOUT_MS, message: '跟随系统偏好必须先完成真实持久化' }).toContain('preference: system')
      await expect.poll(() => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches), { timeout: WINDOW_TIMEOUT_MS, message: '跟随系统必须在原生主题监控周期内恢复真实系统主题' }).toBe(preference === 'light')
      await expect.poll(() => page.evaluate(() => document.documentElement.dataset.dsThemeSource), { message: '初始化交接后必须允许用户选择跟随系统' }).toBe('system')
      await expect.poll(() => page.evaluate(readCanvas), { timeout: WINDOW_TIMEOUT_MS, message: '用户切换跟随系统必须在原生主题监控周期内切换画布色' }).toBe(preference === 'light' ? 'rgb(21, 21, 23)' : 'rgb(255, 255, 255)')
      await captureTheme('before-opposite')
      const oppositeButton = dialog.getByRole('button', { name: preference === 'light' ? /深色|Dark/ : /浅色|Light/, exact: true })
      await oppositeButton.click()
      await expect.poll(() => oppositeButton.getAttribute('aria-pressed'), { message: '反色主题按钮必须完成选中状态更新' }).toBe('true')
      await captureTheme('after-opposite')
      // 从「跟随系统」切回具体主题同样要落盘，否则用户重启后选择就丢了。
      // 不绑定具体写入通道（0.2.2 走 settings/mutate HTTP，0.2.3 走 Typert Remote）：
      // 持久化落点始终是 profile 补丁文件，请求轨迹只在失败诊断里输出。
      await expect.poll(
        () => readFile(path.join(info.data_dir, 'profiles', 'desktop', 'cordis.patch.yml'), 'utf8'),
        { timeout: WINDOW_TIMEOUT_MS, message: '真实用户主题修改必须持久化' },
      ).toContain(`preference: ${preference === 'light' ? 'dark' : 'light'}`)
    }
    catch (error) {
      const dialogText = await page.getByRole('dialog', { name: /设置|Settings/, exact: true }).evaluate(element => element.textContent ?? '').catch(() => '')
      await captureTheme('failure').catch(captureError => runtimeErrors.push(String(captureError)))
      console.error('NATIVE_THEME_DIAGNOSTICS', JSON.stringify({
        preference,
        themeTrace,
        runtimeErrors,
        consoleLogs,
        apiCalls,
        settingsWrites,
        dialogText: dialogText.slice(0, 4000),
      }))
      console.error(await diagnose(app))
      throw error
    }
    finally {
      await app.stop()
    }
  }, ASSEMBLY_TIMEOUT_MS + 120_000)
}
it('renders the startup shell with the native dark system appearance before preferences load', async () => {
  const app = await startShellApp({
    electronArgs: ['--inspect=127.0.0.1:0'],
    prepareHome: async (home) => {
      const profile = path.join(home, 'home', '.dsh.dev', 'profiles', 'desktop')
      await mkdir(profile, { recursive: true })
      await writeFile(path.join(profile, 'cordis.patch.yml'), '- id: ui-theme\n  config:\n    preference: system\n')
    },
  })
  const page = app.window.page
  try {
    await page.locator(SHELL_ROOT).waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
    await page.context().addInitScript(recordThemeFrames)
    await page.emulateMedia({ colorScheme: null })
    await nativeSystemTheme(app.output(), true)
    await expect.poll(() => page.evaluate(() => matchMedia('(prefers-color-scheme: dark)').matches), { timeout: WINDOW_TIMEOUT_MS, message: '原生主题必须先切到深色后才重载启动页' }).toBe(true)
    await page.reload()
    await page.locator(SHELL_ROOT).waitFor({ state: 'visible', timeout: WINDOW_TIMEOUT_MS })
    await expect.poll(() => page.evaluate(() => window.__dshThemeFrames.length), { timeout: WINDOW_TIMEOUT_MS, message: '必须采集到启动首屏帧' }).toBeGreaterThan(0)
    const frames = await page.evaluate(() => window.__dshThemeFrames)
    const lightFrames = frames.filter(frame => frame.hostTheme === 'light' || frame.startup === '#fff')
    expect(lightFrames, `系统深色时启动屏不得先按亮色渲染；异常帧=${JSON.stringify(lightFrames.slice(0, 5))}`).toEqual([])
    expect(frames.some(frame => frame.hostTheme === 'dark' && frame.startup === '#151517'), '必须采集到深色启动帧').toBe(true)
  }
  catch (error) {
    console.error('STARTUP_THEME_DIAGNOSTICS', JSON.stringify(await page.evaluate(() => window.__dshThemeFrames).catch(() => [])))
    console.error(await diagnose(app))
    throw error
  }
  finally {
    await app.stop()
  }
}, ASSEMBLY_TIMEOUT_MS + 120_000)
