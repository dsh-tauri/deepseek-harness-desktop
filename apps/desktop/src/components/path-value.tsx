import type { ComponentPropsWithoutRef, MouseEvent } from 'react'
import { cn } from 'tailwind-variants'
import { writeClipboardText } from '@/utils/clipboard'

const PATH_DISPLAY_LIMIT = 56

export interface PathValueProps extends Omit<ComponentPropsWithoutRef<'button'>, 'children' | 'onClick' | 'type'> {
  path: string
  title?: string
  className?: string
}

function shortenPath(value: string): string {
  if (value.length <= PATH_DISPLAY_LIMIT) {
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
export function PathValue({ path, title, className, ...props }: PathValueProps) {
  async function onCopy(event: MouseEvent<HTMLButtonElement>) {
    event.stopPropagation()
    try {
      await writeClipboardText(path)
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
        'min-w-0 cursor-pointer truncate border-0 bg-transparent p-0 text-left [font:inherit] [color:inherit] hover:underline underline-offset-2',
        className,
      )}
      onClick={onCopy}
    >
      {shortenPath(path)}
    </button>
  )
}
