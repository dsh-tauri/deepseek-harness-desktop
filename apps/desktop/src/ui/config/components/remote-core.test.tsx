// @vitest-environment jsdom
import type { GetApiTauriRemoteCoreCurrentResponse } from '@/apis/remote.types'
import { OverlaysProvider } from '@overlastic/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { createInstance } from 'i18next'
import { I18nextProvider } from 'react-i18next'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import enUS from '@/i18n/locales/en-US.json'
import { RemoteCoreList, RemoteCoreSection } from './remote-core'

const mocks = vi.hoisted(() => ({
  getCoreCurrent: vi.fn(),
  getCoreProfiles: vi.fn(),
  getCoreTasksEvents: vi.fn(),
  getCoreVersions: vi.fn(),
  loadRemoteMachines: vi.fn(),
  postCoreInstall: vi.fn(),
  postCoreSwitch: vi.fn(),
  writeClipboardText: vi.fn(),
  toast: vi.fn(),
}))

vi.mock('@/apis/remote', () => ({
  getCoreCurrent: mocks.getCoreCurrent,
  getCoreProfiles: mocks.getCoreProfiles,
  getCoreTasksEvents: mocks.getCoreTasksEvents,
  getCoreVersions: mocks.getCoreVersions,
  postCoreInstall: mocks.postCoreInstall,
  postCoreSwitch: mocks.postCoreSwitch,
}))
vi.mock('@/hooks/use-remote', () => ({
  dotClassOf: () => 'bg-success',
  loadRemoteMachines: mocks.loadRemoteMachines,
}))
vi.mock('@/utils/clipboard', () => ({
  writeClipboardText: mocks.writeClipboardText,
}))
vi.mock('@/utils/toast', () => ({
  toast: mocks.toast,
}))

type CoreTarget = NonNullable<GetApiTauriRemoteCoreCurrentResponse['item']>
type CoreSlot = Extract<CoreTarget, { availability: 'present' }>['slots'][number]
type UnreadableCoreSlot = Extract<CoreTarget, { availability: 'unreadable' }>['slots'][number]
type TargetState
  = | { availability: 'absent', slots: [] }
    | { availability: 'present', slots: CoreSlot[] }
    | { availability: 'unreadable', error: string, path?: string, slots: UnreadableCoreSlot[] }

const clients = new Set<QueryClient>()
let translations = createInstance()
let dialogsOpened = 0

function remoteCoreUi(machineId: string, client: QueryClient) {
  return (
    <I18nextProvider i18n={translations}>
      <QueryClientProvider client={client}>
        <OverlaysProvider>
          <RemoteCoreList machineId={machineId} />
        </OverlaysProvider>
      </QueryClientProvider>
    </I18nextProvider>
  )
}

function renderRemoteCore(machineId = 'build') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  clients.add(client)
  const view = render(remoteCoreUi(machineId, client))
  return { client, ...view }
}

function renderRemoteCoreSection(machineId = 'build') {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  clients.add(client)
  const view = render(
    <I18nextProvider i18n={translations}>
      <QueryClientProvider client={client}>
        <OverlaysProvider>
          <RemoteCoreSection machineId={machineId} />
        </OverlaysProvider>
      </QueryClientProvider>
    </I18nextProvider>,
  )
  return { client, ...view }
}

function targetOf(machineId: string, target: TargetState): CoreTarget {
  return {
    id: `remote:${machineId}:remote`,
    scope: 'remote',
    machineId,
    remoteProfile: 'remote',
    capabilities: ['listVersions', 'installVersion', 'activate'],
    platforms: ['linux-x64'],
    ...target,
  } as CoreTarget
}

function findDialog() {
  dialogsOpened += 1
  return screen.findByRole('alertdialog')
}

function rowOf(id: string) {
  return screen.getByTestId(`dsh-core-remote-row-${id}`)
}

function taskEvents(taskId: string, terminal: 'success' | 'failed', reason?: string) {
  return {
    items: [
      { taskId, seq: 1, ts: '', state: 'running', stage: 'probe', line: 'working' },
      {
        taskId,
        seq: 2,
        ts: '',
        state: terminal === 'success' ? 'succeeded' : 'failed',
        stage: 'install',
        line: 'done',
        terminal,
        ...reason === undefined ? {} : { reason },
      },
    ],
  }
}

beforeEach(async () => {
  vi.clearAllMocks()
  dialogsOpened = 0
  translations = createInstance()
  await translations.init({
    lng: 'en-US',
    fallbackLng: 'en-US',
    resources: { 'en-US': { translation: enUS } },
    interpolation: { escapeValue: false },
  })
  mocks.loadRemoteMachines.mockResolvedValue({
    enabled: true,
    machines: [
      { id: 'build', name: 'Build box', state: 'connected' },
      { id: 'ops', name: 'Ops box', state: 'disconnected' },
    ],
  })
  mocks.getCoreVersions.mockResolvedValue({
    items: [
      { version: '0.2.6', preview: false },
      { version: '0.2.5-beta.1', preview: true },
      { version: '0.2.4', preview: false },
    ],
  })
  mocks.getCoreProfiles.mockImplementation(async ({ machineId }: { machineId: string }) => ({
    items: [
      { name: 'remote', configured: true },
      { name: `${machineId}-alt`, configured: false },
    ],
  }))
  mocks.getCoreTasksEvents.mockResolvedValue({ items: [] })
  mocks.postCoreInstall.mockResolvedValue({ taskId: 'task-install' })
  mocks.postCoreSwitch.mockResolvedValue({ taskId: 'task-switch' })
})

afterEach(async () => {
  if (dialogsOpened > 0)
    await new Promise<void>(resolve => setTimeout(resolve, 400))
  dialogsOpened = 0
  cleanup()
  for (const client of clients)
    client.clear()
  clients.clear()
  vi.restoreAllMocks()
})

describe('远端核心清单', () => {
  it('keeps downloadable versions visible when the remote has no core yet', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', { availability: 'absent', slots: [] }),
    })
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    expect(await within(list).findByText('Remote core is not installed')).toBeTruthy()
    expect(within(list).getAllByRole('button', { name: 'Switch' })).toHaveLength(3)
    expect(within(list).queryAllByRole('checkbox')).toHaveLength(0)
  })

  it('lists the copy in use, the downloaded copies and the versions still to download', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [
          {
            kind: 'installed',
            slotKey: 'dsh',
            version: '0.2.4',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh',
            active: true,
            removable: false,
            preview: false,
          },
          {
            kind: 'installed',
            slotKey: 'dsh-0.2.5-beta.1-2',
            version: '0.2.5-beta.1',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh-0.2.5-beta.1-2',
            active: false,
            removable: true,
            preview: true,
          },
        ],
      }),
    })
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    expect(await within(list).findByText('0.2.4')).toBeTruthy()
    expect(within(list).getByText('0.2.5-beta.1')).toBeTruthy()
    expect(within(list).getByText('0.2.6')).toBeTruthy()
    expect(within(list).getByText('Active')).toBeTruthy()
    expect(within(list).getByText('not downloaded')).toBeTruthy()
    expect(within(list).getByText('Preview')).toBeTruthy()
    expect(screen.getAllByText('Profile: remote').length).toBeGreaterThan(0)
    expect(within(list).queryByRole('button', { name: 'Uninstall' })).toBeNull()
    expect(within(list).getAllByRole('button', { name: 'Switch' })).toHaveLength(2)
    expect(within(list).queryAllByRole('checkbox')).toHaveLength(0)
  })

  it('offers a switch button only for versions that are not in use', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [{
          kind: 'installed',
          slotKey: 'dsh',
          version: '0.2.4',
          dir: '/home/remote/.dsh-desktop/dependencies/dsh',
          active: true,
          removable: false,
          preview: false,
        }],
      }),
    })
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    const switches = await within(list).findAllByRole('button', { name: 'Switch' })
    expect(switches.length).toBe(2)
  })

  it('groups unsupported copies apart and keeps retired copies in their own group', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [
          {
            kind: 'installed',
            slotKey: 'dsh',
            version: '0.2.4',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh',
            active: true,
            removable: false,
            preview: false,
          },
          {
            kind: 'unsupported',
            slotKey: 'dsh-0.2.1-1',
            version: '0.2.1',
            error: 'REMOTE_DSH_VERSION_UNSUPPORTED',
          },
          {
            kind: 'installed',
            slotKey: 'dsh-0.2.0-1',
            version: '0.2.0',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh-0.2.0-1',
            active: false,
            removable: true,
            preview: false,
          },
        ],
      }),
    })
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    expect(await within(list).findByText('Incompatible versions (1)')).toBeTruthy()
    expect(within(list).getByText('Retired remote versions')).toBeTruthy()
    expect(within(list).getByText('Orphaned')).toBeTruthy()
    expect(within(list).getByText('Unsupported')).toBeTruthy()
  })

  it('copies the path of a remote copy instead of opening a folder', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [{
          kind: 'installed',
          slotKey: 'dsh',
          version: '0.2.4',
          dir: '/home/remote/.dsh-desktop/dependencies/dsh',
          active: true,
          removable: false,
          preview: false,
        }],
      }),
    })
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    const copy = await within(list).findByRole('button', { name: 'Copy path' })
    fireEvent.click(copy)
    expect(mocks.writeClipboardText).toHaveBeenCalledWith('/home/remote/.dsh-desktop/dependencies/dsh')
  })

  it('installs a missing version and then activates it', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [{
          kind: 'installed',
          slotKey: 'dsh',
          version: '0.2.4',
          dir: '/home/remote/.dsh-desktop/dependencies/dsh',
          active: true,
          removable: false,
          preview: false,
        }],
      }),
    })
    mocks.postCoreInstall.mockResolvedValue({ taskId: 'install-1' })
    mocks.postCoreSwitch.mockResolvedValue({ taskId: 'switch-1' })
    mocks.getCoreTasksEvents.mockImplementation(async ({ taskId }: { taskId: string }) =>
      taskEvents(taskId, 'success'))
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    await within(list).findByText('0.2.6')
    fireEvent.click(within(rowOf('version:0.2.6')).getByRole('button', { name: 'Switch' }))

    const dialog = await findDialog()
    expect(within(dialog).getByRole('heading').textContent).toBe('Switch version')
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.postCoreInstall).toHaveBeenCalledWith({ machineId: 'build', version: '0.2.6' }))
    await waitFor(() => expect(mocks.postCoreSwitch).toHaveBeenCalledWith({ machineId: 'build', version: '0.2.6' }))
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Switched to 0.2.6', expect.objectContaining({
      variant: 'accent',
      description: 'Core switched — restarting the service…',
    })))
  })

  it('activates a downloaded version without installing it again', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [
          {
            kind: 'installed',
            slotKey: 'dsh',
            version: '0.2.4',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh',
            active: true,
            removable: false,
            preview: false,
          },
          {
            kind: 'installed',
            slotKey: 'dsh-0.2.5-beta.1-2',
            version: '0.2.5-beta.1',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh-0.2.5-beta.1-2',
            active: false,
            removable: true,
            preview: true,
          },
        ],
      }),
    })
    mocks.postCoreSwitch.mockResolvedValue({ taskId: 'switch-2' })
    mocks.getCoreTasksEvents.mockResolvedValue(taskEvents('switch-2', 'success'))
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    await within(list).findByText('0.2.5-beta.1')
    fireEvent.click(within(rowOf('slot:dsh-0.2.5-beta.1-2')).getByRole('button', { name: 'Switch' }))

    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.postCoreSwitch).toHaveBeenCalledWith({ machineId: 'build', version: '0.2.5-beta.1' }))
    expect(mocks.postCoreInstall).not.toHaveBeenCalled()
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Switched to 0.2.5-beta.1', expect.objectContaining({ variant: 'accent' })))
  })

  it('switches a downloaded version from the row itself but never installs from a row click', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [
          {
            kind: 'installed',
            slotKey: 'dsh',
            version: '0.2.4',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh',
            active: true,
            removable: false,
            preview: false,
          },
          {
            kind: 'installed',
            slotKey: 'dsh-0.2.5-beta.1-2',
            version: '0.2.5-beta.1',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh-0.2.5-beta.1-2',
            active: false,
            removable: true,
            preview: true,
          },
        ],
      }),
    })
    mocks.getCoreTasksEvents.mockResolvedValue(taskEvents('task-switch', 'success'))
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    await within(list).findByText('0.2.6')
    fireEvent.click(within(rowOf('version:0.2.6')).getByText('0.2.6'))
    await Promise.resolve()
    expect(screen.queryByRole('alertdialog')).toBeNull()
    expect(mocks.postCoreInstall).not.toHaveBeenCalled()

    fireEvent.click(within(rowOf('slot:dsh-0.2.5-beta.1-2')).getByText('0.2.5-beta.1'))
    const dialog = await findDialog()
    fireEvent.click(within(dialog).getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(mocks.postCoreSwitch).toHaveBeenCalledWith({ machineId: 'build', version: '0.2.5-beta.1' }))
    expect(list).toBeTruthy()
  })

  it('reports a failed install with the reason from the task', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [{
          kind: 'installed',
          slotKey: 'dsh',
          version: '0.2.4',
          dir: '/home/remote/.dsh-desktop/dependencies/dsh',
          active: true,
          removable: false,
          preview: false,
        }],
      }),
    })
    mocks.postCoreInstall.mockResolvedValue({ taskId: 'install-fail' })
    mocks.getCoreTasksEvents.mockResolvedValue(taskEvents('install-fail', 'failed', 'REMOTE_CORE_INSTALL_FAILED'))
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    await within(list).findByText('0.2.6')
    fireEvent.click(within(rowOf('version:0.2.6')).getByRole('button', { name: 'Switch' }))
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Failed to switch the core', expect.objectContaining({
      variant: 'danger',
      description: 'REMOTE_CORE_INSTALL_FAILED',
    })))
    expect(mocks.postCoreSwitch).not.toHaveBeenCalled()
  })

  it('reports a failed switch with the reason from the task', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'present',
        slots: [
          {
            kind: 'installed',
            slotKey: 'dsh',
            version: '0.2.4',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh',
            active: true,
            removable: false,
            preview: false,
          },
          {
            kind: 'installed',
            slotKey: 'dsh-0.2.5-beta.1-2',
            version: '0.2.5-beta.1',
            dir: '/home/remote/.dsh-desktop/dependencies/dsh-0.2.5-beta.1-2',
            active: false,
            removable: true,
            preview: true,
          },
        ],
      }),
    })
    mocks.postCoreSwitch.mockResolvedValue({ taskId: 'switch-fail' })
    mocks.getCoreTasksEvents.mockResolvedValue(taskEvents('switch-fail', 'failed', 'REMOTE_CORE_SWITCH_FAILED'))
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    await within(list).findByText('0.2.5-beta.1')
    fireEvent.click(within(rowOf('slot:dsh-0.2.5-beta.1-2')).getByRole('button', { name: 'Switch' }))
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))

    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Failed to switch the core', expect.objectContaining({
      variant: 'danger',
      description: 'REMOTE_CORE_SWITCH_FAILED',
    })))
  })

  it('does not allow another switch while one machine is already switching', async () => {
    mocks.getCoreCurrent.mockImplementation(async ({ machineId }: { machineId: string }) => ({
      item: targetOf(machineId, {
        availability: 'present',
        slots: [{
          kind: 'installed',
          slotKey: 'dsh',
          version: '0.2.4',
          dir: `/home/remote/${machineId}/.dsh-desktop/dependencies/dsh`,
          active: true,
          removable: false,
          preview: false,
        }],
      }),
    }))
    mocks.postCoreInstall.mockResolvedValue({ taskId: 'task-pending' })
    mocks.getCoreTasksEvents.mockImplementation(() => new Promise(() => {}))
    const view = renderRemoteCore('build')

    const firstList = await screen.findByTestId('dsh-core-remote-list')
    await within(firstList).findByText('0.2.6')
    fireEvent.click(within(rowOf('version:0.2.6')).getByRole('button', { name: 'Switch' }))
    fireEvent.click(within(await findDialog()).getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(mocks.postCoreInstall).toHaveBeenCalledWith({ machineId: 'build', version: '0.2.6' }))
    await waitFor(() => expect(mocks.getCoreTasksEvents).toHaveBeenCalledWith({ taskId: 'task-pending' }))

    view.rerender(remoteCoreUi('ops', view.client))
    await waitFor(() => expect(mocks.getCoreCurrent).toHaveBeenCalledWith({ machineId: 'ops' }))
    const secondList = await screen.findByTestId('dsh-core-remote-list')
    const switches = within(secondList).getAllByRole('button', { name: 'Switch' })
    expect(switches.every(button =>
      (button as HTMLButtonElement).disabled
      || button.getAttribute('aria-disabled') === 'true'
      || button.getAttribute('data-disabled') === 'true')).toBe(true)
    fireEvent.click(switches[0])
    expect(mocks.postCoreInstall).toHaveBeenCalledTimes(1)
    expect(firstList).toBeTruthy()
  })

  it('hides switch actions when the remote cannot activate a version', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: {
        ...targetOf('build', { availability: 'absent', slots: [] }),
        capabilities: ['listVersions', 'installVersion'],
      },
    })
    renderRemoteCore()

    const list = await screen.findByTestId('dsh-core-remote-list')
    await within(list).findByText('Remote core is not installed')
    expect(within(list).queryAllByRole('button', { name: 'Switch' })).toHaveLength(0)
  })

  it('reports an unreadable target instead of an empty list', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', {
        availability: 'unreadable',
        error: 'REMOTE_DSH_PACKAGE_UNREADABLE: permission denied',
        slots: [],
      }),
    })
    renderRemoteCore()

    expect(await screen.findByText('Remote core information is unavailable')).toBeTruthy()
    expect(screen.getByText('REMOTE_DSH_PACKAGE_UNREADABLE: permission denied')).toBeTruthy()
  })
})

describe('远端核心面板', () => {
  it('lists the cores of the machine the window is attached to', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', { availability: 'absent', slots: [] }),
    })
    renderRemoteCoreSection('build')

    const section = await screen.findByTestId('dsh-core-remote-section')
    expect(within(section).getByText('Harness Core')).toBeTruthy()
    expect(within(section).getByText('Manage the core copies on the selected remote machine: install a version that is not downloaded yet, or switch the running version.')).toBeTruthy()
    expect(await within(section).findByText('Build box')).toBeTruthy()
    expect(await within(section).findByTestId('dsh-core-remote-list')).toBeTruthy()
    expect(mocks.getCoreCurrent).toHaveBeenCalledWith({ machineId: 'build' })
    expect(mocks.getCoreProfiles).toHaveBeenCalledWith({ machineId: 'build' })
  })

  it('refetches the remote core data from the panel header', async () => {
    mocks.getCoreCurrent.mockResolvedValue({
      item: targetOf('build', { availability: 'absent', slots: [] }),
    })
    renderRemoteCoreSection('build')

    const section = await screen.findByTestId('dsh-core-remote-section')
    await within(section).findByTestId('dsh-core-remote-list')
    await waitFor(() => expect(mocks.getCoreCurrent).toHaveBeenCalledTimes(1))

    fireEvent.click(within(section).getByRole('button', { name: 'Refresh' }))

    await waitFor(() => expect(mocks.getCoreCurrent).toHaveBeenCalledTimes(2))
    expect(mocks.getCoreVersions).toHaveBeenCalledTimes(2)
    await waitFor(() => expect(mocks.toast).toHaveBeenCalledWith('Core list refreshed', {}))
  })
})
