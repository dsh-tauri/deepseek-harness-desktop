// @vitest-environment jsdom
import type { ReactNode } from 'react'
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { Navbar } from './navbar'

const { userAgent, native } = vi.hoisted(() => {
  const userAgent = navigator.userAgent
  Object.defineProperty(navigator, 'userAgent', { configurable: true, value: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/605.1.15 (KHTML, like Gecko)' })
  return {
    userAgent,
    native: vi.fn<(command: string, args?: Record<string, unknown>) => unknown>(),
  }
})

vi.mock('@/store', () => ({ store: { desktopUpdater: { updateInfo: null }, setting: { zoom: vi.fn() } } }))
vi.mock('valtio-define', () => ({ useStore: (value: unknown) => value }))
vi.mock('@tanstack/react-query', () => ({
  useQuery: () => ({ data: [{ id: 'dsh-tauri' }] }),
  useQueryClient: () => ({ ensureQueryData: () => Promise.resolve('dsh-tauri') }),
}))
vi.mock('@overlastic/react', () => ({ useOverlay: () => vi.fn() }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))
vi.mock('i18next', () => ({ default: { t: (key: string) => key } }))
vi.mock('@/hooks/use-dsh-style', () => ({ useDshStyle: () => [{}] }))
vi.mock('@/ui/dialog/about', () => ({ DesktopAboutDialog: () => null }))
vi.mock('@/ui/dialog/config', () => ({ ConfigDialog: () => null }))
vi.mock('@/ui/dialog/task-manager', () => ({ TaskManagerDialog: () => null }))
vi.mock('@/ui/dialog/update', () => ({ DesktopUpdateDialog: () => null }))
vi.mock('@/utils/toast', () => ({ toast: vi.fn<(title: string, options?: { description?: ReactNode }) => void>() }))
vi.mock('@/layout/remote/switcher', () => ({ RemoteSwitcher: () => null }))
vi.mock('@/layout/remote/share', () => ({ RemoteShare: () => null }))

beforeEach(() => {
  vi.stubGlobal('CSS', { escape: (value: string) => value.replace(/[^\w-]/g, character => `\\${character}`) })
  native.mockReset().mockImplementation((command) => {
    switch (command) {
      case 'plugin:event|listen':
        return 1
      case 'plugin:window|is_fullscreen':
        return true
      case 'plugin:window|is_maximized':
        return false
      default:
        return undefined
    }
  })
  mockIPC((command, args) => native(command, args as Record<string, unknown> | undefined))
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

afterAll(() => {
  Object.defineProperty(navigator, 'userAgent', { configurable: true, value: userAgent })
})

describe('navbar in macOS fullscreen', () => {
  it('keeps the bar and its sidebar toggle instead of hiding them with the window chrome', async () => {
    mockWindows('main')
    render(<Navbar onRemoteChange={vi.fn()} onToggleSidebar={vi.fn()} />)

    await waitFor(() => expect(native).toHaveBeenCalledWith('plugin:window|is_fullscreen', expect.anything()))

    const root = screen.getByTestId('dsh-navbar-root')
    expect(root.classList.contains('hidden')).toBe(false)
    expect(root.classList.contains('px-1.5')).toBe(true)
    expect(root.classList.contains('pl-24')).toBe(false)
    expect(screen.getByTestId('dsh-navbar-sidebar-toggle')).not.toBeNull()
  })
})
