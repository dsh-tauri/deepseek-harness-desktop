import type { LocaleKey } from '../locales/index.types'
import type { RootRowView, SkillRowView } from '../types'
import { GITHUB_REPOSITORY_PATTERN } from '../constants'

export function policyTag(skill: SkillRowView): { key?: LocaleKey, off: boolean } {
  const { modelInvocable, userInvocable } = skill.invocation
  if (!modelInvocable && !userInvocable)
    return { key: 'skillDisabled', off: true }
  if (!modelInvocable)
    return { key: 'skillUserOnly', off: false }
  if (!userInvocable)
    return { key: 'skillModelOnly', off: false }
  return { off: false }
}

export function normalizeRepository(value: string): string | null {
  const normalized = value.trim().replace(/\/$/, '')
  if (!GITHUB_REPOSITORY_PATTERN.test(normalized))
    return null
  return normalized.startsWith('http') ? normalized : `https://github.com/${normalized}`
}

export function skillKey(skill: Pick<SkillRowView, 'source' | 'name'>): string {
  return `${skill.source}/${skill.name}`
}

export function matchesSkillQuery(skill: SkillRowView, needle: string): boolean {
  return needle === ''
    || skill.name.toLowerCase().includes(needle)
    || skill.description.toLowerCase().includes(needle)
}

export function matchesRootQuery(root: RootRowView, needle: string): boolean {
  if (needle === '')
    return true
  return [root.label, root.description, root.url, root.path, root.ref, ...root.roots]
    .some(value => value !== undefined && value.toLowerCase().includes(needle))
}

export function isInteractiveTarget(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest('button, input, label, a, [role="switch"]') !== null
}
