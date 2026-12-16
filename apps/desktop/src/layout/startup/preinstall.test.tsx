// @vitest-environment jsdom
import type { ReactNode } from 'react'
import type { PreinstallPlugin } from '@/store/modules/preinstall'
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { readManifest } from '../../../../../scripts/bundle-metadata.mjs'
import { PreinstallSetup } from './preinstall'

const { preinstall, manager } = vi.hoisted(() => ({
  preinstall: {
    plugins: [] as PreinstallPlugin[],
    logs: [] as string[],
    loadError: '',
    isFirstTime: true,
    load: vi.fn(),
    skip: vi.fn(),
    finish: vi.fn(),
    pushLog: vi.fn(),
  },
  manager: {
    processes: [] as unknown[],
    pendingApprovals: [] as unknown[],
    install: vi.fn(),
    uninstall: vi.fn(),
  },
}))

vi.mock('@/store', () => ({ store: { preinstall } }))
vi.mock('valtio-define', () => ({ useStore: (value: unknown) => value }))
vi.mock('@reause/core', () => ({ useMount: () => {} }))
vi.mock('@/hooks/use-listen', () => ({ useListen: () => {} }))
vi.mock('@/hooks/use-plugins-manager', () => ({ useDshPluginsManager: () => manager }))
vi.mock('@/utils/clipboard', () => ({ writeClipboardText: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }))
vi.mock('@/components/ellipsis', () => ({ Ellipsis: ({ children }: { children: ReactNode }) => <span>{children}</span> }))
vi.mock('@/components/empty', () => ({ Empty: ({ children, className }: { children: ReactNode, className?: string }) => <div className={className}>{children}</div> }))
vi.mock('@/components/logs', () => ({ Logs: () => null }))
vi.mock('@heroui/react', () => ({
  Button: ({ children, 'aria-label': ariaLabel }: { 'children': ReactNode, 'aria-label'?: string }) => <button type="button" aria-label={ariaLabel}>{children}</button>,
  Card: ({ children }: { children: ReactNode }) => <div>{children}</div>,
  Checkbox: Object.assign(
    ({ children }: { children: ReactNode }) => <span>{children}</span>,
    { Content: ({ children }: { children: ReactNode }) => <>{children}</>, Control: ({ children }: { children: ReactNode }) => <>{children}</>, Indicator: () => null },
  ),
  Chip: ({ children, color }: { children: ReactNode, color?: string }) => <span data-color={color}>{children}</span>,
  ScrollShadow: ({ children, className, 'data-testid': testId }: { 'children': ReactNode, 'className'?: string, 'data-testid'?: string }) => <div className={className} data-testid={testId}>{children}</div>,
  Spinner: () => null,
  Switch: Object.assign(
    ({ children, isSelected, 'aria-label': ariaLabel }: { 'children'?: ReactNode, 'isSelected'?: boolean, 'aria-label'?: string }) => (
      <button type="button" role="switch" aria-label={ariaLabel} aria-checked={isSelected}>{children}</button>
    ),
    { Content: ({ children }: { children: ReactNode }) => <>{children}</>, Control: ({ children }: { children: ReactNode }) => <>{children}</>, Thumb: () => null },
  ),
  Typography: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}))

function plugin(overrides: Partial<PreinstallPlugin> = {}): PreinstallPlugin {
  return {
    id: 'dsh-better-sidebar',
    name: 'DSH Better Sidebar',
    description: '',
    repo_url: '',
    recommended: true,
    fix: false,
    defaultChecked: false,
    defaultUnchecked: false,
    installed: false,
    unsupported: false,
    ...overrides,
  }
}

function chipOf(name: string): Element | null {
  return screen.getByText(name).closest('[data-color]')
}

beforeEach(() => {
  preinstall.plugins = []
  preinstall.logs = []
  preinstall.loadError = ''
  preinstall.isFirstTime = true
  manager.processes = []
  manager.pendingApprovals = []
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('preinstall 推荐卡片', () => {
  it.each(['ds-bot', 'ds-harness-remote'])('随包预设 %s 首次引导仍标推荐，但不预选', (id) => {
    const { preset } = readManifest().plugins as { preset: { id: string, recommended: boolean, checked: boolean }[] }
    preinstall.plugins = preset.filter(p => p.id === id).map(p => plugin({
      id: p.id,
      name: p.id,
      recommended: p.recommended,
      defaultUnchecked: !p.checked,
    }))
    render(<PreinstallSetup />)
    expect(screen.getByRole('switch', { name: id }).getAttribute('aria-checked')).toBe('false')
    expect(chipOf('preinstall.recommend')?.getAttribute('data-color')).toBe('success')
    expect(screen.queryByText('preinstall.confirm')).toBeNull()
  })

  it('已安装的非默认推荐项保持勾选，不提示卸载', () => {
    preinstall.plugins = [plugin({ id: 'ds-bot', name: 'DS Bot', defaultUnchecked: true, installed: true })]
    render(<PreinstallSetup />)
    expect(screen.getByRole('switch', { name: 'DS Bot' }).getAttribute('aria-checked')).toBe('true')
    expect(screen.queryByText('preinstall.to_uninstall')).toBeNull()
  })

  it('未安装的 dsh-neartoken 并排显示橙色「中转」与绿色「推荐」', () => {
    preinstall.plugins = [plugin({ id: 'dsh-neartoken', name: 'DSH NearToken' })]
    render(<PreinstallSetup />)
    const transfer = chipOf('preinstall.transfer')
    const recommend = chipOf('preinstall.recommend')
    expect(transfer?.getAttribute('data-color'), '中转标记必须用橙色警示色').toBe('warning')
    expect(recommend?.getAttribute('data-color')).toBe('success')
    expect(transfer?.compareDocumentPosition(recommend as Element)).toBe(Node.DOCUMENT_POSITION_FOLLOWING)
  })

  it('其余推荐插件只显示绿色「推荐」', () => {
    preinstall.plugins = [plugin()]
    render(<PreinstallSetup />)
    expect(chipOf('preinstall.recommend')?.getAttribute('data-color')).toBe('success')
    expect(screen.queryByText('preinstall.transfer')).toBeNull()
  })

  it('「中转」项默认勾选，与同屏其他推荐项一致', () => {
    preinstall.plugins = [
      plugin({ id: 'dsh-neartoken', name: 'DSH NearToken' }),
      plugin(),
    ]
    render(<PreinstallSetup />)
    expect(screen.getByRole('switch', { name: 'DSH NearToken' }).getAttribute('aria-checked')).toBe('true')
    expect(screen.getByRole('switch', { name: 'DSH Better Sidebar' }).getAttribute('aria-checked')).toBe('true')
  })

  it('保留 DSH Market 预设但不推荐、不默认勾选，并与 DSH Third Kernel 交换顺序', () => {
    const { preset } = readManifest().plugins as {
      preset: { id: string, name: string, recommended: boolean, checked: boolean }[]
    }
    const ids = preset.map(p => p.id)
    expect(ids.indexOf('dsh-third-kernel')).toBeLessThan(ids.indexOf('dsh-niub'))
    expect(ids.indexOf('dsh-third-kernel')).toBeLessThan(ids.indexOf('dshmarket'))
    expect(ids.indexOf('dshmarket')).toBeGreaterThan(ids.indexOf('@xmanrui/dsh-im'))
    expect(ids.indexOf('dshmarket')).toBeLessThan(ids.indexOf('@changfenhuang/dsh-genui'))

    const market = preset.find(p => p.id === 'dshmarket')!
    expect(market.recommended).toBe(false)
    expect(market.checked).toBe(false)
    preinstall.plugins = [plugin({
      id: market.id,
      name: market.name,
      recommended: market.recommended,
      defaultChecked: market.checked && !market.recommended,
      defaultUnchecked: !market.checked,
    })]
    render(<PreinstallSetup />)
    expect(screen.getByRole('switch', { name: market.name }).getAttribute('aria-checked')).toBe('false')
    expect(screen.queryByText('preinstall.recommend')).toBeNull()
  })
})
