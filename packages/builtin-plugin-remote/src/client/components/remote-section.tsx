import type { ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import { SegmentedControl } from 'dsh-tauri-ui/client'
import { useListen, useStore } from 'dsh-tauri/client'
import { useEffect, useState } from 'react'
import { REMOTE_TAB_MACHINES, REMOTE_TAB_SYNC, REMOTE_TABS_ID, SETTINGS_OPEN_EVENT, SETTINGS_SECTION_ID } from '../constants/index'
import * as service from '../service/machines'
import { store } from '../store/index'
import { MachinesSection } from './machines-section'
import { SyncPanel } from './sync-panel'

type RemoteTab = typeof REMOTE_TAB_MACHINES | typeof REMOTE_TAB_SYNC

interface RemoteSectionProps {
  t: (key: RemoteKey) => string
}

const TAB_KEYS: Record<RemoteTab, RemoteKey> = {
  [REMOTE_TAB_MACHINES]: 'tabs.machines',
  [REMOTE_TAB_SYNC]: 'tabs.sync',
}

const TABS: RemoteTab[] = [REMOTE_TAB_MACHINES, REMOTE_TAB_SYNC]

function MigrationWarning({ warning, t }: { warning: string, t: (key: RemoteKey) => string }): ReactNode {
  return (
    <p className="m-0 rounded-[8px] border border-dashed border-border-l3 px-[12px] py-[8px] text-[12px] leading-[19px] text-tertiary" role="alert" data-testid="remote-migration-warning">
      {t('migration.warning')}
      {warning}
    </p>
  )
}

export function RemoteSection({ t }: RemoteSectionProps): ReactNode {
  const state = useStore(store.machines)
  const [tab, setTab] = useState<RemoteTab>(REMOTE_TAB_MACHINES)

  useEffect(() => {
    if (store.machines.enabled === null)
      void service.loadSettings()
  }, [])

  useListen<{ section?: string, tab?: string }>(SETTINGS_OPEN_EVENT, ({ payload }) => {
    if (payload.section !== SETTINGS_SECTION_ID)
      return
    if (payload.tab === REMOTE_TAB_MACHINES || payload.tab === REMOTE_TAB_SYNC)
      setTab(payload.tab)
  })

  return (
    <div className="flex flex-col gap-[12px] max-w-[960px] text-primary" data-testid="remote-section">
      <div className="flex flex-wrap items-center justify-between gap-[12px]" data-testid="remote-tabs">
        <SegmentedControl
          id={REMOTE_TABS_ID}
          label={t('nav')}
          value={tab}
          options={TABS.map(value => ({ value, label: t(TAB_KEYS[value]) }))}
          onChange={(next) => {
            if (next === REMOTE_TAB_MACHINES || next === REMOTE_TAB_SYNC)
              setTab(next)
          }}
        />
      </div>
      {state.migrationWarning === null ? null : <MigrationWarning warning={state.migrationWarning} t={t} />}
      <div
        id={`${REMOTE_TABS_ID}-${tab}-panel`}
        className="flex min-w-0 flex-col gap-[12px]"
        role="tabpanel"
        aria-labelledby={`${REMOTE_TABS_ID}-${tab}`}
      >
        {tab === REMOTE_TAB_MACHINES ? <MachinesSection t={t} /> : <SyncPanel t={t} />}
      </div>
    </div>
  )
}
