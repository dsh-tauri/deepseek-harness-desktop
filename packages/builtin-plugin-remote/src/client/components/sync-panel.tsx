import type { ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import type { SyncItemResult, SyncPluginItem, SyncSkillItem } from '../types/index'
import { Action, ArrowRotateRight, Button, Checkbox, Icon, SegmentedControl, Select, StateDot, Text, Toast, TriangleExclamation } from 'dsh-tauri-ui/client'
import { cn, useMount, useStore, useWatchImmediate } from 'dsh-tauri/client'
import { useState } from 'react'
import * as machinesService from '../service/machines'
import * as syncService from '../service/sync'
import { store } from '../store/index'
import { syncKeyOf, toggleSelection } from '../store/modules/sync.utils'
import { errorTextOf } from '../utils/error'

interface SyncPanelProps {
  t: (key: RemoteKey) => string
  onGoConnect?: () => void
}

type SyncTab = 'plugins' | 'skills'

interface SelectableRow {
  key: string
  name: string
  meta: string
  syncable: boolean
  reason?: string
}

interface SyncToast {
  seq: number
  ok: boolean
  text: string
}

function toggleGroupSelection(selected: ReadonlySet<string>, keys: readonly string[], checked: boolean): Set<string> {
  const next = new Set(selected)
  for (const key of keys) {
    if (checked)
      next.add(key)
    else
      next.delete(key)
  }
  return next
}

function selectionCountOf(rows: readonly SelectableRow[], selected: ReadonlySet<string>): string {
  const syncable = rows.filter(row => row.syncable)
  return `${syncable.filter(row => selected.has(row.key)).length}/${syncable.length}`
}

function failedRefsOf(
  results: readonly SyncItemResult[],
  preview: { plugins: readonly SyncPluginItem[], skills: readonly SyncSkillItem[] },
): { keys: Set<string>, plugins: SyncPluginItem[], skills: SyncSkillItem[] } {
  const keys = new Set(results.filter(item => !item.ok).map(syncKeyOf))
  return {
    keys,
    plugins: preview.plugins.filter(plugin => keys.has(syncKeyOf({ kind: 'plugin', name: plugin.name }))),
    skills: preview.skills.filter(skill => keys.has(syncKeyOf({ kind: 'skill', name: skill.name, root: skill.root }))),
  }
}

function barPercentOf(attempt: number | undefined, total: number | undefined): number {
  if (total === undefined || total <= 0)
    return 0
  return Math.min(100, Math.round((Math.max(0, (attempt ?? 0) - 1) / total) * 100))
}

function SyncItemList({
  empty,
  rows,
  selected,
  resultsMap,
  applying,
  t,
  onToggle,
}: {
  empty: string
  rows: readonly SelectableRow[]
  selected: ReadonlySet<string>
  resultsMap: ReadonlyMap<string, SyncItemResult>
  applying: boolean
  t: (key: RemoteKey) => string
  onToggle: (key: string) => void
}): ReactNode {
  if (rows.length === 0) {
    return (
      <div className="px-[16px] py-[20px] text-center">
        <Text size="xs" tone="tertiary">{empty}</Text>
      </div>
    )
  }

  return (
    <ul className="m-0 flex list-none flex-col p-0">
      {rows.map((row) => {
        const ticked = row.syncable && selected.has(row.key)
        const result = resultsMap.get(row.key)
        return (
          <li
            key={row.key}
            className="flex items-center gap-[12px] px-[16px] py-[12px] [&+&]:border-t [&+&]:border-t-border-l2"
            data-testid={`sync-item-${row.name}`}
          >
            <Checkbox
              checked={ticked}
              disabled={!row.syncable || applying}
              aria-label={row.name}
              {...row.reason === undefined ? {} : { title: row.reason }}
              data-testid={`sync-row-${row.name}`}
              onChange={() => onToggle(row.key)}
            />
            <div className={cn('flex min-w-0 flex-1 flex-col gap-[2px]', !row.syncable && 'opacity-55')}>
              <span className="truncate text-[14px] leading-[20px] font-medium text-primary">{row.name}</span>
              <div className="flex min-w-0 items-center gap-[6px] text-[12px] leading-[18px] text-tertiary">
                <span className="truncate font-mono" title={row.meta}>{row.meta}</span>
                {!row.syncable
                  ? (
                      <>
                        <span aria-hidden="true">·</span>
                        <span className="shrink-0">{row.reason ?? t('sync.notSyncable')}</span>
                      </>
                    )
                  : null}
              </div>
            </div>

            {result !== undefined
              ? result.ok
                ? (
                    <span className="ml-auto inline-flex shrink-0 items-center gap-[6px] text-[12px] leading-[18px] text-success" data-testid={`sync-result-${row.name}`} data-ok="true">
                      <StateDot state="done" size={6} />
                      <span>{t('sync.itemOk')}</span>
                    </span>
                  )
                : (
                    <span
                      className="ml-auto inline-flex max-w-[260px] shrink-0 items-center gap-[6px] text-[12px] leading-[18px] text-error"
                      title={result.log ?? result.error}
                      data-testid={`sync-result-${row.name}`}
                      data-ok="false"
                    >
                      <StateDot state="error" size={6} />
                      <span className="truncate">{result.error ?? t('sync.itemFailed')}</span>
                    </span>
                  )
              : null}
          </li>
        )
      })}
    </ul>
  )
}

export function SyncPanel({ t, onGoConnect }: SyncPanelProps): ReactNode {
  const machinesState = useStore(store.machines)
  const syncState = useStore(store.sync)
  const [touched, setTouched] = useState<ReadonlySet<string> | null>(null)
  const [targetId, setTargetId] = useState<string | null>(null)
  const [tab, setTab] = useState<SyncTab>('plugins')
  const [toast, setToast] = useState<SyncToast | null>(null)

  useMount(() => {
    if (store.sync.status === 'idle')
      void syncService.loadSyncPreview()
    if (store.machines.enabled === true && store.machines.status === 'idle')
      void machinesService.load()
  })

  useWatchImmediate(machinesState.enabled, (enabled) => {
    if (enabled === true && store.machines.status === 'idle')
      void machinesService.load()
  })

  const preview = syncState.preview
  const applying = syncState.applying
  const connected = [...machinesState.machines, ...machinesState.discovered].filter(machine => machinesState.statuses[machine.id]?.state === 'connected')
  const target = connected.find(machine => machine.id === (targetId ?? connected[0]?.id))
  const pluginRows: SelectableRow[] = (preview?.plugins ?? []).map(plugin => ({
    key: syncKeyOf({ kind: 'plugin', name: plugin.name }),
    name: plugin.name,
    meta: plugin.spec,
    syncable: plugin.syncable,
    ...plugin.reason === undefined ? {} : { reason: plugin.reason },
  }))
  const skillRows: SelectableRow[] = (preview?.skills ?? []).map(skill => ({
    key: syncKeyOf({ kind: 'skill', name: skill.name, root: skill.root }),
    name: skill.name,
    meta: skill.root,
    syncable: true,
  }))
  const selectableKeys = [...pluginRows, ...skillRows].filter(row => row.syncable).map(row => row.key)
  const selected = touched ?? new Set(selectableKeys)
  const plugins = (preview?.plugins ?? []).filter(plugin => selected.has(syncKeyOf({ kind: 'plugin', name: plugin.name })))
  const skills = (preview?.skills ?? []).filter(skill => selected.has(syncKeyOf({ kind: 'skill', name: skill.name, root: skill.root })))
  const selectedCount = plugins.length + skills.length
  const canApply = target !== undefined && !applying && selectedCount > 0
  const progress = target === undefined ? undefined : machinesState.statuses[target.id]?.progress
  const syncing = progress?.phase === 'syncing' ? progress : undefined
  const resultsMap = new Map((syncState.results ?? []).map(item => [syncKeyOf(item), item]))
  const failedCount = (syncState.results ?? []).filter(item => !item.ok).length

  const activeRows = tab === 'plugins' ? pluginRows : skillRows
  const activeSyncableKeys = activeRows.filter(row => row.syncable).map(row => row.key)
  const activeCheckedCount = activeSyncableKeys.filter(key => selected.has(key)).length
  const activeAllChecked = activeSyncableKeys.length > 0 && activeCheckedCount === activeSyncableKeys.length
  const activeSomeChecked = activeCheckedCount > 0 && !activeAllChecked

  const notifyResults = (): void => {
    const items = store.sync.results ?? []
    if (items.length === 0)
      return
    const ok = items.filter(item => item.ok).length
    const failed = items.length - ok
    setToast({
      seq: Date.now(),
      ok: failed === 0,
      text: failed > 0
        ? t('sync.summaryPartial').replace('{ok}', String(ok)).replace('{failed}', String(failed))
        : t('sync.summaryOk').replace('{ok}', String(ok)),
    })
  }

  const refresh = (): void => {
    setTouched(null)
    store.sync.clearResults()
    void syncService.loadSyncPreview()
  }

  const apply = (): void => {
    if (target === undefined)
      return
    void syncService.applySync({ machineId: target.id, plugins, skills }).then((result) => {
      if (result.ok)
        notifyResults()
    })
  }

  const retryFailed = (): void => {
    if (target === undefined || preview === null)
      return
    const failed = failedRefsOf(syncState.results ?? [], preview)
    setTouched(new Set(failed.keys))
    void syncService.applySync({ machineId: target.id, plugins: failed.plugins, skills: failed.skills }).then((result) => {
      if (result.ok)
        notifyResults()
    })
  }

  return (
    <section className="flex flex-col gap-[14px] text-primary" data-testid="sync-panel">
      {connected.length === 0
        ? (
            <div className="flex flex-col items-center gap-[12px] rounded-[12px] border border-dashed border-border-l3 px-[20px] py-[28px] text-center" data-testid="sync-empty">
              <Text size="sm" tone="tertiary">{t('sync.emptyNoConnected')}</Text>
              {onGoConnect !== undefined
                ? <Button variant="outline" size="sm" onClick={onGoConnect}>{t('sync.goConnect')}</Button>
                : null}
            </div>
          )
        : (
            <>
              <div className="flex flex-wrap items-center gap-[10px]">
                <span className="text-[13px] leading-[20px] font-medium text-secondary">{t('sync.target')}</span>
                <Select
                  label={t('sync.target')}
                  value={target?.id ?? ''}
                  disabled={applying}
                  options={connected.map(machine => ({
                    value: machine.id,
                    label: machine.name === '' ? machine.id : machine.name,
                    icon: <StateDot state="done" size={6} />,
                  }))}
                  onChange={(next) => {
                    setTargetId(next)
                    store.sync.clearResults()
                  }}
                />
                <div className="ml-auto flex items-center gap-[8px]">
                  <Action
                    variant="toolbar"
                    icon={<Icon as={ArrowRotateRight} />}
                    aria-label={t('refresh')}
                    title={t('refresh')}
                    disabled={syncState.status === 'loading' || applying}
                    onClick={refresh}
                  />
                  {failedCount > 0
                    ? (
                        <Button variant="outline" size="sm" disabled={applying} data-testid="sync-retry" onClick={retryFailed}>
                          {t('sync.retryFailed').replace('{count}', String(failedCount))}
                        </Button>
                      )
                    : null}
                  <Button variant="primary" size="sm" disabled={!canApply} data-testid="sync-apply" onClick={apply}>
                    {applying
                      ? t('sync.applying')
                      : selectedCount > 0
                        ? t('sync.applyCount').replace('{count}', String(selectedCount))
                        : t('sync.apply')}
                  </Button>
                </div>
              </div>

              {syncing !== undefined
                ? (
                    <div className="flex items-center gap-[10px]" data-testid="sync-progress">
                      <span className="block h-[4px] min-w-[120px] flex-1 overflow-hidden rounded-[2px] bg-border-l2" aria-hidden="true">
                        <span
                          className="block h-full rounded-[2px] bg-brand [transition:width_200ms_ease]"
                          style={{ width: `${barPercentOf(syncing.attempt, syncing.total)}%` }}
                        />
                      </span>
                      <Text size="xs" tone="secondary" className="shrink-0">
                        {t('sync.progress')
                          .replace('{done}', String(syncing.attempt ?? 0))
                          .replace('{total}', String(syncing.total ?? 0))
                          .replace('{item}', syncing.item ?? '')}
                      </Text>
                    </div>
                  )
                : null}

              {syncState.status === 'error'
                ? (
                    <Text size="xs" tone="error" role="alert">
                      {t('sync.loadFailed')}
                      {errorTextOf(syncState.error ?? '', t)}
                    </Text>
                  )
                : null}

              {syncState.error !== null && syncState.status !== 'error'
                ? (
                    <Text size="xs" tone="error" role="alert">
                      {t('sync.applyFailed')}
                      {errorTextOf(syncState.error, t)}
                    </Text>
                  )
                : null}

              {preview === null || syncState.status === 'loading'
                ? <Text size="sm" tone="tertiary">{t('loading')}</Text>
                : syncState.status === 'ready'
                  ? (
                      <div className="overflow-hidden rounded-[12px] border border-border-l2 bg-layer-3">
                        <div className="flex items-center justify-between gap-[12px] border-b border-border-l2 px-[16px] pt-[12px]" data-testid="sync-tabs">
                          <SegmentedControl
                            id="dsh-tauri-remote-sync-tabs"
                            variant="underline"
                            label={t('tabs.sync')}
                            value={tab}
                            options={[
                              { value: 'plugins', label: `${t('sync.plugins')} ${selectionCountOf(pluginRows, selected)}` },
                              { value: 'skills', label: `${t('sync.skills')} ${selectionCountOf(skillRows, selected)}` },
                            ]}
                            onChange={next => setTab(next === 'skills' ? 'skills' : 'plugins')}
                          />
                          <Checkbox
                            className="pb-[8px]"
                            size="xs"
                            checked={activeAllChecked}
                            indeterminate={activeSomeChecked}
                            disabled={applying || activeSyncableKeys.length === 0}
                            aria-label={t('sync.selectAll')}
                            data-testid="sync-select-all"
                            onChange={checked => setTouched(toggleGroupSelection(selected, activeSyncableKeys, checked))}
                          >
                            {t('sync.selectAll')}
                          </Checkbox>
                        </div>

                        <SyncItemList
                          empty={tab === 'plugins' ? t('sync.noPlugins') : t('sync.noSkills')}
                          rows={activeRows}
                          selected={selected}
                          resultsMap={resultsMap}
                          applying={applying}
                          t={t}
                          onToggle={key => setTouched(toggleSelection(selected, key))}
                        />
                      </div>
                    )
                  : null}
            </>
          )}

      {toast !== null
        ? (
            <Toast
              key={toast.seq}
              text={toast.text}
              icon={toast.ok ? undefined : <Icon as={TriangleExclamation} />}
              onDone={() => setToast(null)}
            />
          )
        : null}
    </section>
  )
}
