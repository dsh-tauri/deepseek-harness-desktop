import type { RefObject } from 'react'
import { useEffect, useRef } from 'react'

export function useInvalidFocus(attempt: number): RefObject<HTMLDivElement | null> {
  const cardRef = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (attempt > 0)
      cardRef.current?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus()
  }, [attempt])
  return cardRef
}
