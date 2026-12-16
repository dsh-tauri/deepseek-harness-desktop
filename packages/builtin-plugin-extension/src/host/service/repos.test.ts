import type { SkillSourceEntry } from './skills.types'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { repos } from './repos'

const fixture = vi.hoisted(() => ({
  root: '',
  fetch: vi.fn(),
  raw: vi.fn(),
  getSource: vi.fn(),
  saveSource: vi.fn(),
  detectSkillRoots: vi.fn(),
  tarSave: vi.fn(),
}))

vi.mock('dsh-tauri', () => ({
  defineService: <T>(value: T): T => value,
  get DSH_HOME() { return fixture.root },
}))
vi.mock('dsh-h3/utils', () => ({ getServerContext: () => ({}) }))
vi.mock('ofetch', () => ({
  $fetch: Object.assign(fixture.fetch, { raw: fixture.raw }),
}))
vi.mock('./skills', () => ({
  skills: { getSource: fixture.getSource, saveSource: fixture.saveSource },
}))
vi.mock('./repos.utils', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./repos.utils')>()
  return { ...actual, detectSkillRoots: fixture.detectSkillRoots }
})
vi.mock('./tar', () => ({ tar: { save: fixture.tarSave } }))
vi.mock('../config/constants', () => ({
  get SKILLS_DATA_DIR() { return fixture.root },
  SKILL_FILE_NAME: 'SKILL.md',
}))

beforeEach(() => {
  fixture.root = mkdtempSync(join(tmpdir(), 'dsh-repos-test-'))
  fixture.fetch.mockReset().mockResolvedValue({ description: '  Skills for agents\n and teams  ' })
  fixture.raw.mockReset().mockResolvedValue({ _data: new ArrayBuffer(0) })
  fixture.getSource.mockReset().mockResolvedValue(null)
  fixture.saveSource.mockReset().mockImplementation(async (entry: Omit<SkillSourceEntry, 'addedAt'>) => ({ ...entry, addedAt: 1 }))
  fixture.detectSkillRoots.mockReset().mockReturnValue({ roots: [join(fixture.root, 'skills')], single: false })
  fixture.tarSave.mockReset().mockReturnValue(0)
})

afterEach(() => {
  rmSync(fixture.root, { recursive: true, force: true })
})

describe('repository metadata', () => {
  it('stores normalized GitHub repository description with imported source', async () => {
    const saved = await repos.import('Owner/Repo')

    expect(fixture.raw).toHaveBeenCalledWith('https://codeload.github.com/Owner/Repo/tar.gz/HEAD', expect.objectContaining({ responseType: 'arrayBuffer' }))
    expect(fixture.fetch).toHaveBeenCalledWith(
      'https://api.github.com/repos/Owner/Repo',
      expect.objectContaining({ timeout: expect.any(Number), retry: 0 }),
    )
    expect(fixture.saveSource).toHaveBeenCalledWith(expect.objectContaining({
      kind: 'git',
      label: 'Owner/Repo',
      url: 'https://github.com/Owner/Repo',
      description: 'Skills for agents and teams',
    }))
    expect(saved).toMatchObject({ description: 'Skills for agents and teams' })
  })

  it('does not block the import when metadata lookup fails', async () => {
    fixture.fetch.mockRejectedValue(new Error('rate limited'))

    await expect(repos.import('owner/repo')).resolves.toMatchObject({ kind: 'git', label: 'owner/repo' })
    expect(fixture.saveSource).toHaveBeenCalledOnce()
    expect(fixture.saveSource.mock.calls[0][0]).not.toHaveProperty('description')
  })

  it.each([null, '', '   '])('omits an empty GitHub description (%j)', async (description) => {
    fixture.fetch.mockResolvedValue({ description })

    await repos.import('owner/repo')
    expect(fixture.saveSource.mock.calls[0][0]).not.toHaveProperty('description')
  })

  it('skips metadata lookup when the archive contains no skill', async () => {
    fixture.detectSkillRoots.mockReturnValue({ roots: [], single: false })

    await expect(repos.import('owner/repo')).rejects.toThrow('no SKILL.md found in that repository')
    expect(fixture.fetch).not.toHaveBeenCalled()
  })
})
