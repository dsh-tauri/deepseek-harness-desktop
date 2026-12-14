import type { ClientContext } from 'dsh-tauri/client'
import {
  LOCALE_EFFECT,
  PLUGIN_ID,
  SKILL_CREATOR_PREFILL_EFFECT,
  SKILLS_TAB_EFFECT,
} from './constants'
import { locale } from './locales'
import { skillCreatorPrefillFeature } from './register/skill-creator-prefill'
import { registerSkillsTab } from './register/skills-tab'

export const name = PLUGIN_ID

export const inject = ['slots', 'locale', 'sessions', 'workspaces']

export function apply(ctx: ClientContext): void {
  ctx.effect(locale.registerLocale, LOCALE_EFFECT)
  ctx.effect(skillCreatorPrefillFeature, SKILL_CREATOR_PREFILL_EFFECT)
  ctx.effect(registerSkillsTab, SKILLS_TAB_EFFECT)
}
