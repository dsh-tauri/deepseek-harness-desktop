import type { DragEvent, ReactNode } from 'react'
import type { DropHalf, ModelRowOrder } from '../hooks/use-model-row-drag.ts'
import type { DeepSeekModelDraft, ModelFailureField } from './DeepSeekModelsEditor.tsx'
import type { ModelsKey } from './locales.ts'
import { ChevronDown, ChevronRight, EllipsisVertical, TrashBin } from 'dsh-tauri-ui/client'
import { useId } from 'react'
import { ModelInputTypes } from './ModelInputTypes.tsx'
import { modelStyles as styles } from './styles.ts'

interface CapacityInput {
  value: string
  placeholder: string
  onChange: (value: string) => void
  onBlur?: () => void
}

interface ModelRowProps {
  model: DeepSeekModelDraft
  rowKey: string | number
  position: number
  order: ModelRowOrder
  inputField: 'inputModalities' | 'input'
  inputFallback?: readonly string[] | undefined
  inputLoading?: boolean
  expanded: boolean
  failures: ReadonlyMap<ModelFailureField, ModelsKey>
  disabled: boolean
  t: (key: ModelsKey) => string
  contextWindow: CapacityInput
  maxTokens: CapacityInput
  onFieldChange: (field: 'id' | 'name', value: string | undefined) => void
  onIdBlur?: (value: string) => void
  onChange: (model: DeepSeekModelDraft) => void
  onToggle: () => void
  onRemove: () => void
  trailing?: ReactNode
  advanced?: ReactNode
}

function rowHalf(event: DragEvent<HTMLElement>): DropHalf {
  const rect = event.currentTarget.getBoundingClientRect()
  return event.clientY < rect.top + rect.height / 2 ? 'before' : 'after'
}

function textOf(model: DeepSeekModelDraft, field: 'id' | 'name'): string {
  const value = model[field]
  return typeof value === 'string' ? value : ''
}

// 折叠时整行即拖拽源，展开后输入框需要光标与选区
export function ModelRow(props: ModelRowProps): ReactNode {
  const { model, position, t, disabled, failures } = props
  const rowId = useId()
  const refusal = (field: ModelFailureField): { input: { 'aria-invalid'?: true, 'aria-describedby'?: string }, reason: ReactNode } => {
    const key = failures.get(field)
    if (key === undefined)
      return { input: {}, reason: null }
    const id = `${rowId}-${field}`
    return {
      input: { 'aria-invalid': true, 'aria-describedby': id },
      reason: <span id={id} className={styles.error}>{t(key)}</span>,
    }
  }
  const draggable = !props.expanded && !disabled
  const modelField = (field: 'id' | 'name'): ReactNode => (
    <label className={styles.modelField} key={field}>
      <input
        className={styles.input}
        type="text"
        value={textOf(model, field)}
        placeholder={t(field === 'id' ? 'modelId' : 'modelName')}
        aria-label={`${t(field === 'id' ? 'modelId' : 'modelName')} ${String(position)}`}
        disabled={disabled}
        {...refusal(field).input}
        onChange={(event) => {
          const value = event.target.value
          props.onFieldChange(field, field === 'name' && value === '' ? undefined : value)
        }}
        onBlur={field === 'id' ? event => props.onIdBlur?.(event.target.value) : undefined}
      />
      {refusal(field).reason}
    </label>
  )
  const id = textOf(model, 'id')
  const name = textOf(model, 'name')
  return (
    <div
      className={styles.modelEntry}
      data-row-key={String(props.rowKey)}
      data-invalid={failures.size > 0 || undefined}
      data-dragging={props.order.dragging || undefined}
      data-drop-target={props.order.dragging ? undefined : props.order.target}
      draggable={draggable || undefined}
      onDragStart={draggable
        ? (event) => {
            event.dataTransfer.effectAllowed = 'move'
            event.dataTransfer.setData('application/x-dsh-model-order', String(position))
            props.order.onStart()
          }
        : undefined}
      onDragEnd={() => { props.order.onEnd() }}
      onDragOver={(event) => {
        if (!props.order.canDrop)
          return
        event.preventDefault()
        event.dataTransfer.dropEffect = 'move'
        props.order.onOver(rowHalf(event))
      }}
      onDragLeave={(event) => {
        if (event.currentTarget.contains(event.relatedTarget as Node | null))
          return
        props.order.onLeave()
      }}
      onDrop={(event) => {
        if (!props.order.canDrop)
          return
        event.preventDefault()
        props.order.onDrop(rowHalf(event))
      }}
    >
      {draggable
        ? <span className={styles.modelGrip} aria-hidden="true"><EllipsisVertical width={16} height={16} /></span>
        : null}
      <div className={styles.modelRow}>
        {props.expanded
          ? (
              <>
                {modelField('id')}
                {modelField('name')}
              </>
            )
          : (
              // 指针快捷方式，键盘与读屏通过旁边的按钮展开
              <div className={styles.modelSummary} onClick={props.onToggle}>
                <span className={styles.modelSummaryId} data-unnamed={id.length === 0 || undefined}>
                  {id.length === 0 ? t('modelId') : id}
                </span>
                {name.length === 0
                  ? null
                  : (
                      <>
                        {' '}
                        <span className={styles.modelSummaryName}>{name}</span>
                      </>
                    )}
              </div>
            )}
        {props.trailing}
        <button
          type="button"
          className={styles.iconButton}
          aria-label={`${t('modelAdvanced')} ${String(position)}`}
          aria-expanded={props.expanded}
          title={t('modelAdvanced')}
          onClick={(event) => {
            event.currentTarget.focus()
            props.onToggle()
          }}
        >
          {props.expanded ? <ChevronDown width={14} height={14} /> : <ChevronRight width={14} height={14} />}
        </button>
        <button
          type="button"
          className={`${styles.iconButton} ${styles.iconButtonDanger}`}
          aria-label={`${t('removeModel')} ${String(position)}`}
          title={t('removeModel')}
          disabled={disabled}
          onClick={props.onRemove}
        >
          <TrashBin width={14} height={14} />
        </button>
      </div>
      {props.expanded
        ? (
            <div className={styles.modelAdvanced}>
              {(['contextWindow', 'maxTokens'] as const).map(field => (
                <label className={styles.modelField} key={field}>
                  <span className={styles.modelFieldLabel}>{t(field)}</span>
                  <input
                    className={styles.input}
                    type="text"
                    inputMode="numeric"
                    value={props[field].value}
                    placeholder={props[field].placeholder}
                    aria-label={`${t(field)} ${String(position)}`}
                    disabled={disabled}
                    {...refusal(field).input}
                    onChange={(event) => { props[field].onChange(event.target.value) }}
                    onBlur={props[field].onBlur}
                  />
                  {refusal(field).reason}
                </label>
              ))}
              <ModelInputTypes
                model={model}
                field={props.inputField}
                position={position}
                fallback={props.inputFallback}
                disabled={disabled || props.inputLoading === true}
                t={t}
                onChange={props.onChange}
              />
              {props.advanced}
            </div>
          )
        : null}
    </div>
  )
}
