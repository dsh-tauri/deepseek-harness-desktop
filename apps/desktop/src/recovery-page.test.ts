// @vitest-environment jsdom
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, expect, it, vi } from 'vitest'

const source = readFileSync(resolve(process.cwd(), 'apps/desktop/public/recovery.html'), 'utf8')

function load(invoke: (command: string) => Promise<unknown>, language = 'zh-CN') {
  vi.spyOn(console, 'error').mockImplementation(() => {})
  const parsed = new DOMParser().parseFromString(source, 'text/html')
  const script = parsed.querySelector('script')?.textContent ?? ''
  parsed.body.querySelector('script')?.remove()
  document.body.innerHTML = parsed.body.innerHTML
  Object.defineProperty(window.navigator, 'language', { value: language, configurable: true })
  Object.defineProperty(window, '__TAURI_INTERNALS__', {
    value: { invoke: vi.fn(invoke) },
    configurable: true,
  })
  window.eval(script)
}

afterEach(() => {
  document.body.innerHTML = ''
  Reflect.deleteProperty(window, '__TAURI_INTERNALS__')
  vi.restoreAllMocks()
})

it('retries the hosted document from the Chinese recovery page', async () => {
  let settle: (() => void) | undefined
  load(command => command === 'retry_harness_renderer'
    ? new Promise<void>((resolve) => { settle = resolve })
    : Promise.resolve())
  expect(document.getElementById('title')?.textContent).toBe('界面没有正常显示')
  expect(document.getElementById('status')?.textContent).toBe('')
  const retry = document.getElementById('retry') as HTMLButtonElement
  retry.click()
  await vi.waitFor(() => expect(settle).toBeTypeOf('function'))
  const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: ReturnType<typeof vi.fn> } }).__TAURI_INTERNALS__
  expect(internals.invoke).toHaveBeenCalledExactlyOnceWith('retry_harness_renderer', {})
  expect(retry.disabled).toBe(true)
  expect(document.getElementById('status')?.textContent).toBe('')
  settle?.()
})

it('reports a failed retry and lets the user try again', async () => {
  const invoke = vi.fn<(command: string) => Promise<unknown>>().mockRejectedValue(new Error('offline'))
  load(invoke)
  const retry = document.getElementById('retry') as HTMLButtonElement
  retry.click()
  await vi.waitFor(() => expect(document.getElementById('status')?.textContent).toBe('重新加载失败，请稍后再试。'))
  expect(invoke).toHaveBeenCalledExactlyOnceWith('retry_harness_renderer', {})
  expect(retry.disabled).toBe(false)
})

it('quits the application from the recovery page', async () => {
  const invoke = vi.fn<(command: string) => Promise<unknown>>().mockResolvedValue(undefined)
  load(invoke, 'en-US')
  expect(document.getElementById('title')?.textContent).toBe('The window did not recover')
  const quit = document.getElementById('quit') as HTMLButtonElement
  quit.click()
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledExactlyOnceWith('quit_app', {}))
  expect(quit.disabled).toBe(true)
  expect(document.getElementById('status')?.textContent).toBe('Quitting…')
})
