import type { ClientContext } from './types'
import { accountSignInFeature } from './register/account'
import { registerAppearance } from './register/appearance'
import { keyRepeatFeature } from './register/key-repeat'
import { navigationFeature } from './register/navigation'
import { shortcutsFeature } from './register/shortcuts'
import { sidebarFeature } from './register/sidebar'
import { sidebarFullwindowFeature } from './register/sidebar-fullwindow'
import { sidebarTweaksFeature } from './register/sidebar-tweaks'
import { registerStyle } from './register/style'
import { zoomShortcutFeature } from './register/zoom-shortcut'
import { isTauri } from './service/tauri'

const SIDEBAR_TOGGLE_EFFECT = 'dsh-ti: sidebar (toggle command + collapsed report)'
const NAVIGATION_EFFECT = 'dsh-ti: navigation (session target, new session, add workspace)'
const ZOOM_SHORTCUT_EFFECT = 'dsh-ti: zoom shortcuts (ctrl/cmd +/-/0)'
const SIDEBAR_TWEAKS_EFFECT = 'dsh-ti: sidebar tweaks (hide collapse toggle, center brand)'
const SIDEBAR_FULLWINDOW_EFFECT = 'dsh-ti: sidebar full window (open-in-new-window button + full-screen setup)'
const STYLE_EFFECT = 'dsh-ti: style (sidebar background)'
const ACCOUNT_SIGN_IN_EFFECT = 'dsh-ti: account sign-in (auto-open the authorize url)'
const APPEARANCE_EFFECT = 'dsh-ti: appearance'
const SHORTCUTS_EFFECT = 'dsh-ti: shortcuts (catalog report + edit commands)'
const KEY_REPEAT_EFFECT = 'dsh-ti: key repeat normalization (issue #1172)'

export function apply(ctx: ClientContext): void {
  if (typeof window === 'undefined' || typeof document === 'undefined' || !isTauri())
    return

  ctx.effect(keyRepeatFeature, KEY_REPEAT_EFFECT)
  ctx.effect(registerAppearance, APPEARANCE_EFFECT)
  ctx.effect(registerStyle, STYLE_EFFECT)
  ctx.effect(sidebarFeature, SIDEBAR_TOGGLE_EFFECT)
  ctx.inject(['sessions'], (scoped) => {
    scoped.effect(navigationFeature, NAVIGATION_EFFECT)
  })
  ctx.effect(zoomShortcutFeature, ZOOM_SHORTCUT_EFFECT)
  ctx.effect(sidebarTweaksFeature, SIDEBAR_TWEAKS_EFFECT)
  ctx.effect(sidebarFullwindowFeature, SIDEBAR_FULLWINDOW_EFFECT)
  ctx.effect(accountSignInFeature, ACCOUNT_SIGN_IN_EFFECT)
  ctx.effect(shortcutsFeature, SHORTCUTS_EFFECT)
}
