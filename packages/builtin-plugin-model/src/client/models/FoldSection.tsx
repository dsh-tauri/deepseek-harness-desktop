import type { ReactNode } from 'react'
import { ChevronDown, ChevronRight } from 'dsh-tauri-ui/client'
import { useId } from 'react'
import { modelStyles as styles } from './styles.ts'

interface FoldSectionProps {
  title: string
  open: boolean
  collapsible?: boolean
  status?: ReactNode
  actions?: ReactNode
  notice?: ReactNode
  onToggle: (open: boolean) => void
  children: ReactNode
}

export function FoldSection(props: FoldSectionProps): ReactNode {
  const bodyId = useId()
  const shown = props.collapsible === false || props.open
  return (
    <section className={styles.fold} aria-label={props.title}>
      <div className={styles.foldHead}>
        {props.collapsible === false
          ? <span className={styles.foldTitle}>{props.title}</span>
          : (
              <button
                type="button"
                className={styles.foldToggle}
                aria-expanded={props.open}
                aria-controls={bodyId}
                onClick={() => { props.onToggle(!props.open) }}
              >
                {props.title}
                {props.open ? <ChevronDown width={14} height={14} /> : <ChevronRight width={14} height={14} />}
              </button>
            )}
        {props.status}
        {props.actions === undefined ? null : <span className={styles.foldActions}>{props.actions}</span>}
      </div>
      {props.notice}
      <div id={bodyId} className={styles.foldBody} hidden={!shown}>{props.children}</div>
    </section>
  )
}
