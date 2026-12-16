// @vitest-environment jsdom
import type { LocaleKey } from '../locales/index.types'
import type { RootRowView, SkillRowView } from '../types'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { zh } from '../locales'

const mocks = vi.hoisted(() => ({
  getSkills: vi.fn(),
  postSkillsRefresh: vi.fn(),
  getSkill: vi.fn(),
  postSkill: vi.fn(),
  deleteSkill: vi.fn(),
  postSkillPolicy: vi.fn(),
  postOpenDir: vi.fn(),
  getRoots: vi.fn(),
  postRoots: vi.fn(),
  deleteRoots: vi.fn(),
  clipboard: vi.fn(),
}))

vi.mock('@deepseek-ai/dsh-client-ui-primitives', () => ({
  Button: ({ children, onClick, disabled, ...rest }: Record<string, unknown>) =>
    createElement('button', { type: 'button', onClick, disabled, ...rest }, children as never),
  Input: (props: Record<string, unknown>) => createElement('input', props),
  Pill: ({ children, active, onClick, ...rest }: Record<string, unknown>) =>
    createElement('button', { 'type': 'button', 'aria-pressed': active === true, onClick, ...rest }, children as never),
  Switch: ({ checked, onChange, label, disabled }: { checked?: boolean, onChange?: (next: boolean) => void, label?: string, disabled?: boolean }) =>
    createElement('input', {
      'type': 'checkbox',
      'role': 'switch',
      'aria-label': label,
      'checked': checked === true,
      disabled,
      'onChange': (event: { target: { checked: boolean } }) => onChange?.(event.target.checked),
    }),
  Tag: ({ children, ...rest }: Record<string, unknown>) => createElement('span', rest, children as never),
  Toast: ({ text }: { text?: string }) => createElement('div', { role: 'alert' }, text),
  Modal: ({ open, title, description, children, footer }: { open?: boolean, title?: string, description?: string, children?: unknown, footer?: unknown }) =>
    open
      ? createElement(
          'div',
          { 'role': 'dialog', 'aria-label': title },
          title ? createElement('h3', null, title) : null,
          description ? createElement('p', null, description) : null,
          children as never,
          footer ? createElement('div', null, footer as never) : null,
        )
      : null,
}))

vi.mock('../apis', () => ({
  getSkills: mocks.getSkills,
  postSkillsRefresh: mocks.postSkillsRefresh,
  getSkill: mocks.getSkill,
  postSkill: mocks.postSkill,
  deleteSkill: mocks.deleteSkill,
  postSkillPolicy: mocks.postSkillPolicy,
  postOpenDir: mocks.postOpenDir,
  getRoots: mocks.getRoots,
  postRoots: mocks.postRoots,
  deleteRoots: mocks.deleteRoots,
}))

vi.mock('../components/markdown', () => ({
  MarkdownPreview: ({ text }: { text: string }) => createElement('div', null, text),
}))

const { SkillsTab } = await import('./skills-tab')

function t(key: LocaleKey, params?: Record<string, unknown>): string {
  const template = zh[key]
  if (params === undefined)
    return template
  return template.replace(/\{(\w+)\}/g, (match, name: string) => name in params ? String(params[name]) : match)
}

function makeSkill(overrides: Partial<SkillRowView> & { name: string, source: string }): SkillRowView {
  return {
    description: `${overrides.name} description`,
    invocation: { modelInvocable: true, userInvocable: true },
    provider: 'fs',
    editable: overrides.source === 'user-dsh',
    removable: overrides.source === 'user-dsh',
    dir: `/skills/${overrides.name}`,
    policyEditable: true,
    ...overrides,
  }
}

function makeRoot(overrides: Partial<RootRowView> & { id: string, label: string }): RootRowView {
  return {
    kind: 'git',
    url: `https://github.com/${overrides.label}`,
    roots: [`/repos/${overrides.id}`],
    addedAt: 1,
    live: true,
    ...overrides,
  }
}

const sampleSkills: SkillRowView[] = [
  makeSkill({ name: 'user-alpha', source: 'user-dsh', removable: true, editable: true }),
  makeSkill({ name: 'user-beta', source: 'user-dsh', removable: true, editable: true }),
  makeSkill({
    name: 'repo-skill',
    source: 'custom',
    removable: false,
    editable: true,
    repository: { id: 'repo-1', label: 'org/repo-one', kind: 'git', githubUrl: 'https://github.com/org/repo-one' },
  }),
  makeSkill({ name: 'builtin-skill', source: 'bundled', removable: false, editable: false }),
]

const sampleRoots: RootRowView[] = [
  makeRoot({ id: 'repo-1', label: 'org/repo-one', url: 'https://github.com/org/repo-one', description: 'Reusable skills for secure reviews' }),
  makeRoot({ id: 'repo-2', label: 'org/empty-repo', url: 'https://github.com/org/empty-repo', live: false }),
]

beforeEach(() => {
  vi.resetAllMocks()
  mocks.getSkills.mockResolvedValue({ skills: sampleSkills })
  mocks.postSkillsRefresh.mockResolvedValue({ skills: sampleSkills })
  mocks.getRoots.mockResolvedValue({ roots: sampleRoots })
  mocks.deleteSkill.mockResolvedValue({ ok: true })
  mocks.deleteRoots.mockResolvedValue({ ok: true })
  mocks.postOpenDir.mockResolvedValue({ ok: true })
  mocks.clipboard.mockResolvedValue(undefined)
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: mocks.clipboard } })
})

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
})

describe('skillsTab', () => {
  it('renders legacy skill cards with description clamp, bundled-only source tags and no default delete controls', async () => {
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => {
      expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement)
    })

    const list = screen.getByRole('list')
    expect(list.className).toContain('grid-cols-[repeat(2,minmax(0,1fr))]')
    expect(list.className).toContain('max-[680px]:grid-cols-[minmax(0,1fr)]')
    expect(list.className).toContain('gap-[10px]')

    const builtinCard = screen.getByText('builtin-skill').closest('li') as HTMLElement
    expect(within(builtinCard).queryByRole('button', { name: zh.delete })).toBeNull()
    expect(screen.queryAllByRole('button', { name: zh.delete })).toHaveLength(0)
    expect(mocks.deleteSkill).not.toHaveBeenCalled()

    const alphaCard = screen.getByText('user-alpha').closest('li') as HTMLElement
    const alphaDescription = within(alphaCard).getByText('user-alpha description')
    expect(alphaDescription.className).toContain('line-clamp-2')
    expect(alphaDescription.className).toContain('min-h-[36px]')
    expect(alphaDescription.className).toContain('text-[13px]')
    expect(alphaDescription.className).toContain('leading-[18px]')
    expect(within(alphaCard).queryByText(zh.sourceUserDsh)).toBeNull()
  })

  it('removes a single removable skill only through selection mode', async () => {
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))
    await waitFor(() => expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement))
    expect(screen.getByText('user-alpha').closest('li')!.querySelector('.pointer-events-none')).toBeNull()

    const afterDelete = sampleSkills.filter(skill => skill.name !== 'user-alpha')
    mocks.postSkillsRefresh.mockResolvedValueOnce({ skills: afterDelete })
    mocks.getSkills.mockResolvedValue({ skills: afterDelete })

    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    const alphaCard = screen.getByText('user-alpha').closest('li') as HTMLElement
    fireEvent.click(alphaCard)
    expect(screen.getByTestId('dsh-skill-selected-check-user-alpha')).toBeTruthy()
    expect(screen.queryByTestId('dsh-skill-selected-check-user-beta')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: zh.delete }))

    const dialog = screen.getByRole('dialog', { name: zh.confirmDelete })
    expect(within(dialog).getByText('user-alpha')).toBeInstanceOf(HTMLElement)
    fireEvent.click(within(dialog).getByRole('button', { name: zh.delete }))

    await waitFor(() => {
      expect(mocks.deleteSkill).toHaveBeenCalledExactlyOnceWith({ name: 'user-alpha' })
    })
    await waitFor(() => {
      expect(screen.queryByText('user-alpha')).toBeNull()
    })
  })

  it('supports whole-card selection with gray background and no border or checkbox, preserving batch actions', async () => {
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => {
      expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement)
    })

    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    expect(screen.getByText(t('selectedCount', { count: 0 }))).toBeInstanceOf(HTMLElement)
    expect(screen.queryByRole('checkbox', { name: 'user-alpha' })).toBeNull()
    const initialBatchDelete = screen.getAllByRole('button', { name: zh.delete }).find(button => button.textContent === zh.delete) as HTMLButtonElement
    expect(initialBatchDelete.disabled).toBe(true)
    expect(initialBatchDelete.className).toContain('text-error')
    const alphaCard = screen.getByText('user-alpha').closest('li') as HTMLElement
    const betaCard = screen.getByText('user-beta').closest('li') as HTMLElement
    const builtinCard = screen.getByText('builtin-skill').closest('li') as HTMLElement
    expect(within(alphaCard).queryByRole('button', { name: zh.delete })).toBeNull()
    expect(alphaCard.className).not.toContain('border-business')
    expect(alphaCard.className).toContain('cursor-pointer')
    expect(alphaCard.className).not.toContain('bg-hover')

    fireEvent.click(alphaCard)
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)
    expect(alphaCard.className).not.toContain('bg-hover')
    expect(alphaCard.className).not.toContain('border-transparent')
    expect(alphaCard.className).not.toContain('border-business')
    expect(screen.getByTestId('dsh-skill-selected-check-user-alpha')).toBeTruthy()
    expect(screen.queryByTestId('dsh-skill-selected-check-user-beta')).toBeNull()

    fireEvent.click(within(betaCard).getByRole('button', { name: zh.openFolder }))
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)
    expect(betaCard.className).not.toContain('bg-hover')

    expect(builtinCard.className).not.toContain('cursor-pointer')
    fireEvent.click(builtinCard)
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)

    fireEvent.click(screen.getByRole('button', { name: zh.selectAll }))
    expect(screen.getByText(t('selectedCount', { count: 2 }))).toBeInstanceOf(HTMLElement)
    expect(screen.getByRole('button', { name: zh.deselectAll })).toBeInstanceOf(HTMLButtonElement)
    expect(alphaCard.className).not.toContain('bg-hover')
    expect(betaCard.className).not.toContain('bg-hover')
    expect(builtinCard.className).not.toContain('bg-hover')
    expect(screen.getByTestId('dsh-skill-selected-check-user-alpha')).toBeTruthy()
    expect(screen.getByTestId('dsh-skill-selected-check-user-beta')).toBeTruthy()
    expect(screen.queryByTestId('dsh-skill-selected-check-builtin-skill')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: zh.deselectAll }))
    expect(screen.getByText(t('selectedCount', { count: 0 }))).toBeInstanceOf(HTMLElement)
    expect(screen.queryByTestId('dsh-skill-selected-check-user-alpha')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: zh.selectAll }))
    fireEvent.click(screen.getByRole('button', { name: zh.cancel }))
    expect(screen.getByRole('button', { name: zh.select })).toBeInstanceOf(HTMLButtonElement)
    expect(screen.queryByRole('checkbox', { name: 'user-alpha' })).toBeNull()
    expect(screen.queryByTestId('dsh-skill-selected-check-user-alpha')).toBeNull()

    const remaining = sampleSkills.filter(skill => !skill.removable)
    mocks.postSkillsRefresh.mockResolvedValueOnce({ skills: remaining })
    mocks.getSkills.mockResolvedValue({ skills: remaining })

    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    fireEvent.click(screen.getByRole('button', { name: zh.selectAll }))

    const batchDeleteButton = screen.getAllByRole('button', { name: zh.delete }).find(button => button.textContent === zh.delete) as HTMLButtonElement
    fireEvent.click(batchDeleteButton)

    const dialog = screen.getByRole('dialog', { name: zh.confirmDeleteSkills })
    expect(within(dialog).getByText(t('deleteSkillsSummary', { count: 2 }))).toBeInstanceOf(HTMLElement)
    fireEvent.click(within(dialog).getByRole('button', { name: zh.delete }))

    await waitFor(() => {
      expect(mocks.deleteSkill).toHaveBeenCalledTimes(2)
    })
    expect(mocks.deleteSkill.mock.calls).toEqual([[{ name: 'user-alpha' }], [{ name: 'user-beta' }]])
    await waitFor(() => {
      expect(screen.getByRole('button', { name: zh.select })).toBeInstanceOf(HTMLButtonElement)
    })
    expect(screen.queryByText('user-alpha')).toBeNull()
    expect(screen.queryByText('user-beta')).toBeNull()
  })

  it('places repositories tab after bundled, lists all roots from getRoots in a two-column grid, and supports batch deletion via deleteRoots', async () => {
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => {
      expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement)
    })

    const sourceGroup = screen.getByRole('group', { name: zh.source })
    const pills = within(sourceGroup).getAllByRole('button').map(button => button.textContent)
    expect(pills).toEqual([zh.filterAll, zh.sourceUserDsh, zh.sourceCustom, zh.sourceBundled, zh.filterRepositories])

    fireEvent.click(within(sourceGroup).getByRole('button', { name: zh.filterRepositories }))

    expect(screen.getByText('org/repo-one')).toBeInstanceOf(HTMLElement)
    expect(screen.getByText('org/empty-repo')).toBeInstanceOf(HTMLElement)
    expect(screen.getByRole('status').textContent).toBe('2/2')
    expect(screen.queryAllByRole('button', { name: zh.delete })).toHaveLength(0)

    const repoList = screen.getByRole('list')
    expect(repoList.className).toContain('grid-cols-[repeat(2,minmax(0,1fr))]')
    expect(repoList.className).toContain('max-[680px]:grid-cols-[minmax(0,1fr)]')
    expect(repoList.className).toContain('gap-[10px]')

    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    const repoCard = screen.getByText('org/repo-one').closest('li') as HTMLElement
    expect(screen.queryByRole('checkbox', { name: 'org/repo-one' })).toBeNull()
    expect(within(repoCard).queryByRole('button', { name: zh.delete })).toBeNull()
    expect(repoCard.className).not.toContain('border-business')
    expect(repoCard.className).not.toContain('bg-hover')
    expect(repoCard.className).toContain('cursor-pointer')
    fireEvent.click(repoCard)
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)
    expect(repoCard.className).not.toContain('bg-hover')
    expect(repoCard.className).not.toContain('border-transparent')
    expect(screen.getByTestId('dsh-repo-selected-check-repo-1')).toBeTruthy()
    expect(screen.queryByTestId('dsh-repo-selected-check-repo-2')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: zh.selectAll }))
    expect(screen.getByText(t('selectedCount', { count: 2 }))).toBeInstanceOf(HTMLElement)
    expect(screen.getByTestId('dsh-repo-selected-check-repo-1')).toBeTruthy()
    expect(screen.getByTestId('dsh-repo-selected-check-repo-2')).toBeTruthy()

    mocks.getRoots.mockResolvedValueOnce({ roots: [] })
    mocks.postSkillsRefresh.mockResolvedValueOnce({ skills: sampleSkills.filter(skill => skill.repository === undefined) })

    const batchDeleteButton = screen.getAllByRole('button', { name: zh.delete }).find(button => button.textContent === zh.delete) as HTMLButtonElement
    fireEvent.click(batchDeleteButton)

    const dialog = screen.getByRole('dialog', { name: zh.confirmDeleteRepositories })
    expect(within(dialog).getByText(t('deleteRepositoriesSummary', { count: 2 }))).toBeInstanceOf(HTMLElement)
    fireEvent.click(within(dialog).getByRole('button', { name: zh.delete }))

    await waitFor(() => {
      expect(mocks.deleteRoots).toHaveBeenCalledTimes(2)
    })
    expect(mocks.deleteRoots.mock.calls).toEqual([[{ id: 'repo-1' }], [{ id: 'repo-2' }]])
    await waitFor(() => {
      expect(screen.getByText(zh.emptyRepositories)).toBeInstanceOf(HTMLElement)
    })
  })

  it('shows repository description in place of URL, falls back when empty, and searches descriptions', async () => {
    const localRoot: RootRowView = {
      id: 'repo-local',
      kind: 'local',
      label: 'local-skills',
      path: '/local/skills',
      roots: ['/local/skills'],
      addedAt: 1,
      live: true,
    }
    mocks.getRoots.mockResolvedValue({
      roots: [
        makeRoot({ id: 'repo-desc', label: 'org/desc-repo', description: 'Reusable skills for secure reviews' }),
        makeRoot({ id: 'repo-empty', label: 'org/empty-desc', description: '   ' }),
        localRoot,
      ],
    })
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement))
    fireEvent.click(within(screen.getByRole('group', { name: zh.source })).getByRole('button', { name: zh.filterRepositories }))

    const description = await screen.findByText('Reusable skills for secure reviews')
    expect(description.className).toContain('line-clamp-2')
    expect(description.className).toContain('min-h-[36px]')
    expect(description.className).toContain('text-[13px]')
    expect(description.className).toContain('leading-[18px]')
    expect(within(description.closest('li') as HTMLElement).queryByText('https://github.com/org/desc-repo')).toBeNull()
    expect(screen.queryByText('https://github.com/org/desc-repo')).toBeNull()
    expect(screen.getByText('https://github.com/org/empty-desc')).toBeInstanceOf(HTMLElement)
    const localPath = await screen.findByTestId('dsh-repo-path-repo-local')
    expect(localPath.tagName).toBe('BUTTON')
    expect(localPath.textContent).toBe('/local/skills')
    expect(localPath.getAttribute('title')).toBe('/local/skills')
    expect(localPath.className).toContain('font-mono')
    expect(localPath.className).toContain('text-[13px]')
    expect(localPath.className).toContain('leading-[18px]')
    fireEvent.click(localPath)
    await waitFor(() => expect(mocks.clipboard).toHaveBeenCalledWith('/local/skills'))

    fireEvent.change(screen.getByRole('searchbox', { name: zh.searchRepositories }), { target: { value: 'secure reviews' } })
    expect(screen.getByText('org/desc-repo')).toBeInstanceOf(HTMLElement)
    expect(screen.queryByText('org/empty-desc')).toBeNull()
    expect(screen.queryByText('local-skills')).toBeNull()
  })

  it('keeps failed repository selected and surfaces an error toast when deleteRoots returns an error', async () => {
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => {
      expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement)
    })

    fireEvent.click(screen.getByRole('button', { name: zh.filterRepositories }))
    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    const repoCard = screen.getByText('org/repo-one').closest('li') as HTMLElement
    fireEvent.click(repoCard)

    mocks.deleteRoots.mockResolvedValueOnce({ error: 'permission denied' })

    const batchDeleteButton = screen.getAllByRole('button', { name: zh.delete }).find(button => button.textContent === zh.delete) as HTMLButtonElement
    fireEvent.click(batchDeleteButton)
    const dialog = screen.getByRole('dialog', { name: zh.confirmDeleteRepository })
    fireEvent.click(within(dialog).getByRole('button', { name: zh.delete }))

    await waitFor(() => {
      expect(screen.getByRole('alert').textContent).toContain('permission denied')
    })
    expect(screen.getByTestId('dsh-repo-selected-check-repo-1')).toBeTruthy()
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)
  })

  it('selects and batch-deletes a removable custom skill while keeping non-removable items unselectable', async () => {
    const customSkill = makeSkill({
      name: 'custom-toolkit',
      source: 'custom',
      removable: true,
      editable: true,
      repository: { id: 'repo-1', label: 'org/repo-one', kind: 'git', githubUrl: 'https://github.com/org/repo-one' },
    })
    const bundled = sampleSkills.find(skill => skill.name === 'builtin-skill')!
    mocks.getSkills.mockResolvedValue({ skills: [customSkill, bundled] })
    mocks.postSkillsRefresh.mockResolvedValue({ skills: [bundled] })
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => expect(screen.getByText('custom-toolkit')).toBeInstanceOf(HTMLElement))
    expect(screen.queryAllByRole('button', { name: zh.delete })).toHaveLength(0)
    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    const customCard = screen.getByText('custom-toolkit').closest('li') as HTMLElement
    const builtinCard = screen.getByText('builtin-skill').closest('li') as HTMLElement
    expect(customCard.className).toContain('cursor-pointer')
    expect(builtinCard.className).not.toContain('cursor-pointer')

    fireEvent.click(customCard)
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)
    expect(screen.getByTestId('dsh-skill-selected-check-custom-toolkit')).toBeTruthy()
    fireEvent.click(within(customCard).getByRole('button', { name: zh.openFolder }))
    expect(screen.getByText(t('selectedCount', { count: 1 }))).toBeInstanceOf(HTMLElement)

    fireEvent.click(screen.getByRole('button', { name: zh.delete }))
    const dialog = screen.getByRole('dialog', { name: zh.confirmDelete })
    expect(within(dialog).getByText('custom-toolkit')).toBeInstanceOf(HTMLElement)
    fireEvent.click(within(dialog).getByRole('button', { name: zh.delete }))
    await waitFor(() => expect(mocks.deleteSkill).toHaveBeenCalledExactlyOnceWith({ name: 'custom-toolkit' }))
    await waitFor(() => expect(screen.queryByText('custom-toolkit')).toBeNull())
  })

  it('exits selection mode when switching between skills and repositories and supports single repository deletion', async () => {
    render(createElement(SkillsTab, { t, createSkill: async () => {} }))

    await waitFor(() => {
      expect(screen.getByText('user-alpha')).toBeInstanceOf(HTMLElement)
    })

    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    fireEvent.click(screen.getByRole('button', { name: zh.selectAll }))
    expect(screen.getByText(t('selectedCount', { count: 2 }))).toBeInstanceOf(HTMLElement)

    fireEvent.click(screen.getByRole('button', { name: zh.filterRepositories }))
    expect(screen.getByRole('button', { name: zh.select })).toBeInstanceOf(HTMLButtonElement)
    expect(screen.queryByRole('checkbox', { name: 'org/repo-one' })).toBeNull()

    mocks.getRoots.mockResolvedValueOnce({ roots: [sampleRoots[1]] })
    mocks.postSkillsRefresh.mockResolvedValueOnce({ skills: sampleSkills.filter(skill => skill.repository?.id !== 'repo-1') })

    const repoCard = screen.getByText('org/repo-one').closest('li') as HTMLElement
    expect(within(repoCard).queryByRole('button', { name: zh.delete })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: zh.select }))
    fireEvent.click(repoCard)
    expect(screen.getByTestId('dsh-repo-selected-check-repo-1')).toBeTruthy()
    const deleteLink = screen.getByRole('button', { name: zh.delete }) as HTMLButtonElement
    expect(deleteLink.className).toContain('text-error')
    fireEvent.click(deleteLink)
    const dialog = screen.getByRole('dialog', { name: zh.confirmDeleteRepository })
    expect(within(dialog).getByText('org/repo-one')).toBeInstanceOf(HTMLElement)
    fireEvent.click(within(dialog).getByRole('button', { name: zh.delete }))

    await waitFor(() => {
      expect(mocks.deleteRoots).toHaveBeenCalledExactlyOnceWith({ id: 'repo-1' })
    })
    await waitFor(() => {
      expect(screen.queryByText('org/repo-one')).toBeNull()
    })
    expect(screen.getByText('org/empty-repo')).toBeInstanceOf(HTMLElement)
  })
})
