// @vitest-environment jsdom
import type { Remote } from '@/hooks/use-remote'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { RemoteSwitchDialog } from './switch-dialog'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key }),
}))

vi.mock('@heroui/react', () => {
  const Pass = ({ children }: { children?: React.ReactNode }) => <div>{children}</div>
  const Modal = Object.assign(
    ({ children, isOpen }: { children?: React.ReactNode, isOpen?: boolean }) => isOpen ? <div>{children}</div> : null,
    {
      Backdrop: Pass,
      Container: Pass,
      Dialog: ({ children }: { children?: React.ReactNode }) => <div role="dialog">{children}</div>,
      CloseTrigger: () => null,
      Header: Pass,
      Heading: Pass,
      Body: Pass,
      Footer: Pass,
    },
  )
  return {
    Modal,
    Description: Pass,
    Button: ({ children, onPress }: { children?: React.ReactNode, onPress?: () => void }) => (
      <button type="button" onClick={onPress}>{children}</button>
    ),
  }
})

afterEach(cleanup)

function remoteOf(overrides: Partial<Remote> = {}): Remote {
  return {
    machines: [
      { id: 'm1', name: 'alpha', state: 'connected' },
      { id: 'm2', name: 'beta', state: 'disconnected' },
    ],
    activeId: null,
    activeTunnelUrl: '',
    available: true,
    enabled: true,
    pendingId: null,
    switchTo: vi.fn(),
    backToLocal: vi.fn(),
    disconnect: vi.fn(),
    ...overrides,
  } as unknown as Remote
}

describe('remote switch dialog', () => {
  it('switches the current window and closes', () => {
    const remote = remoteOf()
    const onClose = vi.fn()
    render(<RemoteSwitchDialog remote={remote} open onClose={onClose} onManage={vi.fn()} onSync={vi.fn()} />)
    fireEvent.click(screen.getByText('alpha'))
    expect(remote.switchTo).toHaveBeenCalledWith('m1')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('returns to local and closes', () => {
    const remote = remoteOf({ activeId: 'm1' })
    const onClose = vi.fn()
    render(<RemoteSwitchDialog remote={remote} open onClose={onClose} onManage={vi.fn()} onSync={vi.fn()} />)
    fireEvent.click(screen.getByText('remote.local'))
    expect(remote.backToLocal).toHaveBeenCalledTimes(1)
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('stays closed when open is false', () => {
    render(<RemoteSwitchDialog remote={remoteOf()} open={false} onClose={vi.fn()} onManage={vi.fn()} onSync={vi.fn()} />)
    expect(screen.queryByText('remote.local')).toBeNull()
  })
})
