// @vitest-environment jsdom
import type { ReactNode } from 'react'
import type { Plugin } from '@/store/modules/plugins'
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ConfigRecovery } from './recovery'

const mocks = vi.hoisted(() => ({
  diag: { pending: false, requestId: '', snapshot: null as unknown, error: '' },
  request: vi.fn(),
  installed: [] as Plugin[],
  enable: vi.fn(async (_ids: string[]) => []),
  t: vi.fn((key: string, params?: Record<string, unknown>) => params ? `${key}:${Object.values(params).join(',')}` : key),
}))

vi.mock('@/hooks/use-plugins-manager', () => ({
  useDshPluginsManager: () => ({ installed: mocks.installed, enable: mocks.enable }),
}))
vi.mock('@/store', () => ({
  store: {
    pluginDiagnostics: {
      state: mocks.diag,
      request: (...args: unknown[]) => mocks.request(...args),
    },
  },
}))
vi.mock('valtio-define', () => ({
  useStore: (target: { state?: unknown }) => target.state,
}))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: mocks.t }) }))
vi.mock('@tanstack/react-query', () => ({
  useMutation: (options: { mutationFn: (ids: string[]) => Promise<unknown>, onSuccess?: () => void }) => ({
    mutate: (ids: string[]) => {
      void Promise.resolve(options.mutationFn(ids)).then(() => options.onSuccess?.())
    },
    isPending: false,
  }),
}))
vi.mock('@heroui/react', () => ({
  Button: (props: { 'children': ReactNode, 'isDisabled'?: boolean, 'onPress'?: () => void, 'data-testid'?: string }) => (
    <button type="button" disabled={props.isDisabled} onClick={props.onPress} data-testid={props['data-testid']}>{props.children}</button>
  ),
  Chip: (props: { children: ReactNode }) => <span>{props.children}</span>,
}))

function plugin(id: string, disabled = false): Plugin {
  return {
    id,
    name: id,
    version: '1.0.0',
    description: '',
    repoUrl: '',
    bundled: !disabled,
    disabled,
    recommended: false,
    fix: false,
    internal: false,
    error: null,
    latest: null,
    updateAvailable: false,
    incompatible: false,
    latestIncompatible: false,
  }
}

beforeEach(() => {
  document.body.innerHTML = ''
  mocks.diag.pending = false
  mocks.diag.requestId = ''
  mocks.diag.snapshot = null
  mocks.diag.error = ''
  mocks.installed = [plugin('dsh-better-sidebar', true), plugin('dshmarket', true)]
  mocks.enable.mockReset().mockResolvedValue([])
  mocks.request.mockReset()
  mocks.t.mockClear()
})

afterEach(() => {
  cleanup()
  document.body.innerHTML = ''
})

it('lists affected plugins without enabling any until the user selects and confirms', async () => {
  render(<ConfigRecovery />)
  expect(mocks.request).toHaveBeenCalledOnce()
  expect(mocks.enable).not.toHaveBeenCalled()
  expect(screen.getByTestId('dsh-recovery-row-dsh-better-sidebar')).toBeTruthy()
  expect(screen.getByTestId('dsh-recovery-row-dshmarket')).toBeTruthy()
  const restore = screen.getByTestId('dsh-recovery-restore') as HTMLButtonElement
  expect(restore.disabled).toBe(true)
  const first = screen.getByTestId('dsh-recovery-select-dsh-better-sidebar') as HTMLInputElement
  expect(first.checked).toBe(false)

  fireEvent.click(first)
  expect(restore.disabled).toBe(false)
  expect(restore.textContent).toBe('recovery.restore:1')
  fireEvent.click(restore)
  await waitFor(() => expect(mocks.enable).toHaveBeenCalledExactlyOnceWith(['dsh-better-sidebar']))
  await waitFor(() => expect(mocks.request).toHaveBeenCalledTimes(2))
  expect(mocks.enable).not.toHaveBeenCalledWith(['dsh-better-sidebar', 'dshmarket'])
})

it('shows the missing settings component and its bundle patch source', () => {
  document.body.innerHTML = `
    <div class="_frame"><div></div></div>
    <div data-slot="sidebar">
      <div data-slot="sidebar.settings" data-plugin="dsh-tauri-ui"><button>fallback</button></div>
    </div>`
  mocks.installed = []
  mocks.diag.snapshot = {
    requestId: 'diag',
    ok: true,
    plugins: [{ entryId: 'ui-settings-general', moduleName: '@deepseek-ai/dsh-client-ui-settings-general', enabled: false, fiberPhase: null }],
    bundles: [{ name: 'ds-bot', enabled: true, installed: true, rows: [], overrides: ['ui-settings-general'] }],
  }
  render(<ConfigRecovery />)
  const banner = screen.getByTestId('dsh-recovery-missing-settings')
  expect(banner.textContent).toContain('recovery.missing_settings')
  expect(banner.textContent).toContain('recovery.required_component')
  expect(banner.textContent).toContain('recovery.settings_disabled')
  expect(banner.textContent).toContain('ds-bot')
  expect(screen.getByTestId('dsh-recovery-empty')).toBeTruthy()
})

it('shows a runtime-unavailable warning without inventing loaded results', () => {
  mocks.diag.error = 'timeout'
  render(<ConfigRecovery />)
  expect(screen.getByRole('status').textContent).toContain('recovery.runtime_unavailable')
  expect(screen.getByRole('status').textContent).toContain('timeout')
  expect(screen.getAllByText('recovery.actual_unknown')).toHaveLength(2)
})
