import type { ClientContext } from 'dsh-tauri/client'
import { defineRegister } from 'dsh-tauri/client'
import { SkillsTab } from '../components/skills-tab'
import { PLUGIN_ID } from '../constants'
import { locale } from '../locales'
import { store } from '../store'
import { chooseWorkspace, sessionSnapshotOf, workspaceSnapshotOf } from './skills-tab.utils'

const PLUGINS_TAB_SLOT = 'plugins.tab'

export const registerSkillsTab = defineRegister<ClientContext>((controller, ctx, adapter) => {
  async function createSkill(): Promise<void> {
    const id = chooseWorkspace(
      sessionSnapshotOf(adapter.sessions.list?.getSnapshot()),
      workspaceSnapshotOf(adapter.workspaces.list?.getSnapshot()),
    )
    if (id === undefined)
      throw new Error(locale.text('workspaceUnavailable'))
    const sessionId = await adapter.workspaces.connectWorkspace?.(id)
    if (typeof sessionId !== 'string' || sessionId === '')
      throw new Error(locale.text('workspaceUnavailable'))
    store.prefill.add(sessionId)
    adapter.sessions.open?.(sessionId)
  }

  controller.add(ctx.slots.inject(PLUGINS_TAB_SLOT as never, () => ctx.slots.register({
    name: PLUGINS_TAB_SLOT,
    id: `${PLUGIN_ID}-skills`,
    order: 1,
    registrant: PLUGIN_ID,
    label: () => locale.text('skillsTab'),
    inject: () => ({ createSkill, t: locale.text }),
  } as never, SkillsTab)))
})
