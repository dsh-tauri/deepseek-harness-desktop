import type { ReactNode } from 'react'
import type { en } from './locales.ts'
import { Plus } from 'dsh-tauri-ui/client'
import { useState } from 'react'
import { useModelRowDrag } from '../hooks/use-model-row-drag'
import { useModelRowKeys } from '../hooks/use-model-row-keys'
import { FoldSection } from './FoldSection.tsx'
import { ModelRow } from './ModelRow.tsx'
import { modelStyles as styles } from './styles.ts'

export type DeepSeekModelDraft = Record<string, unknown>

type CatalogField = 'id' | 'name' | 'contextWindow' | 'maxTokens'

type CapacityField = 'contextWindow' | 'maxTokens'

export type ModelFailureField = 'id' | 'name' | 'contextWindow' | 'maxTokens'

export type ModelRowFailures = ReadonlyMap<ModelFailureField, DeepSeekModelsValidationFailure['key']>

const EMPTY_FAILURES: ModelRowFailures = new Map()

function rowOf(key: string): number {
  return Number(key.slice(0, key.indexOf(':')))
}

const CAPACITY_PATTERN = /^(\d+(?:\.\d+)?)([km])?$/i

const CAPACITY_SCALE = { k: 1_000, m: 1_000_000 } as const

export function parseCapacity(text: string): number | undefined {
  const trimmed = text.trim()
  if (trimmed.length === 0)
    return undefined
  const match = CAPACITY_PATTERN.exec(trimmed)
  if (match === null)
    return Number.NaN
  const suffix = match[2]?.toLowerCase()
  const scale = suffix === 'k' || suffix === 'm' ? CAPACITY_SCALE[suffix] : 1
  const scaled = Number(match[1]) * scale

  const rounded = Math.round(scaled)
  return Math.abs(scaled - rounded) < 1e-6 ? rounded : scaled
}

export function formatCapacity(value: number): string {
  if (!Number.isInteger(value) || value <= 0)
    return String(value)
  if (value % CAPACITY_SCALE.m === 0)
    return `${String(value / CAPACITY_SCALE.m)}M`
  if (value % CAPACITY_SCALE.k === 0)
    return `${String(value / CAPACITY_SCALE.k)}K`
  return String(value)
}

export interface DeepSeekModelsValidationFailure {
  index: number
  key: 'modelIdRequired' | 'modelIdDuplicate' | 'modelNameInvalid' | 'modelContextInvalid'
    | 'modelMaxTokensInvalid'
}

export function modelDrafts(value: unknown): DeepSeekModelDraft[] {
  if (!Array.isArray(value))
    return []
  return value.map(entry =>
    typeof entry === 'object' && entry !== null && !Array.isArray(entry)
      ? entry as DeepSeekModelDraft
      : {})
}

// 每行按适配器约束逐字段报错，便于在字段旁标出原因
export function modelRowFailures(value: unknown): ModelRowFailures[] {
  const seen = new Set<string>()
  return modelDrafts(value).map((model) => {
    const failures = new Map<ModelFailureField, DeepSeekModelsValidationFailure['key']>()
    const id = model.id
    const trimmed = typeof id === 'string' ? id.trim() : ''
    if (trimmed.length === 0)
      failures.set('id', 'modelIdRequired')
    else if (seen.has(trimmed))
      failures.set('id', 'modelIdDuplicate')
    else seen.add(trimmed)
    const name = model.name
    if (name !== undefined && (typeof name !== 'string' || name.length === 0))
      failures.set('name', 'modelNameInvalid')
    const contextWindow = model.contextWindow
    if (contextWindow !== undefined
      && (typeof contextWindow !== 'number' || !Number.isInteger(contextWindow) || contextWindow <= 0)) {
      failures.set('contextWindow', 'modelContextInvalid')
    }
    const maxTokens = model.maxTokens
    if (maxTokens !== undefined
      && (typeof maxTokens !== 'number' || !Number.isInteger(maxTokens) || maxTokens <= 0)) {
      failures.set('maxTokens', 'modelMaxTokensInvalid')
    }
    return failures
  })
}

export function validateDeepSeekModels(value: unknown): DeepSeekModelsValidationFailure | undefined {
  if (value === undefined)
    return undefined
  for (const [index, failures] of modelRowFailures(value).entries()) {
    const key = failures.values().next().value
    if (key !== undefined)
      return { index, key }
  }
  return undefined
}

export interface DeepSeekModelsEditorProps {
  models: readonly DeepSeekModelDraft[]
  overridden: boolean
  defaultContextWindow: number | undefined
  defaultMaxTokens: number | undefined
  attempt?: number
  t: (key: keyof typeof en) => string
  disabled: boolean
  onChange: (models: DeepSeekModelDraft[]) => void
  onReset: () => void
}

export function DeepSeekModelsEditor(props: DeepSeekModelsEditorProps): ReactNode {
  const attempt = props.attempt ?? 0
  const rowKeys = useModelRowKeys(props.models)
  const [editing, setEditing] = useState<ReadonlyMap<string, string>>(() => new Map())
  const [expanded, setExpanded] = useState<ReadonlySet<number>>(() => new Set())
  const [listOpen, setListOpen] = useState(true)
  const [seenAttempt, setSeenAttempt] = useState(attempt)
  const failures = modelRowFailures(props.models)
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

  const update = (index: number, key: CatalogField, value: unknown): void => {
    const next = props.models.map((model, at) => {
      if (at !== index)
        return model
      const copy = { ...model }
      if (value === undefined)
        Reflect.deleteProperty(copy, key)
      else copy[key] = value
      return copy
    })
    props.onChange(next)
  }

  const movedTo = (from: number, to: number, at: number): number => {
    if (at === from)
      return to
    if (from < to)
      return at > from && at <= to ? at - 1 : at
    return at >= to && at < from ? at + 1 : at
  }

  const move = (from: number, to: number): void => {
    if (from === to)
      return
    const order = [...props.models]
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
      for (const [key, text] of current)
        next.set(key.replace(/^\d+/, String(movedTo(from, to, rowOf(key)))), text)
      return next
    })
    props.onChange(order)
  }

  const dragOrders = useModelRowDrag(props.models.length, move, props.disabled)

  const remove = (index: number): void => {
    setEditing((current) => {
      const next = new Map<string, string>()
      for (const [key, text] of current) {
        const at = rowOf(key)
        if (at === index)
          continue

        next.set(at > index ? key.replace(/^\d+/, String(at - 1)) : key, text)
      }
      return next
    })
    setExpanded((current) => {
      const next = new Set<number>()
      for (const at of current) {
        if (at === index)
          continue
        next.add(at > index ? at - 1 : at)
      }
      return next
    })
    props.onChange(props.models.filter((_model, at) => at !== index))
  }

  const reset = (): void => {
    setEditing(new Map())
    setExpanded(new Set())
    props.onReset()
  }

  const toggle = (index: number): void => {
    setExpanded((current) => {
      const next = new Set(current)
      if (!next.delete(index))
        next.add(index)
      return next
    })
  }

  const add = (): void => {
    setExpanded(current => new Set(current).add(props.models.length))
    props.onChange([...props.models, { id: '' }])
  }

  const capacityText = (model: DeepSeekModelDraft, index: number, field: CapacityField): string => {
    const typed = editing.get(`${String(index)}:${field}`)
    if (typed !== undefined)
      return typed
    const value = model[field]
    return typeof value === 'number' ? formatCapacity(value) : ''
  }

  const settleCapacity = (index: number, field: CapacityField): void => {
    const key = `${String(index)}:${field}`
    const typed = editing.get(key)
    if (typed === undefined)
      return

    const parsed = parseCapacity(typed)
    if (parsed !== undefined && Number.isNaN(parsed))
      return
    setEditing((current) => {
      const next = new Map(current)
      next.delete(key)
      return next
    })
  }

  const capacityInput = (model: DeepSeekModelDraft, index: number, field: CapacityField, fallback: number | undefined) => ({
    value: capacityText(model, index, field),
    placeholder: fallback === undefined
      ? props.t(field === 'contextWindow' ? 'contextWindowPlaceholder' : 'maxTokensPlaceholder')
      : formatCapacity(fallback),
    onChange: (text: string) => {
      setEditing(current => new Map(current).set(`${String(index)}:${field}`, text))
      update(index, field, parseCapacity(text))
    },
    onBlur: () => { settleCapacity(index, field) },
  })

  return (
    <FoldSection
      title={props.t('models')}
      open={listOpen}
      onToggle={setListOpen}
      status={(
        <>
          <span className={styles.foldMeta}>
            {props.overridden ? props.t('modelsCustomized') : props.t('modelsInherited')}
          </span>
          {props.overridden
            ? (
                <button
                  type="button"
                  className={styles.linkButton}
                  disabled={props.disabled}
                  onClick={reset}
                >
                  {props.t('resetModels')}
                </button>
              )
            : null}
        </>
      )}
    >
      {props.models.length === 0
        ? <p className={styles.modelEmpty}>{props.t('modelsEmpty')}</p>
        : (
            <div className={styles.modelList}>
              {props.models.map((model, index) => (
                <ModelRow
                  key={rowKeys[index]}
                  rowKey={rowKeys[index] ?? index}
                  order={dragOrders[index]}
                  model={model}
                  position={index + 1}
                  inputField="inputModalities"
                  expanded={expanded.has(index)}
                  failures={seenAttempt > 0 ? failures[index] ?? EMPTY_FAILURES : EMPTY_FAILURES}
                  disabled={props.disabled}
                  t={props.t}
                  contextWindow={capacityInput(model, index, 'contextWindow', props.defaultContextWindow)}
                  maxTokens={capacityInput(model, index, 'maxTokens', props.defaultMaxTokens)}
                  onFieldChange={(field, value) => { update(index, field, value) }}
                  onIdBlur={(value) => {
                    const trimmed = value.trim()
                    if (trimmed !== value)
                      update(index, 'id', trimmed)
                  }}
                  onChange={(next) => { props.onChange(props.models.map((row, at) => at === index ? next : row)) }}
                  onToggle={() => { toggle(index) }}
                  onRemove={() => { remove(index) }}
                />
              ))}
            </div>
          )}
      <button
        type="button"
        className={styles.addModelButton}
        disabled={props.disabled}
        onClick={add}
      >
        <Plus width={14} height={14} />
        {props.t('addModel')}
      </button>
    </FoldSection>
  )
}
