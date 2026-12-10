import type { KeyboardEvent, ReactNode } from 'react'
import type { PresetTable } from '../../shared/model-presets'
import type { LlmDiscoveredModel } from '../types/remotes.ts'
import type { DeepSeekModelDraft, ModelRowFailures } from './DeepSeekModelsEditor.tsx'
import type { en } from './locales.ts'
import type { ModelsOperations } from './operations.ts'
import { Button, Modal } from '@deepseek-ai/dsh-client-ui-primitives/client'
import { TextSearchIndex } from '@deepseek-ai/dsh-util-text-search'
import { Plus } from 'dsh-tauri-ui/client'
import { useEffect, useMemo, useRef, useState } from 'react'
import { useModelRowDrag } from '../hooks/use-model-row-drag'
import { useModelRowKeys } from '../hooks/use-model-row-keys'
import { TEMPLATE_COMPAT_PROTOCOL } from '../service/model-compat'
import { presetFor } from '../service/model-presets'
import { loadPresets } from '../service/presets'
import { modelPresets } from '../store/modules/model-presets'
import { AutoConfigAllButton, ModelCompatFields, modelExtrasTranslate, ModelFetchConfigButton } from '../ui/model-extras'
import { formatCapacity, modelRowFailures, parseCapacity } from './DeepSeekModelsEditor.tsx'
import { FoldSection } from './FoldSection.tsx'
import { ModelRow } from './ModelRow.tsx'
import { modelStyles as styles } from './styles.ts'

const EMPTY_FAILURES: ModelRowFailures = new Map()

export type ModelDraft = DeepSeekModelDraft

function textOf(model: ModelDraft, key: string): string {
  const value = model[key]
  return typeof value === 'string' ? value : ''
}

function numberOf(model: ModelDraft, key: string): number | undefined {
  const value = model[key]
  return typeof value === 'number' ? value : undefined
}

export interface ProbeTarget {
  settingsNs: string
  provider?: string
  baseURL?: string
  api?: string
  apiKey?: string
  headers?: Record<string, string>
}

export interface ModelListEditorProps {
  models: readonly ModelDraft[]
  catalogProvider?: string | undefined
  defaultInput?: readonly string[] | undefined
  overridden?: boolean
  collapsible?: boolean
  attempt?: number
  listFailure?: string | undefined
  onChange: (models: ModelDraft[]) => void
  onReset?: () => void
  probe: ProbeTarget
  probeBlocked?: keyof typeof en | undefined
  operations: ModelsOperations
  t: (key: keyof typeof en) => string
  disabled: boolean
  onBusyChange: (busy: boolean) => void
}

type CapacityField = 'contextWindow' | 'maxTokens'

const CAPACITY_HINT: Readonly<Record<CapacityField, string>> = {
  contextWindow: '256K',
  maxTokens: '32K',
}

function capacitySpelling(value: number | undefined): string {
  return value === undefined ? '' : formatCapacity(value)
}

function applyPresetDefaults(draft: ModelDraft, id: string, table: PresetTable): ModelDraft {
  const preset = presetFor(table, id)
  if (preset === undefined)
    return draft
  const patchObj: Record<string, unknown> = {}
  if (draft.contextWindow === undefined && preset.contextWindow !== undefined)
    patchObj.contextWindow = preset.contextWindow
  if (draft.maxTokens === undefined && preset.maxTokens !== undefined)
    patchObj.maxTokens = preset.maxTokens
  if (draft.input === undefined && preset.input !== undefined)
    patchObj.input = [...preset.input]
  if (draft.reasoningEfforts === undefined && preset.reasoningEfforts !== undefined)
    patchObj.reasoningEfforts = preset.reasoningEfforts === false ? false : { ...preset.reasoningEfforts }
  return Object.keys(patchObj).length === 0 ? draft : { ...draft, ...patchObj }
}

function adopt(candidate: LlmDiscoveredModel, table: PresetTable): ModelDraft {
  const base: ModelDraft = {
    id: candidate.id,
    ...candidate.name === undefined ? {} : { name: candidate.name },
    ...candidate.contextWindow === undefined ? {} : { contextWindow: candidate.contextWindow },
    ...candidate.maxTokens === undefined ? {} : { maxTokens: candidate.maxTokens },
    ...candidate.inputModalities === undefined ? {} : { input: [...candidate.inputModalities] },
  }
  return applyPresetDefaults(base, candidate.id, table)
}

export function ModelListEditor(props: ModelListEditorProps): ReactNode {
  const { models, onChange, probe, operations, t, disabled, onBusyChange } = props
  const attempt = props.attempt ?? 0
  const rowKeys = useModelRowKeys(models)
  const { catalogProvider } = props
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    void loadPresets()
  }, [])
  useEffect(() => {
    onBusyChange(busy)
  }, [busy, onBusyChange])
  const [failure, setFailure] = useState<string | undefined>(undefined)
  const [inheritedCatalog, setInheritedCatalog] = useState<{
    provider: string
    models: readonly LlmDiscoveredModel[]
  } | undefined>(undefined)
  useEffect(() => {
    if (catalogProvider === undefined)
      return
    let current = true
    void operations.discoverModels(probe.settingsNs, { provider: catalogProvider }).then((answer) => {
      if (!current)
        return
      setInheritedCatalog({ provider: catalogProvider, models: answer.kind === 'found' ? answer.models : [] })
      setFailure(answer.kind === 'refused' ? answer.message : undefined)
    })
    return () => {
      current = false
    }
  }, [catalogProvider, operations, probe.settingsNs])
  const catalog = inheritedCatalog?.provider === catalogProvider ? inheritedCatalog?.models : undefined
  const inputDefaults = useMemo(() => new Map(catalog?.map(model => [model.id, model.inputModalities])), [catalog])
  const [candidates, setCandidates] = useState<readonly LlmDiscoveredModel[] | undefined>(undefined)
  const [picked, setPicked] = useState<ReadonlySet<string>>(() => new Set())
  const [candidateQuery, setCandidateQuery] = useState('')
  const [activeCandidate, setActiveCandidate] = useState(0)
  const [listOpen, setListOpen] = useState(true)
  const [expanded, setExpanded] = useState<ReadonlySet<number>>(() => new Set())
  const [seenAttempt, setSeenAttempt] = useState(attempt)
  const failures = modelRowFailures(models)
  if (seenAttempt !== attempt) {
    setSeenAttempt(attempt)
    const failing = new Set<number>()
    failures.forEach((row, index) => {
      if (row.size > 0)
        failing.add(index)
    })
    if (failing.size > 0) {
      setListOpen(true)
      setExpanded(current => new Set([...current, ...failing]))
    }
  }

  const [editing, setEditing] = useState<ReadonlyMap<string, string>>(() => new Map())

  const bufferKey = (index: number, field: CapacityField): string => `${String(index)}:${field}`

  const capacityText = (model: ModelDraft, index: number, field: CapacityField): string =>
    editing.get(bufferKey(index, field)) ?? capacitySpelling(numberOf(model, field))

  const reindexOnRemove = (
    current: ReadonlyMap<string, string>,
    index: number,
  ): Map<string, string> => {
    const next = new Map<string, string>()
    for (const [key, value] of current) {
      const at = Number(key.slice(0, key.indexOf(':')))
      if (at === index)
        continue

      next.set(at > index ? key.replace(/^\d+/, String(at - 1)) : key, value)
    }
    return next
  }

  const toggleExpanded = (index: number): void => {
    setExpanded((current) => {
      const next = new Set(current)
      if (!next.delete(index))
        next.add(index)
      return next
    })
  }

  const movedTo = (from: number, to: number, at: number): number => {
    if (at === from)
      return to
    if (from < to)
      return at > from && at <= to ? at - 1 : at
    return at >= to && at < from ? at + 1 : at
  }

  const moveRows = (from: number, to: number): void => {
    if (from === to)
      return
    const order = [...models]
    const moved = order.splice(from, 1)
    order.splice(to, 0, ...moved)
    setExpanded((current) => {
      const next = new Set<number>()
      for (const at of current)
        next.add(movedTo(from, to, at))
      return next
    })
    setEditing((current) => {
      const next = new Map<string, string>()
      for (const [key, text] of current) {
        const at = Number(key.slice(0, key.indexOf(':')))
        next.set(key.replace(/^\d+/, String(movedTo(from, to, at))), text)
      }
      return next
    })
    onChange(order)
  }

  const dragOrders = useModelRowDrag(models.length, moveRows, disabled)

  const reset = (): void => {
    setEditing(new Map())
    setExpanded(new Set())
    props.onReset?.()
  }

  const patch = (index: number, next: Record<string, unknown>): void => {
    onChange(models.map((model, at) => {
      if (at !== index)
        return model

      const cleared = new Set(
        Object.entries(next).filter(([, value]) => value === undefined || value === '').map(([key]) => key),
      )
      return Object.fromEntries(
        Object.entries({ ...model, ...next }).filter(([key]) => !cleared.has(key)),
      )
    }))
  }

  const fillPreset = (index: number, id: string): void => {
    const trimmed = id.trim()
    if (trimmed.length === 0)
      return
    void loadPresets().then(() => {
      const current = models[index]
      if (current === undefined)
        return
      const next = applyPresetDefaults(current, trimmed, modelPresets.table)
      if (next !== current)
        onChange(models.map((row, at) => at === index ? next : row))
    })
  }

  const editCapacity = (index: number, field: CapacityField, text: string): void => {
    setEditing(current => new Map(current).set(bufferKey(index, field), text))
    patch(index, { [field]: parseCapacity(text) })
  }

  const fetchModels = async (): Promise<void> => {
    setBusy(true)
    setFailure(undefined)
    try {
      const answer = await operations.discoverModels(probe.settingsNs, {
        ...probe.provider === undefined ? {} : { provider: probe.provider },
        ...probe.baseURL === undefined || probe.baseURL.length === 0 ? {} : { baseURL: probe.baseURL },
        ...probe.api === undefined ? {} : { api: probe.api },
        ...probe.apiKey === undefined ? {} : { apiKey: probe.apiKey },
      })
      if (answer.kind === 'refused') {
        setFailure(answer.message)
        return
      }
      const found = answer.models
      if (catalogProvider !== undefined)
        setInheritedCatalog({ provider: catalogProvider, models: found })
      if (found.length === 0) {
        setFailure(t('fetchEmpty'))
        return
      }

      const known = new Set(models.map(model => textOf(model, 'id')))
      setCandidateQuery('')
      setCandidates(found)
      setPicked(new Set(found.filter(model => !known.has(model.id)).map(model => model.id)))
    }
    finally {
      setBusy(false)
    }
  }

  const closePicker = (): void => {
    setCandidates(undefined)
    setPicked(new Set())
    setCandidateQuery('')
  }

  const adoptPicked = (): void => {
    if (candidates === undefined)
      return
    closePicker()
    void loadPresets().then(() => {
      const byId = new Map(models.map(model => [textOf(model, 'id'), model]))
      for (const candidate of candidates) {
        if (!picked.has(candidate.id))
          continue

        byId.set(candidate.id, byId.get(candidate.id) ?? adopt(candidate, modelPresets.table))
      }
      onChange([...byId.values()])
    })
  }

  const toggle = (id: string): void => {
    setPicked((current) => {
      const next = new Set(current)
      if (!next.delete(id))
        next.add(id)
      return next
    })
  }

  const candidateIndex = useMemo(
    () => new TextSearchIndex(candidates ?? [], candidate => ({ fuzzy: [candidate.id, candidate.name] })),
    [candidates],
  )
  const visibleCandidates = candidateIndex.search(candidateQuery)
  const activeCandidateIndex = Math.min(activeCandidate, Math.max(visibleCandidates.length - 1, 0))
  const candidateRowsRef = useRef(new Map<string, HTMLLIElement>())
  const allVisibleCandidatesPicked = visibleCandidates.length > 0
    && visibleCandidates.every(candidate => picked.has(candidate.id))

  const toggleVisibleCandidates = (): void => {
    setPicked((current) => {
      const next = new Set(current)
      // 只增删可见项：过滤后的可见集合可能远小于已选集合，整体重置会误清看不见的已选项
      if (visibleCandidates.every(candidate => next.has(candidate.id))) {
        for (const candidate of visibleCandidates) next.delete(candidate.id)
        return next
      }
      for (const candidate of visibleCandidates) next.add(candidate.id)
      return next
    })
  }

  const revealCandidate = (id: string | undefined): void => {
    if (id === undefined)
      return
    candidateRowsRef.current.get(id)?.scrollIntoView({ block: 'nearest' })
  }

  const moveCandidate = (event: KeyboardEvent<HTMLInputElement>): void => {
    if (event.nativeEvent.isComposing)
      return
    if (event.key === 'Escape') {
      event.preventDefault()
      closePicker()
      return
    }
    const last = visibleCandidates.length - 1
    if (last < 0)
      return
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      const step = event.key === 'ArrowDown' ? 1 : -1
      const next = (activeCandidateIndex + step + visibleCandidates.length) % visibleCandidates.length
      setActiveCandidate(next)
      revealCandidate(visibleCandidates[next]?.id)
      return
    }
    if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault()
      const next = event.key === 'Home' ? 0 : last
      setActiveCandidate(next)
      revealCandidate(visibleCandidates[next]?.id)
      return
    }
    if (event.key === 'Enter' && visibleCandidates[activeCandidateIndex] !== undefined) {
      event.preventDefault()
      toggle(visibleCandidates[activeCandidateIndex].id)
    }
  }

  const askable = probe.provider !== undefined || (probe.baseURL !== undefined && probe.baseURL.length > 0)
  const target = {
    settingsNs: probe.settingsNs,
    profilePath: [],
    ...probe.provider === undefined ? {} : { provider: probe.provider },
    ...probe.baseURL === undefined ? {} : { baseURL: probe.baseURL },
    ...probe.api === undefined ? {} : { api: probe.api },
    ...probe.apiKey === undefined ? {} : { apiKey: probe.apiKey },
    ...probe.headers === undefined ? {} : { headers: probe.headers },
  }
  return (
    <FoldSection
      title={t('models')}
      open={listOpen}
      onToggle={setListOpen}
      {...props.collapsible === false ? { collapsible: false } : {}}
      status={props.overridden === undefined
        ? undefined
        : (
            <>
              <span className={styles.foldMeta}>
                {props.overridden ? t('modelsCustomized') : t('modelsInherited')}
              </span>
              {props.overridden === true && props.onReset !== undefined
                ? (
                    <button
                      type="button"
                      className={styles.linkButton}
                      disabled={disabled}
                      onClick={reset}
                    >
                      {t('resetModels')}
                    </button>
                  )
                : null}
            </>
          )}
      actions={(
        <>
          <button
            type="button"
            className={styles.linkButton}
            disabled={disabled || busy || !askable || props.probeBlocked !== undefined}
            title={props.probeBlocked !== undefined
              ? t(props.probeBlocked)
              : askable ? undefined : t('fetchNeedsBaseUrl')}
            onClick={() => { void fetchModels() }}
          >
            {busy ? t('fetching') : t('fetchModels')}
          </button>
          <AutoConfigAllButton
            t={modelExtrasTranslate}
            models={models}
            probe={target}
            operations={operations}
            disabled={disabled}
            onApply={(next) => { onChange([...next]) }}
          />
        </>
      )}
      notice={(
        <>
          {props.listFailure === undefined ? null : <p className={styles.error}>{props.listFailure}</p>}
          {failure === undefined ? null : <p className={styles.error}>{failure}</p>}
        </>
      )}
    >
      {models.length === 0 ? <p className={styles.modelEmpty}>{t('modelsEmpty')}</p> : null}
      <div className={styles.modelList}>
        {models.map((model, index) => (
          <ModelRow
            key={rowKeys[index]}
            rowKey={rowKeys[index] ?? index}
            order={dragOrders[index]}
            model={model}
            position={index + 1}
            inputField="input"
            inputFallback={inputDefaults.get(textOf(model, 'id')) ?? props.defaultInput}
            inputLoading={catalogProvider !== undefined && catalog === undefined}
            expanded={expanded.has(index)}
            failures={seenAttempt > 0 ? failures[index] ?? EMPTY_FAILURES : EMPTY_FAILURES}
            disabled={disabled}
            t={t}
            contextWindow={{
              value: capacityText(model, index, 'contextWindow'),
              placeholder: CAPACITY_HINT.contextWindow,
              onChange: (text) => { editCapacity(index, 'contextWindow', text) },
            }}
            maxTokens={{
              value: capacityText(model, index, 'maxTokens'),
              placeholder: CAPACITY_HINT.maxTokens,
              onChange: (text) => { editCapacity(index, 'maxTokens', text) },
            }}
            onFieldChange={(field, value) => { patch(index, { [field]: value }) }}
            onIdBlur={(value) => { fillPreset(index, value) }}
            onChange={(next) => { onChange(models.map((row, at) => at === index ? next : row)) }}
            onToggle={() => { toggleExpanded(index) }}
            trailing={(
              <ModelFetchConfigButton
                t={modelExtrasTranslate}
                modelId={typeof model.id === 'string' ? model.id : ''}
                models={models}
                probe={target}
                operations={operations}
                disabled={disabled}
                onApply={(next) => { onChange([...next]) }}
              />
            )}
            advanced={(
              <ModelCompatFields
                t={modelExtrasTranslate}
                model={model}
                index={index}
                disabled={disabled}
                templateCompat={probe.api === TEMPLATE_COMPAT_PROTOCOL}
                onPatch={(next) => { patch(index, next) }}
              />
            )}
            onRemove={() => {
              onChange(models.filter((_model, at) => at !== index))
              setExpanded((current) => {
                const next = new Set<number>()
                for (const at of current) {
                  if (at < index)
                    next.add(at)
                  else if (at > index)
                    next.add(at - 1)
                }
                return next
              })
              setEditing(current => reindexOnRemove(current, index))
            }}
          />
        ))}
      </div>
      <button
        type="button"
        className={styles.addModelButton}
        disabled={disabled}
        onClick={() => {
          setExpanded(current => new Set(current).add(models.length))
          onChange([...models, { id: '' }])
        }}
      >
        <Plus width={14} height={14} />
        {t('addModel')}
      </button>
      <Modal
        open={candidates !== undefined}
        onClose={closePicker}
        title={t('fetchTitle')}
        closeLabel={t('close')}
        description={t('fetchDescription')}
        className={styles.fetchDialog as string}
        footer={(
          <>
            <Button variant="outline" onClick={closePicker}>{t('cancel')}</Button>
            <Button variant="outline" onClick={adoptPicked}>{t('fetchAdopt')}</Button>
          </>
        )}
      >
        <div className={styles.candidateToolbar}>
          <input
            className={`${styles.input} ${styles.candidateSearch}`}
            type="search"
            value={candidateQuery}
            placeholder={t('fetchSearch')}
            aria-label={t('fetchSearch')}
            onChange={(event) => {
              setCandidateQuery(event.target.value)
              setActiveCandidate(0)
            }}
            onKeyDown={moveCandidate}
          />
          <Button
            variant="ghost"
            size="sm"
            disabled={visibleCandidates.length === 0}
            onClick={toggleVisibleCandidates}
          >
            {t(allVisibleCandidatesPicked ? 'fetchDeselectAll' : 'fetchSelectAll')}
          </Button>
        </div>
        {visibleCandidates.length === 0
          ? <p className={styles.candidateEmpty} role="status">{t('fetchNoMatches')}</p>
          : (
              <ul className={styles.candidateList}>
                {visibleCandidates.map((candidate, index) => (
                  <li
                    key={candidate.id}
                    className={index === activeCandidateIndex
                      ? `${styles.candidate} ${styles.candidateActive}`
                      : styles.candidate}
                    ref={(node) => {
                      if (node === null)
                        candidateRowsRef.current.delete(candidate.id)
                      else
                        candidateRowsRef.current.set(candidate.id, node)
                    }}
                  >
                    <label className={styles.candidateLabel}>
                      <input
                        type="checkbox"
                        checked={picked.has(candidate.id)}
                        onChange={() => { toggle(candidate.id) }}
                      />

                      <span className={styles.candidateId} title={candidate.name ?? candidate.id}>{candidate.id}</span>
                    </label>
                  </li>
                ))}
              </ul>
            )}
      </Modal>
    </FoldSection>
  )
}
