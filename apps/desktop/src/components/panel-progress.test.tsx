// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { Panel } from './panel'

afterEach(cleanup)

function fillWidthPercent(bar: HTMLElement): string {
  return (bar.firstElementChild as HTMLElement).style.width
}

describe('panel.Progress 宽度与数字一致', () => {
  it.each([0, 3, 21, 49.5, 50, 87.6, 100])('%s%% 的宽度、无障碍值与数字取同一整数', (percentage) => {
    render(<Panel.Progress percentage={percentage} />)

    const expected = `${Math.round(percentage)}%`
    const bar = screen.getByRole('progressbar')
    expect(fillWidthPercent(bar)).toBe(expected)
    expect(bar.getAttribute('aria-valuenow')).toBe(String(Math.round(percentage)))
    expect(screen.getByText(`${Math.round(percentage)}%`)).toBeDefined()
  })

  it.each([[-1, '0%'], [-0.5, '0%'], [100.4, '100%'], [250, '100%'], [Number.NaN, '0%']])('%s 收敛为 %s', (percentage, expected) => {
    render(<Panel.Progress percentage={percentage} />)

    const bar = screen.getByRole('progressbar')
    expect(fillWidthPercent(bar)).toBe(expected)
    expect(bar.getAttribute('aria-valuenow')).toBe(expected.slice(0, -1))
    expect(screen.getByText(expected)).toBeDefined()
  })

  it('没有百分比时不渲染进度条，只保留日志', () => {
    render(<Panel.Progress logs={['a log line']} />)

    expect(screen.queryByRole('progressbar')).toBeNull()
    expect(screen.getByText('a log line')).toBeDefined()
  })

  it('日志默认有边框，传入 logsBorderless 后去掉边框并保留圆角与背景', () => {
    const { container, rerender } = render(<Panel.Progress logs={['a log line']} />)
    const bordered = container.querySelector('[class*="bg-log-bg"]') as HTMLElement
    expect(bordered.className.split(/\s+/)).toContain('border')
    expect(bordered.className).toContain('border-line')

    rerender(<Panel.Progress logs={['a log line']} logsBorderless />)
    const borderless = container.querySelector('[class*="bg-log-bg"]') as HTMLElement
    expect(borderless.className.split(/\s+/)).not.toContain('border')
    expect(borderless.className).not.toContain('border-line')
    expect(borderless.className).toContain('rounded-lg')
    expect(borderless.className).toContain('bg-log-bg')
  })

  it('百分比与日志都缺省时不渲染任何内容', () => {
    const { container } = render(<Panel.Progress />)
    expect(container.firstElementChild).toBeNull()
  })
})
