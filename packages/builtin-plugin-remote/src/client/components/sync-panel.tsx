import type { ReactNode } from 'react'
import type { RemoteKey } from '../locales/index'
import type { SyncItemResult, SyncPluginItem, SyncSkillItem } from '../types/index'
import { Action, ArrowRotateRight, Button, Checkbox, Icon, Notice, Select, StateDot, Tag, Text } from 'dsh-tauri-ui/client'
import { useMount, useStore, useWatchImmediate } from 'dsh-tauri/client'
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

interface SelectableRow {
  key: string
  name: string
  meta: string
  syncable: boolean
  reason?: string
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

function SyncGroupCard({
  title,
  empty,
  rows,
  selected,
  resultsMap,
  applying,
  t,
  onToggle,
  onToggleGroup,
}: {
  title: string
  empty: string
  rows: readonly SelectableRow[]
  selected: ReadonlySet<string>
  resultsMap: ReadonlyMap<string, SyncItemResult>
  applying: boolean
  t: (key: RemoteKey) => string
  onToggle: (key: string) => void
  onToggleGroup: (keys: readonly string[], checked: boolean) => void
}): ReactNode {
  const [openLogs, setOpenLogs] = useState<ReadonlySet<string>>(() => new Set())
  const syncableKeys = rows.filter(row => row.syncable).map(row => row.key)
  const checkedCount = syncableKeys.filter(key => selected.has(key)).length
  const allChecked = syncableKeys.length > 0 && checkedCount === syncableKeys.length
  const someChecked = checkedCount > 0 && !allChecked

  function toggleLog(key: string): void {
    setOpenLogs((previous) => {
      const next = new Set(previous)
      if (next.has(key))
        next.delete(key)
      else
        next.add(key)
      return next
    })
  }

  return (
    <section className="flex flex-col gap-[8px]">
      <div className="flex items-center justify-between gap-[12px] px-[2px]">
        <Checkbox
          checked={allChecked}
          indeterminate={someChecked}
          disabled={applying || syncableKeys.length === 0}
          aria-label={`${t('sync.selectAll')} ${title}`}
          onChange={checked => onToggleGroup(syncableKeys, checked)}
        >
          <span className="text-[13px] leading-[20px] font-medium text-primary">{title}</span>
        </Checkbox>
        <span className="text-[12px] leading-[18px] text-tertiary tabular-nums">
          {checkedCount}
          /
          {syncableKeys.length}
        </span>
      </div>

      {rows.length === 0
        ? (
            <div className="rounded-[12px] border border-border-l2 bg-layer-3 px-[16px] py-[14px]">
              <Text size="xs" tone="tertiary">{empty}</Text>
            </div>
          )
        : (
            <ul className="m-0 flex list-none flex-col overflow-hidden rounded-[12px] border border-border-l2 bg-layer-3 p-0">
              {rows.map((row) => {
                const ticked = row.syncable && selected.has(row.key)
                const result = resultsMap.get(row.key)
                const logOpen = openLogs.has(row.key)
                return (
                  <li
                    key={row.key}
                    className="flex flex-col gap-[8px] px-[14px] py-[10px] [&+&]:border-t [&+&]:border-t-border-l2"
                    data-testid={`sync-item-${row.name}`}
                  >
                    <div className="flex items-center gap-[10px]">
                      <Checkbox
                        className="min-w-0 flex-1"
                        checked={ticked}
                        disabled={!row.syncable || applying}
                        {...row.reason === undefined ? {} : { title: row.reason }}
                        data-testid={`sync-row-${row.name}`}
                        onChange={() => onToggle(row.key)}
                      >
                        <span className="block truncate text-[13px] leading-[20px] text-primary">{row.name}</span>
                      </Checkbox>
                      <div className="ml-auto flex shrink-0 items-center gap-[8px]">
                        <span className="max-w-[220px] truncate font-mono text-[11px] leading-[16px] text-tertiary" title={row.meta}>
                          {row.meta}
                        </span>
                        {!row.syncable
                          ? <Tag tone="warning">{row.reason ?? t('sync.notSyncable')}</Tag>
                          : null}
                        {result !== undefined
                          ? (
                              <Tag variant="status" tone={result.ok ? 'info' : 'danger'} data-testid={`sync-result-${row.name}`} data-ok={result.ok}>
                                {result.ok ? t('sync.itemOk') : t('sync.itemFailed')}
                              </Tag>
                            )
                          : null}
                      </div>
                    </div>

                    {result !== undefined && !result.ok
                      ? (
                          <div className="flex flex-col gap-[6px] pl-[22px]">
                            <div className="flex flex-wrap items-center gap-[8px]">
                              {result.error !== undefined
                                ? <Text size="xs" tone="error" role="alert">{result.error}</Text>
                                : null}
                              {result.log !== undefined
                                ? (
                                    <button
                                      type="button"
                                      className="cursor-pointer border-0 bg-transparent p-0 [font-family:inherit] text-[12px] leading-[18px] text-business hover:underline"
                                      aria-expanded={logOpen}
                                      data-testid={`sync-log-toggle-${row.name}`}
                                      onClick={() => toggleLog(row.key)}
                                    >
                                      {logOpen ? t('sync.hideOutput') : t('sync.showOutput')}
                                    </button>
                                  )
                                : null}
                            </div>
                            {logOpen && result.log !== undefined
                              ? (
                                  <pre className="m-0 max-h-[160px] overflow-auto rounded-[8px] border border-border-l2 bg-layer-1 p-[10px] font-mono text-[11px] leading-[16px] whitespace-pre-wrap text-secondary [overflow-wrap:anywhere]" data-testid={`sync-log-${row.name}`}>
                                    {result.log}
                                  </pre>
                                )
                              : null}
                          </div>
                        )
                      : null}
                  </li>
                )
              })}
            </ul>
          )}
    </section>
  )
}

export function SyncPanel({ t, onGoConnect }: SyncPanelProps): ReactNode {
  const machinesState = useStore(store.machines)
  const syncState = useStore(store.sync)
  const [touched, setTouched] = useState<ReadonlySet<string> | null>(null)
  const [targetId, setTargetId] = useState<string | null>(null)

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
  const okCount = (syncState.results ?? []).filter(item => item.ok).length
  const failedCount = (syncState.results ?? []).length - okCount

  const refresh = (): void => {
    setTouched(null)
    store.sync.clearResults()
    void syncService.loadSyncPreview()
  }

  const apply = (): void => {
    if (target === undefined)
      return
    void syncService.applySync({ machineId: target.id, plugins, skills })
  }

  const retryFailed = (): void => {
    if (target === undefined || preview === null)
      return
    const failed = failedRefsOf(syncState.results ?? [], preview)
    setTouched(new Set(failed.keys))
    void syncService.applySync({ machineId: target.id, plugins: failed.plugins, skills: failed.skills })
  }

  return (
    <section className="flex flex-col gap-[16px] text-primary" data-testid="sync-panel">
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
                    <Notice kind="error" role="alert">
                      <Text size="xs" tone="error">
                        {t('sync.loadFailed')}
                        {errorTextOf(syncState.error ?? '', t)}
                      </Text>
                    </Notice>
                  )
                : null}

              {syncState.error !== null && syncState.status !== 'error'
                ? (
                    <Notice kind="error" role="alert">
                      <Text size="xs" tone="error">
                        {t('sync.applyFailed')}
                        {errorTextOf(syncState.error, t)}
                      </Text>
                    </Notice>
                  )
                : null}

              {syncState.results !== null
                ? (
                    <Notice kind={failedCount > 0 ? 'error' : 'ok'} className="items-center justify-between gap-[12px]" data-testid="sync-results">
                      <Text size="xs" tone={failedCount > 0 ? 'error' : 'success'} className="min-w-0 flex-1">
                        {failedCount > 0
                          ? t('sync.summaryPartial').replace('{ok}', String(okCount)).replace('{failed}', String(failedCount))
                          : t('sync.summaryOk').replace('{ok}', String(okCount))}
                      </Text>
                      {failedCount > 0
                        ? (
                            <Button variant="outline" size="sm" disabled={applying} data-testid="sync-retry" onClick={retryFailed}>
                              {t('sync.retryFailed').replace('{count}', String(failedCount))}
                            </Button>
                          )
                        : null}
                    </Notice>
                  )
                : null}

              {preview === null || syncState.status === 'loading'
                ? <Text size="sm" tone="tertiary">{t('loading')}</Text>
                : syncState.status === 'ready'
                  ? (
                      <div className="flex flex-col gap-[16px]">
                        <SyncGroupCard
                          title={t('sync.plugins')}
                          empty={t('sync.noPlugins')}
                          rows={pluginRows}
                          selected={selected}
                          resultsMap={resultsMap}
                          applying={applying}
                          t={t}
                          onToggle={key => setTouched(toggleSelection(selected, key))}
                          onToggleGroup={(keys, checked) => setTouched(toggleGroupSelection(selected, keys, checked))}
                        />
                        <SyncGroupCard
                          title={t('sync.skills')}
                          empty={t('sync.noSkills')}
                          rows={skillRows}
                          selected={selected}
                          resultsMap={resultsMap}
                          applying={applying}
                          t={t}
                          onToggle={key => setTouched(toggleSelection(selected, key))}
                          onToggleGroup={(keys, checked) => setTouched(toggleGroupSelection(selected, keys, checked))}
                        />
                      </div>
                    )
                  : null}
            </>
          )}
    </section>
  )
}
