import type { ClientContext } from 'dsh-tauri/client'
import { isTauri } from 'dsh-tauri/client'
import { PLUGIN_ID } from '../shared/constants'
import { LOCALE_EFFECT, NOTIFY_EFFECT, SETTINGS_EFFECT } from './constants'
import { locale } from './locales'
import { notifyFeature } from './register/notify'
import { settingsFeature } from './register/settings'

export const name = PLUGIN_ID

/**
 * `uiSession.sessionStatus` 不写进 inject：它在部分上下文里可能缺席，通知运行时用
 * `ctx.get('uiSession.sessionStatus')` 探测并降级，读取失败时退回会话列表的运行态。
 */
export const inject = ['slots', 'locale', 'sessions']

export function apply(ctx: ClientContext): void {
  if (!isTauri())
    return
  ctx.effect(locale.registerLocale, LOCALE_EFFECT)
  ctx.effect(settingsFeature, SETTINGS_EFFECT)
  ctx.effect(notifyFeature, NOTIFY_EFFECT)
}
