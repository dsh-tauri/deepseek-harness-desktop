import type { ReactNode } from 'react'
import { cn } from 'tailwind-variants'

/**
 * 空态 / 内联提示：带边框的浅底小字提示条。
 * 默认 p-3 左对齐，size="sm" 收紧内边距与字号，供紧凑设置行使用。
 */
export interface EmptyProps {
  children?: ReactNode
  className?: string
  size?: 'sm'
}

export function Empty({ children, className, size }: EmptyProps) {
  return (
    <p className={cn(
      'rounded-md border border-line bg-panel2/40 text-muted',
      size === 'sm' ? 'px-2.5 py-1.5 text-[11px] leading-4' : 'p-3 text-xs',
      className,
    )}
    >
      {children}
    </p>
  )
}
