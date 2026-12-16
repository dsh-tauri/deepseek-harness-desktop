// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { Empty } from './empty'

afterEach(cleanup)

describe('empty', () => {
  it('默认尺寸保持原有提示样式', () => {
    render(<Empty>提示</Empty>)
    const hint = screen.getByText('提示')
    expect(hint.className).toContain('p-3')
    expect(hint.className).toContain('text-xs')
    expect(hint.className).not.toContain('px-2.5')
  })

  it('小尺寸变体收紧内边距与字号', () => {
    render(<Empty size="sm">提示</Empty>)
    const hint = screen.getByText('提示')
    expect(hint.className).toContain('px-2.5')
    expect(hint.className).toContain('py-1.5')
    expect(hint.className).toContain('text-[11px]')
    expect(hint.className).toContain('leading-4')
    expect(hint.className).not.toContain('p-3')
  })
})
