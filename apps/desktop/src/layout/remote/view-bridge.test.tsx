// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { RemoteViewBridge } from './view-bridge'

const remote = {
  machines: [],
  activeId: null,
  activeTunnelUrl: '',
  available: true,
  enabled: true,
  pendingId: 'm1',
  connectFailed: null,
  connectTrail: [],
  connectLog: [],
  connectDismissed: false,
  switchTo: vi.fn(),
  backToLocal: vi.fn(),
  disconnect: vi.fn(),
  dismissConnect: vi.fn(),
}

vi.mock('@/hooks/use-remote', () => ({
  useRemote: () => remote,
  remoteViewOf: () => ({ url: '', tint: null }),
  dotClassOf: () => '',
}))

vi.mock('./connect-dialog', () => ({
  ConnectDialog: ({ remote: passed }: { remote: unknown }) => (
    <div data-testid="connect-dialog">{passed === remote ? 'same-remote' : 'other-remote'}</div>
  ),
}))

vi.mock('./switch-dialog', () => ({
  RemoteSwitchDialog: ({ open }: { open: boolean }) => (
    <div data-testid="switch-dialog">{open ? 'open' : 'closed'}</div>
  ),
}))

afterEach(cleanup)

describe('remote view bridge', () => {
  it('mounts the connect dialog with the same remote state', () => {
    render(<RemoteViewBridge onChange={vi.fn()} open onClose={vi.fn()} onManage={vi.fn()} onSync={vi.fn()} />)
    expect(screen.getByTestId('connect-dialog').textContent).toBe('same-remote')
  })

  it('keeps the switch dialog controlled by open', () => {
    render(<RemoteViewBridge onChange={vi.fn()} open={false} onClose={vi.fn()} onManage={vi.fn()} onSync={vi.fn()} />)
    expect(screen.getByTestId('switch-dialog').textContent).toBe('closed')
  })
})
