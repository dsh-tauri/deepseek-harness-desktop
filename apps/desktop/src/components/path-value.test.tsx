// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PathValue } from './path-value'

const mocks = vi.hoisted(() => ({
  writeClipboardText: vi.fn(),
}))

vi.mock('@/utils/clipboard', () => ({ writeClipboardText: mocks.writeClipboardText }))

beforeEach(() => {
  vi.clearAllMocks()
  mocks.writeClipboardText.mockResolvedValue(undefined)
})

afterEach(cleanup)

describe('path-value', () => {
  it('短路径原样展示，并透传标题与测试标识', () => {
    const path = 'C:\\DSH\\node\\node.exe'
    render(<PathValue path={path} title={path} data-testid="path-value" />)

    const button = screen.getByTestId('path-value')
    expect(button.tagName).toBe('BUTTON')
    expect(button.getAttribute('type')).toBe('button')
    expect(button.textContent).toBe(path)
    expect(button.getAttribute('title')).toBe(path)
    expect(button.className).toContain('w-fit')
    expect(button.className).toContain('max-w-full')
    expect(button.classList.contains('w-full')).toBe(false)
  })

  it.each([
    ['G:\\Users\\someone\\AppData\\Local\\Programs\\dsh\\runtime\\user-env\\node.exe', 'G:\\…\\user-env\\node.exe'],
    ['/opt/deepseek-harness/runtime/versions/2026.12/user-env/node', '/…/user-env/node'],
  ])('长路径保留根与最后两段，标题保留完整路径', (path, expected) => {
    render(<PathValue path={path} data-testid="path-value" />)

    const button = screen.getByTestId('path-value')
    expect(button.textContent).toBe(expected)
    expect(button.getAttribute('title')).toBe(path)
  })

  it('点击复制完整路径并阻止事件冒泡', async () => {
    const path = 'G:\\Users\\someone\\AppData\\Local\\Programs\\dsh\\runtime\\user-env\\node.exe'
    const onParentClick = vi.fn()
    render(
      <div onClick={onParentClick}>
        <PathValue path={path} data-testid="path-value" />
      </div>,
    )

    fireEvent.click(screen.getByTestId('path-value'))

    await waitFor(() => expect(mocks.writeClipboardText).toHaveBeenCalledWith(path))
    expect(onParentClick).not.toHaveBeenCalled()
  })

  it('小尺寸变体提前裁剪路径并使用统一的小字样式，仍保留完整路径与复制行为', async () => {
    const path = 'C:/Users/someone/AppData/Local/deepseek-harness/bin'
    render(<PathValue path={path} size="sm" data-testid="path-value" />)

    const button = screen.getByTestId('path-value')
    expect(button.textContent).toBe('C:/…/deepseek-harness/bin')
    expect(button.getAttribute('title')).toBe(path)
    expect(button.className).toContain('font-mono')
    expect(button.className).toContain('text-xs')
    expect(button.className).toContain('leading-4')

    fireEvent.click(button)
    await waitFor(() => expect(mocks.writeClipboardText).toHaveBeenCalledWith(path))
  })
})
