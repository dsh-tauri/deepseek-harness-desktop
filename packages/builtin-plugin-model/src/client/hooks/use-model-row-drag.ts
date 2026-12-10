import { useState } from 'react'

export type DropHalf = 'before' | 'after'

export interface ModelRowOrder {
  dragging: boolean
  target: DropHalf | undefined
  canDrop: boolean
  onStart: () => void
  onEnd: () => void
  onOver: (half: DropHalf) => void
  onLeave: () => void
  onDrop: (half: DropHalf) => void
}

interface DragState {
  from: number
  target?: { index: number, half: DropHalf } | undefined
}

export function useModelRowDrag(
  count: number,
  move: (from: number, to: number) => void,
  disabled: boolean,
): readonly ModelRowOrder[] {
  const [drag, setDrag] = useState<DragState>()
  const endDrag = (): void => {
    setDrag(undefined)
  }
  const orders: ModelRowOrder[] = []
  for (let index = 0; index < count; index++) {
    orders.push({
      dragging: drag?.from === index,
      target: drag?.target?.index === index ? drag.target.half : undefined,
      canDrop: !disabled && drag !== undefined,
      onStart: () => { setDrag({ from: index }) },
      onEnd: endDrag,
      onOver: (half) => {
        setDrag(current => current === undefined
          ? current
          : current.target?.index === index && current.target.half === half ? current : { ...current, target: { index, half } })
      },
      onLeave: () => {
        setDrag(current => current?.target?.index === index ? { from: current.from } : current)
      },
      onDrop: (half) => {
        if (drag === undefined) {
          endDrag()
          return
        }
        const insertion = index + (half === 'after' ? 1 : 0)
        move(drag.from, insertion > drag.from ? insertion - 1 : insertion)
        endDrag()
      },
    })
  }
  return orders
}
