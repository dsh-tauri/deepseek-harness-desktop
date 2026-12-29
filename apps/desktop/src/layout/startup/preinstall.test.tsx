// @vitest-environment jsdom
import type { ReactNode } from 'react'
import type { PreinstallPlugin } from '@/store/modules/preinstall'
import { Cpu, Ghost } from '@gravity-ui/icons'
import { act, cleanup, render, screen } from '@testing-library/react'
import { createInstance } from 'i18next'
import { I18nextProvider } from 'react-i18next'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { readManifest } from '../../../../../scripts/bundle-metadata.mjs'
import { PreinstallSetup } from './preinstall'
import { PLUGIN_ICONS } from './preinstall.icons'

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
    description: { en: '', cn: '' },
    repo_url: '',
    recommended: true,
    fix: false,
    new: false,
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

let i18n: ReturnType<typeof createInstance>

function renderSetup() {
  return render(
    <I18nextProvider i18n={i18n}>
      <PreinstallSetup />
    </I18nextProvider>,
  )
}

beforeEach(async () => {
  i18n = createInstance()
  await i18n.init({
    lng: 'zh-CN',
    fallbackLng: 'en-US',
    resources: {
      'zh-CN': { translation: {} },
      'en-US': { translation: {} },
      'ko-KR': { translation: {} },
      'ar-SA': { translation: {} },
    },
    interpolation: { escapeValue: false },
    keySeparator: false,
    nsSeparator: false,
    react: { useSuspense: false },
    initAsync: false,
  })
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
  it.each(['ds-bot', 'ds-harness-remote', 'dsh-free-search'])('随包预设 %s 首次引导仍标推荐，但不预选', (id) => {
    const { preset } = readManifest().plugins as { preset: { id: string, recommended: boolean, checked: boolean }[] }
    preinstall.plugins = preset.filter(p => p.id === id).map(p => plugin({
      id: p.id,
      name: p.id,
      recommended: p.recommended,
      defaultUnchecked: !p.checked,
    }))
    renderSetup()
    expect(screen.getByRole('switch', { name: id }).getAttribute('aria-checked')).toBe('false')
    expect(chipOf('preinstall.recommend')?.getAttribute('data-color')).toBe('success')
    expect(screen.queryByText('preinstall.confirm')).toBeNull()
  })

  it('已安装的非默认推荐项保持勾选，不提示卸载', () => {
    preinstall.plugins = [plugin({ id: 'ds-bot', name: 'DS Bot', defaultUnchecked: true, installed: true })]
    renderSetup()
    expect(screen.getByRole('switch', { name: 'DS Bot' }).getAttribute('aria-checked')).toBe('true')
    expect(screen.queryByText('preinstall.to_uninstall')).toBeNull()
  })

  it('未安装的 dsh-neartoken 并排显示橙色「中转」与绿色「推荐」', () => {
    preinstall.plugins = [plugin({ id: 'dsh-neartoken', name: 'DSH NearToken' })]
    renderSetup()
    const transfer = chipOf('preinstall.transfer')
    const recommend = chipOf('preinstall.recommend')
    expect(transfer?.getAttribute('data-color'), '中转标记必须用橙色警示色').toBe('warning')
    expect(recommend?.getAttribute('data-color')).toBe('success')
    expect(transfer?.compareDocumentPosition(recommend as Element)).toBe(Node.DOCUMENT_POSITION_FOLLOWING)
  })

  it('其余推荐插件只显示绿色「推荐」', () => {
    preinstall.plugins = [plugin()]
    renderSetup()
    expect(chipOf('preinstall.recommend')?.getAttribute('data-color')).toBe('success')
    expect(screen.queryByText('preinstall.transfer')).toBeNull()
  })

  it('「中转」项默认勾选，与同屏其他推荐项一致', () => {
    preinstall.plugins = [
      plugin({ id: 'dsh-neartoken', name: 'DSH NearToken' }),
      plugin(),
    ]
    renderSetup()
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
    expect(ids.indexOf('@xmanrui/dsh-im') + 1, 'DSH IM 必须紧挨在 DSH Pet Lite 前面').toBe(ids.indexOf('dsh-pet-lite'))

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
    renderSetup()
    expect(screen.getByRole('switch', { name: market.name }).getAttribute('aria-checked')).toBe('false')
    expect(screen.queryByText('preinstall.recommend')).toBeNull()
  })

  it('dsh-free-search 位于预设数组尾部、标推荐且默认不勾选，Billion Context 已移除', () => {
    const { preset } = readManifest().plugins as {
      preset: {
        id: string
        spec: string
        name: string
        description: { en: string, cn: string }
        repo: string
        recommended: boolean
        checked: boolean
        version?: string
      }[]
    }
    const ids = preset.map(entry => entry.id)
    expect(ids.at(-1)).toBe('dsh-free-search')
    expect(ids.at(-2)).toBe('dsh-context')
    expect(ids).not.toContain('billion-context')

    const freeSearch = preset.at(-1)!
    expect(freeSearch).toMatchObject({
      id: 'dsh-free-search',
      spec: 'dsh-free-search',
      name: 'DSH Free Search',
      repo: 'https://github.com/DDDMUC/dsh-free-search',
      recommended: true,
      checked: false,
      version: 'latest',
    })
    expect(freeSearch.description).toEqual({
      en: 'Free web search for DeepSeek Harness with 39 built-in engines (21 keyless + 18 keyed), auto routing & fallback, image/scholar search, web settings UI, and standalone MCP server.',
      cn: '免 API Key 即可使用的联网搜索插件：内置 39 个引擎（21 个免 Key + 18 个 Key 扩展）、自动路由与失败回退、图片/学术检索、可视化设置页与独立 MCP 服务。',
    })
  })

  it('其余预设的推荐、默认勾选与平台限制保持不变', () => {
    const { preset } = readManifest().plugins as {
      preset: { id: string, recommended: boolean, checked: boolean, winOnly?: boolean }[]
    }
    expect(preset.filter(entry => entry.id !== 'dsh-free-search').map(({ id, recommended, checked, winOnly }) => ({
      id,
      recommended,
      checked,
      winOnly: winOnly ?? false,
    }))).toEqual([
      { id: 'dsh-neartoken', recommended: true, checked: true, winOnly: false },
      { id: 'dsh-better-sidebar', recommended: true, checked: true, winOnly: false },
      { id: 'dsh-office-kit', recommended: true, checked: false, winOnly: false },
      { id: 'ds-harness-remote', recommended: true, checked: false, winOnly: false },
      { id: 'dsh-rewind-plugin', recommended: true, checked: true, winOnly: false },
      { id: 'ds-bot', recommended: true, checked: false, winOnly: false },
      { id: 'dsh-third-kernel', recommended: false, checked: false, winOnly: false },
      { id: 'dsh-niub', recommended: true, checked: true, winOnly: true },
      { id: '@xmanrui/dsh-im', recommended: false, checked: false, winOnly: false },
      { id: 'dsh-pet-lite', recommended: false, checked: false, winOnly: false },
      { id: 'dshmarket', recommended: false, checked: false, winOnly: false },
      { id: '@changfenhuang/dsh-genui', recommended: false, checked: false, winOnly: false },
      { id: 'dsh-context', recommended: false, checked: false, winOnly: false },
    ])
  })

  it('预设描述均为 en/cn 对象，仅 ds-bot 与 dsh-niub 标记为新增', () => {
    const { preset } = readManifest().plugins as {
      preset: { id: string, description: { en?: unknown, cn?: unknown }, new?: boolean }[]
    }
    for (const entry of preset) {
      expect(Object.keys(entry.description).sort(), `${entry.id} 描述字段必须严格为 en/cn`).toEqual(['cn', 'en'])
      expect(typeof entry.description.en === 'string' && entry.description.en.trim() !== '', `${entry.id} 必须提供英文描述`).toBe(true)
      expect(typeof entry.description.cn === 'string' && entry.description.cn.trim() !== '', `${entry.id} 必须提供中文描述`).toBe(true)
    }
    expect(preset.filter(entry => entry.new).map(entry => entry.id).sort()).toEqual(['ds-bot', 'dsh-niub'])
  })

  it('为 DSH Office Kit 补全中文描述并保留英文描述', () => {
    const { preset } = readManifest().plugins as {
      preset: { id: string, description: { en: string, cn: string } }[]
    }
    const office = preset.find(entry => entry.id === 'dsh-office-kit')!
    expect(office.description.cn).toContain('Office')
    expect(office.description.en).toContain('Office documents')
  })

  it('预设描述按当前 i18n 语言选择，切换语言后无需重载即更新', async () => {
    preinstall.plugins = [plugin({
      id: 'ds-bot',
      name: 'DS Bot',
      description: { en: 'English description', cn: '中文描述' },
    })]
    renderSetup()
    expect(screen.getByText('中文描述')).toBeTruthy()
    expect(screen.queryByText('English description')).toBeNull()

    await act(async () => {
      await i18n.changeLanguage('en-US')
    })
    expect(screen.getByText('English description')).toBeTruthy()
    expect(screen.queryByText('中文描述')).toBeNull()
  })

  it.each([
    { language: 'zh-CN', description: { en: 'English fallback', cn: '' }, expected: 'English fallback' },
    { language: 'ko-KR', description: { en: 'English description', cn: '中文描述' }, expected: 'English description' },
    { language: 'ar-SA', description: { en: '', cn: '中文回退' }, expected: '中文回退' },
  ])('$language 界面在所选语言缺失时回退到可用描述', async ({ language, description, expected }) => {
    await i18n.changeLanguage(language)
    preinstall.plugins = [plugin({ id: 'fallback', name: 'Fallback', description })]
    renderSetup()
    expect(screen.getByText(expected)).toBeTruthy()
  })

  it('新增标记紧跟在现有状态 Chip 右侧', () => {
    preinstall.plugins = [plugin({
      id: 'ds-bot',
      name: 'DS Bot',
      recommended: true,
      fix: true,
      new: true,
    })]
    renderSetup()
    const recommend = chipOf('preinstall.recommend')!
    const fix = chipOf('preinstall.fix')!
    const fresh = chipOf('preinstall.new')!
    expect(recommend.compareDocumentPosition(fix)).toBe(Node.DOCUMENT_POSITION_FOLLOWING)
    expect(fix.compareDocumentPosition(fresh)).toBe(Node.DOCUMENT_POSITION_FOLLOWING)
    expect(fresh.getAttribute('data-color')).toBe('warning')
  })

  it('将 DSH Office Kit 与 DS Bot 交换位置，其余预设相对顺序不变', () => {
    const { preset } = readManifest().plugins as { preset: { id: string }[] }
    const ids = preset.map(entry => entry.id)
    expect(ids.indexOf('dsh-office-kit')).toBeLessThan(ids.indexOf('ds-harness-remote'))
    expect(ids.indexOf('ds-harness-remote')).toBeLessThan(ids.indexOf('dsh-rewind-plugin'))
    expect(ids.indexOf('dsh-rewind-plugin')).toBeLessThan(ids.indexOf('ds-bot'))
    expect(ids.indexOf('ds-bot')).toBeLessThan(ids.indexOf('dsh-third-kernel'))
  })

  it('未标记新增的预设不显示新 Chip', () => {
    preinstall.plugins = [plugin({ new: false })]
    renderSetup()
    expect(screen.queryByText('preinstall.new')).toBeNull()
  })

  it('预设图标使用 Ghost 与 Cpu，且映射不存在重复图标', () => {
    expect(PLUGIN_ICONS['dsh-pet-lite']).toBe(Ghost)
    expect(PLUGIN_ICONS['dsh-third-kernel']).toBe(Cpu)
    const icons = Object.values(PLUGIN_ICONS).filter(Boolean)
    expect(new Set(icons).size).toBe(icons.length)
  })
})
