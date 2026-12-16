import type { ComponentPropsWithoutRef, MouseEvent } from 'react'
import { cn } from 'tailwind-variants'

const PATH_DISPLAY_LIMIT = 56
const PATH_DISPLAY_LIMIT_SMALL = 40

export interface PathValueProps extends Omit<ComponentPropsWithoutRef<'button'>, 'children' | 'onClick' | 'onCopy' | 'type'> {
  path: string
  title?: string
  className?: string
  size?: 'sm'
  onCopy?: (path: string) => void | Promise<void>
}

function shortenPath(value: string, limit: number): string {
  if (value.length <= limit) {
    return value
  }
  const separator = value.includes('\\') ? '\\' : '/'
  const parts = value.split(/[\\/]+/).filter(Boolean)
  if (parts.length <= 3) {
    return `${value.slice(0, 26)}…${value.slice(-24)}`
  }
  const isAbsoluteUnix = separator === '/' && value.startsWith('/')
  const root = isAbsoluteUnix ? separator : `${parts[0]}${separator}`
  const segments = isAbsoluteUnix ? parts : parts.slice(1)
  return `${root}…${separator}${segments.slice(-2).join(separator)}`
}

/** 可点击复制完整路径的路径展示按钮 */
export function PathValue({ path, title, className, size, onCopy, ...props }: PathValueProps) {
  async function handleCopy(event: MouseEvent<HTMLButtonElement>) {
    event.stopPropagation()
    try {
      if (onCopy !== undefined)
        await onCopy(path)
      else
        await navigator.clipboard.writeText(path)
    }
    catch (error) {
      console.error('[PathValue] copy path failed:', error)
    }
  }

  return (
    <button
      type="button"
      {...props}
      title={title ?? (path || undefined)}
      className={cn(
        'min-w-0 w-fit max-w-full cursor-pointer truncate border-0 bg-transparent p-0 text-left [font:inherit] [color:inherit] hover:underline underline-offset-2',
        size === 'sm' && 'font-mono text-xs leading-4',
        className,
      )}
      onClick={handleCopy}
    >
      {shortenPath(path, size === 'sm' ? PATH_DISPLAY_LIMIT_SMALL : PATH_DISPLAY_LIMIT)}
    </button>
  )
}
