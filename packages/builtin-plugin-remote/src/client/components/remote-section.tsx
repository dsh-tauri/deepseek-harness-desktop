import type { ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import { Notice, SegmentedControl, Switch, Text } from 'dsh-tauri-ui/client'
import { cn, useListen, useMount, useStore } from 'dsh-tauri/client'
import { useState } from 'react'
import { REMOTE_TAB_MACHINES, REMOTE_TAB_SYNC, REMOTE_TABS_ID, SETTINGS_OPEN_EVENT, SETTINGS_SECTION_ID } from '../constants/index'
import * as service from '../service/machines'
import { store } from '../store/index'
import { errorTextOf } from '../utils/error'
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

const TABS: readonly RemoteTab[] = [REMOTE_TAB_MACHINES, REMOTE_TAB_SYNC]

export function RemoteSection({ t }: RemoteSectionProps): ReactNode {
  const state = useStore(store.machines)
  const [tab, setTab] = useState<RemoteTab>(REMOTE_TAB_MACHINES)
  const [visited, setVisited] = useState<ReadonlySet<RemoteTab>>(() => new Set<RemoteTab>([REMOTE_TAB_MACHINES]))

  function openTab(next: RemoteTab): void {
    setTab(next)
    setVisited(previous => previous.has(next) ? previous : new Set<RemoteTab>([...previous, next]))
  }

  useMount(() => {
    if (store.machines.enabled === null)
      void service.loadSettings()
  })

  useListen<{ section?: string, tab?: string }>(SETTINGS_OPEN_EVENT, ({ payload }) => {
    if (payload.section !== SETTINGS_SECTION_ID)
      return
    if (payload.tab === REMOTE_TAB_MACHINES || payload.tab === REMOTE_TAB_SYNC)
      openTab(payload.tab)
  })

  return (
    <div className="flex max-w-[960px] flex-col gap-[16px] text-primary" data-testid="remote-section">
      <div className="flex items-start justify-between gap-[16px]">
        <div className="flex min-w-0 flex-col gap-[2px]">
          <h2 className="m-0 text-[18px] leading-[28px] font-semibold text-primary">{t('nav')}</h2>
          <Text size="sm" tone="tertiary">{t('nav.desc')}</Text>
        </div>
        <div className="inline-flex shrink-0 items-center gap-[8px] pt-[3px]" data-testid="machines-enable-toggle">
          <span className="text-[13px] leading-[20px] text-secondary">{t('enable')}</span>
          <Switch
            checked={state.enabled === true}
            label={t('enable')}
            disabled={state.enabling}
            onChange={next => void service.setEnabled(next)}
          />
        </div>
      </div>

      {state.migrationWarning !== null
        ? (
            <Notice kind="info" role="alert" data-testid="remote-migration-warning">
              <Text size="xs" tone="secondary">
                {t('migration.warning')}
                {state.migrationWarning}
              </Text>
            </Notice>
          )
        : null}

      {state.enabled === false
        ? (
            <div className="flex flex-col gap-[12px]" data-testid="machines-disabled">
              {state.error !== null
                ? (
                    <Notice kind="error" role="alert">
                      <Text size="xs" tone="error">{errorTextOf(state.error, t)}</Text>
                    </Notice>
                  )
                : null}
              <div className="rounded-[12px] border border-dashed border-border-l3 px-[20px] py-[28px] text-center">
                <Text size="sm" tone="tertiary">{t('enable.off')}</Text>
              </div>
            </div>
          )
        : (
            <>
              <div className="flex items-center" data-testid="remote-tabs">
                <SegmentedControl
                  id={REMOTE_TABS_ID}
                  label={t('nav')}
                  value={tab}
                  options={TABS.map(value => ({ value, label: t(TAB_KEYS[value]) }))}
                  onChange={(next) => {
                    if (next === REMOTE_TAB_MACHINES || next === REMOTE_TAB_SYNC)
                      openTab(next)
                  }}
                />
              </div>

              {TABS.filter(value => value === tab || visited.has(value)).map((value) => {
                const selected = value === tab
                return (
                  <div
                    key={value}
                    id={`${REMOTE_TABS_ID}-${value}-panel`}
                    className={cn('min-w-0 flex-col gap-[14px]', selected ? 'flex' : 'hidden')}
                    role="tabpanel"
                    aria-labelledby={`${REMOTE_TABS_ID}-${value}`}
                    hidden={!selected}
                  >
                    {value === REMOTE_TAB_MACHINES
                      ? <MachinesSection t={t} />
                      : <SyncPanel t={t} onGoConnect={() => openTab(REMOTE_TAB_MACHINES)} />}
                  </div>
                )
              })}
            </>
          )}
    </div>
  )
}
