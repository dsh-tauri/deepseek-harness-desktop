// @vitest-environment jsdom
import { expect, it } from 'vitest'
import { mountStyle } from '../utils/style'
import globalStyle, { GLOBAL_STYLE_ID } from './global.cssr'

it('任务、目标和队列共存时，全局样式保留输入框上方的原生间距和栏高', () => {
  const dock = document.createElement('div')
  dock.dataset.slot = 'conversation.input.dock'
  const entries = ['todo', 'goal', 'queue'].map(id => Object.assign(document.createElement('div'), { id }))
  dock.append(...entries)
  document.body.append(dock)

  function layout() {
    const { display, rowGap } = getComputedStyle(dock)
    const bars = entries.map((entry) => {
      const { height, marginBlock, overflow, transform, transition } = getComputedStyle(entry)
      return { height, marginBlock, overflow, transform, transition }
    })
    return { display, rowGap, bars }
  }

  const native = layout()
  const unmount = mountStyle(globalStyle, GLOBAL_STYLE_ID)
  try {
    expect(layout()).toEqual(native)
  }
  finally {
    unmount()
    dock.remove()
  }
})
