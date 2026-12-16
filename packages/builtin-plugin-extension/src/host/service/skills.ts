import type { PanelExtensionHost } from '../types'
import type {
  HostSkill,
  HostSkillDefinition,
  PluginState,
  SkillInput,
  SkillRepositoryMetadata,
  SkillRow,
  SkillSourceEntry,
} from './skills.types'
import { lstatSync, mkdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { getServerContext } from 'dsh-h3/utils'
import { defineService } from 'dsh-tauri'
import { orderBy } from 'lodash-es'
import { basename, dirname, isAbsolute, relative, resolve, sep } from 'pathe'
import { SKILL_FILE_NAME, SKILL_NAME_RE, SKILLS_DATA_DIR } from '../config/constants'
import { server } from '../server'
import { storage } from '../storage'
import { skillDir, skillFilePath } from '../utils/paths.utils'
import { rmtree } from './rmtree'
import { isOwnedMaterialDir, isSkillSourceEntry, rewriteSkillContent, rewriteSkillPolicy, serializeSkill } from './skills.utils'

const STATE_FILE_NAME = 'state.json'

export const skills = defineService({
  async get(name: string): Promise<HostSkillDefinition | null> {
    return (await getServerContext<PanelExtensionHost>(server).skills.get(name)) ?? null
  },

  save(input: SkillInput, existing?: SkillRow): string {
    if (existing !== undefined) {
      const file = existing.name === input.name && existing.editable ? instructionFile(existing) : undefined
      if (file === undefined)
        throw new Error('skill has no writable instruction file')
      writeFileSync(file, rewriteSkillContent(readFileSync(file, 'utf8'), input), 'utf8')
      return file
    }
    const target = skillFilePath(input.name)
    mkdirSync(skillDir(input.name), { recursive: true })
    writeFileSync(target, serializeSkill(input), 'utf8')
    return target
  },

  async remove(name: string): Promise<boolean> {
    if (!SKILL_NAME_RE.test(name))
      return false
    const [skillList, entries] = await Promise.all([
      getServerContext<PanelExtensionHost>(server).skills.list(),
      readSources(),
    ])
    const skill = skillList.find(skill => skill.name === name)
    const target = skill === undefined ? undefined : removalTarget(skill, entries)
    if (target === undefined)
      return false
    rmSync(target.path, { recursive: target.recursive, force: true })
    return true
  },

  async getCatalog(): Promise<SkillRow[]> {
    const hostSkills = await getServerContext<PanelExtensionHost>(server).skills.list()
    const sources = await readSources()
    const rows = await Promise.all(hostSkills.map(skill => toSkillRow(skill, sources)))
    return orderBy(rows, [row => row.repository === undefined], ['asc'])
  },

  async listSources(): Promise<SkillSourceEntry[]> {
    return readSources()
  },

  async getSource(url: string): Promise<SkillSourceEntry | null> {
    return (await readSources()).find(entry => entry.url === url) ?? null
  },

  async saveSource(entry: Omit<SkillSourceEntry, 'addedAt'>): Promise<SkillSourceEntry> {
    const sources = await readSources()
    const stored: SkillSourceEntry = { ...entry, addedAt: Date.now() }
    sources.push(stored)
    await writeSources(sources)
    return stored
  },

  async removeSource(id: string): Promise<SkillSourceEntry | null> {
    const sources = await readSources()
    const at = sources.findIndex(entry => entry.id === id)
    if (at === -1)
      return null
    const removed = sources[at]
    if (removed.materialDir !== undefined) {
      if (!isOwnedMaterialDir(removed.id, removed.materialDir))
        throw new Error(`unsafe skill material directory: ${removed.materialDir}`)
      rmtree.remove(removed.materialDir)
    }
    sources.splice(at, 1)
    await writeSources(sources)
    return removed
  },

  setPolicy(file: string, enabled: boolean): void {
    writeFileSync(file, rewriteSkillPolicy(readFileSync(file, 'utf8'), enabled), 'utf8')
  },
})

async function readSources(): Promise<SkillSourceEntry[]> {
  const parsed = await storage.getItem<Partial<PluginState>>(STATE_FILE_NAME)
  if (!Array.isArray(parsed?.skillRoots))
    return []
  return parsed.skillRoots.filter(isSkillSourceEntry)
}

async function writeSources(sources: SkillSourceEntry[]): Promise<void> {
  await storage.setItem(STATE_FILE_NAME, `${JSON.stringify({ skillRoots: sources }, null, 2)}\n`)
}

async function customSkillWritable(dir: string): Promise<boolean> {
  if (pathWithin(dir, SKILLS_DATA_DIR))
    return true
  return (await readSources()).some(entry =>
    entry.roots.some(root => pathWithin(dir, root)))
}

async function skillWritable(skill: HostSkill, dir: string | undefined): Promise<boolean> {
  if (dir === undefined)
    return false
  if (skill.source === 'user-dsh') {
    try {
      return pathWithin(realpathSync(dir), realpathSync(SKILLS_DATA_DIR))
    }
    catch {
      return false
    }
  }
  return skill.source === 'custom' && await customSkillWritable(dir)
}

function pathWithin(path: string, parent: string): boolean {
  const child = resolve(path)
  const root = resolve(parent)
  const nested = relative(root, child)
  return nested === '' || (!nested.startsWith(`..${sep}`) && nested !== '..' && !isAbsolute(nested))
}

function repositoryForSkill(
  skill: HostSkill,
  entries: SkillSourceEntry[],
): SkillRepositoryMetadata | undefined {
  const dir = skill.resourceBase?.kind === 'directory' ? skill.resourceBase.path : undefined
  if (dir === undefined)
    return undefined
  const entry = entries.find(candidate => candidate.roots.some(root => pathWithin(dir, root)))
  if (entry === undefined)
    return undefined
  return {
    id: entry.id,
    label: entry.label,
    kind: entry.kind,
    ...(entry.kind === 'git' && entry.url !== undefined ? { githubUrl: entry.url } : {}),
  }
}

async function toSkillRow(skill: HostSkill, entries: SkillSourceEntry[]): Promise<SkillRow> {
  const dir = skill.resourceBase?.kind === 'directory' ? skill.resourceBase.path : undefined
  const repository = repositoryForSkill(skill, entries)
  return {
    ...skill,
    editable: instructionFile(skill) !== undefined && await skillWritable(skill, dir),
    removable: removalTarget(skill, entries) !== undefined,
    ...(dir !== undefined ? { dir } : {}),
    policyEditable: dir !== undefined,
    ...(repository !== undefined ? { repository } : {}),
  }
}

function instructionFile(skill: HostSkill): string | undefined {
  const dir = skill.resourceBase?.kind === 'directory' ? skill.resourceBase.path : undefined
  if (typeof skill.path !== 'string' || !isAbsolute(skill.path) || typeof dir !== 'string' || !isAbsolute(dir))
    return undefined
  try {
    const file = resolve(realpathSync(skill.path))
    return dirname(file) === resolve(realpathSync(dir)) && basename(file).endsWith('.md') && statSync(file).isFile() ? file : undefined
  }
  catch {
    return undefined
  }
}

function canonicalDirectory(path: string): string | undefined {
  const candidates = path.includes('\\') ? [path, path.replaceAll('\\', '/')] : [path]
  for (const candidate of candidates) {
    try {
      const real = resolve(realpathSync(candidate))
      if (statSync(real).isDirectory())
        return real
    }
    catch {}
  }
  return undefined
}

function removalTarget(skill: HostSkill, entries: SkillSourceEntry[]): { path: string, recursive: boolean } | undefined {
  if (skill.source !== 'user-dsh' && skill.source !== 'custom')
    return undefined
  const file = instructionFile(skill)
  if (file === undefined)
    return undefined
  try {
    if (typeof skill.path !== 'string' || lstatSync(skill.path).isSymbolicLink())
      return undefined
    const dir = dirname(file)
    if (skill.source === 'user-dsh') {
      const root = canonicalDirectory(SKILLS_DATA_DIR)
      if (root === undefined || !pathWithin(dir, root))
        return undefined
      if (dir === root)
        return { path: file, recursive: false }
      if (basename(file) !== SKILL_FILE_NAME || dirname(dir) !== root || ['.system', 'repos'].includes(basename(dir)))
        return undefined
      if (skill.resourceBase?.kind !== 'directory' || lstatSync(skill.resourceBase.path).isSymbolicLink())
        return undefined
      return { path: dir, recursive: true }
    }
    const resourceDir = skill.resourceBase?.kind === 'directory' ? skill.resourceBase.path : undefined
    if (resourceDir === undefined || lstatSync(resourceDir).isSymbolicLink())
      return undefined
    const realDir = resolve(realpathSync(resourceDir))
    if (realDir !== dir)
      return undefined
    let root: string | undefined
    for (const entry of entries) {
      for (const candidate of entry.roots) {
        const realRoot = canonicalDirectory(candidate)
        if (realRoot !== undefined && pathWithin(realDir, realRoot)) {
          root = realRoot
          break
        }
      }
      if (root !== undefined)
        break
    }
    const managedRoot = canonicalDirectory(SKILLS_DATA_DIR)
    if (root === undefined && managedRoot !== undefined && pathWithin(realDir, managedRoot))
      root = managedRoot
    if (root === undefined)
      return undefined
    if (managedRoot !== undefined && root === managedRoot && ['.system', 'repos'].some(name => realDir === resolve(managedRoot, name)))
      return undefined
    if (realDir === root || basename(file) !== SKILL_FILE_NAME)
      return { path: file, recursive: false }
    return { path: realDir, recursive: true }
  }
  catch {
    return undefined
  }
}
