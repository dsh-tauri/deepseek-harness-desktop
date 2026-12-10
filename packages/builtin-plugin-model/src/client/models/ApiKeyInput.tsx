import type { InputHTMLAttributes, ReactNode } from 'react'
import type { en } from './locales.ts'
import { useState } from 'react'
import { modelStyles as styles } from './styles.ts'

const EYE_CONTOUR = 'M1.5 8C2.9 5.25 5.25 3.5 8 3.5C10.75 3.5 13.1 5.25 14.5 8C13.1 10.75 10.75 12.5 8 12.5C5.25 12.5 2.9 10.75 1.5 8Z'
const EYE_PATH = `${EYE_CONTOUR}M10 8C10 9.1 9.1 10 8 10C6.9 10 6 9.1 6 8C6 6.9 6.9 6 8 6C9.1 6 10 6.9 10 8Z`
const EYE_OFF_PATH = `${EYE_CONTOUR}M2.5 2.5L13.5 13.5`
const PENCIL_PATH = 'M10.8 2.6a1.6 1.6 0 0 1 2.6 2.6L5 13.6H2.4V11L10.8 2.6ZM9.2 4.2l2.6 2.6'
const MASK = '•'
const SAVED_KEY_MASK = MASK.repeat(8)

interface ApiKeyInputProps extends Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'type' | 'className' | 'autoComplete' | 'onBlur' | 'onKeyDown' | 'aria-invalid'> {
  /** 未保存的输入值。 */
  readonly value: string
  /** 已保存的密钥；清除已暂存时不再传入。 */
  readonly saved?: {
    readonly masked: string | undefined
    readonly clear?: () => void
  }
  /** 草稿是否校验失败。失败的草稿在失焦后留在输入框里。 */
  readonly invalid?: boolean
  readonly t: (key: keyof typeof en) => string
}

export function ApiKeyInput({ value, saved, invalid = false, t, ...props }: ApiKeyInputProps): ReactNode {
  const [mode, setMode] = useState<'readOnly' | 'editing' | 'returned'>('readOnly')
  const [revealedValue, setRevealedValue] = useState<string | undefined>()
  if (saved !== undefined && mode !== 'editing') {
    const { clear } = saved
    return (
      <div className={styles.keyDisplay}>
        <span className={styles.keyDisplayValue}>
          {value === ''
            ? saved.masked ?? SAVED_KEY_MASK
            : MASK.repeat(Array.from(value.trim()).length)}
        </span>
        <button
          type="button"
          className={styles.iconButton}
          aria-label={t('keyReplace')}
          title={t('keyReplace')}
          autoFocus={mode === 'returned'}
          disabled={props.disabled}
          onClick={() => { setMode('editing') }}
        >
          <svg width={14} height={14} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.3} strokeLinecap="round" aria-hidden="true">
            <path d={PENCIL_PATH} />
          </svg>
        </button>
        {clear === undefined
          ? null
          : (
              <button
                type="button"
                className={`${styles.iconButton} ${styles.iconButtonDanger}`}
                aria-label={t('keyClear')}
                title={t('keyClear')}
                disabled={props.disabled}
                onClick={() => {
                  // 替换行卸载后，焦点落到随后的输入框上
                  setMode('editing')
                  clear()
                }}
              >
                <svg width={14} height={14} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.3} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M2.5 4h11M5.5 4V2.5H10.5V4M4 4l.6 9.5h6.8L12 4" />
                </svg>
              </button>
            )}
      </div>
    )
  }
  const canReveal = value.length > 0 && props.disabled !== true
  const revealed = canReveal && revealedValue === value
  const settles = saved !== undefined && !invalid
  const leave = (next: 'readOnly' | 'returned'): void => {
    setRevealedValue(undefined)
    setMode(next)
  }
  return (
    <div
      className={styles.keyInput}
      onBlur={(event) => {
        // 输入框失焦或回车后，通过校验的草稿回到只读；窗口失焦则保留输入，便于回来粘贴
        if (!settles || event.currentTarget.contains(event.relatedTarget) || !document.hasFocus())
          return
        leave('readOnly')
      }}
    >
      <input
        {...props}
        className={`${styles.input} ${canReveal ? styles.keyInputFilled : ''}`}
        type={revealed ? 'text' : 'password'}
        autoComplete="new-password"
        value={value}
        placeholder={saved === undefined ? props.placeholder : t('keyReplacementPlaceholder')}
        aria-invalid={invalid}
        autoFocus={mode === 'editing' || props.autoFocus === true}
        onKeyDown={(event) => {
          if (event.key !== 'Enter' || event.nativeEvent.isComposing || !settles)
            return
          event.preventDefault()
          leave('returned')
        }}
        onChange={(event) => {
          setRevealedValue(undefined)
          props.onChange?.(event)
        }}
      />
      {!canReveal
        ? null
        : (
            <button
              type="button"
              className={styles.keyToggle}
              aria-label={t(revealed ? 'keyHide' : 'keyReveal')}
              aria-pressed={revealed}
              // Safari 点击按钮不夺焦，输入框会误以为焦点离开了字段
              onMouseDown={(event) => { event.preventDefault() }}
              onClick={() => { setRevealedValue(revealed ? undefined : value) }}
            >
              <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.3} strokeLinecap="round" aria-hidden="true">
                <path d={revealed ? EYE_OFF_PATH : EYE_PATH} />
              </svg>
            </button>
          )}
    </div>
  )
}
