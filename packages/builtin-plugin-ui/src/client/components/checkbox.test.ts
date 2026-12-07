// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { Checkbox } from './checkbox'

afterEach(() => {
  cleanup()
})

describe('checkbox indeterminate', () => {
  it('同步更新原生 input 的 indeterminate 状态并响应勾选', () => {
    const onChange = vi.fn()
    const { rerender } = render(
      createElement(Checkbox, { checked: false, indeterminate: true, onChange }, '全选'),
    )

    const input = screen.getByRole('checkbox') as HTMLInputElement
    expect(input.checked).toBe(false)
    expect(input.indeterminate).toBe(true)

    fireEvent.click(input)
    expect(onChange).toHaveBeenCalledWith(true)

    rerender(createElement(Checkbox, { checked: true, indeterminate: false, onChange }, '全选'))
    expect(input.checked).toBe(true)
    expect(input.indeterminate).toBe(false)
  })
})
